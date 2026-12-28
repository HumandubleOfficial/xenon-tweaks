//! Apps that start with Windows, switched on and off the way Task Manager does it.
use crate::{
    background::Program,
    engine::{Hive, Reader, Target, Val},
    sys,
};
use std::path::PathBuf;
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub target: Target,
    pub enabled: bool,
    /// What it starts, where Windows says so.
    pub program: Option<PathBuf>,
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";

pub fn off() -> Val {
    Val::Bytes(vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
}

pub fn on() -> Val {
    Val::Bytes(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
}

/// Startup switches of Store apps live here, one key per app and task.
const STORE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const STORE_ON: u32 = 2;
const STORE_OFF: u32 = 1;

impl Item {
    /// The value that switches this item.
    pub fn switch(&self, on: bool) -> Val {
        match &self.target {
            Target::Reg { key, .. } if key.starts_with(STORE) => Val::Num(if on { STORE_ON } else { STORE_OFF }),
            Target::Task { .. } => Val::Num(on.into()),
            _ if on => self::on(),
            _ => off(),
        }
    }

    /// Often written by the user or a tool on purpose, so these are never switched off in bulk.
    pub fn is_task(&self) -> bool {
        matches!(self.target, Target::Task { .. })
    }

    /// True when the program was removed and only this entry is left.
    pub fn is_dead(&self) -> bool {
        self.program.as_ref().is_some_and(|p| p.is_absolute() && !p.exists())
    }

    /// Memory its program uses right now.
    pub fn memory_mb(&self, running: &[Program]) -> Option<u64> {
        let exe = self.program.as_ref()?.file_name()?.to_str()?;
        // Many programs share these, so their memory says nothing about this one.
        const HOSTS: [&str; 7] = ["powershell.exe", "pwsh.exe", "cmd.exe", "wscript.exe", "rundll32.exe", "explorer.exe", "python.exe"];
        if HOSTS.iter().any(|h| exe.eq_ignore_ascii_case(h)) {
            return None;
        }
        running.iter().find(|p| p.exe.eq_ignore_ascii_case(exe)).map(|p| p.memory_mb)
    }

    /// Security and sound software that should keep starting.
    pub fn essential(&self) -> bool {
        let name = self.name.to_lowercase();
        ["securityhealth", "defender", "rtk", "realtek"].iter().any(|k| name.contains(k))
    }
}

/// Cuts a trailing ID, as in `Firefox-308046B0AF4A39CB`.
fn friendly(name: &str) -> &str {
    match name.rsplit_once(['_', '-']) {
        Some((start, id)) if id.len() >= 8 && id.chars().all(|c| c.is_ascii_hexdigit()) => start,
        _ => name,
    }
}

/// The program in a startup command, with or without quotes and arguments.
fn program(command: &str) -> Option<PathBuf> {
    let text = command.trim();
    let path = match text.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => text.get(..text.to_ascii_lowercase().find(".exe")? + 4)?,
    };
    // Fills in names such as %windir%. An unknown name stays, which leaves a path that is not absolute.
    let parts: Vec<&str> = path.split('%').collect();
    let filled = parts.iter().enumerate().map(|(i, part)| match i % 2 {
        1 => std::env::var(part).unwrap_or_else(|_| format!("%{part}%")),
        _ => (*part).to_owned(),
    });
    Some(PathBuf::from(filled.collect::<String>())).filter(|p| !p.as_os_str().is_empty())
}

/// The last part of a task's path without its version ID in braces.
fn task_name(path: &str) -> &str {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.split('{').next().filter(|n| !n.is_empty()).unwrap_or(name)
}

fn task_items() -> Vec<Item> {
    let tasks = sys::Tasks::open().map(|t| t.at_startup()).unwrap_or_default();
    tasks
        .into_iter()
        .map(|(path, exe, enabled)| Item { name: task_name(&path).into(), enabled, program: program(&exe), target: Target::Task { path } })
        .collect()
}

/// `Vendor.AppName_hash` as people know it.
fn store_name(family: &str) -> &str {
    let name = family.split('_').next().unwrap_or(family);
    name.rsplit('.').next().unwrap_or(name)
}

fn store_items() -> Vec<Item> {
    let mut out = Vec::new();
    let Ok(root) = CURRENT_USER.open(STORE) else { return out };
    for family in root.keys().into_iter().flatten() {
        let Ok(app) = root.open(&family) else { continue };
        for task in app.keys().into_iter().flatten() {
            // Only tasks that are on, or that someone switched off. The rest never ran.
            let Ok(state @ (STORE_ON | STORE_OFF)) = app.open(&task).and_then(|k| k.get_u32("State")) else { continue };
            let target = Target::Reg { hive: Hive::User, key: format!(r"{STORE}\{family}\{task}"), name: "State".into() };
            out.push(Item { name: store_name(&family).into(), target, enabled: state == STORE_ON, program: None });
        }
    }
    out
}

/// Windows treats an odd first byte as "disabled", and no value as "enabled".
fn is_enabled(val: &Option<Val>) -> bool {
    !matches!(val, Some(Val::Bytes(b)) if b.first().is_some_and(|f| f % 2 == 1))
}

pub fn is_startup(target: &Target) -> Option<&str> {
    match target {
        Target::Reg { key, name, .. } if key.starts_with(APPROVED) => Some(friendly(name)),
        Target::Reg { key, .. } if key.starts_with(STORE) => key.strip_prefix(STORE)?.split('\\').nth(1).map(store_name),
        Target::Task { path } if !path.starts_with(r"\Microsoft\") => Some(task_name(path)),
        _ => None,
    }
}

pub fn list(reader: &Reader) -> Vec<Item> {
    let mut out = store_items();
    out.extend(task_items());
    for (hive, root, run, approved) in [
        (Hive::User, CURRENT_USER, RUN, "Run"),
        (Hive::Machine, LOCAL_MACHINE, RUN, "Run"),
        (Hive::Machine, LOCAL_MACHINE, RUN32, "Run32"),
    ] {
        let Ok(key) = root.open(run) else { continue };
        let Ok(values) = key.values() else { continue };
        for (name, _) in values.filter(|(n, _)| !n.is_empty()) {
            let starts = key.get_string(&name).ok().and_then(|c| program(&c));
            let target = Target::Reg { hive, key: format!("{APPROVED}{approved}"), name: name.clone() };
            let enabled = reader.read(&target).is_ok_and(|v| is_enabled(&v));
            out.push(Item { name: friendly(&name).into(), target, enabled, program: starts });
        }
    }
    out.sort_by_key(|i| i.name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_apps_use_their_own_switch() {
        let item = |key: String| Item { name: String::new(), target: Target::Reg { hive: Hive::User, key, name: "State".into() }, enabled: true, program: None };
        let store = item(format!(r"{STORE}\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\Spotify"));
        assert_eq!((store.switch(false), store.switch(true)), (Val::Num(1), Val::Num(2)));
        assert_eq!(is_startup(&store.target), Some("SpotifyMusic"));
        assert_eq!(item(format!("{APPROVED}Run")).switch(false), off());
        assert!(Item { name: "SecurityHealth".into(), ..store }.essential());
    }

    #[test]
    fn commands_give_their_program() {
        let path = |c: &str| program(c).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(path(r#""C:\A b\app.exe" --hidden"#).as_deref(), Some(r"C:\A b\app.exe"));
        assert_eq!(path(r"C:\A b\App.EXE -x").as_deref(), Some(r"C:\A b\App.EXE"));
        assert_eq!(path("rundll32 something"), None);
        assert_eq!(path(""), None);
        let item = |command: &str| Item { name: String::new(), target: Target::PowerPlan, enabled: true, program: program(command) };
        assert!(item(r"%windir%\explorer.exe").program.unwrap().is_file());
        assert!(item(r"C:\no such folder\gone.exe").is_dead());
        // A name Windows looks up by itself proves nothing.
        assert!(!item("powershell.exe").is_dead() && !item(r"%no such name%\app.exe").is_dead());
    }

    #[test]
    fn memory_is_found_by_program_name() {
        let running = [Program { exe: "Spotify.exe".into(), processes: 5, memory_mb: 400, cpu: 0.0, has_window: false }];
        let item = |command: &str| Item { name: String::new(), target: Target::PowerPlan, enabled: true, program: program(command) };
        assert_eq!(item(r#""C:\x\spotify.exe" --autostart"#).memory_mb(&running), Some(400));
        assert_eq!(item(r"C:\x\steam.exe").memory_mb(&running), None);
        let shared = [Program { exe: "PowerShell.exe".into(), processes: 2, memory_mb: 90, cpu: 0.0, has_window: false }];
        assert_eq!(item("powershell.exe").memory_mb(&shared), None);
    }

    #[test]
    fn tasks_have_their_own_switch_and_name() {
        let path = r"\GoogleUser\GoogleUpdater\GoogleUpdaterTaskUser160{C1BD-77}".to_string();
        let item = Item { name: String::new(), target: Target::Task { path }, enabled: true, program: None };
        assert!(item.is_task() && item.target.needs_admin());
        assert_eq!((item.switch(false), item.switch(true)), (Val::Num(0), Val::Num(1)));
        assert_eq!(is_startup(&item.target), Some("GoogleUpdaterTaskUser160"));
        assert_eq!(is_startup(&Target::Task { path: r"\Microsoft\Windows\Autochk\Proxy".into() }), None);
    }

    #[test]
    #[ignore]
    fn real_startup() {
        let env = crate::engine::Env::system();
        let running = crate::background::Sampler::default().look();
        for i in list(&Reader::new(&env)) {
            println!("{} on={} task={} dead={} memory={:?} {:?}", i.name, i.enabled, i.is_task(), i.is_dead(), i.memory_mb(&running), i.program);
        }
    }

    #[test]
    fn names_lose_their_ids() {
        assert_eq!(friendly("Mozilla-Firefox-308046B0AF4A39CB"), "Mozilla-Firefox");
        assert_eq!(friendly("MicrosoftEdgeAutoLaunch_A1DC2C65AA03"), "MicrosoftEdgeAutoLaunch");
        assert_eq!(friendly("Wallpaper-Engine"), "Wallpaper-Engine");
    }

    #[test]
    fn reads_the_task_manager_format() {
        assert!(is_enabled(&None) && is_enabled(&Some(on())) && !is_enabled(&Some(off())));
        assert!(is_enabled(&Some(Val::Bytes(vec![6, 0]))) && !is_enabled(&Some(Val::Bytes(vec![7, 0]))));
    }
}
