//! Reads and writes settings, and keeps the original of everything it changes.
use crate::{ini, ini::Ini, nvidia, sys};
use serde::{Deserialize, Serialize};
use std::{cell::{Cell, OnceCell}, fs, path::PathBuf};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type, USERS};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Hive {
    User,
    Machine,
}

/// One setting on this PC.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Target {
    Reg { hive: Hive, key: String, name: String },
    /// One `field=value;` entry inside a HKCU string value.
    RegField { key: String, name: String, field: String },
    Ini { section: String, key: String },
    PowerPlan,
    /// A plugged-in value inside one power plan.
    PowerSetting { plan: String, group: String, id: String },
    RefreshRate,
    /// A setting in the driver's Fortnite profile.
    Nvidia { id: u32 },
    /// Whether a scheduled task is enabled, as 1 or 0.
    Task { path: String },
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Val {
    Num(u32),
    Text(String),
    Bytes(Vec<u8>),
}

/// `None` means the setting does not exist.
pub type Change = (Target, Option<Val>);

#[derive(Clone)]
pub struct Env {
    pub ini: PathBuf,
    pub data: PathBuf,
}

impl Env {
    pub fn system() -> Self {
        let dir = |var| PathBuf::from(std::env::var_os(var).unwrap_or_default());
        Self {
            ini: dir("LOCALAPPDATA").join(r"FortniteGame\Saved\Config\WindowsClient\GameUserSettings.ini"),
            data: dir("APPDATA").join("XenonTweaks"),
        }
    }

    fn backup_path(&self) -> PathBuf {
        self.data.join("backup.json")
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Reg { hive, key, name } => {
                let hive = if *hive == Hive::User { "HKCU" } else { "HKLM" };
                write!(f, r"{hive}\{key}\{name}")
            }
            Target::RegField { key, name, field } => write!(f, r"HKCU\{key}\{name}, {field}"),
            Target::Ini { section, key } => write!(f, "GameUserSettings.ini, [{section}] {key}"),
            Target::PowerPlan => write!(f, "Active power plan"),
            Target::PowerSetting { id, .. } => write!(f, "Power plan value {id}"),
            Target::RefreshRate => write!(f, "Main monitor refresh rate"),
            Target::Task { path } => write!(f, "Scheduled task {path}"),
            Target::Nvidia { id } => write!(f, "NVIDIA Fortnite profile, setting 0x{id:08X}"),
        }
    }
}

/// A value as people read it.
pub fn show_value(val: &Option<Val>) -> String {
    match val {
        None => "not set".into(),
        Some(Val::Num(n)) => n.to_string(),
        Some(Val::Text(t)) => t.clone(),
        Some(Val::Bytes(b)) => b.iter().map(|b| format!("{b:02X} ")).collect::<String>().trim_end().into(),
    }
}

impl Target {
    pub fn needs_admin(&self) -> bool {
        match self {
            // Windows lets users read their own policy keys, but only admins write them.
            Target::Reg { hive: Hive::User, key, .. } => key.to_ascii_lowercase().contains(r"\policies\"),
            Target::Reg { hive: Hive::Machine, .. } | Target::Nvidia { .. } | Target::Task { .. } => true,
            _ => false,
        }
    }
}

/// True when `current` already does what `wanted` asks for.
pub fn matches(target: &Target, current: &Option<Val>, wanted: &Option<Val>) -> bool {
    match (target, current, wanted) {
        (Target::Ini { .. }, Some(Val::Text(a)), Some(Val::Text(b))) => {
            a.eq_ignore_ascii_case(b) || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y)) if x == y)
        }
        // Any high-performance plan is good enough, including Ultimate and vendor copies.
        (Target::PowerPlan, Some(Val::Text(a)), Some(Val::Text(b))) => {
            a == b || (sys::is_fast_plan(b) && sys::is_fast_plan(a))
        }
        _ => current == wanted,
    }
}

fn missing(e: &windows::core::Error) -> bool {
    // ERROR_FILE_NOT_FOUND as HRESULT
    e.code().0 as u32 == 0x8007_0002
}

thread_local! {
    /// The registry of the user who asked. The elevated copy does all its work on one thread.
    static USER: Cell<&'static Key> = const { Cell::new(CURRENT_USER) };
}

/// Someone without admin rights types another account's password, and then the elevated copy runs in that account.
pub fn act_for(sid: &str) -> bool {
    USERS.options().read().write().open(sid).map(|key| USER.set(Box::leak(Box::new(key)))).is_ok()
}

fn open(hive: Hive) -> &'static Key {
    match hive {
        Hive::User => USER.get(),
        Hive::Machine => LOCAL_MACHINE,
    }
}

fn read_reg(hive: Hive, key: &str, name: &str) -> Result<Option<Val>> {
    let value = match open(hive).open(key).and_then(|k| k.get_value(name)) {
        Ok(v) => v,
        Err(e) if missing(&e) => return Ok(None),
        Err(e) => return Err(format!("Cannot read {name}: {}", e.message())),
    };
    let unsupported = || format!("{name} has an unexpected type, so it was left alone");
    match value.ty() {
        Type::U32 => value.try_into().map(|n| Some(Val::Num(n))).map_err(|_| unsupported()),
        Type::String => value.try_into().map(|s| Some(Val::Text(s))).map_err(|_| unsupported()),
        Type::Bytes => Ok(Some(Val::Bytes(value.to_vec()))),
        _ => Err(unsupported()),
    }
}

fn write_reg(hive: Hive, key: &str, name: &str, val: &Option<Val>) -> Result<()> {
    let result = match val {
        Some(v) => open(hive).create(key).and_then(|k| match v {
            Val::Num(n) => k.set_u32(name, *n),
            Val::Text(s) => k.set_string(name, s),
            Val::Bytes(b) => k.set_bytes(name, Type::Bytes, b),
        }),
        None => match open(hive).options().read().write().open(key).and_then(|k| k.remove_value(name)) {
            Err(e) if missing(&e) => Ok(()),
            r => r,
        },
    };
    // Keys this app invented must not stay behind empty.
    if val.is_none() && key.rsplit('\\').next().is_some_and(|k| k.starts_with("XenonTweaks")) {
        let empty = open(hive).open(key).and_then(|k| Ok(k.values()?.count() == 0 && k.keys()?.count() == 0));
        if empty.unwrap_or(false) {
            let _ = open(hive).remove_tree(key);
        }
    }
    result.map_err(|e| format!("Cannot change {name}: {}", e.message()))
}

fn fields(text: &str) -> Vec<(&str, &str)> {
    text.split(';').filter_map(|p| p.split_once('=')).collect()
}

fn read_text(key: &str, name: &str) -> Result<String> {
    match read_reg(Hive::User, key, name)? {
        Some(Val::Text(t)) => Ok(t),
        Some(_) => Err(format!("{name} has an unexpected type, so it was left alone")),
        None => Ok(String::new()),
    }
}

fn write_field(key: &str, name: &str, field: &str, val: &Option<Val>) -> Result<()> {
    let text = read_text(key, name)?;
    let mut all = fields(&text);
    all.retain(|(f, _)| *f != field);
    if let Some(Val::Text(v)) = val {
        all.push((field, v));
    }
    let joined: String = all.iter().map(|(f, v)| format!("{f}={v};")).collect();
    write_reg(Hive::User, key, name, &(!joined.is_empty()).then_some(Val::Text(joined)))
}

/// Reads many targets, loading the Fortnite config and the driver profile at most once.
pub struct Reader {
    ini: Option<Ini>,
    nvidia: OnceCell<Result<nvidia::Profile>>,
    tasks: OnceCell<Result<sys::Tasks>>,
}

impl Reader {
    pub fn new(env: &Env) -> Self {
        Self { ini: Ini::load(&env.ini).ok(), nvidia: OnceCell::new(), tasks: OnceCell::new() }
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.ini.as_ref().is_some_and(|i| i.has_section(section))
    }

    pub fn read(&self, target: &Target) -> Result<Option<Val>> {
        Ok(match target {
            Target::Reg { hive, key, name } => read_reg(*hive, key, name)?,
            Target::RegField { key, name, field } => {
                let text = read_text(key, name)?;
                fields(&text).iter().find(|(f, _)| f == field).map(|(_, v)| Val::Text((*v).to_owned()))
            }
            Target::Ini { section, key } => {
                let ini = self.ini.as_ref().ok_or("Fortnite config not found")?;
                ini.get(section, key).map(|v| Val::Text(v.to_owned()))
            }
            Target::PowerPlan => sys::power_plan().map(Val::Text),
            Target::PowerSetting { plan, group, id } => sys::power_setting(plan, group, id).map(Val::Num),
            Target::RefreshRate => sys::refresh_rate().map(|r| Val::Num(r.current)),
            Target::Nvidia { id } => {
                let profile = self.nvidia.get_or_init(nvidia::Profile::open).as_ref().map_err(String::clone)?;
                profile.get(*id)?.map(Val::Num)
            }
            Target::Task { path } => {
                let tasks = self.tasks.get_or_init(sys::Tasks::open).as_ref().map_err(String::clone)?;
                tasks.enabled(path).map(|on| Val::Num(on.into()))
            }
        })
    }
}

fn write_driver(changes: &[&Change]) -> Result<()> {
    let profile = nvidia::Profile::open()?;
    for (target, val) in changes {
        if let Target::Nvidia { id } = target {
            let value = match val {
                Some(Val::Num(n)) => Some(*n),
                _ => None,
            };
            profile.set(*id, value)?;
        }
    }
    profile.save()
}

/// Writes changes, one error per setting that failed.
/// The service whose start type this target holds.
fn service_of(target: &Target) -> Option<&str> {
    match target {
        Target::Reg { hive: Hive::Machine, key, name } if name == "Start" => {
            key.strip_prefix(r"SYSTEM\CurrentControlSet\Services\").filter(|s| !s.contains('\\'))
        }
        _ => None,
    }
}

fn write_all(env: &Env, changes: &[Change]) -> Vec<String> {
    let mut errors = Vec::new();
    let (config, other): (Vec<_>, Vec<_>) = changes.iter().partition(|(t, _)| matches!(t, Target::Ini { .. }));
    if !config.is_empty() {
        let saved = Ini::load(&env.ini).and_then(|mut doc| {
            for (target, val) in &config {
                if let Target::Ini { section, key } = target {
                    let text = match val {
                        Some(Val::Text(t)) => Some(t.as_str()),
                        _ => None,
                    };
                    doc.set(section, key, text);
                }
            }
            doc.save(&env.ini)
        });
        if let Err(e) = saved {
            errors.push(format!("Cannot save the Fortnite config: {e}"));
        }
    }
    let (driver, other): (Vec<_>, Vec<_>) = other.into_iter().partition(|(t, _)| matches!(t, Target::Nvidia { .. }));
    if !driver.is_empty() {
        errors.extend(write_driver(&driver).err());
    }
    for (target, val) in other {
        let result = match (target, val) {
            (Target::Reg { hive, key, name }, v) => write_reg(*hive, key, name, v).or_else(|e| match (service_of(target), v) {
                // Windows guards the keys of some services, but its service manager still lets admins change them.
                (Some(service), Some(Val::Num(start))) => sys::set_service_start(service, *start),
                _ => Err(e),
            }),
            (Target::RegField { key, name, field }, v) => write_field(key, name, field, v),
            (Target::PowerPlan, Some(Val::Text(guid))) => sys::set_power_plan(guid),
            (Target::PowerSetting { plan, group, id }, Some(Val::Num(n))) => sys::set_power_setting(plan, group, id, *n),
            (Target::Task { path }, Some(Val::Num(on))) => sys::Tasks::open().and_then(|t| t.enable(path, *on != 0)),
            (Target::RefreshRate, Some(Val::Num(hz))) => sys::set_refresh_rate(*hz),
            _ => Ok(()),
        };
        errors.extend(result.err());
    }
    errors
}

pub fn load_backup(env: &Env) -> Result<Vec<Change>> {
    match fs::read(env.backup_path()) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| format!("{} is damaged. Nothing was changed.", env.backup_path().display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("Cannot read the backup: {e}")),
    }
}

fn save_backup(env: &Env, backup: &[Change]) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(backup).map_err(|e| e.to_string())?;
    fs::create_dir_all(&env.data)
        .and_then(|()| ini::write_atomic(&env.backup_path(), &bytes))
        .map_err(|e| format!("Cannot save the backup, so nothing was changed: {e}"))
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub changed: usize,
    pub errors: Vec<String>,
}

fn guard_fortnite(changes: &[Change]) -> Result<()> {
    if changes.iter().any(|(t, _)| matches!(t, Target::Ini { .. })) && sys::fortnite_running() {
        return Err("Close Fortnite first. It overwrites its config when it exits.".into());
    }
    Ok(())
}

/// Writes changes, sending machine-wide ones through a single admin prompt.
fn commit(env: &Env, changes: Vec<Change>) -> Vec<String> {
    let (admin, user): (Vec<_>, Vec<_>) = changes.into_iter().partition(|(t, _)| t.needs_admin());
    let mut errors = write_all(env, &user);
    if !admin.is_empty() {
        if sys::is_admin() {
            errors.extend(write_all(env, &admin));
        } else {
            errors.extend(sys::run_elevated(&env.data, &admin).err());
        }
    }
    errors
}

/// Applies changes. Originals are on disk before the first write.
pub fn apply(env: &Env, wanted: Vec<Change>) -> Result<Outcome> {
    guard_fortnite(&wanted)?;
    let mut backup = load_backup(env)?;
    let reader = Reader::new(env);
    let mut errors = Vec::new();
    let mut todo = Vec::new();
    for (target, val) in wanted {
        match reader.read(&target) {
            Ok(current) if matches(&target, &current, &val) => {}
            Ok(current) => {
                if !backup.iter().any(|(t, _)| *t == target) {
                    backup.push((target.clone(), current));
                }
                todo.push((target, val));
            }
            Err(e) => errors.push(e),
        }
    }
    if todo.is_empty() {
        return Ok(Outcome { changed: 0, errors });
    }
    save_backup(env, &backup)?;
    errors.extend(commit(env, todo.clone()));

    let after = Reader::new(env);
    let changed = todo.iter().filter(|(t, v)| after.read(t).is_ok_and(|now| matches(t, &now, v))).count();
    // Forget originals of settings that never changed, such as after a declined admin prompt.
    backup.retain(|(t, original)| !after.read(t).is_ok_and(|now| now == *original));
    save_backup(env, &backup)?;
    Ok(Outcome { changed, errors })
}

/// Puts originals back. `only` limits it to some targets.
pub fn restore(env: &Env, only: Option<&[Target]>) -> Result<Outcome> {
    let mut backup = load_backup(env)?;
    let todo: Vec<Change> =
        backup.iter().filter(|(t, _)| only.is_none_or(|list| list.contains(t))).cloned().collect();
    guard_fortnite(&todo)?;
    let errors = commit(env, todo.clone());
    let after = Reader::new(env);
    let is_back = |(t, original): &Change| after.read(t).is_ok_and(|now| now == *original);
    let changed = todo.iter().filter(|c| is_back(c)).count();
    backup.retain(|c| !(todo.contains(c) && is_back(c)));
    save_backup(env, &backup)?;
    Ok(Outcome { changed, errors })
}

/// Entry point of the elevated copy. Anything outside `allowed` is refused.
pub fn write_elevated(changes: &[Change], allowed: &[Target]) -> Vec<String> {
    if let Some((bad, _)) = changes.iter().find(|(t, _)| !t.needs_admin() || !allowed.contains(t)) {
        return vec![format!("Refused an unknown setting: {bad:?}")];
    }
    write_all(&Env::system(), changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_policy_keys_need_admin() {
        let user = |key: &str| Target::Reg { hive: Hive::User, key: key.into(), name: "x".into() }.needs_admin();
        assert!(user(r"Software\Policies\Microsoft\Windows\Explorer"));
        assert!(user(r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer"));
        assert!(!user(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"));
    }

    #[test]
    fn only_service_start_values_go_through_the_service_manager() {
        let target = |key: &str, name: &str| Target::Reg { hive: Hive::Machine, key: key.into(), name: name.into() };
        assert_eq!(service_of(&target(r"SYSTEM\CurrentControlSet\Services\DPS", "Start")), Some("DPS"));
        assert_eq!(service_of(&target(r"SYSTEM\CurrentControlSet\Services\Tcpip\QoS", "Start")), None);
        assert_eq!(service_of(&target(r"SYSTEM\CurrentControlSet\Services\DPS", "Type")), None);
    }

    struct Sandbox(Env, String);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("xenon-test-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let ini = dir.join("GameUserSettings.ini");
            fs::write(&ini, "[S]\r\nFrameRateLimit=120.000000\r\nbVSync=True\r\n").unwrap();
            Self(Env { ini, data: dir.join("data") }, format!(r"Software\XenonTweaksTest\{name}"))
        }
        fn reg(&self, name: &str) -> Target {
            Target::Reg { hive: Hive::User, key: self.1.clone(), name: name.into() }
        }
        fn ini(&self, key: &str) -> Target {
            Target::Ini { section: "S".into(), key: key.into() }
        }
        fn read(&self, t: &Target) -> Option<Val> {
            Reader::new(&self.0).read(t).unwrap()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.1);
            let _ = fs::remove_dir_all(self.0.ini.parent().unwrap());
        }
    }

    fn text(s: &str) -> Option<Val> {
        Some(Val::Text(s.into()))
    }

    #[test]
    fn apply_twice_then_restore_returns_to_the_very_first_state() {
        let s = Sandbox::new("round-trip");
        let before = fs::read(&s.0.ini).unwrap();
        write_reg(Hive::User, &s.1, "Existing", &Some(Val::Num(7))).unwrap();
        for limit in ["0.000000", "240.000000"] {
            let done = apply(
                &s.0,
                vec![
                    (s.ini("FrameRateLimit"), text(limit)),
                    (s.ini("NewKey"), text("1")),
                    (s.reg("Existing"), Some(Val::Num(1))),
                    (s.reg("Fresh"), Some(Val::Num(1))),
                ],
            )
            .unwrap();
            assert!(done.errors.is_empty(), "{:?}", done.errors);
        }
        assert_eq!(s.read(&s.ini("FrameRateLimit")), text("240.000000"));
        assert_eq!(load_backup(&s.0).unwrap().len(), 4);

        restore(&s.0, None).unwrap();
        assert_eq!(fs::read(&s.0.ini).unwrap(), before);
        assert_eq!(s.read(&s.reg("Existing")), Some(Val::Num(7)));
        assert_eq!(s.read(&s.reg("Fresh")), None);
        assert!(load_backup(&s.0).unwrap().is_empty());
    }

    #[test]
    fn restoring_one_setting_leaves_the_others() {
        let s = Sandbox::new("single");
        let (a, b) = (s.reg("A"), s.reg("B"));
        apply(&s.0, vec![(a.clone(), Some(Val::Num(1))), (b.clone(), Some(Val::Num(1)))]).unwrap();
        restore(&s.0, Some(std::slice::from_ref(&a))).unwrap();
        assert_eq!((s.read(&a), s.read(&b)), (None, Some(Val::Num(1))));
    }

    #[test]
    fn field_edit_keeps_neighbours() {
        let s = Sandbox::new("field");
        write_reg(Hive::User, &s.1, "Gpu", &text("AutoHDREnable=1;GpuPreference=1;")).unwrap();
        let t = Target::RegField { key: s.1.clone(), name: "Gpu".into(), field: "GpuPreference".into() };
        apply(&s.0, vec![(t.clone(), text("2"))]).unwrap();
        assert_eq!(s.read(&s.reg("Gpu")), text("AutoHDREnable=1;GpuPreference=2;"));
        restore(&s.0, None).unwrap();
        assert_eq!(s.read(&t), text("1"));
    }

    #[test]
    fn unexpected_type_is_never_overwritten() {
        let s = Sandbox::new("type");
        CURRENT_USER.create(&s.1).unwrap().set_u64("Q", 5).unwrap();
        let done = apply(&s.0, vec![(s.reg("Q"), Some(Val::Num(1)))]).unwrap();
        assert_eq!((done.changed, done.errors.len()), (0, 1));
        assert_eq!(CURRENT_USER.open(&s.1).unwrap().get_u64("Q").unwrap(), 5);
    }

    #[test]
    fn invented_keys_disappear_on_restore() {
        let s = Sandbox::new("invented");
        let key = format!(r"{}\XenonTweaks Fortnite", s.1);
        let t = |name: &str| Target::Reg { hive: Hive::User, key: key.clone(), name: name.into() };
        apply(&s.0, vec![(t("A"), text("1")), (t("B"), text("2"))]).unwrap();
        assert_eq!(s.read(&t("B")), text("2"));
        restore(&s.0, None).unwrap();
        assert!(CURRENT_USER.open(&key).is_err());
    }

    #[test]
    fn damaged_backup_blocks_changes() {
        let s = Sandbox::new("damaged");
        fs::create_dir_all(&s.0.data).unwrap();
        fs::write(s.0.backup_path(), "{oops").unwrap();
        assert!(apply(&s.0, vec![(s.reg("A"), Some(Val::Num(1)))]).is_err());
        assert_eq!(s.read(&s.reg("A")), None);
    }

    #[test]
    fn elevated_copy_refuses_targets_outside_the_catalog() {
        let evil = Target::Reg { hive: Hive::Machine, key: "SOFTWARE\\Evil".into(), name: "x".into() };
        assert_eq!(write_elevated(&[(evil, Some(Val::Num(1)))], &[]).len(), 1);
        let user = Target::Reg { hive: Hive::User, key: "Software\\X".into(), name: "x".into() };
        assert_eq!(write_elevated(&[(user.clone(), None)], &[user]).len(), 1);
    }
}
