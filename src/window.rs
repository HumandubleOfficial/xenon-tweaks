//! The native window: events from Windows go to egui, and its picture goes back without the graphics card.
//! Loading an OpenGL driver would take longer than everything else at startup together, and hold 60 MB of memory.
use crate::{engine::Env, theme, ui::App};
use egui::{ViewportId, ViewportInfo};
use raster::Raster;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SetDIBitsToDevice},
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::windows::IconExtWindows,
    window::{Icon, Window, WindowId},
};

/// What other threads can tell the window.
enum Wake {
    Repaint { after: Duration, pass: u64 },
    Accessibility(egui_winit::accesskit_winit::Event),
}

impl From<egui_winit::accesskit_winit::Event> for Wake {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        Wake::Accessibility(event)
    }
}

struct Open {
    window: Arc<Window>,
    handle: isize,
    state: egui_winit::State,
    app: App,
    raster: Raster,
    info: ViewportInfo,
    /// Shortest time between two frames, from the monitor's refresh rate.
    pace: Duration,
    painted: Instant,
}

struct Shell {
    ctx: egui::Context,
    proxy: EventLoopProxy<Wake>,
    open: Option<Open>,
    next: Option<Instant>,
    error: Option<String>,
}

fn show(handle: isize, raster: &Raster) {
    let (width, height) = (raster.width as i32, raster.height as i32);
    let format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative means the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let window = HWND(handle as *mut _);
    unsafe {
        let dc = GetDC(Some(window));
        SetDIBitsToDevice(
            dc, 0, 0, width as u32, height as u32, 0, 0, 0, height as u32, raster.pixels.as_ptr().cast(), &format, DIB_RGB_COLORS,
        );
        ReleaseDC(Some(window), dc);
    }
}

/// Zoom and window size for a screen with `space` to spare. The pages need 880 by 600.
fn fit(space: egui::Vec2) -> (f32, egui::Vec2) {
    let zoom = (space.x / 880.0).min(space.y / 600.0).clamp(0.5, 1.0);
    (zoom, egui::vec2(1140.0, 780.0).min(space / zoom))
}

impl Open {
    fn new(ctx: &egui::Context, events: &ActiveEventLoop, proxy: &EventLoopProxy<Wake>) -> Result<Self, String> {
        // Laptops with a small or scaled screen have less room than the app likes. The title bar and taskbar take 90.
        let space = events.primary_monitor().map_or(egui::Vec2::INFINITY, |m| {
            let size = m.size().to_logical::<f32>(m.scale_factor());
            egui::vec2(size.width - 16.0, size.height - 90.0)
        });
        let (zoom, size) = fit(space);
        // set_zoom_factor would only count from the second picture on.
        ctx.options_mut(|o| o.zoom_factor = zoom);
        let builder = egui::ViewportBuilder::default()
            .with_title("Xenon Tweaks")
            .with_inner_size(size)
            .with_min_inner_size([880.0, 600.0])
            // Hidden until the first picture is ready, so no empty window flashes up.
            .with_visible(false);
        let window = Arc::new(egui_winit::create_window(ctx, events, &builder).map_err(|e| e.to_string())?);
        // The icon is already in the exe for Explorer. 1 is the number build.rs gives it.
        window.set_window_icon(Icon::from_resource(1, Some(PhysicalSize::new(32, 32))).ok());
        let handle = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => return Err("Windows gave no window handle".into()),
        };
        let mut state = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(8192));
        state.init_accesskit(events, &window, proxy.clone());
        let hertz = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map_or(60, |m| m / 1000).clamp(30, 120);
        Ok(Self {
            app: App::new(ctx, Env::system(), handle),
            window, handle, state,
            raster: Raster::default(),
            info: ViewportInfo::default(),
            pace: Duration::from_secs(1) / hertz,
            painted: Instant::now(),
        })
    }

    /// Runs one frame and returns how long the app can wait for the next.
    fn paint(&mut self, ctx: &egui::Context, events: &ActiveEventLoop) -> Duration {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            // Minimized. Windows asks for a picture when it comes back.
            return Duration::MAX;
        }
        self.painted = Instant::now();
        egui_winit::update_viewport_info(&mut self.info, ctx, &self.window, false);
        let mut input = self.state.take_egui_input(&self.window);
        input.viewports = std::iter::once((ViewportId::ROOT, self.info.clone())).collect();
        let mut output = ctx.run_ui(input, |ui| self.app.show(ui));
        self.state.handle_platform_output_with_event_loop(&self.window, events, output.platform_output);

        self.raster.update_textures(&mut output.textures_delta);
        let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
        self.raster.draw([size.width as usize, size.height as usize], output.pixels_per_point, theme::pal().base, &shapes);
        self.raster.free_textures(&mut output.textures_delta);
        show(self.handle, &self.raster);
        output.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay)
    }
}

impl Shell {
    /// Paints no later than `after` from now, but never faster than the monitor.
    fn schedule(&mut self, after: Duration) {
        let Some(open) = &self.open else { return };
        let Some(at) = Instant::now().checked_add(after) else { return };
        let at = at.max(open.painted + open.pace);
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    fn paint(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        self.next = None;
        let wait = open.paint(&self.ctx, events);
        self.schedule(wait);
    }
}

impl ApplicationHandler<Wake> for Shell {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match Open::new(&self.ctx, events, &self.proxy) {
            Ok(open) => {
                self.open = Some(open);
                self.paint(events);
                if let Some(open) = &self.open {
                    open.window.set_visible(true);
                    // Windows drops what is painted on a hidden window.
                    show(open.handle, &open.raster);
                }
            }
            Err(e) => {
                self.error = Some(e);
                events.exit();
            }
        }
    }

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) && self.next.is_some_and(|n| n <= Instant::now()) {
            self.paint(events);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        let response = open.state.on_window_event(&open.window, &event);
        match event {
            WindowEvent::CloseRequested => {
                // Dropping the app gives quieted programs their priority back.
                self.open = None;
                events.exit();
            }
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => self.paint(events),
            _ if response.repaint => self.schedule(Duration::ZERO),
            _ => {}
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Repaint { after, pass } => {
                // A request from an older frame has been served already.
                if self.ctx.cumulative_pass_nr() <= pass + 1 {
                    self.schedule(after);
                }
            }
            Wake::Accessibility(event) => {
                use egui_winit::accesskit_winit::WindowEvent as Ask;
                match event.window_event {
                    Ask::InitialTreeRequested => self.ctx.enable_accesskit(),
                    Ask::ActionRequested(request) => {
                        if let Some(open) = &mut self.open {
                            open.state.on_accesskit_action_request(request);
                        }
                    }
                    Ask::AccessibilityDeactivated => self.ctx.disable_accesskit(),
                }
                self.schedule(Duration::ZERO);
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        events.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

pub fn run() -> Result<(), String> {
    let events = EventLoop::<Wake>::with_user_event().build().map_err(|e| e.to_string())?;
    let ctx = egui::Context::default();
    let proxy = events.create_proxy();
    let waker = proxy.clone();
    ctx.set_request_repaint_callback(move |ask| {
        // Fails only while the app is closing.
        let _ = waker.send_event(Wake::Repaint { after: ask.delay, pass: ask.current_cumulative_pass_nr });
    });
    let mut shell = Shell { ctx, proxy, open: None, next: None, error: None };
    events.run_app(&mut shell).map_err(|e| e.to_string())?;
    shell.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn the_window_fits_common_screens() {
        assert_eq!(fit(egui::Vec2::INFINITY), (1.0, vec2(1140.0, 780.0)));
        // 1920 by 1080, then the same at 150%, 1366 by 768 at 100% and 125%, and 1024 by 768.
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0), (1366.0, 768.0), (1092.8, 614.4), (1024.0, 768.0)] {
            let space = vec2(w - 16.0, h - 90.0);
            let (zoom, size) = fit(space);
            assert!((size * zoom).x <= space.x + 0.1 && (size * zoom).y <= space.y + 0.1, "{w} by {h}");
            assert!(size.x >= 879.9 && size.y >= 599.9 && zoom > 0.85, "{w} by {h}: {zoom} {size}");
        }
    }
}
