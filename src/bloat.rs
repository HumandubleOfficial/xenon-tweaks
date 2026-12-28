//! Fewer processes, less memory at startup, and less background traffic for the whole PC.
use crate::{
    edge,
    engine::{Change, Hive, Target, Val},
    sys::Hardware,
    tweaks::{Group, Impact, Tweak, WIRED, network_cards, on, reg, wireless_options},
};
use windows::{
    Management::Deployment::PackageManager,
    core::{HSTRING, Result},
};

fn dword(key: &str, name: &str, value: u32) -> Change {
    reg(Hive::Machine, key, name, Val::Num(value))
}

fn user(key: &str, name: &str, value: u32) -> Change {
    reg(Hive::User, key, name, Val::Num(value))
}

fn services(names: &[&str]) -> Vec<Change> {
    const DISABLED: u32 = 4;
    names.iter().map(|n| dword(&format!(r"SYSTEM\CurrentControlSet\Services\{n}"), "Start", DISABLED)).collect()
}

fn tasks(names: &[&str]) -> Vec<Change> {
    names.iter().map(|n| (Target::Task { path: format!(r"\Microsoft\Windows\{n}") }, Some(Val::Num(0)))).collect()
}

pub fn tweaks(hw: &Hardware) -> Vec<Tweak> {
    use Impact::*;
    let make = |group, id, title, about, impact, restart, warning, changes| Tweak {
        id, group, title, about, impact, restart, warning, choices: on(changes), max_fps: None, competitive: None,
    };
    let strip = |id, title, about, impact, restart, changes| make(Group::Debloat, id, title, about, impact, restart, None, changes);
    let warned = |id, title, about, warning, changes| make(Group::Debloat, id, title, about, Low, true, Some(warning), changes);
    let net = |id, title, about, impact, restart, changes| make(Group::Network, id, title, about, impact, restart, None, changes);
    const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
    const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    const POLICIES: &str = r"SOFTWARE\Policies\Microsoft\Windows";

    let mut suggestions: Vec<Change> = [
        "OemPreInstalledAppsEnabled", "PreInstalledAppsEnabled", "SilentInstalledAppsEnabled", "SoftLandingEnabled",
        "SystemPaneSuggestionsEnabled", "RotatingLockScreenOverlayEnabled", "SubscribedContent-310093Enabled",
        "SubscribedContent-338388Enabled", "SubscribedContent-338389Enabled", "SubscribedContent-338393Enabled",
        "SubscribedContent-353694Enabled", "SubscribedContent-353696Enabled",
    ].map(|name| user(CONTENT, name, 0)).to_vec();
    suggestions.extend([
        user(EXPLORER, "Start_IrisRecommendations", 0),
        user(EXPLORER, "ShowSyncProviderNotifications", 0),
        user(r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
        dword(&format!(r"{POLICIES}\CloudContent"), "DisableWindowsConsumerFeatures", 1),
    ]);
    let mut errors = services(&["WerSvc"]);
    errors.push(dword(r"SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", 1));
    errors.extend(tasks(&[r"Windows Error Reporting\QueueReporting"]));

    let mut all = vec![
        strip("b-svchost", "Group Windows services together",
            "Windows gives most services a process of their own on PCs with over 3.5 GB of memory. Grouping them removes dozens of processes. If one service crashes, its group restarts with it.",
            High, true, vec![dword(r"SYSTEM\CurrentControlSet\Control", "SvcHostSplitThresholdInKB", (hw.ram_gb as u32 + 1).saturating_mul(1 << 20))]),
        strip("b-tasks", "Usage tracking tasks off",
            "Stops scheduled jobs that scan your apps and send usage data. The compatibility scan alone can load a core for minutes.",
            Medium, false, tasks(&[
                r"Application Experience\Microsoft Compatibility Appraiser", r"Application Experience\Microsoft Compatibility Appraiser Exp",
                r"Application Experience\ProgramDataUpdater", r"Application Experience\MareBackup", r"Application Experience\PcaPatchDbTask",
                r"Application Experience\StartupAppTask", r"Autochk\Proxy", r"Customer Experience Improvement Program\Consolidator",
                r"Customer Experience Improvement Program\UsbCeip", r"DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector",
                r"Feedback\Siuf\DmClient", r"Feedback\Siuf\DmClientOnScenarioDownload", r"Flighting\FeatureConfig\UsageDataFlushing",
                r"Flighting\FeatureConfig\UsageDataReceiver", r"Flighting\FeatureConfig\UsageDataReporting",
                r"Flighting\FeatureConfig\GovernedFeatureUsageProcessing", r"Maps\MapsToastTask", r"Maps\MapsUpdateTask",
                r"Power Efficiency Diagnostics\AnalyzeSystem", r"Device Information\Device", r"Device Information\Device User",
                r"Sustainability\SustainabilityTelemetry", r"DiskFootprint\Diagnostics", r"PerformanceTrace\ShowFeedbackToast",
            ])),
        strip("b-inventory", "App inventory services off",
            "Three always-running services that catalogue your apps and check old programs for compatibility.",
            Low, true, {
                let mut c = services(&["InventorySvc", "PcaSvc", "whesvc"]);
                c.push(dword(&format!(r"{POLICIES}\AppCompat"), "DisableInventory", 1));
                c.push(dword(&format!(r"{POLICIES}\AppCompat"), "AITEnable", 0));
                c
            }),
        strip("b-unused", "Rarely used services off",
            "Store demo, offline maps, fax, phone calls, wallet, card payments, text message routing, media sharing and file link tracking.",
            Low, true, services(&["RetailDemo", "MapsBroker", "Fax", "PhoneSvc", "WalletService", "SEMgrSvc", "SmsRouter", "WMPNetworkSvc", "TrkWks"])),
        strip("b-remote", "Remote control services off",
            "Closes Remote Registry, Windows Remote Management and Remote Assistance. Remote Desktop keeps working.",
            Unproven, true, {
                let mut c = services(&["RemoteRegistry", "RemoteAccess", "WinRM"]);
                c.push(dword(r"SYSTEM\CurrentControlSet\Control\Remote Assistance", "fAllowToGetHelp", 0));
                c
            }),
        strip("b-errors", "Error reports off",
            "Crashed programs close at once instead of building a report to send to Microsoft.",
            Low, false, errors),
        strip("b-suggestions", "Ads and suggested apps off",
            "Windows stops installing suggested apps by itself and showing tips, offers and setup reminders.",
            Low, false, {
                let mut c = suggestions;
                c.push(dword(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", "AllowOnlineTips", 0));
                c
            }),
        strip("b-tracking", "Activity tracking off",
            "No advertising ID, app launch history, activity feed or feedback requests. Diagnostic data drops to the required minimum.",
            Low, false, vec![
                user(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0),
                user(r"Software\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0),
                user(EXPLORER, "Start_TrackProgs", 0),
                dword(&format!(r"{POLICIES}\System"), "EnableActivityFeed", 0),
                dword(&format!(r"{POLICIES}\System"), "PublishUserActivities", 0),
                dword(&format!(r"{POLICIES}\System"), "UploadUserActivities", 0),
                dword(&format!(r"{POLICIES}\DataCollection"), "AllowTelemetry", 1),
                dword(&format!(r"{POLICIES}\DataCollection"), "DoNotShowFeedbackNotifications", 1),
                dword(&format!(r"{POLICIES}\DataCollection"), "LimitDiagnosticLogCollection", 1),
                dword(&format!(r"{POLICIES}\DataCollection"), "LimitDumpCollection", 1),
            ]),
        strip("b-search", "Web results in Start off",
            "Searches in Start stay on your PC, so results appear faster and nothing goes to Bing.",
            Low, true, vec![
                user(r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
                user(r"Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0),
                user(r"Software\Microsoft\Windows\CurrentVersion\SearchSettings", "IsDynamicSearchBoxEnabled", 0),
            ]),
        strip("b-ai", "Windows AI features off",
            "Turns off Copilot, Click to Do, the AI agent in Settings, the AI tools in Paint and Notepad, and the service that hosts them.",
            Low, true, {
                const PAINT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint";
                let mut c = services(&["WSAIFabricSvc"]);
                c.extend([
                    user(r"Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1),
                    dword(&format!(r"{POLICIES}\WindowsAI"), "DisableClickToDo", 1),
                    dword(&format!(r"{POLICIES}\WindowsAI"), "DisableSettingsAgent", 1),
                    dword(PAINT, "DisableCocreator", 1),
                    dword(PAINT, "DisableGenerativeFill", 1),
                    dword(PAINT, "DisableImageCreator", 1),
                    dword(r"SOFTWARE\Policies\WindowsNotepad", "DisableAIFeatures", 1),
                ]);
                c
            }),
        strip("b-typing", "Typing and contact history off",
            "Windows stops learning from what you type and write, and stops sending samples of it.",
            Low, false, vec![
                user(r"Software\Microsoft\Input\TIPC", "Enabled", 0),
                user(r"Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1),
                user(r"Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1),
                user(r"Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0),
            ]),
        strip("b-explorer", "File Explorer preloading off",
            "Newer Windows versions keep a hidden File Explorer in memory from the start. The first window opens slightly slower without it.",
            Low, true, vec![user(EXPLORER, "ShouldPrelaunchFileExplorer", 0)]),
        strip("b-folders", "Folders open without scanning",
            "File Explorer stops checking whether a folder holds music, photos or videos. Large folders open faster.",
            Low, true, vec![reg(Hive::User, r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\Bags\AllFolders\Shell",
                "FolderType", Val::Text("NotSpecified".into()))]),
        strip("b-companions", "No apps from new devices",
            "Plugging in a mouse or headset no longer makes Windows install its maker's app. Drivers still install, and you can add such apps yourself.",
            Low, false, vec![
                dword(&format!(r"{POLICIES}\Device Metadata"), "PreventDeviceMetadataFromNetwork", 1),
                dword(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Device Installer", "DisableCoInstallers", 1),
            ]),
        strip("b-menus", "Instant menus and windows",
            "Menus open without a delay, and windows and the taskbar skip their animations.",
            Low, true, vec![
                reg(Hive::User, r"Control Panel\Desktop", "MenuShowDelay", Val::Text("0".into())),
                reg(Hive::User, r"Control Panel\Desktop\WindowMetrics", "MinAnimate", Val::Text("0".into())),
                user(EXPLORER, "TaskbarAnimations", 0),
            ]),
        strip("b-reopen", "Apps stay closed after a restart",
            "Windows no longer reopens your last apps when you sign in, or signs you in by itself after an update to load them early.",
            Medium, true, vec![
                user(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "RestartApps", 0),
                dword(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "DisableAutomaticRestartSignOn", 1),
            ]),
        strip("b-lock-screen", "No lock screen picture",
            "You go straight to the PIN or password box. The app that shows the picture held 55 MB on the PC this was measured on.",
            Low, true, vec![dword(&format!(r"{POLICIES}\Personalization"), "NoLockScreen", 1)]),
        strip("b-voice", "Voice activation off",
            "Apps stop listening for wake words in the background. Voice chat and push to talk are not affected.",
            Low, false, vec![
                dword(&format!(r"{POLICIES}\AppPrivacy"), "LetAppsActivateWithVoice", 2),
                dword(&format!(r"{POLICIES}\AppPrivacy"), "LetAppsActivateWithVoiceAboveLock", 2),
            ]),
        strip("b-resume", "Resume from phone off",
            "Windows stops offering to continue on this PC what you had open on your phone. It keeps a helper running for that from the start.",
            Unproven, true, vec![
                user(r"Software\Microsoft\Windows\CurrentVersion\CrossDeviceResume\Configuration", "IsResumeAllowed", 0),
                user(r"Software\Microsoft\Windows\CurrentVersion\CrossDeviceResume\Configuration", "IsOneDriveResumeAllowed", 0),
            ]),
        strip("b-start-delay", "No wait before startup apps",
            "Windows holds startup apps back after you sign in. This lets them load at once, so the PC settles sooner.",
            Low, true, vec![user(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize", "StartupDelayInMSec", 0)]),
        strip("b-fresh-boot", "Clean start on every boot",
            "Shutting down really ends Windows instead of saving part of it to disk. Clears leaks and driver faults, and boot takes a few seconds longer.",
            Unproven, false, vec![dword(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 0)]),
        // Only the pace of scheduled scans changes. Presets still leave everything about Windows Security alone.
        warned("b-scans", "Gentler virus scans",
            "Scheduled Windows Security scans run at low priority and use about 20% of the processor instead of 50%.",
            "Protection stays on, but a scheduled scan takes longer to finish.",
            vec![
                dword(r"SOFTWARE\Policies\Microsoft\Windows Defender\Scan", "LowCpuPriority", 1),
                dword(r"SOFTWARE\Policies\Microsoft\Windows Defender\Scan", "AvgCPULoadFactor", 20),
            ]),
        warned("b-recent", "Recent files list off",
            "File Explorer opens without collecting recent files, frequent folders and suggestions from OneDrive first.",
            "File Explorer's start page no longer shows your recent files.",
            ["ShowRecent", "ShowFrequent", "ShowCloudFilesInQuickAccess"]
                .map(|name| user(r"Software\Microsoft\Windows\CurrentVersion\Explorer", name, 0)).to_vec()),
        warned("b-diagnostics", "Troubleshooting services off",
            "Stops the services behind Windows' built-in troubleshooters.",
            "Windows can no longer find and repair problems such as a broken network connection by itself.",
            services(&["DPS", "WdiServiceHost", "WdiSystemHost"])),
        warned("b-xbox", "Xbox services off",
            "Stops Xbox sign-in, cloud saves and networking. Controllers keep working.",
            "Game Pass and any game that signs in to Xbox, such as Minecraft or Forza, will stop working.",
            services(&["XblAuthManager", "XblGameSave", "XboxNetApiSvc"])),
        warned("b-printing", "Printing off",
            "Stops the print service.",
            "You cannot print, not even to PDF, until you undo this.",
            services(&["Spooler"])),
        warned("b-bluetooth", "Bluetooth off",
            "Stops three Bluetooth services.",
            "Bluetooth headsets, controllers, mice and keyboards stop working until you undo this.",
            services(&["bthserv", "BTAGService", "BthAvctpSvc"])),
        warned("b-firmware", "Motherboard app installer off",
            "Stops programs that the motherboard's firmware puts into Windows at every start, such as Armoury Crate.",
            "Anti-theft software in some laptops is installed the same way and will stop working.",
            vec![dword(r"SYSTEM\CurrentControlSet\Control\Session Manager", "DisableWpbtExecution", 1)]),
        warned("b-cross-device", "Phone and nearby device links off",
            "Stops Windows from staying in touch with your phone and other PCs.",
            "Phone Link, Nearby sharing and continuing work on another device stop working until you undo this.",
            vec![dword(&format!(r"{POLICIES}\System"), "EnableCdp", 0)]),
        warned("b-sharing", "File sharing off",
            "Stops the service that lets other PCs open your shared folders.",
            "Other PCs can no longer reach your shared folders and printers. You can still open theirs.",
            services(&["LanmanServer"])),
        warned("b-vpn", "Built-in VPN services off",
            "Stops two services that Windows runs in case you connect to a VPN.",
            "VPN connections set up in Windows stop working, and some VPN apps need these services too.",
            services(&["RasMan", "SstpSvc"])),
        warned("n-location", "Location off",
            "Windows finds your location by scanning for Wi-Fi networks, and each scan can cause a short ping spike on Wi-Fi.",
            "Maps, weather, Find my device and the automatic time zone no longer know where you are.",
            vec![dword(&format!(r"{POLICIES}\LocationAndSensors"), "DisableLocation", 1)]),
        warned("b-maintenance", "Automatic maintenance off",
            "Windows stops running its cleanup and disk optimization while the PC is idle.",
            "Drives are no longer optimized on schedule. Run Optimize Drives yourself once a month.",
            vec![dword(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance", "MaintenanceDisabled", 1)]),
        net("n-updates", "Cap update downloads at 10%",
            "Windows and Store updates may use at most a tenth of your connection. A full line is the most common cause of lag and lost packets at home.",
            High, false, vec![
                dword(&format!(r"{POLICIES}\DeliveryOptimization"), "DOPercentageMaxBackgroundBandwidth", 10),
                dword(&format!(r"{POLICIES}\DeliveryOptimization"), "DOPercentageMaxForegroundBandwidth", 10),
            ]),
        net("n-buffers", "Largest network receive buffer",
            "Gives the wired network card more room, so a burst of traffic is dropped less often.",
            Medium, true, receive_buffers()),
        net("n-5ghz", "Prefer 5 GHz Wi-Fi",
            "Your wireless card picks 5 GHz when your router offers it. The 2.4 GHz band is shared with neighbours and Bluetooth, which causes lost packets.",
            Medium, true, wireless_options(&[("PreferredBand", "prefer 5ghz"), ("RoamingPreferredBandType", "prefer 5ghz")])),
        net("n-wifi-awake", "Wi-Fi card stays awake",
            "Turns off the wireless card's own power saving, on top of the setting in the Windows power plan.",
            Low, true, wireless_options(&[
                ("LowPowerEnable", "disabled"), ("uAPSDSupport", "disabled"), ("*PacketCoalescing", "disabled"), ("MIMOPowerSaveMode", "no smps"),
            ])),
        net("n-broadcasts", "Local name broadcasts off",
            "Your PC stops asking every device on the network for names it cannot find. Less chatter, and safer on shared networks.",
            Low, true, vec![dword(r"SOFTWARE\Policies\Microsoft\Windows NT\DNSClient", "EnableMulticast", 0)]),
        net("n-usage-meter", "Data usage meter off",
            "Removes a driver that inspects every packet to count traffic per app. Data usage in Settings stops counting.",
            Unproven, true, services(&["Ndu", "DusmSvc"])),
    ];
    all.push(Tweak {
        group: Group::Network,
        ..warned("n-discovery", "Device discovery off",
            "Stops your PC from searching the network for TVs, printers and other PCs.",
            "Casting to a TV and finding other PCs stop working. Games can no longer open router ports by themselves.",
            services(&["SSDPSRV", "upnphost", "FDResPub", "fdPHost", "lltdsvc"]))
    });
    all.push(Tweak {
        group: Group::Network,
        ..warned("n-roaming", "Stay on one access point",
            "The wireless card stops looking around for a better access point, which can cause ping spikes.",
            "Only for a PC that stays in one place. A laptop you carry around will hold on to a weak signal.",
            wireless_options(&[("RoamAggressiveness", "lowest"), ("RoamingAggressiveness", "lowest"), ("RoamIndicateTh", "lowest")]))
    });
    all
}

/// The largest receive buffer each wired card's driver allows.
fn receive_buffers() -> Vec<Change> {
    const NAME: &str = "*ReceiveBuffers";
    network_cards(WIRED)
        .into_iter()
        .filter_map(|(path, card)| {
            card.get_string(NAME).ok()?;
            let max = card.open(format!(r"Ndi\Params\{NAME}")).and_then(|k| k.get_string("max")).ok()?;
            max.parse::<u32>().ok()?;
            Some(reg(Hive::Machine, &path, NAME, Val::Text(max)))
        })
        .collect()
}

/// A Store app that Windows or the PC maker put here.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub package: String,
    pub label: &'static str,
    pub about: &'static str,
    /// Plenty of people use it, so it is not picked by default.
    pub popular: bool,
    /// Windows shows no working uninstall button for it.
    pub locked: bool,
}

/// Not a Store app, so it has a name of its own here.
pub const EDGE: &str = "Microsoft Edge";
pub const GAME_BAR: &str = "Microsoft.XboxGamingOverlay";

/// Parts of Windows itself, the Store and Windows Security are left out on purpose: removing those breaks sign-in, Start or updates.
const LOCKED: &[&str] = &[EDGE, GAME_BAR, "Microsoft.XboxSpeechToTextOverlay", "MicrosoftWindows.CrossDevice", "Microsoft.StartExperiencesApp"];

/// Package name prefix, label, what it is, popular. Nothing outside this list can be removed.
const REMOVABLE: &[(&str, &str, &str, bool)] = &[
    ("Microsoft.BingSearch", "Bing web search", "Adds web results to Start", false),
    ("Microsoft.BingNews", "News", "Microsoft news feed", false),
    ("Microsoft.BingWeather", "Weather", "Microsoft weather app", false),
    ("Microsoft.Copilot", "Copilot", "Microsoft AI assistant", false),
    ("Microsoft.MicrosoftOfficeHub", "Microsoft 365 Copilot", "Start page for Office", false),
    ("Microsoft.GetHelp", "Get Help", "Microsoft support app", false),
    ("Microsoft.Getstarted", "Tips", "Windows tips", false),
    ("Microsoft.WindowsFeedbackHub", "Feedback Hub", "Sends feedback to Microsoft", false),
    ("Microsoft.Windows.DevHome", "Dev Home", "Discontinued developer dashboard", false),
    ("Microsoft.StartExperiencesApp", "Start Experiences", "News feed behind Widgets", false),
    ("Microsoft.WidgetsPlatformRuntime", "Widgets runtime", "Runs the Widgets panel", false),
    ("MicrosoftWindows.Client.WebExperience", "Widgets", "News and weather panel", false),
    ("Microsoft.549981C3F5F10", "Cortana", "Discontinued assistant", false),
    ("Microsoft.WindowsMaps", "Maps", "Discontinued maps app", false),
    ("Microsoft.People", "People", "Discontinued contacts app", false),
    ("Microsoft.MixedReality.Portal", "Mixed Reality Portal", "Discontinued VR app", false),
    ("Microsoft.SkypeApp", "Skype", "Discontinued chat app", false),
    ("Microsoft.PowerAutomateDesktop", "Power Automate", "Office automation", false),
    ("Microsoft.MicrosoftSolitaireCollection", "Solitaire", "Card games with ads", false),
    ("king.com.", "King games", "Preinstalled Candy Crush games", false),
    ("Microsoft.YourPhone", "Phone Link", "Shows your phone on the PC", true),
    ("MicrosoftWindows.CrossDevice", "Cross Device", "Shares files and calls with your phone", true),
    ("MSTeams", "Teams", "Chat and meetings", true),
    ("MicrosoftTeams", "Teams (personal)", "Chat and meetings", true),
    ("Microsoft.OutlookForWindows", "Outlook", "Mail and calendar", true),
    ("microsoft.windowscommunicationsapps", "Mail and Calendar", "Older mail app", true),
    ("Microsoft.Todos", "To Do", "Task lists", true),
    ("Clipchamp.Clipchamp", "Clipchamp", "Video editor", true),
    ("Microsoft.ZuneMusic", "Media Player", "Plays music and video", true),
    ("Microsoft.ZuneVideo", "Films & TV", "Plays video", true),
    ("MicrosoftCorporationII.QuickAssist", "Quick Assist", "Remote help", true),
    ("MicrosoftCorporationII.MicrosoftFamily", "Family", "Parental controls", true),
    (GAME_BAR, "Xbox Game Bar", "The Win+G overlay. Recording and widgets go with it", true),
    ("Microsoft.XboxSpeechToTextOverlay", "Xbox speech overlay", "Reads game chat aloud and writes it down", true),
    ("Disney.", "Disney+", "Video streaming", true),
    ("AmazonVideo.", "Prime Video", "Video streaming", true),
    ("BytedancePte.", "TikTok", "Short videos", true),
    ("Facebook.", "Facebook apps", "Facebook, Instagram or Messenger", true),
    ("7EE7776C.LinkedInforWindows", "LinkedIn", "Job network", true),
];

fn known(package: &str) -> Option<App> {
    let (_, label, about, popular) = REMOVABLE.iter().find(|(prefix, ..)| {
        // A full name has to match exactly, so "Teams" never catches a longer name.
        if prefix.ends_with('.') { package.starts_with(prefix) } else { package.eq_ignore_ascii_case(prefix) }
    })?;
    let locked = LOCKED.iter().any(|l| package.eq_ignore_ascii_case(l));
    Some(App { package: package.into(), label, about, popular: *popular, locked })
}

/// Removable apps of this user as (app, full package name).
fn installed() -> Result<Vec<(App, HSTRING)>> {
    let mut out = Vec::new();
    // An empty user means the current one, which needs no admin rights.
    for package in PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())? {
        let id = package.Id()?;
        if let Some(app) = known(&id.Name()?.to_string_lossy()) {
            out.push((app, id.FullName()?));
        }
    }
    out.sort_by_key(|(a, _)| (a.popular, a.label));
    Ok(out)
}

pub fn apps() -> Vec<App> {
    let mut out: Vec<App> = installed().unwrap_or_default().into_iter().map(|(a, _)| a).collect();
    if edge::installed() {
        out.push(App { package: EDGE.into(), label: "Edge", about: "Microsoft's browser. Parts of other apps that need it keep working", popular: true, locked: true });
    }
    out
}

/// Stops games from asking for a Game Bar that is no longer there.
pub fn without_game_bar() -> Vec<Change> {
    let nothing = edge::windows_folder().join(r"System32\systray.exe").to_string_lossy().into_owned();
    let mut out = vec![
        user(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0),
        user(r"System\GameConfigStore", "GameDVR_Enabled", 0),
        user(r"Software\Microsoft\GameBar", "UseNexusForGameBarEnabled", 0),
    ];
    for link in ["ms-gamebar", "ms-gamebarservices", "ms-gamingoverlay"] {
        let key = format!(r"Software\Classes\{link}");
        let text = |key: &str, name: &str, value: &str| reg(Hive::User, key, name, Val::Text(value.into()));
        out.push(text(&key, "", &format!("URL:{link}")));
        out.push(text(&key, "URL Protocol", ""));
        out.push(text(&key, "NoOpenWith", ""));
        out.push(text(&format!(r"{key}\shell\open\command"), "", &nothing));
    }
    out
}

/// Uninstalls apps for this user. Returns how many went and what failed.
pub fn remove_apps(packages: &[String]) -> (usize, Vec<String>) {
    let (mut removed, mut errors) = (0, Vec::new());
    let list = match installed() {
        Ok(l) => l,
        Err(e) => return (0, vec![format!("Cannot list apps: {}", e.message())]),
    };
    for (app, full_name) in list.iter().filter(|(a, _)| packages.contains(&a.package)) {
        let done = PackageManager::new().and_then(|m| m.RemovePackageAsync(full_name)).and_then(|op| op.join());
        match done.and_then(|r| r.ExtendedErrorCode()) {
            Ok(code) if code.is_ok() => removed += 1,
            Ok(code) => errors.push(format!("Cannot remove {}: {}", app.label, code.message())),
            Err(e) => errors.push(format!("Cannot remove {}: {}", app.label, e.message())),
        }
    }
    if packages.iter().any(|p| p == EDGE) && edge::installed() {
        match edge::remove() {
            Ok(()) => removed += 1,
            Err(e) => errors.push(format!("Edge stays: {e}")),
        }
    }
    (removed, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_apps_can_be_removed() {
        for keep in [
            "Microsoft.WindowsStore", "Microsoft.SecHealthUI", "Microsoft.DesktopAppInstaller", "Microsoft.GamingApp",
            "Microsoft.XboxIdentityProvider", "NVIDIACorp.NVIDIAControlPanel", "Microsoft.HEVCVideoExtension", "Microsoft.WindowsTerminal",
            "MSTeamsSomethingElse", "Claude", "", EDGE, "Microsoft.MicrosoftEdge.Stable", "Microsoft.Win32WebViewHost",
            "Microsoft.Windows.StartMenuExperienceHost", "Microsoft.AAD.BrokerPlugin", "MicrosoftWindows.Client.CBS", "Microsoft.XboxGameCallableUI",
        ] {
            assert_eq!(known(keep), None, "{keep}");
        }
        assert!(known("king.com.CandyCrushSaga").is_some_and(|a| !a.popular));
        assert!(known("microsoft.yourphone").is_some_and(|a| a.popular));
        // Locked apps need a decision, so only the news feed is picked in advance.
        assert!(known(GAME_BAR).is_some_and(|a| a.locked && a.popular));
    }

    #[test]
    fn removing_nothing_removes_nothing() {
        assert_eq!(remove_apps(&[]).0, 0);
        assert_eq!(remove_apps(&["Microsoft.WindowsStore".into()]).0, 0);
    }

    #[test]
    fn services_games_need_are_never_touched_without_a_warning() {
        let hw = Hardware { ram_gb: 32, ..Default::default() };
        for t in tweaks(&hw).iter().filter(|t| t.warning.is_none()) {
            for target in t.targets() {
                let text = target.to_string();
                for word in ["Audio", "WinDefend", "wscsvc", "mpssvc", "BFE", "Dhcp", "Dnscache", "WlanSvc", "wuauserv", "UsoSvc", "Xbox", "Xbl", "bth", "Spooler", "hidserv"] {
                    assert!(!text.contains(&format!(r"\{word}")), "{} touches {text}", t.id);
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn real_apps() {
        for a in apps() {
            println!("{} ({}){}", a.label, a.package, if a.popular { " popular" } else { "" });
        }
    }
}
