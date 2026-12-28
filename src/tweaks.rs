//! The catalog: every tweak as plain data.
use crate::{
    bloat, deep,
    engine::{Change, Hive, Reader, Target, Val, matches},
    nvidia,
    sys::{self, Hardware},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Group {
    Fortnite,
    Windows,
    Nvidia,
    Network,
    Debloat,
    Deep,
}

impl Group {
    pub const ALL: [Group; 6] = [Group::Fortnite, Group::Windows, Group::Nvidia, Group::Network, Group::Debloat, Group::Deep];

    pub fn name(self) -> &'static str {
        match self {
            Group::Fortnite => "Fortnite",
            Group::Windows => "Windows",
            Group::Nvidia => "NVIDIA",
            Group::Network => "Network",
            Group::Debloat => "Debloat",
            Group::Deep => "Deep",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Impact {
    High,
    Medium,
    Low,
    /// Popular, but nobody has shown a reliable gain.
    Unproven,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    MaxFps,
    Competitive,
    /// Max FPS plus every network, debloat and deep tweak that carries no warning.
    Extreme,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug)]
pub struct Tweak {
    pub id: &'static str,
    pub group: Group,
    pub title: &'static str,
    pub about: &'static str,
    pub impact: Impact,
    pub restart: bool,
    /// A real downside. The user has to confirm it, and no preset includes it.
    pub warning: Option<&'static str>,
    /// One choice shows as a switch, several as a list.
    pub choices: Vec<Choice>,
    /// Choice index each preset picks. `None` leaves the setting alone.
    pub max_fps: Option<usize>,
    pub competitive: Option<usize>,
}

impl Tweak {
    pub fn preset(&self, preset: Preset) -> Option<usize> {
        match preset {
            Preset::MaxFps => self.max_fps,
            Preset::Competitive => self.competitive,
            Preset::Extreme if self.group >= Group::Network => self.warning.is_none().then_some(0),
            Preset::Extreme => self.max_fps,
        }
    }

    /// Which choice is active now.
    pub fn active(&self, reader: &Reader) -> Option<usize> {
        self.choices
            .iter()
            .position(|c| c.changes.iter().all(|(t, v)| reader.read(t).is_ok_and(|now| matches(t, &now, v))))
    }

    pub fn targets(&self) -> impl Iterator<Item = &Target> {
        self.choices.iter().flat_map(|c| c.changes.iter().map(|(t, _)| t))
    }

    /// False for matters of taste that no preset touches.
    pub fn in_a_preset(&self) -> bool {
        [Preset::MaxFps, Preset::Competitive, Preset::Extreme].iter().any(|p| self.preset(*p).is_some())
    }

    pub fn needs_admin(&self) -> bool {
        self.targets().any(Target::needs_admin)
    }
}

const GAME: &str = "/Script/FortniteGame.FortGameUserSettings";
const QUALITY: &str = "ScalabilityGroups";
/// Only current Fortnite versions write this section.
pub const RENDERER: &str = "D3DRHIPreference";

fn ini(section: &str, key: &str, value: &str) -> Change {
    (Target::Ini { section: section.into(), key: key.into() }, Some(Val::Text(value.into())))
}

pub fn reg(hive: Hive, key: &str, name: &str, val: Val) -> Change {
    (Target::Reg { hive, key: key.into(), name: name.into() }, Some(val))
}

pub fn on(changes: Vec<Change>) -> Vec<Choice> {
    vec![Choice { label: "On".into(), changes }]
}

fn levels(key: &str, labels: &[&str]) -> Vec<Choice> {
    let choice = |(i, l): (usize, &&str)| Choice { label: (*l).into(), changes: vec![ini(QUALITY, key, &i.to_string())] };
    labels.iter().enumerate().map(choice).collect()
}

fn resolution(label: &str, w: u32, h: u32) -> Choice {
    let (w, h) = (w.to_string(), h.to_string());
    let changes = [
        ("ResolutionSizeX", &w),
        ("ResolutionSizeY", &h),
        ("LastUserConfirmedResolutionSizeX", &w),
        ("LastUserConfirmedResolutionSizeY", &h),
        ("DesiredScreenWidth", &w),
        ("DesiredScreenHeight", &h),
        ("LastUserConfirmedDesiredScreenWidth", &w),
        ("LastUserConfirmedDesiredScreenHeight", &h),
    ];
    Choice {
        label: format!("{w} × {h}{label}"),
        changes: changes.iter().map(|(k, v)| ini(GAME, k, v)).collect(),
    }
}

/// Values that are safe to create. Others are only written when already present.
fn always_present(target: &Target) -> bool {
    if let Target::Reg { key, name, .. } = target {
        // Creating a value here would invent a service that does not exist.
        return !(key.contains(r"\Services\") && name == "Start");
    }
    if matches!(target, Target::PowerSetting { .. } | Target::Task { .. }) {
        return false;
    }
    !matches!(target, Target::Ini { key, .. } if matches!(
        key.as_str(),
        "LatencyTweak2" | "bLatencyTweak1" | "PreferredFeatureLevel" | "MeshQuality" | "bUseNanite" | "bRayTracing"
            | "r.RayTracing.EnableInGame" | "sg.GlobalIlluminationQuality" | "sg.ReflectionQuality"
            | "DesiredGlobalIlluminationQuality" | "DesiredReflectionQuality" | "FortAntiAliasingMethod"
            | "FrontendFrameRateLimit" | "bEnableDLSSFrameGeneration" | "bUseHDRDisplayOutput" | "bUseGPUCrashDebugging"
            | "bIsEnergySavingEnabledIdle" | "bIsEnergySavingEnabledFocusLoss" | "bDisableMouseAcceleration"
            | "bAllowMultithreadedRendering" | "AudioQualityLevel" | "LastConfirmedAudioQualityLevel"
    ))
}

/// Windows 10 does not have what these change.
const WINDOWS_11: [&str; 7] = ["windowed", "auto-hdr", "b-explorer", "b-resume", "d-widgets", "d-recall", "d-mouse-rate"];

pub fn catalog(hw: &Hardware, reader: &Reader) -> Vec<Tweak> {
    let mut all = fortnite(hw);
    all.extend(windows(hw));
    if hw.has_nvidia() {
        all.extend(nvidia_driver());
    }
    all.extend(bloat::tweaks(hw));
    all.extend(deep::tweaks(hw));
    for tweak in &mut all {
        tweak.group = match tweak.id {
            "wifi" | "network" | "update-sharing" | "d-qos" | "d-net-throttle" | "d-net-irq" | "n-location" => Group::Network,
            "store-apps" | "d-widgets" | "d-recall" | "d-telemetry" | "d-browsers" | "d-browser-tabs" | "d-browser-extras" | "d-sysmain" | "d-search" => Group::Debloat,
            _ => tweak.group,
        };
    }
    if hw.build < 22000 {
        all.retain(|t| !WINDOWS_11.contains(&t.id));
    }
    all.sort_by_key(|t| t.group);
    for tweak in &mut all {
        for choice in &mut tweak.choices {
            choice.changes.retain(|(t, _)| match t {
                Target::Nvidia { .. } => reader.read(t).is_ok(),
                _ => always_present(t) || matches!(reader.read(t), Ok(Some(_))),
            });
        }
        tweak.choices.retain(|c| !c.changes.is_empty());
    }
    all.retain(|t| !t.choices.is_empty());
    all
}

fn fortnite(hw: &Hardware) -> Vec<Tweak> {
    use Impact::*;
    let tweak = |id, title, about, impact, choices, max_fps, competitive| Tweak {
        id, group: Group::Fortnite, title, about, impact, restart: false, warning: None, choices, max_fps, competitive,
    };
    let limit = |label: &str, fps: u32| Choice {
        label: label.into(),
        changes: vec![ini(GAME, "FrameRateLimit", &format!("{fps}.000000"))],
    };
    let scale = |pct: u32| Choice {
        label: format!("{pct}%"),
        changes: vec![
            ini(QUALITY, "sg.ResolutionQuality", &format!("{pct}.000000")),
            ini(GAME, "bUseDynamicResolution", "False"),
        ],
    };
    let mode = |label: &str, level: &str| Choice {
        label: label.into(),
        changes: vec![ini(RENDERER, "PreferredFeatureLevel", level)],
    };
    let vram = hw.main_gpu().map_or(0.0, |g| g.vram_gb);
    let native = sys::refresh_rate().map_or((1920, 1080), |r| (r.width, r.height));
    let mut sizes = vec![resolution(" (native)", native.0, native.1)];
    for (w, h, label) in [
        (1920, 1080, ""), (1600, 900, ""), (1280, 720, ""),
        (1720, 1080, " stretched"), (1440, 1080, " stretched"), (1280, 960, " stretched"),
    ] {
        if (w, h) != native && w <= native.0 && h <= native.1 {
            sizes.push(resolution(label, w, h));
        }
    }

    let mut all = vec![
        tweak("render-mode", "Rendering mode",
            "Performance swaps in simpler models and lighting. The biggest single FPS gain on most PCs.",
            High, vec![mode("Performance", "es31"), mode("DirectX 12", "sm6")], Some(0), Some(0)),
        tweak("fps-limit", "Frame rate limit",
            "A low limit caps FPS and adds delay. Pick a number only if your FPS swings a lot.",
            High, vec![limit("Unlimited", 0), limit("360", 360), limit("240", 240), limit("165", 165), limit("144", 144), limit("120", 120)],
            Some(0), Some(0)),
        tweak("scale", "3D resolution",
            "Renders the world at fewer pixels. Large gain when the graphics card is the limit, but blurrier.",
            // A strong card at 1080p waits for the processor anyway, so blur would buy nothing.
            High, vec![scale(100), scale(90), scale(80), scale(67), scale(50)],
            Some(if vram >= 5.5 && native.1 <= 1080 { 0 } else { 2 }), Some(0)),
        tweak("resolution", "Display resolution",
            "Fewer pixels, more FPS. Stretched sizes need fullscreen scaling in your GPU control panel.",
            High, sizes, None, None),
        tweak("shadows", "Shadows",
            "Heavy on both processor and graphics card. Off also makes players easier to see.",
            High, levels("sg.ShadowQuality", &["Off", "Medium", "High", "Epic"]), Some(0), Some(0)),
        tweak("lumen", "Lumen lighting and reflections off",
            "Turns off real-time global illumination and reflections. DirectX 12 only.",
            High, on(vec![
                ini(QUALITY, "sg.GlobalIlluminationQuality", "0"),
                ini(QUALITY, "sg.ReflectionQuality", "0"),
                ini(GAME, "DesiredGlobalIlluminationQuality", "0"),
                ini(GAME, "DesiredReflectionQuality", "0"),
            ]), Some(0), Some(0)),
        tweak("nanite", "Nanite geometry and ray tracing off",
            "Turns off the heaviest DirectX 12 features.",
            High, on(vec![
                ini(GAME, "bUseNanite", "False"),
                ini(GAME, "bRayTracing", "False"),
                ini("RayTracing", "r.RayTracing.EnableInGame", "False"),
            ]), Some(0), Some(0)),
        tweak("fullscreen", "Exclusive fullscreen",
            "Skips the desktop compositor. Lowest display delay of the three window modes.",
            Medium, on(vec![
                ini(GAME, "FullscreenMode", "0"),
                ini(GAME, "LastConfirmedFullscreenMode", "0"),
                ini(GAME, "PreferredFullscreenMode", "0"),
            ]), Some(0), Some(0)),
        tweak("vsync", "VSync off",
            "VSync holds finished frames back until the monitor is ready, which adds delay.",
            High, on(vec![ini(GAME, "bUseVSync", "False")]), Some(0), Some(0)),
        tweak("effects", "Effects",
            "Explosions, water and storm detail. Low steadies FPS in fights.",
            Medium, levels("sg.EffectsQuality", &["Low", "Medium", "High", "Epic"]), Some(0), Some(0)),
        tweak("post", "Post processing",
            "Bloom, blur and colour effects.",
            Medium, levels("sg.PostProcessQuality", &["Low", "Medium", "High", "Epic"]), Some(0), Some(0)),
        tweak("view-distance", "View distance",
            "How far objects are drawn. Players always show at full range. Mostly a processor cost.",
            Medium, levels("sg.ViewDistanceQuality", &["Near", "Medium", "Far", "Epic"]), Some(0), Some(1)),
        tweak("textures", "Textures",
            "Costs graphics memory, not much FPS. Lower it if you have 4 GB or less.",
            Low, levels("sg.TextureQuality", &["Low", "Medium", "High", "Epic"]), Some(0), Some(usize::from(vram >= 3.5))),
        tweak("aa", "Anti-aliasing off",
            "Smooths edges at a small FPS cost. Off is sharper but more jagged.",
            Medium, on(vec![
                ini(QUALITY, "sg.AntiAliasingQuality", "0"),
                ini(GAME, "FortAntiAliasingMethod", "Disabled"),
            ]), Some(0), None),
        tweak("meshes", "Low-detail meshes",
            "Simplest building and character models in Performance mode. Best on slow processors.",
            Medium, on(vec![ini("PerformanceMode", "MeshQuality", "0")]), Some(0), Some(0)),
        tweak("grass", "Grass and foliage low",
            "Removes grass, which also makes loot and players easier to see.",
            Medium, on(vec![ini(GAME, "bShowGrass", "False"), ini(QUALITY, "sg.FoliageQuality", "0")]), Some(0), Some(0)),
        tweak("motion-blur", "Motion blur off",
            "Blur costs FPS and hides targets while you turn.",
            Low, on(vec![ini(GAME, "bMotionBlur", "False")]), Some(0), Some(0)),
        tweak("frame-gen", "DLSS frame generation off",
            "Generated frames raise the FPS number but add input delay.",
            Medium, on(vec![ini(GAME, "bEnableDLSSFrameGeneration", "False")]), Some(0), Some(0)),
        tweak("threads", "Multithreaded rendering",
            "Spreads drawing work over several processor cores. A PC with this off loses a lot of FPS.",
            High, on(vec![ini(GAME, "bAllowMultithreadedRendering", "True")]), Some(0), Some(0)),
        tweak("hdr", "HDR output off",
            "HDR adds processing to every frame.",
            Low, on(vec![ini(GAME, "bUseHDRDisplayOutput", "False")]), Some(0), None),
        tweak("audio", "Low audio quality",
            "Mixes fewer sounds at once, which saves processor time in busy fights.",
            Low, on(vec![ini(GAME, "AudioQualityLevel", "0"), ini(GAME, "LastConfirmedAudioQualityLevel", "0")]), Some(0), None),
        tweak("crash-debug", "GPU crash debugging off",
            "A diagnostic mode that slows rendering while it is on.",
            Low, on(vec![ini(GAME, "bUseGPUCrashDebugging", "False")]), Some(0), Some(0)),
        tweak("energy", "Energy saving off",
            "Fortnite lowers FPS and quality when you stand still for a while or switch windows. This keeps it at full speed.",
            Medium, on(vec![ini(GAME, "bIsEnergySavingEnabledIdle", "False"), ini(GAME, "bIsEnergySavingEnabledFocusLoss", "False")]), Some(0), Some(0)),
        tweak("game-mouse", "Fortnite mouse acceleration off",
            "The game reads your mouse without acceleration, so the same hand movement always turns you the same amount.",
            Low, on(vec![ini(GAME, "bDisableMouseAcceleration", "True")]), Some(0), Some(0)),
        // Smooth menus are a matter of taste, so presets leave them alone.
        tweak("lobby-limit", "Lobby at 60 FPS",
            "The lobby otherwise runs the graphics card hot for nothing, so a match starts warmer. Matches keep their own limit.",
            Low, on(vec![ini(GAME, "FrontendFrameRateLimit", "60")]), None, None),
        tweak("fps-counter", "Show FPS counter",
            "Lets you see the result in a match.",
            Low, on(vec![ini(GAME, "bShowFPS", "True")]), Some(0), Some(0)),
    ];
    if hw.has_nvidia() {
        all.insert(2, tweak("reflex", "NVIDIA Reflex On + Boost",
            "Stops frames queueing up in front of the graphics card. The biggest input delay fix in the game.",
            High, on(vec![ini(GAME, "LatencyTweak2", "2"), ini(GAME, "bLatencyTweak1", "True")]), Some(0), Some(0)));
    }
    all
}

pub const WIRED: &str = "14";
pub const WIRELESS: &str = "9";

/// Registry path and key of every network card of one kind.
pub fn network_cards(kind: &str) -> Vec<(String, windows_registry::Key)> {
    const CARDS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
    let Ok(root) = windows_registry::LOCAL_MACHINE.open(CARDS) else { return Vec::new() };
    let Ok(cards) = root.keys() else { return Vec::new() };
    let fits = |id: &String| {
        let Ok(card) = root.open(id) else { return false };
        // The type is stored as a number by some drivers and as text by others.
        card.get_u32("*PhysicalMediaType").map(|n| n.to_string()).or_else(|_| card.get_string("*PhysicalMediaType")).is_ok_and(|t| t == kind)
    };
    cards.filter(fits).filter_map(|id| Some((format!(r"{CARDS}\{id}"), root.open(&id).ok()?))).collect()
}

/// Turns off the named switches of wired network cards. Only values the driver already has are offered.
pub fn network_card_values(names: &[&str]) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, card) in network_cards(WIRED) {
        for name in names.iter().filter(|n| card.get_string(n).is_ok()) {
            out.push(reg(Hive::Machine, &path, name, Val::Text("0".into())));
        }
    }
    out
}

/// Picks an option of wireless cards by its label, because every driver numbers its options differently.
/// Each entry is (value name, start or part of the label in lower case).
pub fn wireless_options(wanted: &[(&str, &str)]) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, card) in network_cards(WIRELESS) {
        for (name, label) in wanted.iter().filter(|(n, _)| card.get_string(n).is_ok()) {
            let Ok(options) = card.open(format!(r"Ndi\Params\{name}\Enum")) else { continue };
            let Ok(values) = options.values() else { continue };
            let mut ids = values.map(|(id, _)| id);
            if let Some(id) = ids.find(|id| options.get_string(id).is_ok_and(|text| option_fits(&text, label))) {
                out.push(reg(Hive::Machine, &path, name, Val::Text(id)));
            }
        }
    }
    out
}

/// `3. Prefer 5GHz band` fits `prefer 5ghz`, with or without a space in the unit.
fn option_fits(text: &str, label: &str) -> bool {
    text.to_lowercase().replace(' ', "").contains(&label.replace(' ', ""))
}

/// Ryzen chips with two core groups. They need Game Bar and the Balanced plan to put games on the fast one.
pub fn has_two_core_groups(cpu: &str) -> bool {
    ["7900X3D", "7950X3D", "9900X3D", "9950X3D"].iter().any(|m| cpu.contains(m))
}

fn windows(hw: &Hardware) -> Vec<Tweak> {
    use Hive::*;
    use Impact::*;
    let tweak = |id, title, about, impact, restart, changes| Tweak {
        id, group: Group::Windows, title, about, impact, restart, warning: None, choices: on(changes), max_fps: Some(0), competitive: Some(0),
    };
    const DIRECTX: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const MOUSE: &str = r"Control Panel\Mouse";
    let directx = |name: &str, field: &str, value: &str| {
        (
            Target::RegField { key: DIRECTX.into(), name: name.into(), field: field.into() },
            Some(Val::Text(value.into())),
        )
    };
    let zero = || Val::Text("0".into());

    let mut all = Vec::new();
    if let Some(r) = sys::refresh_rate()
        && r.max > 60
    {
        all.push(tweak("refresh", "Highest monitor refresh rate",
            "Runs your main monitor at its fastest rate for this resolution. Extra FPS stays invisible without it.",
            High, false, vec![(Target::RefreshRate, Some(Val::Num(r.max)))]));
    }
    all.extend([
        tweak("capture", "Background recording off",
            "Stops Xbox Game Bar from recording gameplay all the time.",
            Medium, false, vec![
                reg(User, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", Val::Num(0)),
                reg(User, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "HistoricalCaptureEnabled", Val::Num(0)),
                reg(User, r"System\GameConfigStore", "GameDVR_Enabled", Val::Num(0)),
            ]),
        tweak("game-mode", "Game Mode",
            "Holds back Windows Update and background work while you play.",
            Medium, false, vec![
                reg(User, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", Val::Num(1)),
                reg(User, r"Software\Microsoft\GameBar", "AllowAutoGameMode", Val::Num(1)),
            ]),
        tweak("power", "High performance power plan",
            "Keeps the processor at full clocks. Uses more power, so expect shorter battery life on laptops.",
            Medium, false, vec![(Target::PowerPlan, Some(Val::Text(sys::high_performance_plan())))]),
        tweak("priority", "High priority for Fortnite",
            "Windows starts Fortnite with High priority, so background apps interrupt it less.",
            Medium, false, vec![reg(
                Machine,
                &format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{}\PerfOptions", sys::FORTNITE_EXE),
                "CpuPriorityClass",
                Val::Num(3),
            )]),
        tweak("hags", "GPU scheduling (HAGS)",
            "Lets the graphics card manage its own work queue. Usually a small gain. Undo it if you get stutter.",
            Low, true, vec![reg(Machine, r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", Val::Num(2))]),
        tweak("windowed", "Optimizations for windowed games",
            "Gives windowed and borderless games the same short display path as fullscreen.",
            Low, false, vec![directx("DirectXUserGlobalSettings", "SwapEffectUpgradeEnable", "1")]),
        tweak("store-apps", "Store apps in the background off",
            "Microsoft Store apps stop running while you are not using them.",
            Low, true, vec![reg(User, r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications", "GlobalUserDisabled", Val::Num(1))]),
        tweak("update-sharing", "Update sharing off",
            "Stops Windows from uploading updates to other PCs, which can cause ping spikes.",
            Low, false, vec![reg(Machine, r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", Val::Num(0))]),
        tweak("mouse", "Mouse acceleration off",
            "Hand movement maps 1:1 to the cursor. Better aim consistency, no FPS change.",
            Low, false, vec![
                reg(User, MOUSE, "MouseSpeed", zero()),
                reg(User, MOUSE, "MouseThreshold1", zero()),
                reg(User, MOUSE, "MouseThreshold2", zero()),
            ]),
        tweak("transparency", "Window transparency off",
            "Frees a little graphics memory and GPU time.",
            Low, false, vec![reg(User, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency", Val::Num(0))]),
        tweak("sticky", "Keyboard shortcut popups off",
            "Tapping or holding Shift no longer opens Sticky Keys or Filter Keys in the middle of a fight.",
            Low, true, vec![
                reg(User, r"Control Panel\Accessibility\StickyKeys", "Flags", Val::Text("506".into())),
                reg(User, r"Control Panel\Accessibility\ToggleKeys", "Flags", Val::Text("58".into())),
                reg(User, r"Control Panel\Accessibility\Keyboard Response", "Flags", Val::Text("122".into())),
            ]),
        tweak("auto-hdr", "Auto HDR off",
            "Stops Windows from converting games to HDR on the graphics card.",
            Low, false, vec![directx("DirectXUserGlobalSettings", "AutoHDREnable", "0")]),
        tweak("game-bar", "Game Bar popups off",
            "The controller button and game launch no longer open Game Bar.",
            Low, false, vec![
                reg(User, r"Software\Microsoft\GameBar", "UseNexusForGameBarEnabled", Val::Num(0)),
                reg(User, r"Software\Microsoft\GameBar", "ShowStartupPanel", Val::Num(0)),
            ]),
        tweak("wifi", "Wi-Fi power saving off",
            "Keeps the wireless card fully awake while plugged in. Matters only if you play on Wi-Fi.",
            Medium, false, vec![(
                Target::PowerSetting {
                    plan: deep::plan(), group: "19cbb8fa-5279-450e-9fac-8a3d5fedd0c1".into(), id: "12bbebe6-58d6-4636-95bb-3217ef867c1a".into(),
                },
                Some(Val::Num(0)),
            )]),
    ]);
    if has_two_core_groups(&hw.cpu) {
        all.retain(|t| t.id != "power");
        for t in all.iter_mut().filter(|t| t.id == "capture") {
            for c in &mut t.choices {
                c.changes.retain(|(target, _)| !matches!(target, Target::Reg { name, .. } if name == "GameDVR_Enabled"));
            }
        }
    }
    // 5 is "below normal". Launchers themselves are left alone, because games inherit their priority.
    let helper = |exe: &str| reg(Machine, &format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{exe}\PerfOptions"), "CpuPriorityClass", Val::Num(5));
    all.push(tweak("helpers", "Launcher helpers in the background",
        "The web pages inside the Epic and Steam launchers and the Edge updater start with low priority, so they give way to your game.",
        Low, false, vec![helper("EpicWebHelper.exe"), helper("steamwebhelper.exe"), helper("MicrosoftEdgeUpdate.exe")]));
    all.push(tweak("ducking", "Keep game volume during calls",
        "Windows normally turns everything else down by 80% while a voice call is active, which hides footsteps.",
        Low, false, vec![reg(User, r"Software\Microsoft\Multimedia\Audio", "UserDuckingPreference", Val::Num(3))]));
    let network = network_card_values(&[
        "*EEE", "AdvancedEEE", "EnableGreenEthernet", "GigaLite", "PowerSavingMode", "EEELinkAdvertisement",
    ]);
    if !network.is_empty() {
        all.push(tweak("network", "Network card power saving off",
            "Keeps the wired network card awake between packets, which can prevent small ping spikes.",
            Low, true, network));
    }
    // Key repeat and popups are a matter of taste, so presets leave them alone.
    all.push(Tweak {
        max_fps: None, competitive: None,
        ..tweak("key-repeat", "Fastest key repeat",
            "A held key starts repeating after a quarter of a second, at top speed. Makes typing and deleting faster, not games.",
            Low, true, vec![
                reg(User, r"Control Panel\Keyboard", "KeyboardDelay", zero()),
                reg(User, r"Control Panel\Keyboard", "KeyboardSpeed", Val::Text("31".into())),
            ])
    });
    all.push(Tweak {
        max_fps: None, competitive: None,
        ..tweak("popups", "Notification popups off",
            "Stops messages from sliding in over the game. Applies to all apps until you undo it.",
            Low, true, vec![reg(User, r"Software\Microsoft\Windows\CurrentVersion\PushNotifications", "ToastEnabled", Val::Num(0))])
    });
    if let Some(exe) = sys::fortnite_exe() {
        all.insert(1, tweak("gpu-choice", "Fortnite on the fast GPU",
            "Stops Windows from running Fortnite on integrated graphics.",
            High, false, vec![directx(&exe.to_string_lossy(), "GpuPreference", "2")]));
    }
    all
}

fn nvidia_driver() -> Vec<Tweak> {
    use Impact::*;
    let tweak = |id, title, about, impact, setting, value| Tweak {
        id, group: Group::Nvidia, title, about, impact, restart: false, warning: None, max_fps: Some(0), competitive: Some(0),
        choices: on(vec![(Target::Nvidia { id: setting }, Some(Val::Num(value)))]),
    };
    vec![
        tweak("nv-power", "Prefer maximum performance",
            "Stops the graphics card from dropping its clocks between frames. Uses more power while you play.",
            Medium, nvidia::POWER_MODE, 1),
        tweak("nv-latency", "Low latency mode",
            "Queues at most one frame. Reflex takes over when it is on, so this covers you when it is not.",
            Medium, nvidia::PRERENDER_LIMIT, 1),
        tweak("nv-vsync", "Force VSync off",
            "Keeps the driver from adding VSync on top of the game's setting.",
            Medium, nvidia::VSYNC, 0x0841_6747),
        Tweak {
            choices: on([(nvidia::SHADER_CACHE, 1), (nvidia::SHADER_CACHE_SIZE, u32::MAX)].map(|(id, v)| (Target::Nvidia { id }, Some(Val::Num(v)))).to_vec()),
            ..tweak("nv-cache", "Unlimited shader cache",
                "Keeps compiled shaders instead of deleting old ones, which cuts stutter.",
                Medium, 0, 0)
        },
        tweak("nv-limit", "No driver FPS limit",
            "Overrides a limit set for all games in the NVIDIA app, so Fortnite runs uncapped.",
            Medium, nvidia::FRAME_LIMIT, 0),
        Tweak {
            choices: on([nvidia::AMBIENT_OCCLUSION, nvidia::FXAA, nvidia::MFAA, nvidia::IMAGE_SCALING].map(|id| (Target::Nvidia { id }, Some(Val::Num(0)))).to_vec()),
            ..tweak("nv-effects", "No added driver effects",
                "Keeps the driver from adding ambient occlusion, FXAA, MFAA or image scaling on top of the game.",
                Low, 0, 0)
        },
        Tweak {
            choices: on([nvidia::WHISPER_MODE, nvidia::BATTERY_FPS].map(|id| (Target::Nvidia { id }, Some(Val::Num(0)))).to_vec()),
            ..tweak("nv-quiet", "Whisper Mode and Battery Boost off",
                "Both cap your FPS to keep a laptop quiet or save battery. They stay on for other games.",
                Medium, 0, 0)
        },
        tweak("nv-ansel", "Ansel photo mode off",
            "Stops the driver from loading its photo mode into the game.",
            Low, nvidia::ANSEL, 0),
        tweak("nv-texture", "High performance texture filtering",
            "Slightly simpler texture filtering for a small FPS gain.",
            Low, nvidia::TEXTURE_QUALITY, 0x14),
        Tweak {
            choices: on([nvidia::ANISO_SAMPLES, nvidia::ANISO_BILINEAR].map(|id| (Target::Nvidia { id }, Some(Val::Num(1)))).to_vec()),
            ..tweak("nv-aniso", "Texture sample optimization",
                "Takes fewer and simpler texture samples at steep angles.",
                Low, 0, 0)
        },
        tweak("nv-refresh", "Always use the highest refresh rate",
            "Stops Fortnite from starting at 60 Hz on a faster monitor.",
            Medium, nvidia::REFRESH_RATE, 1),
    ]
}

/// Everything a preset wants to change.
pub fn preset_changes(tweaks: &[Tweak], preset: Preset, fortnite_ready: bool) -> Vec<Change> {
    tweaks
        .iter()
        .filter(|t| fortnite_ready || t.group != Group::Fortnite)
        .filter_map(|t| t.choices.get(t.preset(preset)?))
        .flat_map(|c| c.changes.clone())
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::engine::{Env, apply, restore};
    use std::{collections::HashSet, fs, path::PathBuf};

    pub fn nvidia_pc() -> Hardware {
        let gpu = sys::Gpu { name: "NVIDIA GeForce GTX 1660 Ti".into(), vram_gb: 6.0, vendor: sys::NVIDIA, drives_monitor: true, ..Default::default() };
        Hardware {
            build: 26100,
            cpu: "AMD Ryzen 5 8500G".into(), ram_gb: 32, ram_free_gb: 20.0,
            sticks: vec![sys::Stick { rated: 5600, running: 5600 }; 2],
            gpus: vec![gpu], ..Default::default()
        }
    }

    /// A made-up config with the sections current Fortnite writes.
    pub const CURRENT_CONFIG: &str = "[/Script/FortniteGame.FortGameUserSettings]\r\nFullscreenMode=1\r\nLastConfirmedFullscreenMode=1\r\nPreferredFullscreenMode=1\r\nbMotionBlur=True\r\nbShowGrass=True\r\nbShowFPS=False\r\nLatencyTweak2=0\r\nbUseNanite=True\r\nbRayTracing=False\r\nbUseVSync=False\r\nbUseDynamicResolution=False\r\nResolutionSizeX=1920\r\nResolutionSizeY=1080\r\nFrameRateLimit=60.000000\r\nFortAntiAliasingMethod=TSRHigh\r\nDesiredGlobalIlluminationQuality=2\r\nDesiredReflectionQuality=2\r\nbEnableDLSSFrameGeneration=False\r\nbLatencyTweak1=False\r\nbIsEnergySavingEnabledIdle=True\r\nbIsEnergySavingEnabledFocusLoss=True\r\nbDisableMouseAcceleration=False\r\nFrontendFrameRateLimit=120\r\n\r\n[ScalabilityGroups]\r\nsg.ResolutionQuality=100\r\nsg.ViewDistanceQuality=3\r\nsg.AntiAliasingQuality=3\r\nsg.ShadowQuality=3\r\nsg.GlobalIlluminationQuality=2\r\nsg.ReflectionQuality=2\r\nsg.PostProcessQuality=3\r\nsg.TextureQuality=3\r\nsg.EffectsQuality=3\r\nsg.FoliageQuality=3\r\n\r\n[D3DRHIPreference]\r\nPreferredRHI=dx12\r\nPreferredFeatureLevel=sm6\r\n\r\n[PerformanceMode]\r\nMeshQuality=1\r\n\r\n[RayTracing]\r\nr.RayTracing.EnableInGame=False\r\n";

    fn sandbox(name: &str, config: &str) -> Env {
        let dir: PathBuf = std::env::temp_dir().join(format!("xenon-catalog-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = Env { ini: dir.join("GameUserSettings.ini"), data: dir.join("data") };
        fs::write(&env.ini, config).unwrap();
        env
    }

    #[test]
    fn wireless_options_are_found_by_label() {
        for text in ["3. Prefer 5GHz band", "Prefer 5 GHz", "3. prefer 5GHz Band"] {
            assert!(option_fits(text, "prefer 5ghz"), "{text}");
        }
        assert!(!option_fits("2. Prefer 2.4GHz band", "prefer 5ghz") && !option_fits("1. No Preference", "prefer 5ghz"));
    }

    /// Lists every setting this PC does not have, which is how a mistyped power setting shows up. Read only.
    #[test]
    #[ignore]
    fn real_missing_settings() {
        let (hw, env) = (Hardware::detect(), Env::system());
        let reader = Reader::new(&env);
        let kept: HashSet<_> = catalog(&hw, &reader).iter().flat_map(|t| t.targets().cloned().collect::<Vec<_>>()).map(|t| t.to_string()).collect();
        for t in windows(&hw).iter().chain(&nvidia_driver()).chain(&bloat::tweaks(&hw)).chain(&deep::tweaks(&hw)) {
            for target in t.targets().filter(|x| !kept.contains(&x.to_string())) {
                println!("missing {}: {target}", t.id);
                assert!(!matches!(target, Target::PowerSetting { .. }) || t.id == "d-hybrid", "{target}");
            }
        }
        let all = catalog(&hw, &reader);
        for group in Group::ALL {
            let ids: Vec<_> = all.iter().filter(|t| t.group == group).map(|t| t.id).collect();
            println!("{} {}: {}", group.name(), ids.len(), ids.join(" "));
        }
        println!("{} settings in use", kept.len());
    }

    #[test]
    fn catalog_is_consistent() {
        let env = sandbox("consistent", CURRENT_CONFIG);
        let all = catalog(&nvidia_pc(), &Reader::new(&env));
        let ids: HashSet<_> = all.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), all.len(), "duplicate id");
        for id in ["render-mode", "reflex", "lumen", "nanite", "meshes", "energy", "game-mouse", "lobby-limit"] {
            assert!(ids.contains(id), "{id} missing on a current config");
        }
        for t in &all {
            for preset in [t.max_fps, t.competitive].into_iter().flatten() {
                assert!(preset < t.choices.len(), "{} preset out of range", t.id);
            }
        }
        // Two tweaks writing one setting would fight over it.
        let mut seen: Vec<(&str, &Target)> = Vec::new();
        for t in &all {
            for target in t.targets() {
                assert!(!seen.iter().any(|(id, s)| *id != t.id && *s == target), "{target:?} used twice");
                seen.push((t.id, target));
            }
        }
        fs::remove_dir_all(env.ini.parent().unwrap()).unwrap();
    }

    #[test]
    fn windows_10_gets_no_windows_11_tweaks() {
        let env = Env::system();
        let ids = |build| catalog(&Hardware { build, ..nvidia_pc() }, &Reader::new(&env)).iter().map(|t| t.id).collect::<Vec<_>>();
        let (old, new) = (ids(19045), ids(22000));
        assert!(!old.iter().any(|id| WINDOWS_11.contains(id)));
        assert!(new.contains(&"auto-hdr") && old.contains(&"game-mode"));
    }

    #[test]
    fn presets_adapt_to_the_graphics_card() {
        let env = sandbox("adapt", CURRENT_CONFIG);
        let picks = |vram: f32| {
            let mut hw = nvidia_pc();
            hw.gpus[0].vram_gb = vram;
            let all = catalog(&hw, &Reader::new(&env));
            let get = |id: &str, p| { let t = all.iter().find(|t| t.id == id).unwrap(); t.choices[t.preset(p).unwrap()].label.clone() };
            (get("scale", Preset::MaxFps), get("textures", Preset::Competitive))
        };
        assert_eq!(picks(2.0), ("80%".into(), "Low".into()));
        assert_eq!(picks(8.0).1, "Medium");
        fs::remove_dir_all(env.ini.parent().unwrap()).unwrap();
    }

    #[test]
    fn presets_never_include_a_tweak_with_a_warning() {
        let env = sandbox("warnings", CURRENT_CONFIG);
        let all = catalog(&nvidia_pc(), &Reader::new(&env));
        assert!(all.iter().any(|t| t.id == "d-memory-integrity" && t.warning.is_some()));
        for t in all.iter().filter(|t| t.warning.is_some()) {
            assert!(!t.in_a_preset(), "{} is in a preset", t.id);
        }
        assert!(all.is_sorted_by_key(|t| t.group));
        for t in all.iter().filter(|t| t.group == Group::Deep) {
            assert_eq!((t.preset(Preset::MaxFps), t.preset(Preset::Competitive)), (None, None), "{}", t.id);
        }
        // Extreme takes everything from Network on that has no warning.
        assert!(all.iter().filter(|t| t.group >= Group::Network && t.warning.is_none()).all(|t| t.preset(Preset::Extreme) == Some(0)));
        // Security features stay on whatever the preset.
        for preset in [Preset::MaxFps, Preset::Competitive, Preset::Extreme] {
            let touched = format!("{:?}", preset_changes(&all, preset, true));
            for word in ["DeviceGuard", "Defender", "wuauserv", "SecurityHealth"] {
                assert!(!touched.contains(word), "{preset:?} touches {word}");
            }
        }
        fs::remove_dir_all(env.ini.parent().unwrap()).unwrap();
    }

    #[test]
    fn two_group_ryzen_keeps_what_it_needs() {
        let env = sandbox("x3d", CURRENT_CONFIG);
        let mut hw = nvidia_pc();
        let has = |hw: &Hardware| {
            let all = catalog(hw, &Reader::new(&env));
            let dvr = all.iter().flat_map(|t| t.targets()).any(|t| matches!(t, Target::Reg { name, .. } if name == "GameDVR_Enabled"));
            assert_eq!(all.iter().any(|t| t.id == "d-parking"), !has_two_core_groups(&hw.cpu));
            (all.iter().any(|t| t.id == "power"), dvr, all.iter().any(|t| t.id == "capture"))
        };
        assert_eq!(has(&hw), (true, true, true));
        hw.cpu = "AMD Ryzen 9 9950X3D 16-Core Processor".into();
        assert_eq!(has(&hw), (false, false, true));
        fs::remove_dir_all(env.ini.parent().unwrap()).unwrap();
    }

    /// Fortnite tweaks only: this runs on a sandboxed config, never on the real one.
    #[test]
    fn max_fps_preset_applies_and_restores() {
        let env = sandbox("preset", CURRENT_CONFIG);
        let mut all = catalog(&nvidia_pc(), &Reader::new(&env));
        all.retain(|t| t.group == Group::Fortnite);
        let done = apply(&env, preset_changes(&all, Preset::MaxFps, true)).unwrap();
        assert!(done.errors.is_empty(), "{:?}", done.errors);
        let reader = Reader::new(&env);
        for t in &all {
            assert!(t.max_fps.is_none() || t.active(&reader) == t.max_fps, "{} not active", t.id);
        }
        restore(&env, None).unwrap();
        assert_eq!(fs::read_to_string(&env.ini).unwrap(), CURRENT_CONFIG);
        fs::remove_dir_all(env.ini.parent().unwrap()).unwrap();
    }

    #[test]
    fn version_specific_keys_are_not_invented() {
        let env = sandbox("old", "[/Script/FortniteGame.FortGameUserSettings]\r\nbUseVSync=True\r\n");
        let all = catalog(&nvidia_pc(), &Reader::new(&env));
        assert!(!all.iter().any(|t| ["render-mode", "reflex", "lumen", "nanite", "meshes", "energy", "game-mouse", "lobby-limit"].contains(&t.id)));
        fs::remove_dir_all(env.ini.parent().unwrap()).unwrap();
    }
}
