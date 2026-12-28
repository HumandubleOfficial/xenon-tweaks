//! Registry, power plan and driver internals. All of it goes through the same backup as everything else.
use crate::{
    engine::{Change, Hive, Target, Val},
    sys::{self, Hardware},
    tweaks::{Group, Impact, Tweak, has_two_core_groups, network_card_values, on, reg},
};
use windows_registry::LOCAL_MACHINE;

const DISPLAY_CLASS: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
const PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
const USB: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
const DISK: &str = "0012ee47-9041-4b5d-9b77-535fba8b1442";
const PCI_EXPRESS: &str = "501a4d13-42af-4429-9fd1-a8218c268e20";

/// Interrupt settings of every graphics card whose driver declares MSI support.
fn gpu_interrupts() -> Vec<Change> {
    const PCI: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
    let mut out = Vec::new();
    let Ok(root) = LOCAL_MACHINE.open(PCI) else { return out };
    for device in root.keys().into_iter().flatten() {
        let Ok(device_key) = root.open(&device) else { continue };
        for instance in device_key.keys().into_iter().flatten() {
            let Ok(key) = device_key.open(&instance) else { continue };
            if !key.get_string("ClassGUID").is_ok_and(|c| c.eq_ignore_ascii_case(DISPLAY_CLASS)) {
                continue;
            }
            let base = r"Device Parameters\Interrupt Management";
            let msi = format!(r"{base}\MessageSignaledInterruptProperties");
            if key.open(&msi).and_then(|k| k.get_u32("MSISupported")).is_ok() {
                let path = format!(r"{PCI}\{device}\{instance}");
                out.push(reg(Hive::Machine, &format!(r"{path}\{msi}"), "MSISupported", Val::Num(1)));
                out.push(reg(Hive::Machine, &format!(r"{path}\{base}\Affinity Policy"), "DevicePriority", Val::Num(3)));
            }
        }
    }
    out
}

fn nvidia_clock_lock() -> Vec<Change> {
    let class = format!(r"SYSTEM\CurrentControlSet\Control\Class\{DISPLAY_CLASS}");
    let Ok(root) = LOCAL_MACHINE.open(&class) else { return Vec::new() };
    root.keys()
        .into_iter()
        .flatten()
        .filter(|id| root.open(id).and_then(|k| k.get_string("ProviderName")).is_ok_and(|p| p.eq_ignore_ascii_case("NVIDIA")))
        .map(|id| reg(Hive::Machine, &format!(r"{class}\{id}"), "DisableDynamicPstate", Val::Num(1)))
        .collect()
}

pub const TIMER_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
pub const TIMER_VALUE: &str = "GlobalTimerResolutionRequests";

/// The fast plan, even while another one is active, because presets switch to it.
pub fn plan() -> String {
    sys::power_plan().filter(|p| sys::is_fast_plan(p)).unwrap_or_else(sys::high_performance_plan)
}

/// Tags Fortnite's packets as urgent through Windows' own QoS policies.
fn packet_priority() -> Vec<Change> {
    const POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\QoS\XenonTweaks Fortnite";
    let mut out: Vec<Change> = [
        ("Version", "1.0"), ("Application Name", sys::FORTNITE_EXE), ("Protocol", "UDP"),
        ("Local Port", "*"), ("Local IP", "*"), ("Local IP Prefix Length", "*"),
        ("Remote Port", "*"), ("Remote IP", "*"), ("Remote IP Prefix Length", "*"),
        ("DSCP Value", "46"), ("Throttle Rate", "-1"),
    ]
    .into_iter()
    .map(|(name, value)| reg(Hive::Machine, POLICY, name, Val::Text(value.into())))
    .collect();
    // Without this, Windows only applies the tag on company networks.
    out.push(reg(Hive::Machine, r"SYSTEM\CurrentControlSet\Services\Tcpip\QoS", "Do not use NLA", Val::Text("1".into())));
    out
}

/// (sleep state changes, frame queue changes) for AMD cards.
fn amd_card() -> (Vec<Change>, Vec<Change>) {
    let class = format!(r"SYSTEM\CurrentControlSet\Control\Class\{DISPLAY_CLASS}");
    let (mut sleep, mut queue) = (Vec::new(), Vec::new());
    let Ok(root) = LOCAL_MACHINE.open(&class) else { return (sleep, queue) };
    for id in root.keys().into_iter().flatten() {
        let Ok(card) = root.open(&id) else { continue };
        if card.get_u32("EnableUlps").is_ok() {
            sleep.push(reg(Hive::Machine, &format!(r"{class}\{id}"), "EnableUlps", Val::Num(0)));
        }
        if card.open("UMD").is_ok() && card.get_string("ProviderName").is_ok_and(|p| p.contains("Advanced Micro Devices")) {
            // The text "1" as the driver stores it.
            queue.push(reg(Hive::Machine, &format!(r"{class}\{id}\UMD"), "FlipQueueSize", Val::Bytes(vec![0x31, 0x00])));
        }
    }
    (sleep, queue)
}

pub fn tweaks(hw: &Hardware) -> Vec<Tweak> {
    use Hive::*;
    use Impact::*;
    let plan = plan();
    let power = |group: &str, id: &str, value: u32| {
        (Target::PowerSetting { plan: plan.clone(), group: group.into(), id: id.into() }, Some(Val::Num(value)))
    };
    let tweak = |id, title, about, impact, restart, warning, changes| Tweak {
        id, group: Group::Deep, title, about, impact, restart, warning, choices: on(changes), max_fps: None, competitive: None,
    };
    let dword = |key: &str, name: &str, value: u32| reg(Machine, key, name, Val::Num(value));
    const MMCSS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
    const EDGE: &str = r"SOFTWARE\Policies\Microsoft\Edge";
    const CHROME: &str = r"SOFTWARE\Policies\Google\Chrome";
    const MANAGED: &str = "Your browsers will say they are managed by your organization until you undo this.";
    const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";

    let mut all = vec![
        tweak("d-boost", "Aggressive processor boost",
            "Hidden power plan values. The processor jumps to its top clock at once and never trades speed for energy.",
            Low, false, None, vec![
                power(PROCESSOR, "be337238-0d82-4146-a960-4f3749d470c7", 2),
                power(PROCESSOR, "36687f9e-e3a5-4dbf-b1dc-15eb381c6863", 0),
                power(PROCESSOR, "893dee8e-2bef-41e0-89c6-b55d0929964c", 100),
                // The same two for the second kind of core in mixed processors.
                power(PROCESSOR, "36687f9e-e3a5-4dbf-b1dc-15eb381c6864", 0),
                power(PROCESSOR, "893dee8e-2bef-41e0-89c6-b55d0929964d", 100),
            ]),
        tweak("d-limits", "Processor speed limits off",
            "Removes speed caps from the fast power plan and makes fans speed up before the processor slows down. Laptop makers and undervolting guides often set such caps.",
            Low, false, None, vec![
                power(PROCESSOR, "bc5038f7-23e0-4960-96da-33abaf5935ec", 100),
                power(PROCESSOR, "bc5038f7-23e0-4960-96da-33abaf5935ed", 100),
                power(PROCESSOR, "75b0ae3f-bce0-45a7-8c89-c9611c25e100", 0),
                power(PROCESSOR, "75b0ae3f-bce0-45a7-8c89-c9611c25e101", 0),
                power(PROCESSOR, "94d3a615-a899-4ac5-ae2b-e4d8f634367f", 1),
            ]),
        tweak("d-usb", "USB power saving off",
            "Stops Windows from putting USB ports to sleep, which can delay or drop mouse and keyboard input.",
            Low, false, None, vec![
                power(USB, "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", 0),
                power(USB, "d4e98f31-5ffe-4ce1-be31-1b38b384c009", 0),
            ]),
        tweak("d-drive", "Drive power saving off",
            "Keeps SSDs and hard drives awake, so loading new parts of the map does not wait for one to wake up.",
            Low, false, None, vec![
                power(DISK, "6738e2c4-e8a5-4a42-b16a-e040e769756e", 0),
                // The longest idle time Windows accepts, in milliseconds.
                power(DISK, "d639518a-e56d-4345-8af2-b9f32fb26109", 60_000),
                power(DISK, "d3d55efd-c1ff-424e-9dc3-441be7833010", 60_000),
            ]),
        tweak("d-qos", "Priority tag for Fortnite packets",
            "Marks game traffic as urgent. Helps on Wi-Fi and with routers that honour the tag, and does nothing elsewhere.",
            Unproven, true, None, packet_priority()),
        tweak("d-widgets", "Widgets off",
            "Stops the news and weather panel and the browser it runs in the background.",
            Low, true, None, vec![dword(r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0)]),
        tweak("d-recall", "Recall snapshots off",
            "Keeps Copilot+ PCs from saving and analysing pictures of the screen.",
            Low, true, None, vec![dword(r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1)]),
        tweak("d-pcie", "PCI Express power saving off",
            "Keeps the link to the graphics card and SSD at full speed.",
            Low, false, None, vec![power(PCI_EXPRESS, "ee12f906-d277-404b-b6da-e5fa1a576df5", 0)]),
        tweak("d-gpu-irq", "GPU message interrupts, high priority",
            "The graphics card signals the processor directly and is served first. Most modern drivers already use message interrupts.",
            Unproven, true, None, gpu_interrupts()),
        tweak("d-mmcss", "Multimedia scheduler set for games",
            "Reserves 10% of processor time for background work instead of 20%, and puts the Games task in the High category. 10 is the lowest value Windows accepts.",
            Unproven, true, None, vec![
                dword(MMCSS, "SystemResponsiveness", 10),
                // Microsoft documents GPU Priority and SFIO Priority as unused, and Priority as ignored for High.
                reg(Machine, GAMES, "Scheduling Category", Val::Text("High".into())),
            ]),
        tweak("d-net-throttle", "Network throttling off",
            "Removes the packet limit Windows applies while audio or video plays.",
            Unproven, true, None, vec![dword(MMCSS, "NetworkThrottlingIndex", u32::MAX)]),
        tweak("d-quantum", "Short time slices, foreground first",
            "Spells out the Windows default. Useful when another tweaker changed it, otherwise you will not notice it.",
            Unproven, false, None, vec![dword(r"SYSTEM\CurrentControlSet\Control\PriorityControl", "Win32PrioritySeparation", 0x26)]),
        tweak("d-fth", "Fault tolerant heap off",
            "After crashes, Windows quietly runs a game with slower memory handling. This stops that.",
            Low, true, None, vec![dword(r"SOFTWARE\Microsoft\FTH", "Enabled", 0)]),
        tweak("d-telemetry", "Telemetry service off",
            "Stops the service that collects and uploads Windows usage data.",
            Low, true, None, vec![
                dword(&format!(r"{SERVICES}\DiagTrack"), "Start", 4),
                dword(&format!(r"{SERVICES}\dmwappushservice"), "Start", 4),
                dword(&format!(r"{SERVICES}\NvTelemetryContainer"), "Start", 4),
            ]),
        tweak("d-last-access", "File access stamps off",
            "Windows stops writing a timestamp each time a file is read.",
            Unproven, true, None, vec![dword(r"SYSTEM\CurrentControlSet\Control\FileSystem", "NtfsDisableLastAccessUpdate", 0x8000_0001)]),
        tweak("d-short-names", "Old short file names off",
            "Windows stops storing a second, DOS-style name such as PROGRA~1 for each new file. Only very old installers need them.",
            Unproven, true, None, vec![dword(r"SYSTEM\CurrentControlSet\Control\FileSystem", "NtfsDisable8dot3NameCreation", 1)]),
        tweak("d-mouse-rate", "Fewer mouse updates for background apps",
            "Apps behind your game hear about mouse movement 50 times a second instead of 125. Your game keeps every update. Helps with 1000 Hz mice and faster.",
            Unproven, true, None, vec![reg(User, r"Control Panel\Mouse", "RawMouseThrottleDuration", Val::Num(20))]),
        tweak("d-browsers", "Browsers really close",
            "Edge, Chrome and Firefox stop running in the background after you close them. Firefox then updates only while it is open.",
            Low, false, Some(MANAGED), vec![
                dword(EDGE, "BackgroundModeEnabled", 0),
                dword(EDGE, "StartupBoostEnabled", 0),
                dword(CHROME, "BackgroundModeEnabled", 0),
                dword(r"SOFTWARE\Policies\Mozilla\Firefox", "BackgroundAppUpdate", 0),
                dword(r"SOFTWARE\Policies\Mozilla\Firefox", "DisableDefaultBrowserAgent", 1),
            ]),
        tweak("d-browser-tabs", "Browser tabs sleep sooner",
            "Edge pauses tabs you have not looked at for 5 minutes, and Chrome removes them from memory. They reload when you return.",
            Low, false, Some(MANAGED), vec![
                dword(EDGE, "SleepingTabsEnabled", 1),
                dword(EDGE, "SleepingTabsTimeout", 300),
                dword(CHROME, "HighEfficiencyModeEnabled", 1),
                dword(CHROME, "MemorySaverModeSavings", 2),
            ]),
        tweak("d-browser-extras", "Browser AI and extras off",
            "Edge and Chrome no longer download an AI model of several gigabytes. Edge also drops its sidebar, shopping helper, offers and preloaded new tab page.",
            Low, false, Some(MANAGED), vec![
                dword(EDGE, "GenAILocalFoundationalModelSettings", 1),
                dword(CHROME, "GenAILocalFoundationalModelSettings", 1),
                dword(EDGE, "HubsSidebarEnabled", 0),
                dword(EDGE, "EdgeShoppingAssistantEnabled", 0),
                dword(EDGE, "SpotlightExperiencesAndRecommendationsEnabled", 0),
                dword(EDGE, "NewTabPagePrerenderEnabled", 0),
            ]),
        tweak("d-fse", "Fullscreen optimizations off for all games",
            "Forces the old exclusive fullscreen path everywhere.",
            Unproven, false, Some("Can help or hurt. Benchmark both ways."), [
                ("GameDVR_FSEBehaviorMode", 2), ("GameDVR_HonorUserFSEBehaviorMode", 1), ("GameDVR_DXGIHonorFSEWindowsCompatible", 1),
            ].map(|(name, value)| reg(User, r"System\GameConfigStore", name, Val::Num(value))).to_vec()),
        tweak("d-timer", "0.5 ms system timer",
            "Windows wakes programs with finer timing while Fortnite runs. Guides disagree on whether it helps.",
            Unproven, true, Some("Uses more power, and only works while Xenon Tweaks stays open."),
            vec![dword(TIMER_KEY, TIMER_VALUE, 1)]),
        tweak("d-idle", "Processor idle states off",
            "Cores never sleep, so they react without a wake-up delay.",
            Unproven, false, Some("The processor runs hot all the time and can lose boost clock. Only for desktops with strong cooling."),
            vec![power(PROCESSOR, "5d76a2ca-e8c0-402f-a133-2158492d58ad", 1)]),
        tweak("d-mpo", "Multiplane overlay off",
            "Changes how Windows combines windows on screen. Fixes flicker and stutter on some PCs.",
            Unproven, true, Some("Can add delay in windowed games. Use it only if you see flicker or stutter."),
            vec![dword(r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode", 5)]),
        tweak("d-sysmain", "App preloading off",
            "Stops the SysMain service from filling memory with apps you might open.",
            Unproven, true, Some("Apps and games can load slower, most of all from a hard drive."),
            vec![dword(&format!(r"{SERVICES}\SysMain"), "Start", 4)]),
        tweak("d-search", "Search indexing off",
            "Stops background file indexing.",
            Low, true, Some("Searching in the Start menu and File Explorer gets slower."),
            vec![dword(&format!(r"{SERVICES}\WSearch"), "Start", 4)]),
        tweak("d-memory-integrity", "Memory Integrity off",
            "Removes a virtualization layer. Published tests range from under 1% to about 10% FPS, depending on the processor.",
            Medium, true, Some("This turns off a Windows protection that stops malicious drivers from taking over your PC. Leave it on if you install mods, cheats or unknown software, or if a tournament requires it."),
            vec![dword(r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity", "Enabled", 0)]),
    ];
    // Newer Windows versions run a driver that refuses changes to this setting, even from admins.
    // Removing the Widgets app on the Debloat page does the same there.
    if LOCAL_MACHINE.open(format!(r"{SERVICES}\UCPD")).and_then(|k| k.get_u32("Start")).is_ok_and(|start| start < 4) {
        all.retain(|t| t.id != "d-widgets");
    }
    if !has_two_core_groups(&hw.cpu) {
        all.insert(0, tweak("d-parking", "Core parking off",
            "Hidden power plan value. Keeps every core ready instead of shutting some down between bursts.",
            Low, false, None, vec![
                power(PROCESSOR, "0cc5b647-c1df-4637-891a-dec35c318583", 100),
                power(PROCESSOR, "0cc5b647-c1df-4637-891a-dec35c318584", 100),
            ]));
    }
    if hw.hybrid {
        all.push(tweak("d-hybrid", "Prefer performance cores",
            "Hidden power plan values that steer work to the fast cores. Windows usually gets this right by itself.",
            Unproven, false, None, vec![
                power(PROCESSOR, "93b8b6dc-0698-4d1c-9ee4-0644e900c85d", 2),
                power(PROCESSOR, "bae08b81-2d5e-4688-ad6a-13243356654b", 2),
            ]));
    }
    let (sleep, queue) = amd_card();
    all.push(tweak("d-amd-sleep", "AMD deep sleep off",
        "Keeps a second AMD card from powering down between frames.",
        Unproven, true, None, sleep));
    all.push(tweak("d-amd-queue", "AMD short frame queue",
        "Asks the AMD driver to prepare one frame ahead.",
        Unproven, true, Some("An undocumented driver value. Undo it if FPS drops."), queue));
    if hw.ram_gb >= 16 {
        all.push(tweak("d-paging", "Keep Windows core in memory",
            "Never moves drivers and kernel code to disk.",
            Unproven, true, None, vec![dword(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management", "DisablePagingExecutive", 1)]));
    }
    all.push(tweak("d-net-irq", "Network card batching off",
        "The wired network card reports each packet at once and ignores pause requests from the router.",
        Low, true, Some("Costs processor time. Skip it when your processor is the bottleneck."),
        network_card_values(&["*InterruptModeration", "*FlowControl"])));
    if hw.has_nvidia() {
        all.push(tweak("d-pstate", "Lock NVIDIA card at full clocks",
            "An undocumented driver value that stops the card from changing power states.",
            Unproven, true, Some("The card stays at full clocks on the desktop too. Expect more heat, noise and power use."), nvidia_clock_lock()));
    }
    if let Some(exe) = sys::fortnite_exe() {
        all.push(tweak("d-fso", "Fullscreen optimizations off for Fortnite",
            "Forces the old exclusive fullscreen path.",
            Unproven, false, Some("Can help or hurt. Benchmark both ways."),
            vec![reg(User, r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers", &exe.to_string_lossy(),
                Val::Text("~ DISABLEDXMAXIMIZEDWINDOWEDMODE".into()))]));
    }
    all
}
