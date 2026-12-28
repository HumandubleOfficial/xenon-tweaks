//! Removes the Edge browser with Edge's own uninstaller, which Windows locks outside Europe.
//! WebView2, which many apps need, is a separate product and stays. So does the user's Edge data.
use crate::{engine::Result, sys};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    Win32::{
        System::{Com::CoTaskMemFree, SystemInformation::GetSystemWindowsDirectoryW, Threading::CREATE_NO_WINDOW},
        UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW, FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    },
    core::{PWSTR, w},
};
use windows_registry::{Key, LOCAL_MACHINE};

/// Starts this exe as the elevated copy that runs the uninstaller.
pub const REMOVE_FLAG: &str = "--remove-edge";
const UNLOCK_KEY: &str = r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev";
const UNLOCK_VALUE: &str = "AllowUninstall";

/// Asks Windows rather than the environment, which a program without admin rights can change.
fn application() -> Option<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        Some(PathBuf::from(path?).join(r"Microsoft\Edge\Application"))
    }
}

pub fn windows_folder() -> PathBuf {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..len.min(buf.len())]))
}

/// The uninstaller of the newest version in Edge's folder.
fn uninstaller(application: &Path) -> Option<PathBuf> {
    fs::read_dir(application)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version: Vec<u32> = entry.file_name().to_str()?.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
            let setup = entry.path().join(r"Installer\setup.exe");
            setup.is_file().then_some((version, setup))
        })
        .max()
        .map(|(_, setup)| setup)
}

pub fn installed() -> bool {
    application().is_some_and(|a| a.join("msedge.exe").is_file())
}

/// The program that opens web links.
fn default_browser() -> Option<PathBuf> {
    let (mut buf, mut len) = ([0u16; 1024], 1024);
    unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, w!("https"), None, Some(PWSTR(buf.as_mut_ptr())), &mut len) }.ok().ok()?;
    let end = buf.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..end])))
}

/// Whether web links still open once Edge is gone.
fn replaces_edge(browser: Option<&Path>) -> bool {
    browser.is_some_and(|b| b.is_file() && !b.file_name().is_some_and(|n| n.eq_ignore_ascii_case("msedge.exe")))
}

/// What Edge's uninstaller looks for before it agrees to run. Takes away what it added when dropped.
struct Unlock<'a> {
    root: &'a Key,
    key: &'a str,
    made_key: bool,
    made_value: bool,
    made: Vec<PathBuf>,
}

impl<'a> Unlock<'a> {
    fn new(root: &'a Key, key: &'a str, apps: &Path) -> Result<Self> {
        let mut unlock = Self { root, key, made_key: root.open(key).is_err(), made_value: false, made: Vec::new() };
        let folder = apps.join("Microsoft.MicrosoftEdge_8wekyb3d8bbwe");
        let marker = folder.join("MicrosoftEdge.exe");
        let failed = |e: std::io::Error| format!("Cannot prepare the uninstaller: {e}");
        if !folder.exists() {
            fs::create_dir(&folder).map_err(failed)?;
            unlock.made.push(folder);
        }
        if !marker.exists() {
            fs::File::create_new(&marker).map_err(failed)?;
            unlock.made.push(marker);
        }
        let opened = root.create(key).map_err(|e| e.message())?;
        if opened.get_type(UNLOCK_VALUE).is_err() {
            opened.set_string(UNLOCK_VALUE, "").map_err(|e| e.message())?;
            unlock.made_value = true;
        }
        Ok(unlock)
    }
}

impl Drop for Unlock<'_> {
    fn drop(&mut self) {
        for path in self.made.iter().rev() {
            // Both calls only succeed on what was made here: an empty folder and an empty file.
            let _ = if path.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) };
        }
        if self.made_value {
            let _ = self.root.options().read().write().open(self.key).and_then(|k| k.remove_value(UNLOCK_VALUE));
        }
        let empty = self.root.open(self.key).and_then(|k| Ok(k.values()?.count() == 0 && k.keys()?.count() == 0));
        if self.made_key && empty.unwrap_or(false) {
            let _ = self.root.remove_tree(self.key);
        }
    }
}

/// Runs in the elevated copy.
pub fn uninstall() -> Result<()> {
    let setup = application().and_then(|a| uninstaller(&a)).ok_or("Edge's uninstaller is missing")?;
    let _unlock = Unlock::new(LOCAL_MACHINE, UNLOCK_KEY, &windows_folder().join("SystemApps"))?;
    let done = Command::new(setup)
        .args(["--uninstall", "--msedge", "--channel=stable", "--system-level", "--force-uninstall"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .status()
        .map_err(|e| e.to_string())?;
    match done.code() {
        // The installer's own codes: 19 is uninstalled, 29 is uninstalled after a restart.
        Some(0 | 19 | 29) => Ok(()),
        code => Err(format!("Edge's uninstaller stopped with code {code:?}")),
    }
}

/// Asks for admin rights, removes Edge and checks that it is gone.
pub fn remove() -> Result<()> {
    if !replaces_edge(default_browser().as_deref()) {
        return Err("no other browser is your default yet. Pick one in Windows Settings, Apps, Default apps, then try again".into());
    }
    sys::run_as_admin(REMOVE_FLAG)?;
    if installed() { Err("some files are still in use. Restart your PC, then check again".into()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::CURRENT_USER;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xenon-edge-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn picks_the_newest_complete_version() {
        let dir = folder("versions");
        for version in ["99.0.1.2", "159.0.4402.72", "159.0.4402.78", "SetupMetrics"] {
            fs::create_dir_all(dir.join(version).join("Installer")).unwrap();
            fs::write(dir.join(version).join(r"Installer\setup.exe"), "").unwrap();
        }
        fs::create_dir_all(dir.join("200.0.0.0")).unwrap();
        assert_eq!(uninstaller(&dir), Some(dir.join(r"159.0.4402.78\Installer\setup.exe")));
        assert_eq!(uninstaller(&dir.join("missing")), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn edge_stays_until_another_browser_is_the_default() {
        let dir = folder("default");
        for name in ["MSEdge.exe", "firefox.exe"] {
            fs::write(dir.join(name), "").unwrap();
        }
        assert!(replaces_edge(Some(&dir.join("firefox.exe"))));
        assert!(!replaces_edge(Some(&dir.join("MSEdge.exe"))));
        assert!(!replaces_edge(Some(&dir.join("uninstalled.exe"))) && !replaces_edge(None));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unlocking_leaves_nothing_behind() {
        let (dir, key) = (folder("unlock"), r"Software\XenonTweaksTest\edge-unlock");
        let marker = dir.join(r"Microsoft.MicrosoftEdge_8wekyb3d8bbwe\MicrosoftEdge.exe");
        let _ = CURRENT_USER.remove_tree(key);
        {
            let _unlock = Unlock::new(CURRENT_USER, key, &dir).unwrap();
            assert!(marker.is_file() && CURRENT_USER.open(key).unwrap().get_string(UNLOCK_VALUE).is_ok());
        }
        assert!(fs::read_dir(&dir).unwrap().next().is_none() && CURRENT_USER.open(key).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unlocking_keeps_what_was_there() {
        let (dir, key) = (folder("kept"), r"Software\XenonTweaksTest\edge-kept");
        let marker = dir.join(r"Microsoft.MicrosoftEdge_8wekyb3d8bbwe\MicrosoftEdge.exe");
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(&marker, "mine").unwrap();
        CURRENT_USER.create(key).unwrap().set_string(UNLOCK_VALUE, "mine").unwrap();
        drop(Unlock::new(CURRENT_USER, key, &dir).unwrap());
        assert_eq!(fs::read_to_string(&marker).unwrap(), "mine");
        assert_eq!(CURRENT_USER.open(key).unwrap().get_string(UNLOCK_VALUE).unwrap(), "mine");
        CURRENT_USER.remove_tree(key).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    /// Read only. The installer has to contain the checks that the unlocking relies on.
    #[test]
    #[ignore]
    fn real_edge() {
        println!("installed {}, links open in {:?}, can go: {}", installed(), default_browser(), replaces_edge(default_browser().as_deref()));
        let setup = application().and_then(|a| uninstaller(&a)).expect("no uninstaller");
        let bytes = fs::read(&setup).unwrap();
        for text in [UNLOCK_VALUE, r"Software\Microsoft\EdgeUpdateDev", r"SystemApps\Microsoft.MicrosoftEdge_8wekyb3d8bbwe\MicrosoftEdge.exe", "force-uninstall"] {
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let known = bytes.windows(text.len()).any(|w| w == text.as_bytes()) || bytes.windows(wide.len()).any(|w| w == wide);
            println!("{} knows {text}: {known}", setup.display());
            assert!(known);
        }
        assert!(windows_folder().join("SystemApps").is_dir());
    }
}
