//! Quiets heavy background apps while a game runs, and lists what uses memory and processor time.
use crate::sys;
use std::{
    collections::HashMap,
    mem::size_of,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    thread::JoinHandle,
    time::Duration,
};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, WPARAM},
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{
            GetCurrentProcess, GetPriorityClass, GetProcessTimes, IDLE_PRIORITY_CLASS, OpenProcess, PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SET_INFORMATION, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    },
};
use windows::core::BOOL;

/// Known heavy apps that are safe to slow down. Voice chat, audio and mouse software are left out on purpose.
const HEAVY: &[&str] = &[
    "chrome.exe", "msedge.exe", "msedgewebview2.exe", "firefox.exe", "opera.exe", "brave.exe", "vivaldi.exe",
    "epicgameslauncher.exe", "epicwebhelper.exe", "steam.exe", "steamwebhelper.exe", "battle.net.exe", "galaxyclient.exe",
    "riotclientservices.exe", "eadesktop.exe", "ubisoftconnect.exe", "upc.exe", "onedrive.exe", "dropbox.exe",
    "googledrivefs.exe", "ms-teams.exe", "slack.exe", "creative cloud.exe", "adobeupdateservice.exe", "widgets.exe",
    "phoneexperiencehost.exe", "searchhost.exe",
];

/// Windows parts, which are not apps to close.
const SYSTEM: &[&str] = &[
    "explorer.exe", "applicationframehost.exe", "textinputhost.exe", "systemsettings.exe", "shellexperiencehost.exe",
    "startmenuexperiencehost.exe", "searchhost.exe", "lockapp.exe", "dwm.exe", "taskmgr.exe", "svchost.exe", "csrss.exe",
    "winlogon.exe", "services.exe", "lsass.exe", "smss.exe", "wininit.exe", "fontdrvhost.exe", "sihost.exe", "ctfmon.exe",
    "runtimebroker.exe", "taskhostw.exe", "conhost.exe", "dllhost.exe", "registry", "system", "[system process]", "memory compression",
    "audiodg.exe", "spoolsv.exe", "wudfhost.exe", "msmpeng.exe", "nissrv.exe", "securityhealthservice.exe", "securityhealthsystray.exe",
];

struct Quieted {
    process: HANDLE,
    priority: u32,
}

impl Quieted {
    fn new(pid: u32) -> Option<Self> {
        unsafe {
            let process = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let priority = GetPriorityClass(process);
            if priority == 0 || SetPriorityClass(process, IDLE_PRIORITY_CLASS).is_err() {
                let _ = CloseHandle(process);
                return None;
            }
            efficiency_mode(process, true);
            Some(Self { process, priority })
        }
    }
}

impl Drop for Quieted {
    fn drop(&mut self) {
        unsafe {
            let _ = SetPriorityClass(self.process, PROCESS_CREATION_FLAGS(self.priority));
            efficiency_mode(self.process, false);
            let _ = CloseHandle(self.process);
        }
    }
}

/// On moves the process to efficient, low-clock scheduling. Off hands the choice back to Windows.
fn efficiency_mode(process: HANDLE, on: bool) {
    let flag = if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
    let state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: flag, StateMask: flag };
    let _ = unsafe {
        SetProcessInformation(process, ProcessPowerThrottling, (&raw const state).cast(), size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32)
    };
}

/// Holds the finest system timer until dropped.
struct FineTimer;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSetTimerResolution(desired: u32, set: u8, current: *mut u32) -> i32;
}

/// 0.5 ms in 100 ns units.
const FINE: u32 = 5000;

impl FineTimer {
    fn hold() -> Self {
        // Windows 11 ignores timer requests of hidden windows unless a process opts out.
        const IGNORE_TIMER_RESOLUTION: u32 = 4;
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: IGNORE_TIMER_RESOLUTION, StateMask: 0,
        };
        let mut current = 0;
        unsafe {
            let _ = SetProcessInformation(
                GetCurrentProcess(), ProcessPowerThrottling, (&raw const state).cast(), size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
            NtSetTimerResolution(FINE, 1, &mut current);
        }
        Self
    }
}

impl Drop for FineTimer {
    fn drop(&mut self) {
        let mut current = 0;
        unsafe { NtSetTimerResolution(FINE, 0, &mut current) };
    }
}

/// Watches for games. Dropping it gives every app its old priority back.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// `quiet` slows heavy apps while any game fills the screen. `timer` holds a 0.5 ms system timer while Fortnite runs.
    pub fn start(quiet: bool, timer: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut quieted: HashMap<u32, Quieted> = HashMap::new();
            let mut fine_timer: Option<FineTimer> = None;
            while !flag.load(Ordering::Relaxed) {
                let all = sys::processes();
                let fortnite = all.iter().any(|(_, n)| n.eq_ignore_ascii_case(sys::FORTNITE_EXE));
                if !(fortnite && timer) {
                    fine_timer = None;
                } else if fine_timer.is_none() {
                    fine_timer = Some(FineTimer::hold());
                }
                if quiet && sys::playing() {
                    // A full-screen video also counts as a game to Windows, so the app in front is never slowed.
                    let front = sys::front_process();
                    let front = all.iter().find(|(p, _)| *p == front).map_or("", |(_, n)| n.as_str());
                    let heavy = |n: &str| HEAVY.contains(&n.to_lowercase().as_str()) && !n.eq_ignore_ascii_case(front);
                    quieted.retain(|pid, _| all.iter().any(|(p, n)| p == pid && heavy(n)));
                    for (pid, _) in all.iter().filter(|(_, n)| heavy(n)) {
                        if !quieted.contains_key(pid)
                            && let Some(q) = Quieted::new(*pid)
                        {
                            quieted.insert(*pid, q);
                        }
                    }
                } else {
                    quieted.clear();
                }
                std::thread::park_timeout(Duration::from_secs(4));
            }
        });
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

/// All processes of one program.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub exe: String,
    pub processes: usize,
    pub memory_mb: u64,
    /// Share of the whole processor since the last look.
    pub cpu: f32,
    pub has_window: bool,
}

fn app_windows() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn add(hwnd: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let out = &mut *(out.0 as *mut Vec<(HWND, u32)>);
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if IsWindowVisible(hwnd).as_bool() && !owned && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                out.push((hwnd, pid));
            }
        }
        true.into()
    }
    let mut out: Vec<(HWND, u32)> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut out as isize)) };
    out
}

/// (memory in MB, processor time in 100 ns) of a process.
fn usage(pid: u32) -> Option<(u64, u64)> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut info = PROCESS_MEMORY_COUNTERS::default();
        let _ = GetProcessMemoryInfo(process, &mut info, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        let _ = GetProcessTimes(process, &mut born, &mut ended, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        Some((info.WorkingSetSize as u64 >> 20, n(kernel) + n(user)))
    }
}

/// Remembers processor times, so each look can report the use since the one before.
#[derive(Default)]
pub struct Sampler {
    last: HashMap<u32, u64>,
    total: u64,
}

impl Sampler {
    /// Programs by memory use, biggest first. Windows parts are left out.
    pub fn look(&mut self) -> Vec<Program> {
        let (_, total) = sys::cpu_times();
        let passed = total.saturating_sub(self.total) as f32;
        let me = std::process::id();
        let windows: Vec<u32> = app_windows().into_iter().map(|(_, pid)| pid).collect();
        let mut times = HashMap::new();
        let mut out: Vec<Program> = Vec::new();
        for (pid, exe) in sys::processes() {
            let name = exe.to_lowercase();
            if pid == me || SYSTEM.contains(&name.as_str()) || name.eq_ignore_ascii_case(sys::FORTNITE_EXE) {
                continue;
            }
            let Some((memory_mb, time)) = usage(pid) else { continue };
            times.insert(pid, time);
            let used = self.last.get(&pid).map_or(0, |before| time.saturating_sub(*before)) as f32;
            let cpu = if self.total > 0 && passed > 0.0 { 100.0 * used / passed } else { 0.0 };
            let has_window = windows.contains(&pid);
            match out.iter_mut().find(|p| p.exe.eq_ignore_ascii_case(&exe)) {
                Some(p) => {
                    p.processes += 1;
                    p.memory_mb += memory_mb;
                    p.cpu += cpu;
                    p.has_window |= has_window;
                }
                None => out.push(Program { exe, processes: 1, memory_mb, cpu, has_window }),
            }
        }
        (self.last, self.total) = (times, total);
        out.sort_by_key(|p| std::cmp::Reverse(p.memory_mb));
        out
    }
}

/// Asks an app to close, like its X button. It can still ask about unsaved work.
/// Asks a window to close, like its X does.
pub fn close_window(handle: isize) {
    let _ = unsafe { PostMessageW(Some(HWND(handle as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

pub fn close_app(exe: &str) {
    let all = sys::processes();
    for (hwnd, pid) in app_windows() {
        if all.iter().any(|(p, n)| *p == pid && n.eq_ignore_ascii_case(exe)) {
            close_window(hwnd.0 as isize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use windows::Win32::System::Threading::NORMAL_PRIORITY_CLASS;

    #[test]
    fn quieting_is_undone_on_drop() {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new("ping").args(["-n", "20", "127.0.0.1"])
            .creation_flags(NO_WINDOW | NORMAL_PRIORITY_CLASS.0).stdout(std::process::Stdio::null()).spawn().unwrap();
        let priority = || unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, child.id()).unwrap();
            let c = GetPriorityClass(p);
            CloseHandle(p).unwrap();
            c
        };
        assert_eq!(priority(), NORMAL_PRIORITY_CLASS.0);
        let quiet = Quieted::new(child.id()).unwrap();
        assert_eq!(priority(), IDLE_PRIORITY_CLASS.0);
        drop(quiet);
        assert_eq!(priority(), NORMAL_PRIORITY_CLASS.0);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn watcher_stops_quickly() {
        let start = std::time::Instant::now();
        drop(Watcher::start(true, true));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn lists_never_contain_the_game_or_system_parts() {
        assert!(HEAVY.iter().chain(SYSTEM).all(|n| *n == n.to_lowercase()));
        assert!(!HEAVY.contains(&sys::FORTNITE_EXE.to_lowercase().as_str()));
        let mut sampler = Sampler::default();
        assert!(sampler.look().iter().all(|p| p.cpu == 0.0), "the first look has nothing to compare with");
        std::thread::sleep(Duration::from_millis(60));
        let list = sampler.look();
        assert!(!list.is_empty() && list.iter().all(|p| !SYSTEM.contains(&p.exe.to_lowercase().as_str()) && p.cpu <= 101.0));
    }
}
