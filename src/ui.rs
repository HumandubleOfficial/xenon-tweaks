//! The window.
use crate::{
    background::{self, Program, Sampler, Watcher},
    bench::{self, Runs},
    bloat, board, chart,
    engine::{self, Change, Env, Outcome, Reader, Result, Target},
    health::{self, Finding, Level},
    logo, net, nvidia, startup,
    sys::{self, Hardware},
    theme::{self, Fade, Look, pal},
    tweaks::{self, Group, Impact, Preset, Tweak},
    update::{self, Update},
};
use egui::{self, Align, Align2, Color32, FontId, Layout, Rect, RichText, Sense, Ui, pos2, vec2};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc, OnceLock,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Home,
    Tweaks(Group),
    Running,
    Benchmark,
    Restore,
}

/// Page, name, and whether a gap goes above it.
const PAGES: [(Page, &str, bool); 10] = [
    (Page::Home, "Home", false),
    (Page::Tweaks(Group::Fortnite), "Fortnite", true),
    (Page::Tweaks(Group::Windows), "Windows", false),
    (Page::Tweaks(Group::Nvidia), "NVIDIA driver", false),
    (Page::Tweaks(Group::Network), "Network", false),
    (Page::Tweaks(Group::Debloat), "Debloat", false),
    (Page::Tweaks(Group::Deep), "Deep tweaks", false),
    (Page::Running, "Running apps", true),
    (Page::Benchmark, "Benchmark", false),
    (Page::Restore, "Restore", false),
];

const PRESETS: [(Preset, &str, &str); 3] = [
    (Preset::Competitive, "Competitive", "Lowest delay with a sharp image and medium view distance."),
    (Preset::MaxFps, "Max FPS", "Lowest settings everywhere, matched to your graphics card."),
    (Preset::Extreme, "Extreme", "Max FPS, plus full debloat, network and deep system tweaks."),
];

/// Whether the Fortnite config can be edited.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Config {
    Ready,
    Missing,
    /// Written by an old build, not the current season.
    Old,
    Running,
}

/// (processes, MB of memory in use)
type Load = (usize, u64);

fn load_now() -> Load {
    (sys::processes().len(), sys::memory_used_mb())
}

/// Everything the window shows about this PC.
#[derive(Clone)]
pub struct Snapshot {
    pub hw: Hardware,
    pub tweaks: Vec<Tweak>,
    pub active: Vec<Option<usize>>,
    /// Current value of every setting in the catalog, as text.
    pub values: Vec<(Target, String)>,
    pub backup: Vec<Change>,
    pub findings: Vec<Finding>,
    pub config: Config,
    pub startup: Vec<startup::Item>,
    pub store_apps: Vec<bloat::App>,
    pub runs: Runs,
    pub shader_cache_mb: u64,
    /// Load right before the first change.
    pub load_before: Option<Load>,
}

fn load_path(env: &Env) -> std::path::PathBuf {
    env.data.join("load-before.json")
}

impl Snapshot {
    pub fn take(env: &Env) -> Self {
        // The slow parts do not depend on each other.
        let (hw, store_apps, shader_cache_mb) = std::thread::scope(|s| {
            let apps = s.spawn(bloat::apps);
            let cache = s.spawn(sys::shader_cache_mb);
            (Hardware::detect(), apps.join().unwrap_or_default(), cache.join().unwrap_or_default())
        });
        // These processors rely on Game Bar to put games on the fast cores.
        let mut store_apps = store_apps;
        store_apps.retain(|a| a.package != bloat::GAME_BAR || !tweaks::has_two_core_groups(&hw.cpu));
        let reader = Reader::new(env);
        let tweaks = tweaks::catalog(&hw, &reader);
        let active = tweaks.iter().map(|t| t.active(&reader)).collect();
        let mut seen = HashSet::new();
        let mut values: Vec<(Target, String)> = Vec::new();
        for target in tweaks.iter().flat_map(|t| t.targets()) {
            if seen.insert(target.to_string()) {
                let text = reader.read(target).map_or("unreadable".into(), |v| engine::show_value(&v));
                values.push((target.clone(), text));
            }
        }
        let config = if sys::fortnite_running() {
            Config::Running
        } else if !env.ini.exists() {
            Config::Missing
        } else if !reader.has_section(tweaks::RENDERER) {
            Config::Old
        } else {
            Config::Ready
        };
        let findings = health::check(&hw, sys::refresh_rate().map_or(0, |r| r.max));
        Self {
            startup: startup::list(&reader),
            runs: Runs::load(env),
            backup: engine::load_backup(env).unwrap_or_default(),
            load_before: std::fs::read(load_path(env)).ok().and_then(|b| serde_json::from_slice(&b).ok()),
            hw, active, values, findings, config, tweaks, store_apps, shader_cache_mb,
        }
    }

    fn usable(&self, t: &Tweak) -> bool {
        t.group != Group::Fortnite || self.config == Config::Ready
    }

    /// True when Xenon Tweaks changed this tweak, so it can be undone.
    fn changed_by_us(&self, t: &Tweak) -> bool {
        t.targets().any(|target| self.saved(target))
    }

    fn saved(&self, target: &Target) -> bool {
        self.backup.iter().any(|(b, _)| b == target)
    }

    fn rows(&self) -> impl Iterator<Item = (&Tweak, Option<usize>)> {
        self.tweaks.iter().zip(self.active.iter().copied())
    }

    fn lit(&self, t: &Tweak, active: Option<usize>) -> bool {
        self.usable(t) && is_lit(t, active)
    }

    /// Tweaks a preset would still change, in one group or in all.
    fn missing(&self, preset: Preset, group: Option<Group>) -> Vec<&Tweak> {
        self.rows()
            .filter(|(t, a)| {
                self.usable(t) && group.is_none_or(|g| t.group == g) && t.preset(preset).is_some_and(|p| *a != Some(p))
            })
            .map(|(t, _)| t)
            .collect()
    }
}

/// Load of the last minute, sampled once a second while the window is in front.
#[derive(Default)]
struct Live {
    at: Option<f64>,
    times: (u64, u64),
    cpu: VecDeque<f32>,
    gpu: VecDeque<f32>,
    gpu_temp: i32,
    load: Load,
}

impl Live {
    fn sample(&mut self, now: f64) {
        if self.at.is_some_and(|at| now - at < 1.0) {
            return;
        }
        let times = sys::cpu_times();
        let (idle, total) = (times.0 - self.times.0, times.1 - self.times.1);
        if self.at.is_some() && total > 0 {
            push(&mut self.cpu, 100.0 * (1.0 - idle as f32 / total as f32));
        }
        self.times = times;
        self.at = Some(now);
        self.load = load_now();
        if let Some((load, temp)) = nvidia::live() {
            push(&mut self.gpu, load);
            self.gpu_temp = temp;
        }
    }
}

fn push(values: &mut VecDeque<f32>, v: f32) {
    if values.len() == 60 {
        values.pop_front();
    }
    values.push_back(v);
}

enum Job {
    Refresh,
    Apply(Vec<Change>),
    Restore(Option<Vec<Target>>),
    Record(Slot),
    ClearRuns,
    ClearShaderCache,
    RemoveApps(Vec<String>),
    TestConnection,
    CloseApp(String),
    Update(Update),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    Before,
    After,
}

struct Done {
    pc: Snapshot,
    message: Option<Message>,
    report: Option<net::Report>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tone {
    Good,
    Plain,
    Warn,
    Bad,
}

impl Tone {
    fn color(self) -> Color32 {
        match self {
            Tone::Good => pal().good,
            Tone::Plain => pal().muted,
            Tone::Warn => pal().warn,
            Tone::Bad => pal().bad,
        }
    }
}

#[derive(Clone)]
struct Message {
    text: String,
    tone: Tone,
}

/// Names for questions that are not about one tweak.
const SHADER_CACHE: &str = "shader-cache";
const STORE_APPS: &str = "store-apps-removal";

pub struct App {
    env: Env,
    page: Page,
    /// When the current page opened, and from which side it comes in.
    page_since: f64,
    page_from: f32,
    /// When the board last changed.
    board_since: Option<f64>,
    motion: bool,
    fade: Fade,
    /// Native window handle, for the title bar colour. 0 in tests.
    pub window: isize,
    search: String,
    /// Which rows the lists show: all, off, changed by this app.
    filter: usize,
    /// Index into `PRESETS`.
    preset: usize,
    /// Preset under the pointer, shown on the board.
    preview: Option<usize>,
    pc: Option<Snapshot>,
    live: Live,
    sampler: Sampler,
    programs: Vec<Program>,
    programs_at: Option<f64>,
    /// Store apps picked for removal.
    picked: Option<HashSet<String>>,
    report: Option<net::Report>,
    busy: bool,
    /// What the running job is, in words.
    working: &'static str,
    restart: bool,
    /// A running watcher and the (quiet, timer) options it was started with.
    watcher: Option<(Watcher, (bool, bool))>,
    quiet: bool,
    /// Tweak or action whose warning is waiting for an answer.
    confirm: Option<&'static str>,
    /// Tweak whose exact changes are shown.
    open: Option<&'static str>,
    message: Option<(Message, f64)>,
    had_focus: bool,
    /// A newer release, once the check has found one.
    update: Arc<OnceLock<Update>>,
    /// When the first picture was drawn.
    born: Option<f64>,
    /// Where the big panel was in the last picture.
    slab: Rect,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl App {
    fn empty(env: Env, look: Look) -> Self {
        let (tx, rx) = channel();
        Self {
            env, page: Page::Home, page_since: 0.0, page_from: 1.0, board_since: None, motion: true, fade: Fade::new(look), window: 0,
            search: String::new(), filter: 0, preset: 1, preview: None, pc: None, live: Live::default(), sampler: Sampler::default(),
            programs: Vec::new(), programs_at: None, picked: None, report: None, busy: false, working: "", restart: false, watcher: None,
            quiet: false, confirm: None, open: None, message: None, had_focus: true, update: Arc::default(), born: None, slab: Rect::NOTHING, tx, rx,
        }
    }

    pub fn new(ctx: &egui::Context, env: Env, window: isize) -> Self {
        let look = std::fs::read_to_string(env.data.join("look.txt"))
            .map_or(Look { blue: false, light: sys::prefers_light() }, |t| Look::from_text(&t));
        let mut app = Self::empty(env, look);
        app.window = window;
        theme::install(ctx, look.light);
        app.tint();
        app.motion = sys::animations_allowed();
        app.quiet = app.quiet_marker().exists();
        app.start(ctx, Job::Refresh);
        let (found, ctx) = (app.update.clone(), ctx.clone());
        std::thread::spawn(move || {
            if let Some(update) = update::check() {
                let _ = found.set(update);
                ctx.request_repaint();
            }
        });
        app
    }

    fn tint(&self) {
        if self.window != 0 {
            let [r, g, b, _] = pal().rail.to_array();
            sys::tint_title_bar(self.window, [r, g, b], self.fade.look().light);
        }
    }

    fn set_look(&mut self, look: Look, now: f64) {
        if look != self.fade.look() {
            self.fade.go(look, now);
            // Losing the file only means the default look next time.
            let _ = std::fs::create_dir_all(&self.env.data).and_then(|()| std::fs::write(self.env.data.join("look.txt"), look.to_text()));
        }
    }

    fn quiet_marker(&self) -> std::path::PathBuf {
        self.env.data.join("quiet-background-apps")
    }

    fn set_quiet(&mut self, on: bool) {
        let marker = self.quiet_marker();
        // Losing the marker only means the switch is off next time.
        let _ = if on {
            std::fs::create_dir_all(&self.env.data).and_then(|()| std::fs::write(marker, b""))
        } else {
            std::fs::remove_file(marker)
        };
        self.quiet = on;
    }

    /// Keeps the background watcher in step with the settings.
    fn sync_watcher(&mut self, pc: &Snapshot) {
        let timer = pc.rows().any(|(t, a)| t.id == "d-timer" && a.is_some());
        let wanted = (self.quiet, timer);
        if self.watcher.as_ref().map(|(_, w)| *w) != Some(wanted) {
            // The old one must let go before a new one starts.
            self.watcher = None;
            if wanted != (false, false) {
                self.watcher = Some((Watcher::start(wanted.0, wanted.1), wanted));
            }
        }
    }

    /// Runs work off the UI thread, so the window never freezes during an admin prompt.
    fn start(&mut self, ctx: &egui::Context, job: Job) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.working = match job {
            Job::Refresh => "",
            Job::Record(_) => "Recording",
            Job::RemoveApps(_) => "Removing apps",
            Job::TestConnection => "Testing connection",
            Job::Update(_) => "Updating",
            _ => "Working",
        };
        if !matches!(job, Job::Refresh) {
            self.message = None;
        }
        let (env, tx, ctx, window) = (self.env.clone(), self.tx.clone(), ctx.clone(), self.window);
        std::thread::spawn(move || {
            let (mut message, mut report) = (None, None);
            match job {
                Job::Refresh => {}
                Job::Apply(changes) => {
                    if !load_path(&env).exists()
                        && let Ok(json) = serde_json::to_vec(&load_now())
                    {
                        // Losing this only hides the comparison on Home.
                        let _ = std::fs::create_dir_all(&env.data).and_then(|()| std::fs::write(load_path(&env), json));
                    }
                    message = Some(describe(engine::apply(&env, changes), "Changed"));
                }
                Job::Restore(only) => {
                    message = Some(describe(engine::restore(&env, only.as_deref()), "Restored"));
                    if engine::load_backup(&env).is_ok_and(|b| b.is_empty()) {
                        let _ = std::fs::remove_file(load_path(&env));
                    }
                }
                Job::Record(slot) => message = Some(record(&env, slot)),
                Job::ClearRuns => message = Runs::default().save(&env).err().map(|text| Message { text, tone: Tone::Bad }),
                Job::ClearShaderCache => message = Some(clear_shader_cache()),
                Job::RemoveApps(names) => message = Some(remove_apps(&env, &names)),
                Job::TestConnection => match net::test() {
                    Ok(r) => report = Some(r),
                    Err(text) => message = Some(Message { text, tone: Tone::Bad }),
                },
                Job::CloseApp(exe) => {
                    background::close_app(&exe);
                    std::thread::sleep(Duration::from_millis(1200));
                }
                Job::Update(to) => match update::install(&to) {
                    // The new version is open already.
                    Ok(()) => return background::close_window(window),
                    Err(text) => message = Some(Message { text, tone: Tone::Bad }),
                },
            }
            if message.is_some() {
                sys::notify_windows();
            }
            let _ = tx.send(Done { pc: Snapshot::take(&env), message, report });
            ctx.request_repaint();
        });
    }

    fn finish(&mut self, now: f64) {
        while let Ok(done) = self.rx.try_recv() {
            self.busy = false;
            self.report = done.report.or(self.report.take());
            if let Some(message) = done.message {
                if let Some(old) = &self.pc {
                    self.restart |= old.tweaks.iter().any(|t| {
                        let state = |s: &Snapshot| s.tweaks.iter().position(|x| x.id == t.id).map(|i| s.active[i]);
                        t.restart && state(old) != state(&done.pc)
                    });
                    if old.active != done.pc.active {
                        self.board_since = Some(now);
                    }
                }
                self.message = Some((message, now));
            }
            self.board_since.get_or_insert(now);
            self.pc = Some(done.pc);
        }
    }

    fn go(&mut self, page: Page, now: f64) {
        let place = |p: Page| PAGES.iter().position(|(x, ..)| *x == p);
        if self.page != page || !self.search.is_empty() {
            self.page_since = now;
            self.page_from = if place(page) < place(self.page) { -1.0 } else { 1.0 };
        }
        self.page = page;
        self.search.clear();
        self.confirm = None;
        self.open = None;
        self.filter = 0;
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.finish(now);
        if self.fade.tick(&ctx, now, self.motion) {
            self.tint();
        }
        // Settings may have changed elsewhere, so look again when the user comes back.
        let born = *self.born.get_or_insert(now);
        // Lists read this to bring their rows in one after another.
        let page_age = if self.motion { (now - self.page_since) as f32 } else { f32::MAX };
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(PAGE_AGE), page_age));
        if self.motion && (page_age < 0.7 || now - born < 1.0) {
            ctx.request_repaint();
        }
        let focus = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focus && !self.had_focus {
            self.start(&ctx, Job::Refresh);
        }
        self.had_focus = focus;

        egui::Panel::left("rail")
            .exact_size(196.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(pal().rail).inner_margin(egui::Margin::symmetric(14, 16)))
            .show(ui, |ui| self.rail(ui, now));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal().base)).show(ui, |ui| {
            let Some(pc) = self.pc.take() else {
                // The panel is already there while the PC is being read, so nothing jumps.
                if self.page == Page::Home {
                    let rect = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), 200.0));
                    ui.painter().rect_filled(rect, 0.0, pal().slab);
                    ui.painter().text(rect.min + vec2(36.0, 30.0), Align2::LEFT_TOP, "Reading your PC", theme::figure(30.0), pal().on_slab);
                }
                return;
            };
            self.sync_watcher(&pc);
            // A page slides in from the side its name is on.
            let t = if self.motion { theme::ease((now - self.page_since) as f32 / 0.26) } else { 1.0 };
            if t < 1.0 {
                ctx.request_repaint();
            }
            ui.multiply_opacity(t);
            let searching = !self.search.trim().is_empty();
            let scroll = if searching { "search".to_owned() } else { format!("{:?}", self.page) };
            let area = ui.max_rect().translate(vec2(0.0, (1.0 - t) * 18.0 * self.page_from));
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                egui::ScrollArea::vertical().id_salt(scroll).auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if !searching && self.page == Page::Home {
                        self.home(ui, &pc, now, focus);
                        return;
                    }
                    margin(ui, 28, |ui| {
                        if self.restart {
                            restart_note(ui);
                        }
                        if searching {
                            self.results(ui, &pc);
                            return;
                        }
                        match self.page {
                            Page::Home => {}
                            Page::Tweaks(group) => self.list(ui, &pc, group),
                            Page::Running => self.running(ui, &pc, now, focus),
                            Page::Benchmark => self.benchmark(ui, &pc),
                            Page::Restore => self.restore(ui, &pc),
                        }
                    });
                });
            });
            self.pc = Some(pc);
        });
        self.toast(&ctx, now);
    }

    fn rail(&mut self, ui: &mut Ui, now: f64) {
        let c = pal();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Xenon Tweaks"));
        let mut pose = self.pose(ui.ctx(), now);
        if self.motion {
            // A quarter turn, after which it looks the same again.
            pose.turn = theme::ease(ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.45));
        }
        let center = rect.left_center() + vec2(15.0, 0.0);
        ui.painter().extend(logo::shapes(center, 14.0, [c.accent.lerp_to_gamma(Color32::WHITE, 0.1), c.accent.lerp_to_gamma(Color32::BLACK, 0.3)], c.text, &pose));
        // The name follows the mark.
        let t = theme::ease(pose.build * 1.8 - 0.8);
        let at = rect.left_center() + vec2(40.0 - (1.0 - t) * 10.0, 0.0);
        ui.painter().text(at + vec2(0.0, 6.0), Align2::LEFT_BOTTOM, "Xenon", theme::figure(24.0), c.text.gamma_multiply(t));
        // Xenon is the company, so the product's name stands out.
        ui.painter().text(at + vec2(0.0, 2.0), Align2::LEFT_TOP, "Tweaks", theme::figure(17.0), c.mark.gamma_multiply(t));
        ui.add_space(4.0);
        let search = egui::Id::unique("search");
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            ui.ctx().memory_mut(|m| m.request_focus(search));
        }
        if !self.search.is_empty() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.search.clear();
        }
        let field = egui::TextEdit::singleline(&mut self.search)
            .id(search)
            .hint_text("Search (Ctrl K)")
            .margin(egui::Margin::symmetric(9, 6))
            .desired_width(f32::INFINITY);
        ui.add(field);
        ui.add_space(8.0);

        let searching = !self.search.trim().is_empty();
        let marker = ui.painter().add(egui::Shape::Noop);
        let mut selected_rect = None;
        ui.spacing_mut().item_spacing.y = 1.0;
        for (page, name, gap) in PAGES {
            let group = if let Page::Tweaks(g) = page { Some(g) } else { None };
            let count = self.pc.as_ref().zip(group).map(|(pc, g)| {
                // Same count as on the board.
                let rows = || pc.rows().filter(|(t, _)| t.group == g && t.in_a_preset());
                (rows().filter(|(t, a)| pc.lit(t, *a)).count(), rows().count())
            });
            if count.is_some_and(|(_, all)| all == 0) || (count.is_none() && group == Some(Group::Nvidia)) {
                continue;
            }
            if gap {
                ui.add_space(12.0);
            }
            let selected = self.page == page && !searching;
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 33.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
            let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
            let on = ui.ctx().animate_bool_with_time(response.id.with("on"), selected, 0.16);
            let ink = c.muted.lerp_to_gamma(c.text, hover).lerp_to_gamma(c.on_accent, on);
            ui.painter().text(rect.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(15.0), ink);
            if let Some((lit, _)) = count {
                let at = rect.right_center() - vec2(10.0, 0.0);
                ui.painter().text(at, Align2::RIGHT_CENTER, lit.to_string(), FontId::proportional(13.0), ink.gamma_multiply(0.85));
            }
            if response.has_focus() {
                ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.5, c.mark), egui::StrokeKind::Inside);
            }
            if selected {
                selected_rect = Some(rect);
            }
            if response.clicked() {
                self.go(page, now);
            }
        }
        if let Some(rect) = selected_rect {
            // One block slides between entries.
            // Its front edge is faster than its back edge, so it stretches on the way.
            let edge = |name, time| ui.ctx().animate_value_with_time(ui.scope_id().with(name), rect.top(), if self.motion { time } else { 0.0 });
            let (fast, slow) = (edge("marker", 0.13), edge("marker-end", 0.26));
            let block = Rect::from_x_y_ranges(rect.x_range(), fast.min(slow)..=fast.max(slow) + rect.height());
            ui.painter().set(marker, egui::Shape::rect_filled(block, 4.0, c.accent));
        }
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
            // On the same line, because small windows have no room for one more.
            match self.update.get().cloned() {
                Some(to) => {
                    let text = RichText::new(format!("Update to {}", to.version)).small().strong().color(c.mark);
                    let link = ui.add_enabled(!self.busy, egui::Button::new(text).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if link.clicked() {
                        let ctx = ui.ctx().clone();
                        self.start(&ctx, Job::Update(to));
                    }
                }
                None => {
                    ui.label(RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION"))).small().color(c.muted));
                }
            }
            let look = self.fade.look();
            let mut next = look;
            ui.horizontal(|ui| {
                for (blue, name) in [(false, "Crimson"), (true, "Blue")] {
                    if theme::swatch(ui, theme::swatch_color(blue), look.blue == blue, name).clicked() {
                        next.blue = blue;
                    }
                }
                ui.add_space(8.0);
                let mut mode = usize::from(look.light);
                theme::tabs(ui, &["Dark".into(), "Light".into()], &mut mode, FontId::proportional(14.0), c.text, c.accent);
                next.light = mode == 1;
            });
            self.set_look(next, now);
            if self.busy && !self.working.is_empty() {
                ui.label(RichText::new(self.working).small().color(c.mark));
            }
        });
    }

    /// How the mark stands right now: it assembles at the start, runs while work runs and flashes when it is done.
    fn pose(&self, ctx: &egui::Context, now: f64) -> logo::Pose {
        if !self.motion {
            return logo::Pose::STILL;
        }
        let born = self.born.unwrap_or(now);
        let working = self.busy && !self.working.is_empty();
        if working {
            ctx.request_repaint();
        }
        logo::Pose {
            build: ((now - born) / 0.9) as f32,
            turn: 0.0,
            chase: working.then_some((now * 0.9).fract() as f32),
            flash: self.board_since.map_or(0.0, |at| logo::pulse(((now - at) / 0.8) as f32)),
        }
    }

    /// Light and the big mark on the panel of Home. Both follow the pointer a little.
    fn slab_light(&self, ui: &Ui, now: f64) {
        let c = pal();
        let slab = self.slab;
        if !slab.is_positive() {
            return;
        }
        let p = ui.painter().with_clip_rect(slab.intersect(ui.clip_rect()));
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|at| self.motion && slab.contains(*at) && ui.rect_contains_pointer(slab));
        let near = ui.ctx().animate_bool_with_time(egui::Id::unique("slab-light"), pointer.is_some(), 0.3);
        let last = egui::Id::unique("slab-pointer");
        let at = pointer.unwrap_or_else(|| ui.ctx().data(|d| d.get_temp(last)).unwrap_or(slab.center()));
        ui.ctx().data_mut(|d| d.insert_temp(last, at));
        let shift = (at - slab.center()) * -0.03 * theme::ease(near);
        let center = pos2(slab.right() - slab.height() * 0.5, slab.center().y) + shift;
        let tones = [c.slab.lerp_to_gamma(Color32::BLACK, 0.17), c.slab.lerp_to_gamma(Color32::BLACK, 0.09)];
        let pose = logo::Pose { chase: None, ..self.pose(ui.ctx(), now) };
        p.extend(logo::shapes(center, slab.height() * 0.78, tones, c.slab.lerp_to_gamma(c.on_slab, 0.1), &pose));
        theme::glow(&p, at, 300.0, c.on_slab.gamma_multiply(0.13 * near));
    }

    /// Result of the last action. It slides in at the bottom and leaves by itself.
    fn toast(&mut self, ctx: &egui::Context, now: f64) {
        let Some((message, since)) = &self.message else { return };
        // Problems stay longer, because they need reading.
        let stay = if matches!(message.tone, Tone::Good | Tone::Plain) { 5.0 } else { 14.0 };
        let age = (now - since) as f32;
        if age > stay {
            self.message = None;
            return;
        }
        let t = if self.motion { theme::ease(age / 0.28) * theme::ease((stay - age) / 0.28) } else { 1.0 };
        let c = pal();
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::CENTER_BOTTOM, vec2(98.0, -20.0 + (1.0 - t) * 22.0))
            .interactable(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(t);
                egui::Frame::new().fill(c.text).corner_radius(4).inner_margin(egui::Margin::symmetric(16, 11)).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    ui.add(egui::Label::new(RichText::new(&message.text).color(c.base)).wrap());
                });
            });
        if self.motion && (age < 0.28 || stay - age < 0.28) {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32((stay - 0.28 - age).max(0.05)));
        }
    }

    fn home(&mut self, ui: &mut Ui, pc: &Snapshot, now: f64, focus: bool) {
        let ctx = ui.ctx().clone();
        let shown = self.preview.take().unwrap_or(self.preset);
        let cells: Vec<board::Cell> = pc
            .rows()
            .filter(|(t, _)| t.in_a_preset())
            .map(|(tweak, a)| board::Cell {
                tweak,
                lit: pc.lit(tweak, a),
                next: pc.usable(tweak) && tweak.preset(PRESETS[shown].0).is_some_and(|p| a != Some(p)),
            })
            .collect();
        let age = self.board_since.map_or(10.0, |s| (now - s) as f32);
        let busy = self.busy && !self.working.is_empty();
        let motion = board::Motion { age, now: now as f32, busy, allowed: self.motion };
        let c = pal();
        let behind = ui.painter().add(egui::Shape::Noop);
        self.slab_light(ui, now);
        let panel = egui::Frame::new().inner_margin(egui::Margin { left: 36, right: 36, top: 26, bottom: 24 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(group) = board::show(ui, &cells, &motion) {
                self.go(Page::Tweaks(group), now);
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let names = PRESETS.map(|(_, name, _)| name.to_owned());
                    // The board shows what the preset under the pointer would turn on.
                    self.preview = theme::tabs(ui, &names, &mut self.preset, theme::heading(17.0), c.on_slab, c.lit);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = !self.busy && pc.config != Config::Running;
                    if theme::slab_button(ui, if busy { "Working" } else { "Optimize" }, ready).clicked() {
                        let preset = PRESETS[self.preset].0;
                        self.start(&ctx, Job::Apply(tweaks::preset_changes(&pc.tweaks, preset, pc.config == Config::Ready)));
                        self.set_quiet(true);
                    }
                });
            });
            let (preset, _, about) = PRESETS[shown];
            let left = match pc.missing(preset, None).len() {
                0 => "Fully applied.".to_owned(),
                1 => "1 tweak to apply.".to_owned(),
                n => format!("{n} tweaks to apply."),
            };
            ui.add(egui::Label::new(RichText::new(format!("{about} {left}")).color(c.on_slab.gamma_multiply(0.85))).wrap());
        });
        self.slab = panel.response.rect;
        ui.painter().set(behind, egui::Shape::rect_filled(panel.response.rect.expand2(vec2(1.0, 0.0)), 0.0, c.slab));
        if self.motion && (age < 1.3 || busy) {
            ctx.request_repaint();
        }

        margin(ui, 24, |ui| {
            if self.restart {
                restart_note(ui);
            }
            // The first look also happens in the background, so the numbers never start at zero.
            if focus || self.live.at.is_none() {
                self.live.sample(now);
            }
            if focus {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
            self.vitals(ui, pc);
            ui.add_space(22.0);
            if let Some((title, fix)) = config_help(pc.config) {
                finding_row(ui, Tone::Warn, title, fix);
            }
            for f in &pc.findings {
                finding_row(ui, if f.level == Level::Problem { Tone::Warn } else { Tone::Plain }, &f.title, &f.fix);
            }
            if pc.findings.is_empty() {
                finding_row(ui, Tone::Good, "No hardware bottlenecks found", "Memory speed, memory channels and monitor connection look right.");
            }
        });
    }

    /// What the PC is carrying right now.
    fn vitals(&self, ui: &mut Ui, pc: &Snapshot) {
        let c = pal();
        let (processes, memory) = self.live.load;
        let gb = |mb: u64| format!("{:.1}", mb as f32 / 1024.0);
        let before = |text: String| pc.load_before.map(|_| text);
        let gpu = pc.hw.main_gpu().map_or("Graphics card", |g| g.name.trim_start_matches("NVIDIA ").trim_start_matches("AMD "));
        let cells: [(&str, f32, &str, String, Option<&VecDeque<f32>>); 4] = [
            ("Processes", processes as f32, "",
                before(format!("{} before optimizing", pc.load_before.map_or(0, |l| l.0))).unwrap_or("Running right now".into()), None),
            ("Memory in use", memory as f32 / 1024.0, " GB",
                before(format!("{} GB before, of {}", gb(pc.load_before.map_or(0, |l| l.1)), pc.hw.ram_gb)).unwrap_or(format!("of {} GB", pc.hw.ram_gb)), None),
            (short_cpu(&pc.hw.cpu), self.live.cpu.back().map_or(0.0, |v| v.round()), "%", String::new(), Some(&self.live.cpu)),
            (gpu, self.live.gpu.back().map_or(0.0, |v| v.round()), "%",
                if self.live.gpu.is_empty() { "Load not available".into() } else { format!("{} °C", self.live.gpu_temp) }, Some(&self.live.gpu)),
        ];
        const GAP: f32 = 30.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::hover());
        let width = (rect.width() - GAP * 3.0) / 4.0;
        for (i, (name, value, unit, note, history)) in cells.into_iter().enumerate() {
            let cell = Rect::from_min_size(rect.min + vec2((width + GAP) * i as f32, 0.0), vec2(width, rect.height()));
            let id = ui.scope_id().with(("vital", i));
            ui.interact(cell, id, Sense::hover())
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name}, {value:.0}{unit}. {note}")));
            let value = if self.motion { ui.ctx().animate_value_with_time(id, value, 0.6) } else { value };
            let p = ui.painter().with_clip_rect(cell.expand(2.0).intersect(ui.clip_rect()));
            p.text(cell.left_top(), Align2::LEFT_TOP, name, FontId::proportional(13.5), c.muted);
            let at = cell.left_top() + vec2(0.0, 17.0);
            let right = if unit == " GB" {
                p.text(at, Align2::LEFT_TOP, format!("{value:.1}"), theme::figure(38.0), c.text).right()
            } else {
                theme::counter(&p, at, theme::figure(38.0), c.text, value)
            };
            let unit = p.text(pos2(right + 2.0, at.y + 40.0), Align2::LEFT_BOTTOM, unit, theme::figure(20.0), c.muted);
            match history {
                Some(values) => {
                    p.text(pos2(unit.right() + 10.0, at.y + 38.0), Align2::LEFT_BOTTOM, note, FontId::proportional(13.0), c.muted);
                    chart::trend(&p, Rect::from_min_max(cell.left_bottom() - vec2(0.0, 26.0), cell.right_bottom()), values.iter().copied());
                }
                None => {
                    p.text(cell.left_top() + vec2(0.0, 66.0), Align2::LEFT_TOP, note, FontId::proportional(13.0), c.muted);
                }
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, pc: &Snapshot, group: Group) {
        let ctx = ui.ctx().clone();
        let (name, about) = match group {
            Group::Fortnite => ("Fortnite settings", "Written to Fortnite's own config file."),
            Group::Windows => ("Windows settings", "Documented Windows switches that affect games."),
            Group::Nvidia => ("NVIDIA driver", "Changes the driver's Fortnite profile. Other games keep their settings."),
            Group::Network => ("Network", "Keeps other traffic out of the way of your game. No setting can repair a bad line, so test it first."),
            Group::Debloat => ("Debloat", "Fewer processes, less memory at startup, and nothing working behind your back. Speeds up the whole PC."),
            Group::Deep => ("Deep tweaks", "Registry, hidden power plan values, interrupts and scheduling."),
        };
        let rows: Vec<_> = pc.rows().filter(|(t, _)| t.group == group).collect();
        let on = rows.iter().filter(|(t, a)| pc.lit(t, *a)).count();
        let ours = rows.iter().filter(|(t, _)| pc.changed_by_us(t)).count();
        let missing = pc.missing(Preset::Extreme, Some(group));
        ui.horizontal(|ui| {
            title(ui, name);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !missing.is_empty() && theme::primary_button(ui, &format!("Turn on all {}", missing.len()), !self.busy).clicked() {
                    let changes = missing.iter().flat_map(|t| t.preset(Preset::Extreme).map(|p| t.choices[p].changes.clone())).flatten().collect();
                    self.start(&ctx, Job::Apply(changes));
                }
            });
        });
        ui.label(RichText::new(about).color(pal().muted));
        ui.add_space(14.0);
        if let (Group::Fortnite, Some((title, fix))) = (group, config_help(pc.config)) {
            finding_row(ui, Tone::Warn, title, fix);
        }
        if group == Group::Network {
            self.connection(ui);
        }
        if group == Group::Debloat && !pc.store_apps.is_empty() {
            self.store_apps(ui, pc);
        }
        let names = [format!("All {}", rows.len()), format!("Off {}", rows.len() - on), format!("Changed {ours}")];
        theme::tabs(ui, &names, &mut self.filter, FontId::proportional(14.5), pal().text, pal().accent);
        ui.add_space(12.0);

        let filter = self.filter;
        let mut any = false;
        for (impact, text) in [
            (Impact::High, "High impact"),
            (Impact::Medium, "Medium impact"),
            (Impact::Low, "Low impact"),
            (Impact::Unproven, "Gain unproven"),
        ] {
            let shown: Vec<_> =
                rows.iter().filter(|(t, a)| t.impact == impact && [true, !pc.lit(t, *a), pc.changed_by_us(t)][filter]).collect();
            if shown.is_empty() {
                continue;
            }
            any = true;
            subtitle(ui, text);
            for (t, active) in shown {
                self.row(ui, pc, t, *active, false);
            }
            ui.add_space(20.0);
        }
        if !any {
            ui.label(RichText::new(if filter == 1 { "Everything here is on." } else { "You have not changed anything here." }).color(pal().muted));
        }
        let steps: &[(&str, &str)] = match group {
            Group::Fortnite => &[
                ("Turn off Latency Debug Stats", "Settings, Game UI. One tuner measured 1250 FPS dropping to about 1100 with it on."),
                ("Remove High-Quality Assets", "Epic Games Launcher, Library, the three dots on Fortnite, Manage. Performance mode never uses them."),
                ("Turn off replays", "Settings, Game, Replays. Recording every match costs processor time."),
            ],
            Group::Nvidia => &[
                ("Turn off the NVIDIA overlay", "NVIDIA App, Settings, Features. Instant Replay records the whole time you play."),
                ("Turn on Automatic Tuning", "NVIDIA App, System, Performance. A safe overclock that NVIDIA tests on your card. Takes about 20 minutes."),
            ],
            Group::Network => &[
                ("Play over a cable", "Wi-Fi loses packets that a cable does not. Nothing on this page helps as much."),
                ("Turn on Smart Queue or QoS in your router", "Often called SQM, FQ-CoDel or gaming mode. It stops other devices at home from causing lag."),
            ],
            _ => &[],
        };
        if !steps.is_empty() && filter == 0 {
            subtitle(ui, "Do these by hand");
            for (name, how) in steps {
                simple_row(ui, name, how, |_| {});
            }
        }
    }

    /// Ping, jitter and loss to the router and to Fortnite.
    fn connection(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let c = pal();
        let testing = self.busy && self.working == "Testing connection";
        simple_row(ui, "Connection test", "Sends 100 small pings to your router and to the nearest Fortnite server. Takes about 10 seconds.", |ui| {
            let text = if testing { "Testing" } else if self.report.is_some() { "Test again" } else { "Test" };
            if ui.add_enabled(!self.busy, egui::Button::new(text)).clicked() {
                self.start(&ctx, Job::TestConnection);
            }
        });
        if let Some(report) = &self.report {
            ui.add_space(6.0);
            let place = format!("Fortnite, {}", report.region);
            egui::Grid::new("connection").num_columns(5).spacing(vec2(38.0, 4.0)).show(ui, |ui| {
                for head in ["", "Lost packets", "Ping", "Jitter", "Slowest"] {
                    ui.label(RichText::new(head).small().color(c.muted));
                }
                ui.end_row();
                for (name, quality) in [("Your router", report.router), (place.as_str(), Some(report.server))] {
                    ui.label(name);
                    match quality {
                        None => {
                            ui.label(RichText::new("Ignores pings").color(c.muted));
                        }
                        Some(q) => {
                            let color = if q.loss >= 1.0 { c.bad } else { c.text };
                            ui.label(RichText::new(format!("{:.0}%", q.loss)).font(theme::figure(24.0)).color(color));
                            for ms in [q.ping, q.jitter, q.worst] {
                                ui.label(RichText::new(format!("{ms:.0} ms")).font(theme::figure(24.0)));
                            }
                        }
                    }
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.label(report.advice());
        }
        ui.add_space(20.0);
    }

    /// Preinstalled apps, with a box in front of each.
    fn store_apps(&mut self, ui: &mut Ui, pc: &Snapshot) {
        let ctx = ui.ctx().clone();
        let picked = self.picked.get_or_insert_with(|| pc.store_apps.iter().filter(|a| !a.popular).map(|a| a.package.clone()).collect());
        picked.retain(|p| pc.store_apps.iter().any(|a| a.package == *p));
        let columns = if ui.available_width() > 700.0 { 3 } else { 2 };
        let width = ui.available_width() / columns as f32;
        let (locked, normal): (Vec<_>, Vec<_>) = pc.store_apps.iter().partition(|a| a.locked);
        let groups = [("Preinstalled apps", normal), ("Apps Windows tries to keep", locked)];
        for (heading, apps) in groups.iter().filter(|(_, apps)| !apps.is_empty()) {
            subtitle(ui, heading);
            for line in apps.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for app in line {
                        ui.allocate_ui_with_layout(vec2(width, 26.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(width);
                            let on = picked.contains(&app.package);
                            if theme::check(ui, on, app.label).on_hover_text(app.about).clicked() && !picked.remove(&app.package) {
                                picked.insert(app.package.clone());
                            }
                        });
                    }
                });
            }
            ui.add_space(8.0);
        }
        let (count, names) = (picked.len(), picked.iter().cloned().collect::<Vec<_>>());
        ui.add_space(6.0);
        if self.confirm == Some(STORE_APPS) {
            ui.label(RichText::new(
                "This uninstalls them for your account, and Restore cannot bring them back. You can reinstall most of them from the Microsoft Store."
            ).color(pal().warn));
            if names.iter().any(|n| n == bloat::EDGE) {
                ui.label(RichText::new(
                    "Edge closes at once, so save your work in it first. Its bookmarks and passwords stay on this PC. Web results in Start stop opening, and Windows updates may bring Edge back. To reinstall it, go to microsoft.com/edge."
                ).color(pal().warn));
            }
            ui.horizontal(|ui| {
                if ui.button(format!("Remove {count}")).clicked() {
                    self.confirm = None;
                    self.start(&ctx, Job::RemoveApps(names));
                }
                if ui.button("Keep them").clicked() {
                    self.confirm = None;
                }
            });
        } else {
            let text = if count == 1 { "Remove 1 app".to_owned() } else { format!("Remove {count} apps") };
            if ui.add_enabled(count > 0 && !self.busy, egui::Button::new(text)).clicked() {
                self.confirm = Some(STORE_APPS);
            }
        }
        ui.add_space(20.0);
    }

    fn results(&mut self, ui: &mut Ui, pc: &Snapshot) {
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let found: Vec<_> = pc
            .rows()
            .filter(|(t, _)| {
                let text = format!("{} {} {}", t.title, t.about, t.group.name()).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect();
        title(ui, &match found.len() {
            1 => "1 match".to_owned(),
            n => format!("{n} matches"),
        });
        ui.add_space(10.0);
        if found.is_empty() {
            ui.label(RichText::new("Try a shorter word, such as \"power\", \"network\" or \"shadow\".").color(pal().muted));
        }
        for (t, active) in found {
            self.row(ui, pc, t, active, true);
        }
    }

    /// One tweak. `mixed` adds its group and impact, for lists that hold several.
    fn row(&mut self, ui: &mut Ui, pc: &Snapshot, t: &Tweak, active: Option<usize>, mixed: bool) {
        let c = pal();
        let enabled = pc.usable(t) && !self.busy;
        let ours = pc.changed_by_us(t);
        let targets = || Some(t.targets().cloned().collect());
        let mut job = None;
        let id = ui.scope_id().with(("row", t.id));
        let title_id = std::cell::Cell::new(egui::Id::NULL);
        let current = active.map_or("Custom", |i| t.choices[i].label.as_str());
        let controls = match t.choices.len() {
            1 if active.is_some() && !ours => 172.0,
            1 => 100.0,
            _ => 188.0 + if ours { 74.0 } else { 0.0 } + if current.len() > 14 { 56.0 } else { 0.0 },
        };
        let rect = line_row(ui, id, |ui| {
            split_row(ui, controls, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = 20.0;
                    let color = if pc.usable(t) { c.text } else { c.muted };
                    title_id.set(ui.label(RichText::new(t.title).font(theme::heading(15.0)).color(color)).id);
                    let impact = match t.impact {
                        Impact::High => "High impact",
                        Impact::Medium => "Medium impact",
                        Impact::Low => "Low impact",
                        Impact::Unproven => "Gain unproven",
                    };
                    let notes = [(mixed, t.group.name()), (mixed, impact), (t.restart, "Needs restart"), (t.needs_admin(), "Asks for admin")];
                    for (_, note) in notes.iter().filter(|(show, _)| *show) {
                        ui.add_space(2.0);
                        ui.label(RichText::new(*note).size(12.5).color(c.muted));
                    }
                });
                ui.label(RichText::new(t.about).color(c.muted));
                if let Some(warning) = t.warning {
                    ui.label(RichText::new(warning).color(c.warn));
                }
            }, |ui| {
                let open = self.open == Some(t.id);
                let details = theme::chevron(ui, open, if open { "Hide details" } else { "Details" });
                if details.on_hover_text("Show exactly what this changes").clicked() {
                    self.open = (!open).then_some(t.id);
                }
                if let [only] = t.choices.as_slice() {
                    let on = active.is_some();
                    // A setting that was already right has no saved original to go back to.
                    let response = theme::switch(ui, on, enabled && (!on || ours), t.title);
                    if response.clicked() {
                        if on {
                            job = Some(Job::Restore(targets()));
                        } else if t.warning.is_some() {
                            self.confirm = Some(t.id);
                        } else {
                            job = Some(Job::Apply(only.changes.clone()));
                        }
                    }
                    if on && !ours {
                        ui.label(RichText::new("Already set").small().color(c.muted));
                    }
                } else {
                    ui.add_enabled_ui(enabled, |ui| {
                        let combo = egui::ComboBox::from_id_salt(t.id).selected_text(current).width(124.0).show_ui(ui, |ui| {
                            for (i, choice) in t.choices.iter().enumerate() {
                                if ui.selectable_label(active == Some(i), &choice.label).clicked() && active != Some(i) {
                                    job = Some(Job::Apply(choice.changes.clone()));
                                }
                            }
                        });
                        combo.response.labelled_by(title_id.get());
                        if ours && ui.button("Undo").clicked() {
                            job = Some(Job::Restore(targets()));
                        }
                    });
                }
            });
            drawer(ui, id.with("confirm"), self.confirm == Some(t.id), |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Change it anyway").clicked() {
                        self.confirm = None;
                        job = Some(Job::Apply(t.choices[0].changes.clone()));
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm = None;
                    }
                });
            });
            drawer(ui, id.with("details"), self.open == Some(t.id), |ui| details(ui, pc, t));
        });
        // Light runs along a row when it switches on.
        let lit = ui.ctx().animate_bool_with_time(id.with("lit"), active.is_some(), 0.7);
        if self.motion && active.is_some() {
            theme::sweep(ui.painter(), rect.expand2(vec2(12.0, 0.0)), lit, c.accent.gamma_multiply(0.4));
        }
        if let Some(job) = job {
            let ctx = ui.ctx().clone();
            self.start(&ctx, job);
        }
    }

    fn running(&mut self, ui: &mut Ui, pc: &Snapshot, now: f64, focus: bool) {
        let ctx = ui.ctx().clone();
        title(ui, "Running apps");
        ui.add_space(6.0);
        let quiet = self.quiet;
        simple_row(ui, "Quiet heavy apps while you play",
            "Browsers, launchers and cloud sync drop to the lowest priority while a game fills the screen, then go back. Works while Xenon Tweaks is open. Voice chat is never slowed.",
            |ui| {
                if theme::switch(ui, quiet, true, "Quiet heavy apps while you play").clicked() {
                    self.set_quiet(!quiet);
                }
            });

        ui.add_space(20.0);
        subtitle(ui, "Using the most memory");
        if focus && self.programs_at.is_none_or(|at| now - at >= 2.0) {
            self.programs = self.sampler.look();
            self.programs_at = Some(now);
        }
        ctx.request_repaint_after(Duration::from_secs(2));
        let most = self.programs.iter().map(|p| p.memory_mb).max().unwrap_or(1).max(1) as f32;
        for app in self.programs.iter().take(12).cloned().collect::<Vec<_>>() {
            let processes = if app.processes == 1 { "1 process".to_owned() } else { format!("{} processes", app.processes) };
            let about = format!("{} MB of memory, {:.1}% of the processor, {processes}", app.memory_mb, app.cpu);
            let rect = simple_row(ui, app.exe.trim_end_matches(".exe"), &about, |ui| {
                if app.has_window {
                    let close = ui.add_enabled(!self.busy, egui::Button::new("Close"));
                    if close.on_hover_text("Same as the X button, so it can still ask you to save").clicked() {
                        self.start(&ctx, Job::CloseApp(app.exe.clone()));
                    }
                }
            });
            // The line above a program is its share of the biggest one.
            let share = app.memory_mb as f32 / most;
            let id = ui.scope_id().with(("share", &app.exe));
            let share = if self.motion { ctx.animate_value_with_time(id, share, 0.5) * theme::ease(page_age(&ctx) / 0.6) } else { share };
            ui.painter().hline(rect.left()..=rect.left() + rect.width() * share, rect.top(), egui::Stroke::new(2.0, pal().accent));
        }

        ui.add_space(20.0);
        ui.horizontal(|ui| {
            subtitle(ui, "Starts with Windows");
            let used: u64 = pc.startup.iter().filter(|i| i.enabled).filter_map(|i| i.memory_mb(&self.programs)).sum();
            if used > 0 {
                ui.label(RichText::new(format!("These use {used} MB right now")).color(pal().muted));
            }
            let extra: Vec<Change> = pc
                .startup
                .iter()
                .filter(|i| i.enabled && !i.essential() && !i.is_task())
                .map(|i| (i.target.clone(), Some(i.switch(false))))
                .collect();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !extra.is_empty() && ui.add_enabled(!self.busy, egui::Button::new(format!("Turn off all {}", extra.len()))).clicked() {
                    self.start(&ctx, Job::Apply(extra));
                }
            });
        });
        if pc.startup.is_empty() {
            ui.label(RichText::new("No apps start with Windows.").color(pal().muted));
        }
        for item in &pc.startup {
            let kind = match (item.essential(), item.is_task(), item.target.needs_admin()) {
                (true, ..) => "Security or sound software. Better left on.",
                (_, true, _) => "Scheduled task that Task Manager does not list. Asks for admin.",
                (.., true) => "For all users. Asks for admin.",
                _ => "For your account.",
            };
            let about = match item.memory_mb(&self.programs) {
                _ if item.is_dead() => format!("Its program is gone, so this does nothing. {kind}"),
                Some(mb) => format!("Uses {mb} MB right now. {kind}"),
                None => kind.to_owned(),
            };
            simple_row(ui, &item.name, &about, |ui| {
                if theme::switch(ui, item.enabled, !self.busy, &item.name).clicked() {
                    let job = if pc.saved(&item.target) {
                        Job::Restore(Some(vec![item.target.clone()]))
                    } else {
                        Job::Apply(vec![(item.target.clone(), Some(item.switch(!item.enabled)))])
                    };
                    self.start(&ctx, job);
                }
            });
        }

        ui.add_space(20.0);
        subtitle(ui, "Cleanup");
        let asking = self.confirm == Some(SHADER_CACHE);
        let about = if asking {
            "Games rebuild the cache, so the first matches afterwards stutter. This cannot be undone."
        } else {
            "Fixes stutter that starts after a graphics driver update. Leave it alone otherwise."
        };
        simple_row(ui, &format!("Shader cache, {} MB", pc.shader_cache_mb), about, |ui| {
            let ready = !self.busy && pc.config != Config::Running && pc.shader_cache_mb > 0;
            if asking {
                if ui.button("Delete").clicked() {
                    self.confirm = None;
                    self.start(&ctx, Job::ClearShaderCache);
                }
                if ui.button("Cancel").clicked() {
                    self.confirm = None;
                }
            } else if ui.add_enabled(ready, egui::Button::new("Clear")).clicked() {
                self.confirm = Some(SHADER_CACHE);
            }
        });
    }

    fn benchmark(&mut self, ui: &mut Ui, pc: &Snapshot) {
        let ctx = ui.ctx().clone();
        title(ui, "Benchmark");
        ui.label(RichText::new(format!(
            "Measures real Fortnite frames for {} seconds. Record once before optimizing and once after, in the same mode and area.",
            bench::RECORD_SECS
        )).color(pal().muted));
        ui.add_space(12.0);
        if self.busy && self.working == "Recording" {
            ui.label(RichText::new(format!(
                "Switch back to Fortnite. Recording starts {} seconds after you accept the admin prompt, on the first beep, and stops on the second.",
                bench::DELAY_SECS
            )).color(pal().mark));
        } else if pc.config != Config::Running {
            ui.label("Start Fortnite and enter a match, then come back here to record.");
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = !self.busy && pc.config == Config::Running;
            for (slot, text) in [(Slot::Before, "Record before"), (Slot::After, "Record after")] {
                if theme::primary_button(ui, text, ready).clicked() {
                    self.start(&ctx, Job::Record(slot));
                }
            }
            if (pc.runs.before.is_some() || pc.runs.after.is_some())
                && ui.add_enabled(!self.busy, egui::Button::new("Delete recordings")).clicked()
            {
                self.start(&ctx, Job::ClearRuns);
            }
        });
        ui.add_space(22.0);
        chart::results(ui, &pc.runs);
    }

    fn restore(&mut self, ui: &mut Ui, pc: &Snapshot) {
        title(ui, "Restore");
        if pc.backup.is_empty() {
            ui.label(RichText::new("Nothing to restore. Settings you change show up here with their original value saved.").color(pal().muted));
            return;
        }
        ui.label(RichText::new("Puts back the exact values from before Xenon Tweaks changed them. Removed apps come back through the Microsoft Store.").color(pal().muted));
        ui.add_space(12.0);
        let ctx = ui.ctx().clone();
        if theme::primary_button(ui, "Restore everything", !self.busy).clicked() {
            self.start(&ctx, Job::Restore(None));
        }
        ui.add_space(16.0);
        let tweaks = pc
            .tweaks
            .iter()
            .filter(|t| pc.changed_by_us(t))
            .map(|t| (t.title.to_owned(), t.group.name(), t.targets().cloned().collect::<Vec<_>>()));
        let startup = pc.backup.iter().filter_map(|(t, _)| Some((format!("{} at startup", startup::is_startup(t)?), "Startup app", vec![t.clone()])));
        for (name, group, targets) in tweaks.chain(startup) {
            simple_row(ui, &name, group, |ui| {
                if ui.add_enabled(!self.busy, egui::Button::new("Undo")).clicked() {
                    self.start(&ctx, Job::Restore(Some(targets)));
                }
            });
        }
    }
}

/// Setting by setting: where it lives, what it is now and what it becomes.
fn details(ui: &mut Ui, pc: &Snapshot, t: &Tweak) {
    let c = pal();
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.spacing_mut().interact_size.y = 0.0;
    let mut seen: Vec<&Target> = Vec::new();
    for target in t.targets() {
        if seen.contains(&target) {
            continue;
        }
        seen.push(target);
        let now = pc.values.iter().find(|(v, _)| v == target).map_or("unknown", |(_, v)| v.as_str());
        let mut wanted: Vec<String> =
            t.choices.iter().flat_map(|c| &c.changes).filter(|(x, _)| x == target).map(|(_, v)| engine::show_value(v)).collect();
        wanted.dedup();
        ui.add(egui::Label::new(RichText::new(target.to_string()).small()).wrap().selectable(true));
        ui.label(RichText::new(format!("Now {now}. Sets {}.", wanted.join(", "))).small().color(c.muted));
        ui.add_space(7.0);
    }
}

fn record(env: &Env, slot: Slot) -> Message {
    let saved = bench::record(env).and_then(|run| {
        let mut runs = Runs::load(env);
        match slot {
            Slot::Before => runs.before = Some(run),
            Slot::After => runs.after = Some(run),
        }
        runs.save(env)
    });
    match saved {
        Ok(()) => Message { text: "Recording saved.".into(), tone: Tone::Good },
        Err(text) => Message { text, tone: Tone::Bad },
    }
}

fn clear_shader_cache() -> Message {
    if sys::fortnite_running() {
        return Message { text: "Close Fortnite first. It is using the shader cache.".into(), tone: Tone::Bad };
    }
    Message { text: format!("Cleared {} MB. Files in use were skipped.", sys::clear_shader_cache()), tone: Tone::Good }
}

fn remove_apps(env: &Env, names: &[String]) -> Message {
    let (removed, mut errors) = bloat::remove_apps(names);
    let game_bar = |list: &[String]| list.iter().any(|n| n == bloat::GAME_BAR);
    if game_bar(names) && !bloat::apps().iter().any(|a| a.package == bloat::GAME_BAR) {
        match engine::apply(env, bloat::without_game_bar()) {
            Ok(done) => errors.extend(done.errors),
            Err(e) => errors.push(e),
        }
    }
    let apps = if removed == 1 { "app" } else { "apps" };
    if errors.is_empty() {
        Message { text: format!("Removed {removed} {apps}."), tone: Tone::Good }
    } else {
        Message { text: format!("Removed {removed} {apps}. {}.", errors.join(". ")), tone: Tone::Warn }
    }
}

fn describe(result: Result<Outcome>, verb: &str) -> Message {
    let plural = |n: usize| if n == 1 { "setting" } else { "settings" };
    match result {
        Err(text) => Message { text, tone: Tone::Bad },
        Ok(o) if o.errors.is_empty() && o.changed == 0 => {
            Message { text: "Everything was already set. Nothing changed.".into(), tone: Tone::Plain }
        }
        Ok(o) if o.errors.is_empty() => Message { text: format!("{verb} {} {}.", o.changed, plural(o.changed)), tone: Tone::Good },
        Ok(o) => Message {
            text: format!("{verb} {} {}. {}.", o.changed, plural(o.changed), o.errors.join(". ")),
            tone: Tone::Warn,
        },
    }
}

fn config_help(config: Config) -> Option<(&'static str, &'static str)> {
    match config {
        Config::Ready => None,
        Config::Running => Some(("Fortnite is running", "Close it to change Fortnite settings. It overwrites its config when it exits.")),
        Config::Missing => Some(("Fortnite has no config yet", "Install Fortnite from the Epic Games Launcher, start it once, close it, then come back.")),
        Config::Old => Some((
            "This config is not from the current Fortnite season",
            "An old build wrote it. Install Fortnite from the Epic Games Launcher, start it once, close it, then come back.",
        )),
    }
}

/// A multi-choice tweak counts as active when it sits on a choice some preset makes.
fn is_lit(t: &Tweak, active: Option<usize>) -> bool {
    active.is_some() && (t.choices.len() == 1 || active == t.max_fps || active == t.competitive)
}

fn short_cpu(name: &str) -> &str {
    name.split(" w/").next().unwrap_or(name).trim()
}

const PAGE_AGE: &str = "page-age";

/// Seconds since the page was opened.
fn page_age(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp(egui::Id::unique(PAGE_AGE))).unwrap_or(f32::MAX)
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::figure(34.0)));
}

fn subtitle(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::figure(20.0)));
    // Lists set their own spacing, so this gap has to be the same either way.
    ui.add_space(8.0 - ui.spacing().item_spacing.y);
}

fn restart_note(ui: &mut Ui) {
    ui.label(RichText::new("Restart Windows to finish. One of the changed settings only loads at startup.").color(pal().warn));
    ui.add_space(10.0);
}

/// The space around a page. Lines never get longer than comfortable reading.
fn margin(ui: &mut Ui, top: i8, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new().inner_margin(egui::Margin { left: 36, right: 36, top, bottom: 28 }).show(ui, |ui| {
        ui.set_width(ui.available_width().min(980.0));
        content(ui);
    });
}

/// A row of a ruled list. The one under the pointer is tinted.
fn line_row(ui: &mut Ui, id: egui::Id, content: impl FnOnce(&mut Ui)) -> Rect {
    let c = pal();
    // Rows lower on the page come in a little later.
    let age = page_age(ui.ctx());
    let depth = ((ui.cursor().top() - ui.clip_rect().top()) / ui.clip_rect().height()).clamp(0.0, 1.0);
    let shown_by = theme::ease((age - depth * 0.3) / 0.32);
    let hover = ui.ctx().animate_bool_with_time(id, ui.ctx().data(|d| d.get_temp(id)).unwrap_or(false), 0.12);
    ui.spacing_mut().item_spacing.y = 0.0;
    let behind = ui.painter().add(egui::Shape::Noop);
    let shown = egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.multiply_opacity(shown_by);
        content(ui);
    });
    let rect = shown.response.rect;
    ui.painter().hline(rect.left()..=rect.left() + rect.width() * shown_by, rect.top(), egui::Stroke::new(1.0, c.line));
    let tint = c.base.lerp_to_gamma(c.raised, hover * 0.45);
    ui.painter().set(behind, egui::Shape::rect_filled(rect.expand2(vec2(12.0, 0.0)), 0.0, tint));
    // Asked before `data_mut`, because both take the same lock.
    let hovered = ui.rect_contains_pointer(rect);
    ui.ctx().data_mut(|d| d.insert_temp(id, hovered));
    rect
}

/// Text on the left, controls centred on the right.
fn split_row(ui: &mut Ui, controls: f32, text: impl FnOnce(&mut Ui), control: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        // The row starts at zero height, so it ends up exactly as tall as its text.
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width() - controls, 0.0), Layout::top_down(Align::LEFT), |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                text(ui);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().interact_size.y = 30.0;
                control(ui);
            });
        });
    });
}

/// Content that slides open below a row.
fn drawer(ui: &mut Ui, id: egui::Id, open: bool, content: impl FnOnce(&mut Ui)) {
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    state.set_open(open);
    state.show_body_unindented(ui, |ui| {
        ui.add_space(10.0);
        content(ui);
    });
}

/// Name and description on the left, one control on the right.
fn simple_row(ui: &mut Ui, name: &str, about: &str, control: impl FnOnce(&mut Ui)) -> Rect {
    let id = ui.scope_id().with(("simple", name));
    line_row(ui, id, |ui| {
        split_row(ui, 160.0, |ui| {
            ui.label(RichText::new(name).font(theme::heading(15.0)));
            ui.label(RichText::new(about).color(pal().muted));
        }, control);
    })
}

fn finding_row(ui: &mut Ui, tone: Tone, title: &str, fix: &str) {
    ui.label(RichText::new(title).font(theme::heading(15.0)).color(if tone == Tone::Warn { tone.color() } else { pal().text }));
    ui.label(RichText::new(fix).color(pal().muted));
    ui.add_space(10.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bench::Run,
        tweaks::tests::{CURRENT_CONFIG, nvidia_pc},
    };
    use egui_kittest::{Harness, kittest::Queryable};

    /// A window on a made-up PC. It never starts a job by itself, so it cannot touch real settings.
    fn window(name: &str, page: Page, config: Config) -> Harness<'static, App> {
        window_in(name, page, config, Look { blue: false, light: false })
    }

    fn window_in(name: &str, page: Page, config: Config, look: Look) -> Harness<'static, App> {
        let dir = std::env::temp_dir().join(format!("xenon-ui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = Env { ini: dir.join("GameUserSettings.ini"), data: dir.join("data") };
        std::fs::write(&env.ini, CURRENT_CONFIG).unwrap();
        let hw = nvidia_pc();
        let reader = Reader::new(&env);
        let tweaks = tweaks::catalog(&hw, &reader);
        let active: Vec<_> = tweaks.iter().enumerate().map(|(i, t)| (i % 3 != 0).then_some(t.max_fps.unwrap_or(0))).collect();
        let backup = tweaks.iter().step_by(4).flat_map(|t| t.targets().cloned()).map(|t| (t, None)).collect();
        let mut findings = health::check(&hw, 60);
        findings.truncate(3);
        let wave = |base: f32| Run {
            frames: (0..6000).map(|i| base + (i as f32 / 90.0).sin() + if i % 1700 == 900 { base * 2.0 } else { 0.0 }).collect(),
        };
        let user = |name: &str| Target::Reg { hive: engine::Hive::User, key: "test".into(), name: name.into() };
        let pc = Snapshot {
            hw, active, backup, findings, config,
            values: tweaks.iter().flat_map(|t| t.targets()).map(|t| (t.clone(), "0".into())).collect(),
            tweaks,
            store_apps: [("Bing web search", false), ("Get Help", false), ("News", false), ("Phone Link", true), ("Teams", true), ("Xbox Game Bar", true), (bloat::EDGE, true)]
                .map(|(label, popular)| bloat::App { package: label.into(), label, about: "", popular, locked: label.contains("Bar") || label == bloat::EDGE })
                .to_vec(),
            load_before: Some((214, 11_800)),
            startup: vec![
                startup::Item { name: "OneDrive".into(), target: user("OneDrive"), enabled: true, program: None },
                startup::Item { name: "Discord".into(), target: user("Discord"), enabled: true, program: Some("Discord.exe".into()) },
                startup::Item { name: "Old Launcher".into(), target: user("Old"), enabled: true, program: Some(r"C:\no such folder\old.exe".into()) },
                startup::Item { name: "Steam".into(), target: user("Steam"), enabled: false, program: None },
            ],
            runs: Runs { before: Some(wave(14.0)), after: Some(wave(7.0)) },
            shader_cache_mb: 412,
        };
        let mut app = App::empty(env, look);
        (app.page, app.pc, app.page_since) = (page, Some(pc), -10.0);
        app.live = Live {
            at: Some(f64::MAX), gpu_temp: 61,
            gpu: (0..60).map(|i| 70.0 + 20.0 * (i as f32 / 5.0).sin()).collect(),
            cpu: (0..60).map(|i| 45.0 + 15.0 * (i as f32 / 3.0).cos()).collect(),
            load: (131, 7_900),
            ..Live::default()
        };
        let program = |exe: &str, processes, memory_mb, cpu| Program { exe: exe.into(), processes, memory_mb, cpu, has_window: true };
        app.programs = vec![program("chrome.exe", 18, 2140, 3.2), program("Discord.exe", 6, 610, 0.4)];
        app.programs_at = Some(f64::MAX);
        let mut h = Harness::builder()
            .with_size(vec2(1140.0, 780.0))
            .with_context_setup(move |ctx| {
                Fade::new(look);
                theme::install(ctx, look.light);
            })
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.show(ui), app);
        h.run_steps(60);
        h
    }

    fn shot(h: &mut Harness<'static, App>, name: &str) {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/target/shots");
        std::fs::create_dir_all(dir).unwrap();
        h.render().unwrap().save(format!("{dir}/{name}.png")).unwrap();
    }

    /// Pictures from the middle of the animations, and proof that they end.
    #[test]
    fn motion_starts_and_ends() {
        let mut h = window("motion", Page::Home, Config::Ready);
        let time = |h: &Harness<App>| h.ctx.input(|i| i.time);
        let before = time(&h);
        h.step();
        let step = time(&h) - before;
        for (name, age) in [("motion-launch-1", 0.22), ("motion-launch-2", 0.5)] {
            h.state_mut().born = Some(time(&h) + step - age);
            h.step();
            shot(&mut h, name);
        }
        h.state_mut().born = Some(time(&h) - 5.0);
        h.state_mut().busy = true;
        h.state_mut().working = "Applying";
        h.hover_at(egui::pos2(760.0, 90.0));
        h.run_steps(6);
        shot(&mut h, "motion-busy");
        h.state_mut().busy = false;
        h.state_mut().go(Page::Running, 0.0);
        h.state_mut().page_since = time(&h) + step - 0.16;
        h.step();
        shot(&mut h, "motion-list");
        h.run_steps(20);
        assert!(page_age(&h.ctx) > 0.7);
        let (ctx, now) = (h.ctx.clone(), time(&h));
        let pose = h.state().pose(&ctx, now);
        assert!(pose.build >= 1.0 && pose.chase.is_none() && pose.flash == 0.0);
        h.state_mut().motion = false;
        assert_eq!(h.state().pose(&ctx, now).build, 1.0);
    }

    /// Every preset must be able to light the whole lamp.
    #[test]
    fn extreme_lights_every_cell() {
        let h = window("lamp", Page::Home, Config::Ready);
        let pc = h.state().pc.as_ref().unwrap();
        assert!(pc.tweaks.iter().filter(|t| t.in_a_preset()).all(|t| is_lit(t, t.preset(Preset::Extreme))));
    }

    /// Settings of this PC's own cards have IDs in their names, which must not end up on the website.
    fn public_name(target: &Target) -> String {
        let name = target.to_string();
        match name.to_ascii_lowercase() {
            n if n.contains("{4d36e972") => "A setting of your network card".into(),
            n if n.contains(r"\enum\") || n.contains("{4d36e968") => "A setting of your graphics card".into(),
            _ => name,
        }
    }

    /// Writes the data and pictures of the website. Run the other tests of this file first, they draw the pictures:
    /// `sh test.sh ui`, then `.\build.ps1 test make_site_data '--' --ignored`
    #[test]
    #[ignore]
    fn make_site_data() {
        let h = window("site", Page::Home, Config::Ready);
        let pc = h.state().pc.as_ref().unwrap();
        let tweaks: Vec<_> = pc.tweaks.iter().map(|t| {
            let mut details: Vec<(String, Vec<String>)> = Vec::new();
            for (target, val) in t.choices.iter().flat_map(|c| &c.changes) {
                let (name, val) = (public_name(target), engine::show_value(val));
                match details.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, vals)) if vals.contains(&val) => {}
                    Some((_, vals)) => vals.push(val),
                    None => details.push((name, vec![val])),
                }
            }
            serde_json::json!({
                "id": t.id, "group": t.group.name(), "title": t.title, "about": t.about, "impact": format!("{:?}", t.impact),
                "restart": t.restart, "admin": t.needs_admin(), "warning": t.warning, "choices": t.choices.iter().map(|c| &c.label).collect::<Vec<_>>(),
                "presets": PRESETS.map(|(p, ..)| t.preset(p)), "details": details,
            })
        }).collect();
        let site = concat!(env!("CARGO_MANIFEST_DIR"), "/site");
        std::fs::create_dir_all(format!("{site}/img")).unwrap();
        let data = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "presets": PRESETS.map(|(_, name, about)| [name, about]),
            "groups": Group::ALL.map(Group::name),
            "tweaks": tweaks,
        });
        std::fs::write(format!("{site}/tweaks.json"), serde_json::to_string_pretty(&data).unwrap()).unwrap();
        // The test recordings look like a doubled frame rate, which nobody has measured.
        let mut h = window("site-benchmark", Page::Benchmark, Config::Ready);
        h.state_mut().pc.as_mut().unwrap().runs = Runs::default();
        h.run_steps(5);
        shot(&mut h, "benchmark-empty");
        for name in ["benchmark-empty", "running", "removal", "report"] {
            // The test pictures have a margin of 8 around the window.
            let shot = image::open(format!("{site}/../target/shots/{name}.png")).unwrap();
            shot.crop_imm(8, 8, shot.width() - 16, shot.height() - 16).save(format!("{site}/img/{name}.png")).unwrap();
        }
    }

    #[test]
    fn website_shows_this_version() {
        let data: serde_json::Value = serde_json::from_str(include_str!("../site/tweaks.json")).unwrap();
        assert_eq!(data["version"], env!("CARGO_PKG_VERSION"), "run make_site_data");
    }

    fn font_texture(ctx: &egui::Context) -> egui::TexturesDelta {
        let mut all = egui::TexturesDelta::default();
        let image = ctx.fonts(|f| f.image());
        all.push(egui::TextureId::default(), egui::epaint::ImageDelta::full(image, egui::TextureOptions::LINEAR));
        all
    }

    /// Time to run and draw one whole Home frame:
    /// `cargo test --release frame_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn frame_cost() {
        let mut h = window("cost", Page::Home, Config::Ready);
        let mut own = raster::Raster::default();
        own.update_textures(&mut font_texture(&h.ctx));
        let start = std::time::Instant::now();
        for _ in 0..500 {
            h.step();
            let out = h.output();
            own.draw([1140, 780], 1.0, Color32::BLACK, &h.ctx.tessellate(out.shapes.clone(), 1.0));
        }
        println!("{:.2} ms per frame", start.elapsed().as_secs_f32() * 2.0);
    }

    /// The app draws without the graphics card. Every page has to look the way egui's own GPU renderer draws it.
    #[test]
    fn drawing_matches_the_gpu() {
        for (page, look) in [
            (Page::Home, Look { blue: false, light: false }), (Page::Tweaks(Group::Debloat), Look { blue: false, light: true }),
            (Page::Benchmark, Look { blue: true, light: false }), (Page::Running, Look { blue: true, light: true }),
        ] {
            let name = format!("match-{}", look.to_text().replace(' ', "-"));
            let mut h = window_in(&name, page, Config::Ready, look);
            let gpu = h.render().unwrap();
            let [w, height] = [gpu.width() as usize, gpu.height() as usize];
            let mut own = raster::Raster::default();
            own.update_textures(&mut font_texture(&h.ctx));
            let out = h.output();
            own.draw([w, height], 1.0, Color32::TRANSPARENT, &h.ctx.tessellate(out.shapes.clone(), 1.0));
            let ours = own.rgba();
            let off = |p: &(usize, (&[u8], &[u8]))| p.1.0.iter().zip(p.1.1).take(3).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            let pairs = || ours.chunks_exact(4).zip(gpu.as_raw().chunks_exact(4)).enumerate();
            let wrong: Vec<usize> = pairs().filter(|p| off(p) > 6).map(|p| p.0).collect();
            image::RgbaImage::from_raw(w as u32, height as u32, ours.clone()).unwrap()
                .save(format!("{}/target/shots/{name}.png", env!("CARGO_MANIFEST_DIR"))).unwrap();
            println!("{name}: {} of {} pixels differ, first at {:?}", wrong.len(), w * height, wrong.first().map(|i| (i % w, i / w)));
            assert!(wrong.len() * 1000 < w * height, "{name} differs in {} pixels", wrong.len());
        }
    }

    /// Read-only look at this PC: `cargo test real_pc -- --ignored`
    #[test]
    #[ignore]
    fn real_pc() {
        for (page, name) in [(Page::Home, "real-home"), (Page::Tweaks(Group::Deep), "real-deep"), (Page::Tweaks(Group::Debloat), "real-debloat"), (Page::Tweaks(Group::Network), "real-network"), (Page::Running, "real-running")] {
            let mut h = window(name, page, Config::Ready);
            h.state_mut().pc = Some(Snapshot::take(&Env::system()));
            h.run_steps(60);
            shot(&mut h, name);
        }
    }

    #[test]
    fn page_home() {
        let mut h = window("home", Page::Home, Config::Ready);
        h.get_by_label("Optimize");
        shot(&mut h, "home");
    }

    #[test]
    fn update_shows_up_and_waits_for_a_click() {
        let mut h = window("update", Page::Home, Config::Ready);
        h.set_size(vec2(880.0, 600.0));
        assert!(h.query_by_label("Update to 9.9.9").is_none());
        // An address that leads nowhere, so the click fails without a download.
        let json = r#"{"version":"9.9.9","url":"https://localhost:1/x","sha256":"00","signature":"00"}"#;
        h.state_mut().update.set(serde_json::from_str(json).unwrap()).unwrap();
        h.run_steps(5);
        shot(&mut h, "update");
        h.get_by_label("Update to 9.9.9").click();
        h.run_steps(2);
        assert_eq!(h.state().working, "Updating");
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(50));
            h.step();
            if !h.state().busy {
                break;
            }
        }
        let (message, _) = h.state().message.as_ref().unwrap();
        assert!(message.text.starts_with("The download failed"), "{}", message.text);
    }

    #[test]
    fn page_home_small_window() {
        let mut h = window("small", Page::Home, Config::Old);
        h.set_size(vec2(880.0, 600.0));
        h.run_steps(30);
        shot(&mut h, "home-small");
    }

    #[test]
    fn page_lists() {
        for (page, name) in [(Page::Tweaks(Group::Fortnite), "fortnite"), (Page::Tweaks(Group::Windows), "windows"), (Page::Tweaks(Group::Network), "network"), (Page::Tweaks(Group::Debloat), "debloat"), (Page::Tweaks(Group::Deep), "deep")] {
            let mut h = window(name, page, Config::Ready);
            shot(&mut h, name);
        }
    }

    #[test]
    fn every_look_renders() {
        for (blue, light, name) in [(false, true, "crimson-light"), (true, false, "blue-dark"), (true, true, "blue-light")] {
            let mut h = window_in(name, Page::Home, Config::Ready, Look { blue, light });
            shot(&mut h, name);
            h.get_by_label("Network").click();
            h.run_steps(40);
            shot(&mut h, &format!("{name}-list"));
        }
    }

    #[test]
    fn look_switches_and_is_remembered() {
        let mut h = window("look", Page::Home, Config::Ready);
        h.get_by_label("Blue").click();
        h.run_steps(3);
        h.get_by_label("Light").click();
        h.run_steps(60);
        let app = h.state();
        assert_eq!(app.fade.look(), Look { blue: true, light: true });
        assert_eq!(std::fs::read_to_string(app.env.data.join("look.txt")).unwrap(), "blue light");
    }

    /// Removing apps cannot be undone, so it needs a second click, and popular apps start unpicked.
    #[test]
    fn app_removal_asks_first() {
        let mut h = window("removal", Page::Tweaks(Group::Debloat), Config::Ready);
        h.get_by_label("Remove 3 apps").click();
        h.run_steps(5);
        assert!(!h.state().busy && h.state().confirm == Some(STORE_APPS));
        shot(&mut h, "removal");
        h.get_by_label("Keep them").click();
        h.run_steps(5);
        // Edge gets its own warning.
        assert!(h.query_by_label_contains("Edge closes at once").is_none());
        h.get_by_label(bloat::EDGE).click();
        h.run_steps(5);
        h.get_by_label("Remove 4 apps").click();
        h.run_steps(5);
        h.get_by_label_contains("Edge closes at once");
        shot(&mut h, "removal-edge");
        h.get_by_label("Keep them").click();
        h.run_steps(5);
        assert!(!h.state().busy && h.state().confirm.is_none());
    }

    #[test]
    fn connection_report_is_shown() {
        let mut h = window("report", Page::Tweaks(Group::Network), Config::Ready);
        let good = net::Quality { loss: 0.0, ping: 1.0, jitter: 0.0, worst: 3.0 };
        let bad = net::Quality { loss: 3.0, ping: 24.0, jitter: 6.0, worst: 88.0 };
        h.state_mut().report = Some(net::Report { router: Some(good), region: "Europe", server: bad });
        h.run_steps(10);
        h.get_by_label_contains("after the router");
        shot(&mut h, "report");
    }

    #[test]
    fn page_restore() {
        let mut h = window("restore", Page::Restore, Config::Ready);
        h.get_by_label("Restore everything");
        shot(&mut h, "restore");
    }

    #[test]
    fn page_running_asks_before_deleting() {
        let mut h = window("running", Page::Running, Config::Ready);
        h.get_by_label("chrome");
        shot(&mut h, "running");
        h.get_by_label("Clear").click();
        h.run_steps(5);
        assert!(!h.state().busy && h.state().confirm == Some(SHADER_CACHE));
        h.get_by_label("Cancel").click();
        h.run_steps(5);
        assert!(!h.state().busy && h.state().confirm.is_none());
    }

    #[test]
    fn page_benchmark() {
        let mut h = window("benchmark", Page::Benchmark, Config::Running);
        h.get_by_label("Record before");
        h.hover_at(egui::pos2(640.0, 520.0));
        h.run_steps(20);
        shot(&mut h, "benchmark");
    }

    #[test]
    fn search_finds_tweaks_across_pages_and_shows_details() {
        let mut h = window("search", Page::Home, Config::Ready);
        h.state_mut().search = "core parking".into();
        h.run_steps(10);
        h.get_by_role_and_label(egui::accesskit::Role::Switch, "Core parking off");
        assert!(h.query_by_label("Shadows").is_none());
        h.get_by_label("Details").click();
        h.run_steps(20);
        h.get_by_label_contains("0cc5b647-c1df-4637-891a-dec35c318583");
        shot(&mut h, "search");
        h.get_by_label("Home").click();
        h.run_steps(5);
        assert!(h.state().search.is_empty());
    }

    #[test]
    fn toast_leaves_by_itself() {
        let mut h = window("toast", Page::Home, Config::Ready);
        let now = h.ctx.input(|i| i.time);
        // Caught in the middle of the cells turning over.
        h.state_mut().board_since = Some(now + 0.8);
        h.state_mut().message = Some((Message { text: "Changed 31 settings.".into(), tone: Tone::Good }, now));
        h.run_steps(5);
        h.get_by_label("Changed 31 settings.");
        shot(&mut h, "toast");
        h.run_steps(60);
        assert!(h.state().message.is_none());
    }

    /// A tweak with a warning must not run on the first click.
    #[test]
    fn warned_tweak_asks_first() {
        let mut h = window("warned", Page::Tweaks(Group::Deep), Config::Ready);
        h.set_size(vec2(1140.0, 1500.0));
        {
            let pc = h.state_mut().pc.as_mut().unwrap();
            let keep = |t: &Tweak| t.group == Group::Deep && t.warning.is_some();
            pc.tweaks.retain(keep);
            pc.active = vec![None; pc.tweaks.len()];
        }
        h.run_steps(30);
        h.get_by_role_and_label(egui::accesskit::Role::Switch, "Processor idle states off").click();
        h.run_steps(20);
        assert!(!h.state().busy && h.state().confirm == Some("d-idle"));
        shot(&mut h, "deep-confirm");
        h.get_by_label("Cancel").click();
        h.run_steps(5);
        assert!(!h.state().busy && h.state().confirm.is_none());
    }

    #[test]
    fn navigation_and_running_lock() {
        let mut h = window("locked", Page::Home, Config::Running);
        h.get_by_label("Optimize").click();
        h.run_steps(5);
        assert!(!h.state().busy, "Optimize must stay locked while Fortnite runs");
        h.get_by_label("Windows").click();
        h.run_steps(30);
        assert!(h.state().page == Page::Tweaks(Group::Windows));
        h.get_by_label("Fortnite").click();
        h.run_steps(30);
        assert!(h.state().page == Page::Tweaks(Group::Fortnite));
        h.get_by_label("Fortnite is running");
        shot(&mut h, "locked");
    }
}
