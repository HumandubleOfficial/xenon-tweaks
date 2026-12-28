//! Colours, fonts, motion and the custom widgets.
use egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use std::{cell::Cell, sync::Arc};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    pub base: Color32,
    pub rail: Color32,
    /// Buttons, tracks and hovered rows.
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Filled controls, and what sits on them.
    pub accent: Color32,
    pub on_accent: Color32,
    /// The accent as text or a thin mark on the page.
    pub mark: Color32,
    /// The big panel on Home.
    pub slab: Color32,
    pub on_slab: Color32,
    pub lit: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub bad: Color32,
    /// Chart series.
    pub before: Color32,
    pub after: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const CRIMSON_DARK: Palette = Palette {
    base: hex(0x1D1B1C), rail: hex(0x151314), raised: hex(0x332F30), hover: hex(0x453F41), line: hex(0x353132),
    text: hex(0xF5F1F1), muted: hex(0xACA4A5), accent: hex(0xCE1836), on_accent: hex(0xFFFFFF), mark: hex(0xFF6F82),
    slab: hex(0xAE112C), on_slab: hex(0xFFFFFF), lit: hex(0xFFFFFF),
    good: hex(0x7CC79A), warn: hex(0xE6B35C), bad: hex(0xFF8A7A), before: hex(0xD9853B), after: hex(0x5F96F0),
};
const CRIMSON_LIGHT: Palette = Palette {
    base: hex(0xFAFAFA), rail: hex(0xEEECEC), raised: hex(0xE3DFDF), hover: hex(0xD3CDCD), line: hex(0xDCD8D8),
    text: hex(0x1F1B1C), muted: hex(0x645C5E), accent: hex(0xB3122E), on_accent: hex(0xFFFFFF), mark: hex(0xB3122E),
    slab: hex(0xB3122E), on_slab: hex(0xFFFFFF), lit: hex(0xFFFFFF),
    good: hex(0x2A7A4B), warn: hex(0x8A5A00), bad: hex(0xB3261E), before: hex(0xB5601A), after: hex(0x2F6BD0),
};
const BLUE_DARK: Palette = Palette {
    base: hex(0x111723), rail: hex(0x0B0F18), raised: hex(0x293449), hover: hex(0x384663), line: hex(0x263044),
    text: hex(0xECF1F9), muted: hex(0x9DA9BD), accent: hex(0xA9C7FF), on_accent: hex(0x0B0F18), mark: hex(0xA9C7FF),
    slab: hex(0x1D3568), on_slab: hex(0xF2F6FF), lit: hex(0xA9C7FF),
    good: hex(0x7FD6B0), warn: hex(0xE8B765), bad: hex(0xF08C8C), before: hex(0xD9853B), after: hex(0x5F96F0),
};
const BLUE_LIGHT: Palette = Palette {
    base: hex(0xF9FAFD), rail: hex(0xEAEEF6), raised: hex(0xDCE3EF), hover: hex(0xC9D3E5), line: hex(0xD5DCE8),
    text: hex(0x151B27), muted: hex(0x55607A), accent: hex(0x2456C7), on_accent: hex(0xFFFFFF), mark: hex(0x2456C7),
    slab: hex(0x2456C7), on_slab: hex(0xFFFFFF), lit: hex(0xFFFFFF),
    good: hex(0x2A7A4B), warn: hex(0x8A5A00), bad: hex(0xB3261E), before: hex(0xB5601A), after: hex(0x2F6BD0),
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    pub blue: bool,
    pub light: bool,
}

impl Look {
    fn palette(self) -> Palette {
        match (self.blue, self.light) {
            (false, false) => CRIMSON_DARK,
            (false, true) => CRIMSON_LIGHT,
            (true, false) => BLUE_DARK,
            (true, true) => BLUE_LIGHT,
        }
    }

    pub fn from_text(text: &str) -> Self {
        Self { blue: text.contains("blue"), light: text.contains("light") }
    }

    pub fn to_text(self) -> String {
        format!("{} {}", if self.blue { "blue" } else { "crimson" }, if self.light { "light" } else { "dark" })
    }
}

thread_local! {
    static NOW: Cell<Palette> = const { Cell::new(CRIMSON_DARK) };
}

/// The colours of this frame.
pub fn pal() -> Palette {
    NOW.get()
}

impl Palette {
    fn mix(self, to: Self, t: f32) -> Self {
        let m = |a: Color32, b: Color32| a.lerp_to_gamma(b, t);
        Self {
            base: m(self.base, to.base), rail: m(self.rail, to.rail), raised: m(self.raised, to.raised), hover: m(self.hover, to.hover),
            line: m(self.line, to.line), text: m(self.text, to.text), muted: m(self.muted, to.muted), accent: m(self.accent, to.accent),
            on_accent: m(self.on_accent, to.on_accent), mark: m(self.mark, to.mark), slab: m(self.slab, to.slab),
            on_slab: m(self.on_slab, to.on_slab), lit: m(self.lit, to.lit), good: m(self.good, to.good), warn: m(self.warn, to.warn),
            bad: m(self.bad, to.bad), before: m(self.before, to.before), after: m(self.after, to.after),
        }
    }
}

/// Fades from one look to another instead of flashing.
pub struct Fade {
    from: Palette,
    look: Look,
    since: f64,
}

impl Fade {
    pub fn new(look: Look) -> Self {
        NOW.set(look.palette());
        Self { from: look.palette(), look, since: f64::NEG_INFINITY }
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn go(&mut self, look: Look, now: f64) {
        *self = Self { from: pal(), look, since: now };
    }

    /// Sets this frame's colours. True when they changed.
    pub fn tick(&self, ctx: &egui::Context, now: f64, motion: bool) -> bool {
        let t = if motion { ease((now - self.since) as f32 / 0.32) } else { 1.0 };
        let next = self.from.mix(self.look.palette(), t);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let changed = next != NOW.replace(next);
        if changed {
            paint_visuals(ctx, self.look.light);
        }
        changed
    }
}

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// Names and headings.
pub fn heading(size: f32) -> FontId {
    FontId::new(size, family("heading"))
}

/// Big numbers and page titles.
pub fn figure(size: f32) -> FontId {
    FontId::new(size, family("figure"))
}

pub fn install(ctx: &egui::Context, light: bool) {
    let mut fonts = FontDefinitions::empty();
    // All three ship with Windows, so the app carries no fonts of its own.
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
    let read = |names: &[&str]| names.iter().find_map(|n| std::fs::read(dir.join(n)).ok()).map(Arc::new);
    let body = read(&["segoeui.ttf", "arial.ttf", "tahoma.ttf"]).expect("Windows has no Segoe UI, Arial or Tahoma font");
    let bold = read(&["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]).unwrap_or_else(|| body.clone());
    let din = read(&["bahnschrift.ttf"]);
    let mut add = |name: &str, data: &Arc<Vec<u8>>, tweak: egui::FontTweak| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data.to_vec()).tweak(tweak)));
    };
    add("body", &body, Default::default());
    add("heading", &bold, Default::default());
    match &din {
        Some(data) => {
            let coords = egui::epaint::text::VariationCoords::new([(b"wght", 700.0), (b"wdth", 78.0)]);
            add("figure", data, egui::FontTweak { y_offset_factor: 0.09, coords, ..Default::default() });
        }
        None => add("figure", &bold, Default::default()),
    }
    let stack = |first: &str| vec![first.to_owned(), "body".to_owned()];
    fonts.families.insert(FontFamily::Proportional, vec!["body".into()]);
    fonts.families.insert(FontFamily::Monospace, vec!["body".into()]);
    fonts.families.insert(family("heading"), stack("heading"));
    fonts.families.insert(family("figure"), stack("figure"));
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(13.0));
        s.spacing.item_spacing = vec2(10.0, 6.0);
        s.spacing.button_padding = vec2(14.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.scroll = egui::style::ScrollStyle::thin();
    });
    paint_visuals(ctx, light);
}

fn paint_visuals(ctx: &egui::Context, light: bool) {
    let c = pal();
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = c.base;
        v.window_fill = c.base;
        v.window_stroke = Stroke::new(1.0, c.hover);
        v.extreme_bg_color = c.base;
        v.override_text_color = Some(c.text);
        v.selection.bg_fill = c.accent.lerp_to_gamma(c.base, 0.55);
        v.selection.stroke = Stroke::new(1.5, c.mark);
        v.window_corner_radius = CornerRadius::same(4);
        v.menu_corner_radius = CornerRadius::same(4);
        for (w, fill) in [
            (&mut v.widgets.inactive, c.raised),
            (&mut v.widgets.hovered, c.hover),
            (&mut v.widgets.active, c.hover),
            (&mut v.widgets.open, c.hover),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = CornerRadius::same(4);
            w.expansion = 0.0;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.5, c.text);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c.line);
    });
}

/// Fast start, soft landing.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Lands a little too far and settles, like a real switch.
pub fn snap(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.2 * u * u * u + 1.2 * u * u
}

/// A band of light that crosses `rect` once while `t` goes from 0 to 1.
pub fn sweep(painter: &Painter, rect: Rect, t: f32, color: Color32) {
    if t <= 0.0 || t >= 1.0 {
        return;
    }
    const SLANT: f32 = 14.0;
    let half = (rect.width() * 0.16).clamp(24.0, 110.0);
    let x = egui::lerp(rect.left() - half - SLANT..=rect.right() + half + SLANT, t);
    let mut mesh = egui::Mesh::default();
    for (dx, ink) in [(-half, Color32::TRANSPARENT), (0.0, color), (half, Color32::TRANSPARENT)] {
        mesh.colored_vertex(pos2(x + dx + SLANT, rect.top()), ink);
        mesh.colored_vertex(pos2(x + dx - SLANT, rect.bottom()), ink);
    }
    for i in [0, 2] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 3, i + 2);
    }
    painter.with_clip_rect(rect.intersect(painter.clip_rect())).add(mesh);
}

/// A soft round light.
pub fn glow(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    const STEPS: u32 = 32;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    // The middle ring makes the light fall off softly instead of in a straight line.
    for (size, ink) in [(0.45, color.gamma_multiply(0.38)), (1.0, Color32::TRANSPARENT)] {
        for i in 0..STEPS {
            mesh.colored_vertex(center + egui::Vec2::angled(i as f32 / STEPS as f32 * std::f32::consts::TAU) * radius * size, ink);
        }
    }
    for i in 0..STEPS {
        let (a, b) = (1 + i, 1 + (i + 1) % STEPS);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + STEPS, b);
        mesh.add_triangle(b, a + STEPS, b + STEPS);
    }
    painter.add(mesh);
}

fn focus_ring(ui: &Ui, response: &Response, color: Color32) {
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect.expand(3.0), 6.0, Stroke::new(2.0, color), StrokeKind::Middle);
    }
}

/// On/off switch. Returns the response; the caller owns the state.
pub fn switch(ui: &mut Ui, on: bool, enabled: bool, label: &str) -> Response {
    let c = pal();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(42.0, 22.0), sense);
    response.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, label));
    let raw = ui.ctx().animate_bool_with_time(response.id, on, 0.24);
    // Both directions start fast, so turning off feels the same as turning on.
    let t = if on { snap(raw) } else { 1.0 - snap(1.0 - raw) };
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered() && enabled, 0.12);
    let fade = |color: Color32| if enabled { color } else { color.lerp_to_gamma(c.base, 0.5) };
    ui.painter().rect_filled(rect, 4.0, fade(c.raised.lerp_to_gamma(c.hover, hover).lerp_to_gamma(c.accent, t.clamp(0.0, 1.0))));
    // The knob stretches while it travels.
    let width = 15.0 + 7.0 * (1.0 - (2.0 * raw - 1.0).abs());
    let x = egui::lerp(rect.left() + 3.5 + width / 2.0..=rect.right() - 3.5 - width / 2.0, t);
    let knob = Rect::from_center_size(pos2(x, rect.center().y), vec2(width, 15.0)).intersect(rect.shrink(2.0));
    ui.painter().rect_filled(knob, 2.5, fade(c.muted.lerp_to_gamma(c.on_accent, t.clamp(0.0, 1.0))));
    focus_ring(ui, &response, c.mark);
    response
}

/// The main action of a page.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let c = pal();
    solid_button(ui, text, enabled, c.accent, c.on_accent, c.raised, c.muted)
}

/// The same button on the big panel.
pub fn slab_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let c = pal();
    solid_button(ui, text, enabled, c.on_slab, c.slab, c.slab.lerp_to_gamma(Color32::BLACK, 0.25), c.on_slab.gamma_multiply(0.7))
}

fn solid_button(ui: &mut Ui, text: &str, enabled: bool, fill: Color32, ink: Color32, off: Color32, off_ink: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), heading(15.5), ink);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 44.0, 40.0), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered() && enabled, 0.14);
    let press = ui.ctx().animate_bool_with_time(response.id.with("press"), response.is_pointer_button_down_on(), 0.07);
    let shape = rect.shrink2(vec2(press * 2.0, press));
    let (fill, ink) = if enabled { (fill.lerp_to_gamma(ink, hover * 0.14), ink) } else { (off, off_ink) };
    ui.painter().rect_filled(shape, 4.0, fill);
    if response.hovered() && enabled {
        let t = ui.ctx().animate_bool_with_time(response.id.with("sheen"), true, 0.55);
        sweep(ui.painter(), shape.shrink(1.0), t, ink.gamma_multiply(0.22));
    } else {
        ui.ctx().animate_bool_with_time(response.id.with("sheen"), false, 0.0);
    }
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, ink);
    focus_ring(ui, &response, fill);
    response
}

/// Words in a row. A bar slides under the selected one.
pub fn tabs(ui: &mut Ui, names: &[String], selected: &mut usize, font: FontId, ink: Color32, bar: Color32) -> Option<usize> {
    let mut hovered = None;
    let galleys: Vec<_> = names.iter().map(|n| ui.painter().layout_no_wrap(n.clone(), font.clone(), ink)).collect();
    const GAP: f32 = 22.0;
    let height = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + 12.0;
    let width: f32 = galleys.iter().map(|g| g.size().x + GAP).sum::<f32>() - GAP;
    let (rect, whole) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut x = rect.left();
    let mut target = rect;
    for (i, galley) in galleys.into_iter().enumerate() {
        let part = Rect::from_min_size(pos2(x, rect.top()), vec2(galley.size().x, height));
        x = part.right() + GAP;
        let response = ui.interact(part.expand2(vec2(GAP / 2.0, 0.0)), whole.id.with(i), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, *selected == i, &names[i]));
        if response.clicked() {
            *selected = i;
        }
        if response.hovered() {
            hovered = Some(i);
        }
        let on = ui.ctx().animate_bool_with_time(response.id, *selected == i || response.hovered(), 0.15);
        let faded = ink.gamma_multiply(0.68 + 0.32 * on);
        ui.painter().galley_with_override_text_color(part.left_top() + vec2(0.0, 3.0), galley, faded);
        if *selected == i {
            target = part;
        }
        if response.has_focus() {
            ui.painter().rect_stroke(part.expand(4.0), 4.0, Stroke::new(2.0, bar), StrokeKind::Middle);
        }
    }
    let left = ui.ctx().animate_value_with_time(whole.id.with("x"), target.left() - rect.left(), 0.2) + rect.left();
    let wide = ui.ctx().animate_value_with_time(whole.id.with("w"), target.width(), 0.2);
    ui.painter().rect_filled(Rect::from_min_size(pos2(left, rect.bottom() - 3.0), vec2(wide, 3.0)), 0.0, bar);
    hovered
}

/// Opens and closes a drawer. The arrow turns with it.
pub fn chevron(ui: &mut Ui, open: bool, label: &str) -> Response {
    let c = pal();
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
    let turn = ease(ui.ctx().animate_bool_with_time(response.id.with("open"), open, 0.2)) * std::f32::consts::PI;
    let spin = egui::emath::Rot2::from_angle(turn);
    let points = [vec2(-4.5, -2.0), vec2(0.0, 2.5), vec2(4.5, -2.0)].map(|v| rect.center() + spin * v);
    ui.painter().add(egui::Shape::line(points.to_vec(), Stroke::new(1.6, c.muted.lerp_to_gamma(c.text, hover))));
    focus_ring(ui, &response, c.mark);
    response
}

/// A box to tick, with its label.
pub fn check(ui: &mut Ui, on: bool, label: &str) -> Response {
    let c = pal();
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(14.5), c.text);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 27.0, 26.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label));
    let t = ease(ui.ctx().animate_bool_with_time(response.id, on, 0.16));
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    let square = Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(17.0, 17.0));
    let p = ui.painter();
    p.rect_filled(square, 3.0, c.accent.gamma_multiply(t));
    p.rect_stroke(square, 3.0, Stroke::new(1.5, c.muted.lerp_to_gamma(c.text, hover).lerp_to_gamma(c.accent, t)), StrokeKind::Inside);
    // The tick is drawn from its short end to its long end.
    let (a, b, z) = (square.center() + vec2(-4.0, 0.0), square.center() + vec2(-1.2, 3.0), square.center() + vec2(4.2, -3.2));
    let ink = Stroke::new(1.8, c.on_accent.gamma_multiply(t));
    p.line_segment([a, a.lerp(b, (t * 3.0).min(1.0))], ink);
    if t > 0.33 {
        p.line_segment([b, b.lerp(z, (t - 0.33) / 0.67)], ink);
    }
    p.galley(pos2(square.right() + 9.0, rect.center().y - galley.size().y / 2.0), galley, c.text);
    focus_ring(ui, &response, c.mark);
    response
}

/// A colour to choose. The chosen one is framed.
pub fn swatch(ui: &mut Ui, color: Color32, selected: bool, label: &str) -> Response {
    let c = pal();
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, label));
    let on = ease(ui.ctx().animate_bool_with_time(response.id, selected || response.hovered(), 0.16));
    ui.painter().rect_stroke(rect.shrink(1.0), 4.0, Stroke::new(1.5, c.text.gamma_multiply(on)), StrokeKind::Inside);
    ui.painter().rect_filled(rect.shrink(3.0 + 2.0 * on), 2.0, color);
    focus_ring(ui, &response, c.mark);
    response.on_hover_text(label)
}

pub fn swatch_color(blue: bool) -> Color32 {
    if blue { hex(0x4F82E8) } else { hex(0xC4142F) }
}

/// A whole number whose digits roll like a counter. Returns its right edge.
pub fn counter(painter: &Painter, at: Pos2, font: FontId, color: Color32, value: f32) -> f32 {
    let digit = |d: u32| painter.layout_no_wrap(d.to_string(), font.clone(), color);
    let size = digit(0).size();
    let value = value.max(0.0);
    let places = (value.round().max(1.0).log10().floor() as u32) + 1;
    let clip = painter.with_clip_rect(Rect::from_min_size(at, vec2(size.x * places as f32 + 2.0, size.y)).intersect(painter.clip_rect()));
    for place in 0..places {
        let unit = 10f32.powi(place as i32);
        let whole = (value / unit).floor();
        // A digit only moves while every digit to its right passes nine.
        let turn = (value - whole * unit - (unit - 1.0)).clamp(0.0, 1.0);
        let x = at.x + size.x * (places - 1 - place) as f32;
        for (d, y) in [(whole, -turn), (whole + 1.0, 1.0 - turn)] {
            if y.abs() < 1.0 && !(d == 0.0 && place > 0) {
                let galley = digit(d as u32 % 10);
                let x = x + (size.x - galley.size().x) / 2.0;
                clip.galley_with_override_text_color(pos2(x, at.y + y * size.y), galley, color.gamma_multiply(1.0 - y.abs() * 0.6));
            }
        }
    }
    at.x + size.x * places as f32
}


#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_is_readable_in_every_look() {
        for (blue, light) in [(false, false), (false, true), (true, false), (true, true)] {
            let look = Look { blue, light };
            let c = look.palette();
            assert_eq!(Look::from_text(&look.to_text()), look);
            for (name, ink, paper) in [
                ("text", c.text, c.base), ("muted", c.muted, c.base), ("muted on rail", c.muted, c.rail), ("mark", c.mark, c.base),
                ("on accent", c.on_accent, c.accent), ("on slab", c.on_slab, c.slab), ("warn", c.warn, c.base), ("bad", c.bad, c.base),
                ("good", c.good, c.base), ("button", c.text, c.raised),
            ] {
                assert!(contrast(ink, paper) >= 4.5, "{} {name}: {:.2}", look.to_text(), contrast(ink, paper));
            }
        }
    }
}
