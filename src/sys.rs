//! Win32 calls: processes, power, display, hardware.
use crate::engine::{Change, Result};
use std::{
    ffi::c_void,
    mem::size_of,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{CM_Get_DevNode_PropertyW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS},
            Properties::DEVPROPTYPE,
        },
        Foundation::{CloseHandle, DEVPROPKEY, FILETIME, HANDLE, HLOCAL, HWND, LPARAM, LocalFree, NTSTATUS, UNICODE_STRING, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1},
            Gdi::{
                CDS_UPDATEREGISTRY, ChangeDisplaySettingsW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY,
                ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW,
            },
        },
        NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, MIB_IF_ROW2},
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::{
            Services::{
                ChangeServiceConfigW, CloseServiceHandle, ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT,
                SERVICE_CHANGE_CONFIG, SERVICE_ERROR, SERVICE_NO_CHANGE, SERVICE_START_TYPE,
            },
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            TaskScheduler::{
                IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON, TASK_TRIGGER_TYPE2, TaskScheduler,
            },
            Variant::VARIANT,
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
            },
            Power::{
                GetSystemPowerStatus, PowerDuplicateScheme, PowerGetActiveScheme, PowerReadACValueIndex, PowerSetActiveScheme,
                PowerWriteACValueIndex, SYSTEM_POWER_STATUS,
            },
            SystemInformation::{GetLocalTime, GetSystemFirmwareTable, GlobalMemoryStatusEx, MEMORYSTATUSEX, RSMB, SYSTEM_CPU_SET_INFORMATION},
            Threading::{GetExitCodeProcess, GetSystemTimes, INFINITE, WaitForSingleObject},
        },
        UI::{
            Shell::{IsUserAnAdmin, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{
                GetForegroundWindow, GetWindowThreadProcessId, HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_GETCLIENTAREAANIMATION, SPI_SETMOUSE, SPIF_SENDCHANGE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SW_HIDE, SendMessageTimeoutW,
                SystemParametersInfoW, WM_SETTINGCHANGE,
            },
        },
    },
    core::{BSTR, GUID, HSTRING, Interface, PCWSTR, w},
};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

pub const FORTNITE_EXE: &str = "FortniteClient-Win64-Shipping.exe";

fn wide_str(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

/// (process id, exe name) of everything running.
pub fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            out.push((entry.th32ProcessID, wide_str(&entry.szExeFile)));
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn fortnite_running() -> bool {
    processes().iter().any(|(_, name)| name.eq_ignore_ascii_case(FORTNITE_EXE))
}

/// The game exe of the Epic Games Launcher install. Other copies are ignored on purpose.
pub fn fortnite_exe() -> Option<PathBuf> {
    let list = PathBuf::from(std::env::var_os("ProgramData")?).join(r"Epic\UnrealEngineLauncher\LauncherInstalled.dat");
    let exe = install_dir(&std::fs::read_to_string(list).ok()?)?
        .join(r"FortniteGame\Binaries\Win64")
        .join(FORTNITE_EXE);
    exe.is_file().then_some(exe)
}

fn install_dir(launcher_json: &str) -> Option<PathBuf> {
    let json: serde_json::Value = serde_json::from_str(launcher_json.trim_start_matches('\u{feff}')).ok()?;
    let entry = json["InstallationList"].as_array()?.iter().find(|e| e["AppName"] == "Fortnite")?;
    Some(PathBuf::from(entry["InstallLocation"].as_str()?))
}

// ---- power -----------------------------------------------------------------

const HIGH_PERFORMANCE: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);
const NO_SUBGROUP: GUID = GUID::from_u128(0xfea3413e_7e05_4911_9a71_700331f1c294);
const PERSONALITY: GUID = GUID::from_u128(0x245d8541_3943_4422_b025_13a784f679b7);

fn guid_text(g: &GUID) -> String {
    format!("{g:?}").to_lowercase()
}

pub fn power_plan() -> Option<String> {
    unsafe {
        let mut guid = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut guid).ok().ok()?;
        let text = guid_text(&*guid);
        LocalFree(Some(HLOCAL(guid.cast())));
        Some(text)
    }
}

pub fn high_performance_plan() -> String {
    guid_text(&HIGH_PERFORMANCE)
}

pub fn is_fast_plan(guid: &str) -> bool {
    let Ok(guid) = GUID::try_from(guid) else { return false };
    if guid == HIGH_PERFORMANCE {
        return true;
    }
    let mut kind = 0;
    let read = unsafe { PowerReadACValueIndex(None, Some(&guid), Some(&NO_SUBGROUP), Some(&PERSONALITY), &mut kind) };
    read.is_ok() && kind == 1
}

pub fn set_power_plan(guid: &str) -> Result<()> {
    let id = GUID::try_from(guid).map_err(|_| "Unknown power plan".to_string())?;
    unsafe {
        if PowerSetActiveScheme(None, Some(&id)).is_ok() {
            return Ok(());
        }
        // Many laptops hide High performance. Creating it from the built-in template brings it back.
        let mut wanted = id;
        let mut dest: *mut GUID = &mut wanted;
        PowerDuplicateScheme(None, &id, &mut dest)
            .ok()
            .and_then(|()| PowerSetActiveScheme(None, Some(&id)).ok())
            .map_err(|e| format!("Cannot switch the power plan: {}", e.message()))
    }
}

fn power_ids(plan: &str, group: &str, id: &str) -> Option<[GUID; 3]> {
    Some([GUID::try_from(plan).ok()?, GUID::try_from(group).ok()?, GUID::try_from(id).ok()?])
}

pub fn power_setting(plan: &str, group: &str, id: &str) -> Option<u32> {
    let [plan, group, id] = power_ids(plan, group, id)?;
    let mut value = 0;
    unsafe { PowerReadACValueIndex(None, Some(&plan), Some(&group), Some(&id), &mut value) }.is_ok().then_some(value)
}

pub fn set_power_setting(plan: &str, group: &str, id: &str, value: u32) -> Result<()> {
    let [scheme, group, id] = power_ids(plan, group, id).ok_or("Unknown power setting")?;
    let written = unsafe { PowerWriteACValueIndex(None, &scheme, Some(&group), Some(&id), value) };
    if written.is_err() {
        return Err(format!("Windows refused a power setting (code {})", written.0));
    }
    // The active plan only picks up new values when it is activated again.
    if power_plan().as_deref() == Some(plan) { set_power_plan(plan) } else { Ok(()) }
}

// ---- display ---------------------------------------------------------------

pub struct Refresh {
    pub current: u32,
    pub max: u32,
    pub width: u32,
    pub height: u32,
}

fn display_mode(index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(PCWSTR::null(), index, &mut mode) }.as_bool().then_some(mode)
}

/// Primary monitor: current refresh rate and the best one at this resolution.
pub fn refresh_rate() -> Option<Refresh> {
    let now = display_mode(ENUM_CURRENT_SETTINGS)?;
    let max = (0..)
        .map_while(|i| display_mode(ENUM_DISPLAY_SETTINGS_MODE(i)))
        .filter(|m| (m.dmPelsWidth, m.dmPelsHeight) == (now.dmPelsWidth, now.dmPelsHeight))
        .map(|m| m.dmDisplayFrequency)
        .max()
        .unwrap_or(now.dmDisplayFrequency);
    Some(Refresh { current: now.dmDisplayFrequency, max, width: now.dmPelsWidth, height: now.dmPelsHeight })
}

pub fn set_refresh_rate(hz: u32) -> Result<()> {
    let mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        dmFields: DM_DISPLAYFREQUENCY,
        dmDisplayFrequency: hz,
        ..Default::default()
    };
    match unsafe { ChangeDisplaySettingsW(Some(&mode), CDS_UPDATEREGISTRY) } {
        DISP_CHANGE_SUCCESSFUL => Ok(()),
        _ => Err(format!("The monitor refused {hz} Hz")),
    }
}

/// Makes Windows pick up mouse and transparency values that were written to the registry.
pub fn notify_windows() {
    let area = w!("ImmersiveColorSet");
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(area.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
    }
    let Ok(key) = CURRENT_USER.open(r"Control Panel\Mouse") else { return };
    let read = |name| key.get_string(name).ok().and_then(|v| v.parse::<i32>().ok());
    if let (Some(a), Some(b), Some(speed)) = (read("MouseThreshold1"), read("MouseThreshold2"), read("MouseSpeed")) {
        let mut params = [a, b, speed];
        let _ = unsafe { SystemParametersInfoW(SPI_SETMOUSE, 0, Some(params.as_mut_ptr().cast::<c_void>()), SPIF_SENDCHANGE) };
    }
}

// ---- admin -----------------------------------------------------------------

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

pub const ELEVATED_FLAG: &str = "--write-machine-settings";

/// Writes `changes` through an elevated copy of this exe.
/// They travel in a file, because a long list may not fit on a command line.
pub fn run_elevated(dir: &Path, changes: &[Change]) -> Result<()> {
    let file = dir.join("pending.json");
    let json = serde_json::to_vec(changes).map_err(|e| e.to_string())?;
    std::fs::write(&file, json).map_err(|e| format!("Cannot hand over the admin changes: {e}"))?;
    let result = user_sid().and_then(|sid| run_as_admin(&format!("{ELEVATED_FLAG} \"{}\" {sid}", file.display())));
    let _ = std::fs::remove_file(&file);
    result
}

windows::core::link!("ntdll.dll" "system" fn RtlFormatCurrentUserKeyPath(path: *mut UNICODE_STRING) -> NTSTATUS);

/// The name of this user's registry below HKEY_USERS.
fn user_sid() -> Result<String> {
    let mut path = UNICODE_STRING::default();
    let text = unsafe {
        RtlFormatCurrentUserKeyPath(&mut path).ok().map_err(|e| e.message())?;
        // Windows hands out a small buffer, once per admin prompt, that is never given back.
        String::from_utf16_lossy(std::slice::from_raw_parts(path.Buffer.0, path.Length as usize / 2))
    };
    text.rsplit('\\').next().filter(|s| s.starts_with("S-")).map(str::to_owned).ok_or("Windows gave no user ID".into())
}

/// Runs this exe as admin and waits for it.
pub fn run_as_admin(args: &str) -> Result<()> {
    let exe = HSTRING::from(std::env::current_exe().map_err(|e| e.to_string())?.as_os_str());
    let args = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| "Admin prompt declined, so that part was skipped")?;
        let process: HANDLE = info.hProcess;
        WaitForSingleObject(process, INFINITE);
        let mut code = 1;
        let read = GetExitCodeProcess(process, &mut code);
        let _ = CloseHandle(process);
        match (read, code) {
            (Ok(()), 0) => Ok(()),
            _ => Err("Windows refused one of the admin changes".into()),
        }
    }
}

// ---- hardware --------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    pub vram_gb: f32,
    pub vendor: u32,
    pub drives_monitor: bool,
    /// PCI Express lanes as (in use, supported by the card).
    pub lanes: Option<(u32, u32)>,
    pub driver_age_months: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stick {
    pub rated: u16,
    pub running: u16,
}

#[derive(Clone, Debug, Default)]
pub struct Hardware {
    /// Windows build number. Windows 11 starts at 22000.
    pub build: u32,
    pub cpu: String,
    pub ram_gb: u64,
    pub ram_free_gb: f32,
    pub sticks: Vec<Stick>,
    pub gpus: Vec<Gpu>,
    pub memory_integrity: bool,
    /// Intel chips that mix fast and efficient cores.
    pub hybrid: bool,
    pub battery: bool,
    /// Internet comes in through Wi-Fi.
    pub wifi: bool,
    /// Speed of the network cable in use.
    pub cable_mbps: Option<u64>,
    /// Free share of the Windows drive.
    pub disk_free_percent: Option<u64>,
    /// Running apps that can draw over a game.
    pub overlays: Vec<&'static str>,
}

pub const NVIDIA: u32 = 0x10DE;
pub const AMD: u32 = 0x1002;

impl Hardware {
    pub fn detect() -> Self {
        let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let _ = unsafe { GlobalMemoryStatusEx(&mut mem) };
        let cpu = LOCAL_MACHINE
            .open(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
            .and_then(|k| k.get_string("ProcessorNameString"))
            .unwrap_or_else(|_| "Unknown CPU".into());
        let memory_integrity = LOCAL_MACHINE
            .open(r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity")
            .and_then(|k| k.get_u32("Enabled"))
            .is_ok_and(|v| v == 1);
        let build = LOCAL_MACHINE
            .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .and_then(|k| k.get_string("CurrentBuildNumber"))
            .ok()
            .and_then(|b| b.parse().ok())
            .unwrap_or(0);
        let (wifi, cable_mbps) = connection();
        Self {
            build,
            cpu: cpu.trim().to_owned(),
            ram_gb: (mem.ullTotalPhys as f64 / (1u64 << 30) as f64).round() as u64,
            ram_free_gb: mem.ullAvailPhys as f32 / (1u64 << 30) as f32,
            sticks: memory_sticks(),
            gpus: gpus().unwrap_or_default(),
            memory_integrity,
            hybrid: is_hybrid(),
            battery: has_battery(),
            wifi, cable_mbps,
            disk_free_percent: disk_free_percent(),
            overlays: overlays(&processes()),
        }
    }

    /// The GPU games should use: the one with the most dedicated memory.
    pub fn main_gpu(&self) -> Option<&Gpu> {
        self.gpus.iter().max_by(|a, b| a.vram_gb.total_cmp(&b.vram_gb))
    }

    pub fn has_nvidia(&self) -> bool {
        self.gpus.iter().any(|g| g.vendor == NVIDIA)
    }
}

fn has_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.BatteryFlag != UNKNOWN && status.BatteryFlag & NO_BATTERY == 0
}

windows::core::link!("kernel32.dll" "system" fn GetSystemCpuSetInformation(info: *mut SYSTEM_CPU_SET_INFORMATION, size: u32, needed: *mut u32, process: isize, flags: u32) -> i32);

fn is_hybrid() -> bool {
    let mut needed = 0;
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut needed, 0, 0) };
    let count = needed as usize / size_of::<SYSTEM_CPU_SET_INFORMATION>();
    let mut sets = vec![SYSTEM_CPU_SET_INFORMATION::default(); count];
    let size = (count * size_of::<SYSTEM_CPU_SET_INFORMATION>()) as u32;
    if count == 0 || unsafe { GetSystemCpuSetInformation(sets.as_mut_ptr(), size, &mut needed, 0, 0) } == 0 {
        return false;
    }
    let class = |s: &SYSTEM_CPU_SET_INFORMATION| unsafe { s.Anonymous.CpuSet.EfficiencyClass };
    sets.iter().any(|s| class(s) != class(&sets[0]))
}

fn collect_startup(folder: &ITaskFolder, out: &mut Vec<(String, String, bool)>) {
    unsafe {
        // Tasks the user may not read are skipped.
        if let Ok(tasks) = folder.GetTasks(0) {
            for i in 1..=tasks.Count().unwrap_or(0) {
                out.extend(tasks.get_Item(&VARIANT::from(i)).and_then(|t| startup_task(&t)).ok().flatten());
            }
        }
        if let Ok(folders) = folder.GetFolders(0) {
            for i in 1..=folders.Count().unwrap_or(0) {
                let Ok(inner) = folders.get_Item(&VARIANT::from(i)) else { continue };
                if inner.Path().is_ok_and(|p| p != r"\Microsoft") {
                    collect_startup(&inner, out);
                }
            }
        }
    }
}

fn startup_task(task: &IRegisteredTask) -> windows::core::Result<Option<(String, String, bool)>> {
    unsafe {
        let definition = task.Definition()?;
        let triggers = definition.Triggers()?;
        let (mut count, mut runs) = (0, false);
        triggers.Count(&mut count)?;
        for i in 1..=count {
            let mut kind = TASK_TRIGGER_TYPE2::default();
            triggers.get_Item(i)?.Type(&mut kind)?;
            runs |= kind == TASK_TRIGGER_LOGON || kind == TASK_TRIGGER_BOOT;
        }
        if !runs {
            return Ok(None);
        }
        let mut program = BSTR::new();
        // Some tasks start a Windows component instead of a program.
        if let Ok(action) = definition.Actions().and_then(|a| a.get_Item(1)).and_then(|a| a.cast::<IExecAction>()) {
            let _ = action.Path(&mut program);
        }
        Ok(Some((String::from_utf16_lossy(&task.Path()?), String::from_utf16_lossy(&program), task.Enabled()?.as_bool())))
    }
}

/// The Windows task scheduler.
pub struct Tasks(ITaskFolder);

impl Tasks {
    pub fn open() -> Result<Self> {
        Self::connect().map(Self).map_err(|e| format!("Cannot open the task scheduler: {}", e.message()))
    }

    fn connect() -> windows::core::Result<ITaskFolder> {
        let none = VARIANT::default();
        unsafe {
            // Fails harmlessly when this thread already uses COM.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            service.Connect(&none, &none, &none, &none)?;
            service.GetFolder(&"\\".into())
        }
    }

    /// Tasks of other companies that run at sign-in or startup, as (path, program, enabled).
    pub fn at_startup(&self) -> Vec<(String, String, bool)> {
        let mut out = Vec::new();
        collect_startup(&self.0, &mut out);
        out
    }

    /// `None` when the task does not exist.
    pub fn enabled(&self, path: &str) -> Option<bool> {
        unsafe { self.0.GetTask(&path.into()).ok()?.Enabled() }.ok().map(|v| v.as_bool())
    }

    pub fn enable(&self, path: &str, on: bool) -> Result<()> {
        unsafe { self.0.GetTask(&path.into()).and_then(|t| t.SetEnabled(on.into())) }
            .map_err(|e| format!("Cannot change the task {path}: {}", e.message()))
    }
}

/// (idle, total) processor time since startup.
pub fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Kernel time already includes idle time.
    (n(idle), n(kernel) + n(user))
}

/// The "Animation effects" switch in Windows accessibility settings.
pub fn animations_allowed() -> bool {
    let mut on = 1i32;
    let read = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    read.is_err() || on != 0
}

/// Paints the Windows title bar in the app's colour. Windows 10 ignores the colour.
pub fn tint_title_bar(window: isize, [r, g, b]: [u8; 3], light: bool) {
    let color = u32::from_le_bytes([r, g, b, 0]);
    let dark = u32::from(!light);
    for (attribute, value) in [(DWMWA_CAPTION_COLOR, &color), (DWMWA_USE_IMMERSIVE_DARK_MODE, &dark)] {
        let _ = unsafe { DwmSetWindowAttribute(HWND(window as *mut c_void), attribute, (&raw const *value).cast(), 4) };
    }
}

/// True when Windows apps are set to light.
pub fn prefers_light() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_u32("AppsUseLightTheme"))
        .is_ok_and(|v| v == 1)
}

/// True while Fortnite runs or any game fills the screen.
pub fn playing() -> bool {
    fortnite_running()
        || unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_BUSY)
}

/// Process that owns the window in front.
pub fn front_process() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    pid
}

/// Physical memory in use, in MB.
pub fn memory_used_mb() -> u64 {
    let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut mem) };
    (mem.ullTotalPhys - mem.ullAvailPhys) >> 20
}

fn shader_caches() -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return Vec::new() };
    [r"NVIDIA\DXCache", r"AMD\DxCache", r"AMD\DxcCache", "D3DSCache"].iter().map(|d| local.join(d)).collect()
}

/// Files below `dir`. Links are not followed, so nothing outside can be reached.
fn files_below(dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(m) if m.is_dir() => files_below(&entry.path(), out),
            Ok(m) if m.is_file() => out.push((entry.path(), m.len())),
            _ => {}
        }
    }
}

pub fn shader_cache_mb() -> u64 {
    let mut files = Vec::new();
    shader_caches().iter().for_each(|d| files_below(d, &mut files));
    files.iter().map(|(_, size)| size).sum::<u64>() >> 20
}

/// Deletes compiled shaders and returns the MB freed. Files in use are skipped. Games rebuild them.
pub fn clear_shader_cache() -> u64 {
    let mut files = Vec::new();
    shader_caches().iter().for_each(|d| files_below(d, &mut files));
    files.iter().filter(|(path, _)| std::fs::remove_file(path).is_ok()).map(|(_, size)| size).sum::<u64>() >> 20
}

fn gpus() -> windows::core::Result<Vec<Gpu>> {
    let mut out = Vec::new();
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let desc = adapter.GetDesc1()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let (lanes, driver_age_months) = card_details(desc.VendorId, desc.DeviceId);
            out.push(Gpu {
                lanes, driver_age_months,
                name: wide_str(&desc.Description),
                vram_gb: desc.DedicatedVideoMemory as f32 / (1u64 << 30) as f32,
                vendor: desc.VendorId,
                drives_monitor: adapter.EnumOutputs(0).is_ok(),
            });
        }
    }
    Ok(out)
}

/// (lanes in use and supported, age of the driver in months) of a graphics card.
fn card_details(vendor: u32, device: u32) -> (Option<(u32, u32)>, Option<u32>) {
    const PCI: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
    let prefix = format!("VEN_{vendor:04X}&DEV_{device:04X}");
    let Ok(root) = LOCAL_MACHINE.open(PCI) else { return (None, None) };
    for id in root.keys().into_iter().flatten().filter(|id| id.starts_with(&prefix)) {
        let Ok(card) = root.open(&id) else { continue };
        for instance in card.keys().into_iter().flatten() {
            // Fails for cards that are no longer in the PC.
            let mut node = 0;
            let path = HSTRING::from(format!(r"PCI\{id}\{instance}"));
            if unsafe { CM_Locate_DevNodeW(&mut node, &path, CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
                continue;
            }
            let age = card.open(&instance).and_then(|k| k.get_string("Driver"))
                .and_then(|driver| LOCAL_MACHINE.open(format!(r"SYSTEM\CurrentControlSet\Control\Class\{driver}")))
                .and_then(|k| k.get_string("DriverDate"))
                .ok()
                .and_then(|date| {
                    let now = unsafe { GetLocalTime() };
                    months_since(&date, now.wYear.into(), now.wMonth.into())
                });
            return (pci_number(node, 10).zip(pci_number(node, 12)), age);
        }
    }
    (None, None)
}

/// Reads one of Windows' PCI Express properties. 10 is the link width in use, 12 the widest the card supports.
fn pci_number(node: u32, pid: u32) -> Option<u32> {
    let key = DEVPROPKEY { fmtid: GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62), pid };
    let (mut kind, mut value, mut size) = (DEVPROPTYPE::default(), 0u32, size_of::<u32>() as u32);
    let result = unsafe { CM_Get_DevNode_PropertyW(node, &key, &mut kind, Some((&raw mut value).cast()), &mut size, 0) };
    (result == CR_SUCCESS && value > 0).then_some(value)
}

/// Whole calendar months since a driver date such as `7-22-2026`.
fn months_since(date: &str, year: u32, month: u32) -> Option<u32> {
    let parts: Vec<u32> = date.split('-').map_while(|p| p.parse().ok()).collect();
    let [m, _, y] = parts[..] else { return None };
    (year * 12 + month).checked_sub(y * 12 + m)
}

/// (internet comes through Wi-Fi, speed of the cable in use)
fn connection() -> (bool, Option<u64>) {
    const WIFI: u32 = 71;
    const CABLE: u32 = 6;
    let mut row = MIB_IF_ROW2::default();
    // Any public address works. Nothing is sent to it.
    let public = u32::from_ne_bytes([1, 1, 1, 1]);
    if unsafe { GetBestInterface(public, &mut row.InterfaceIndex) } != 0 || unsafe { GetIfEntry2(&mut row) }.0 != 0 {
        return (false, None);
    }
    (row.Type == WIFI, (row.Type == CABLE).then_some(row.ReceiveLinkSpeed / 1_000_000))
}

fn disk_free_percent() -> Option<u64> {
    let drive = HSTRING::from(format!(r"{}\", std::env::var("SystemDrive").ok()?));
    let (mut free, mut total) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(&drive, None, Some(&mut total), Some(&mut free)) }.ok()?;
    (free * 100).checked_div(total)
}

fn overlays(running: &[(u32, String)]) -> Vec<&'static str> {
    [("nvidia overlay.exe", "NVIDIA App"), ("discord.exe", "Discord"), ("overwolf.exe", "Overwolf"), ("medal.exe", "Medal"), ("rtss.exe", "RivaTuner")]
        .into_iter()
        .filter(|(exe, _)| running.iter().any(|(_, name)| name.eq_ignore_ascii_case(exe)))
        .map(|(_, name)| name)
        .collect()
}

/// Changes how a service starts through the service manager. Needs admin rights.
pub fn set_service_start(name: &str, start: u32) -> Result<()> {
    unsafe {
        let manager = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| e.message())?;
        let result = OpenServiceW(manager, &HSTRING::from(name), SERVICE_CHANGE_CONFIG).and_then(|service| {
            let same = SERVICE_NO_CHANGE;
            let done = ChangeServiceConfigW(service, ENUM_SERVICE_TYPE(same), SERVICE_START_TYPE(start), SERVICE_ERROR(same), None, None, None, None, None, None, None);
            let _ = CloseServiceHandle(service);
            done
        });
        let _ = CloseServiceHandle(manager);
        result.map_err(|e| format!("Cannot change the {name} service: {}", e.message()))
    }
}

fn memory_sticks() -> Vec<Stick> {
    unsafe {
        let size = GetSystemFirmwareTable(RSMB, 0, None) as usize;
        let mut buf = vec![0u8; size];
        let got = GetSystemFirmwareTable(RSMB, 0, Some(&mut buf)) as usize;
        buf.truncate(got.min(size));
        // The first 8 bytes are Windows' own header.
        parse_smbios(buf.get(8..).unwrap_or_default())
    }
}

/// Reads "memory device" records (type 17) from raw SMBIOS data.
fn parse_smbios(mut data: &[u8]) -> Vec<Stick> {
    let mut out = Vec::new();
    while data.len() >= 4 {
        let (kind, len) = (data[0], data[1] as usize);
        if len < 4 || len > data.len() || kind == 127 {
            break;
        }
        let word = |at: usize| (at + 2 <= len).then(|| u16::from_le_bytes([data[at], data[at + 1]]));
        if kind == 17 && word(0x0C).is_some_and(|size| size != 0) {
            out.push(Stick { rated: word(0x15).unwrap_or(0), running: word(0x20).unwrap_or(0) });
        }
        // Text strings follow each record and end with two zero bytes.
        let Some(end) = data[len..].windows(2).position(|w| w == [0, 0]) else { break };
        data = &data[len + end + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks for the value the service already has, so nothing changes even with admin rights.
    #[test]
    #[ignore]
    fn real_service_manager_is_reached() {
        let start = LOCAL_MACHINE.open(r"SYSTEM\CurrentControlSet\Services\DPS").unwrap().get_u32("Start").unwrap();
        let result = set_service_start("DPS", start);
        println!("{result:?}");
        assert_eq!(result.is_ok(), is_admin());
    }

    #[test]
    fn user_id_leads_to_this_users_registry() {
        let sid = user_sid().unwrap();
        assert!(windows_registry::USERS.open(format!(r"{sid}\Control Panel\Desktop")).is_ok(), "{sid}");
    }

    #[test]
    fn driver_age_counts_calendar_months() {
        assert_eq!(months_since("7-22-2026", 2026, 12), Some(5));
        assert_eq!(months_since("11-1-2025", 2026, 2), Some(3));
        assert_eq!(months_since("1-1-2027", 2026, 12), None);
        assert_eq!(months_since("unknown", 2026, 12), None);
    }

    #[test]
    fn overlays_are_matched_by_whole_name() {
        let running = [(1, "Discord.exe".to_string()), (2, "discordhelper.exe".into()), (3, "RTSS.exe".into())];
        assert_eq!(overlays(&running), ["Discord", "RivaTuner"]);
    }

    #[test]
    fn finds_only_the_epic_fortnite() {
        let json = r#"{"InstallationList":[{"InstallLocation":"D:\\Rocket","AppName":"Sugar"},{"InstallLocation":"D:\\Fortnite","AppName":"Fortnite"}]}"#;
        assert_eq!(install_dir(json), Some(PathBuf::from("D:\\Fortnite")));
        assert_eq!(install_dir("{}"), None);
        assert_eq!(install_dir("not json"), None);
    }

    #[test]
    fn smbios_skips_empty_slots_and_survives_garbage() {
        let stick = |size: u16, rated: u16, running: u16| {
            let mut r = vec![0u8; 0x22];
            (r[0], r[1]) = (17, 0x22);
            r[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
            r[0x15..0x17].copy_from_slice(&rated.to_le_bytes());
            r[0x20..0x22].copy_from_slice(&running.to_le_bytes());
            r.extend(b"DIMM\0\0");
            r
        };
        let data = [stick(16384, 6000, 4800), stick(0, 0, 0)].concat();
        assert_eq!(parse_smbios(&data), [Stick { rated: 6000, running: 4800 }]);
        for cut in 0..data.len() {
            parse_smbios(&data[..cut]);
        }
    }

    #[test]
    fn cache_scan_stays_inside_its_folder() {
        let dir = std::env::temp_dir().join(format!("xenon-cache-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in/deep")).unwrap();
        std::fs::write(dir.join("in/deep/a.bin"), [0; 10]).unwrap();
        std::fs::write(dir.join("outside.bin"), [0; 10]).unwrap();
        let mut files = Vec::new();
        files_below(&dir.join("in"), &mut files);
        assert_eq!(files, [(dir.join("in").join("deep").join("a.bin"), 10)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_scheduled_tasks() {
        let tasks = Tasks::open().unwrap();
        // Part of every Windows installation.
        assert!(tasks.enabled(r"\Microsoft\Windows\Defrag\ScheduledDefrag").is_some());
        assert_eq!(tasks.enabled(r"\XenonTweaks\Missing"), None);
    }

    #[test]
    fn processor_time_moves_forward() {
        let (a, b) = (cpu_times(), cpu_times());
        assert!(a.0 <= a.1 && a.1 <= b.1 && memory_used_mb() > 0);
    }

    /// Writes a value back unchanged, to prove Windows allows it without admin rights.
    #[test]
    #[ignore]
    fn real_power_setting_is_writable() {
        let (group, id) = ("2a737441-1930-4402-8d77-b2bebba308a3", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226");
        let plan = power_plan().unwrap();
        let now = power_setting(&plan, group, id).unwrap();
        set_power_setting(&plan, group, id, now).unwrap();
        assert_eq!(power_setting(&plan, group, id), Some(now));
    }

    /// Read-only look at the real PC: `cargo test real_hardware -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_hardware() {
        println!("{:#?}", Hardware::detect());
        let r = refresh_rate().unwrap();
        println!("{}x{} {} Hz, max {}", r.width, r.height, r.current, r.max);
        let plan = power_plan().unwrap();
        println!("plan {plan} fast={}", is_fast_plan(&plan));
        println!("balanced fast={}", is_fast_plan("381b4222-f694-41f0-9685-ff5bb260df2e"));
        println!("fortnite {:?} running={}", fortnite_exe(), fortnite_running());
    }
}
