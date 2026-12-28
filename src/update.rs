//! Finds a newer release on GitHub and swaps this exe for it. Nothing is downloaded until the user asks.
use crate::engine::Result;
use serde::Deserialize;
use std::{fs, process::Command};
use windows::{
    Foundation::Uri,
    Storage::Streams::DataReader,
    Web::Http::{
        Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior},
        HttpClient,
    },
    Win32::Security::Cryptography::{
        BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptDestroyKey,
        BCryptHash, BCryptImportKeyPair, BCryptVerifySignature,
    },
    core::HSTRING,
};

const LATEST: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest/download/latest.json");
/// Only release.ps1 on the developer's PC has the other half.
const PUBLIC_KEY: &[u8] = include_bytes!("../assets/update-key.bin");

/// The contents of latest.json.
#[derive(Clone, Debug, Deserialize)]
pub struct Update {
    pub version: String,
    url: String,
    sha256: String,
    signature: String,
}

impl Update {
    /// True when the owner of the key signed this version and file.
    fn is_genuine(&self) -> bool {
        let text = format!("XenonTweaks {} {}", self.version, self.sha256);
        from_hex(&self.signature).is_some_and(|signature| verify(PUBLIC_KEY, text.as_bytes(), &signature))
    }
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    text.as_bytes().chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()).collect()
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    assert!(status.is_ok(), "Windows could not calculate a checksum");
    hash
}

fn verify(key: &[u8], data: &[u8], signature: &[u8]) -> bool {
    let mut handle = BCRYPT_KEY_HANDLE::default();
    unsafe {
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut handle, key, 0).is_err() {
            return false;
        }
        let good = BCryptVerifySignature(handle, None, &sha256(data), signature, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(handle);
        good
    }
}

fn is_newer(version: &str, than: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    parts(version).zip(parts(than)).is_some_and(|(a, b)| a > b)
}

fn download(url: &str) -> windows::core::Result<Vec<u8>> {
    let filter = HttpBaseProtocolFilter::new()?;
    // Asks the server each time instead of trusting an old copy.
    filter.CacheControl()?.SetReadBehavior(HttpCacheReadBehavior::MostRecent)?;
    let buffer = HttpClient::Create(&filter)?.GetBufferAsync(&Uri::CreateUri(&HSTRING::from(url))?)?.join()?;
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// A newer release, if there is one. Being offline is no error worth showing.
pub fn check() -> Option<Update> {
    let update: Update = serde_json::from_slice(&download(LATEST).ok()?).ok()?;
    // The last update leaves the old version behind, because a running exe cannot delete itself.
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(exe.with_extension("old"));
    }
    (is_newer(&update.version, env!("CARGO_PKG_VERSION")) && update.is_genuine()).then_some(update)
}

/// Puts the new version in place of this one and starts it. The caller then closes this one.
pub fn install(update: &Update) -> Result<()> {
    let bytes = download(&update.url).map_err(|e| format!("The download failed: {}", e.message()))?;
    if from_hex(&update.sha256).as_deref() != Some(&sha256(&bytes)[..]) {
        return Err("The download was damaged, so nothing changed. Try again.".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (exe.with_extension("new"), exe.with_extension("old"));
    let blocked = |e: std::io::Error| format!("Cannot replace the app here: {e}. Move it to another folder, such as Documents, and try again.");
    fs::write(&new, &bytes).map_err(blocked)?;
    fs::rename(&exe, &old).map_err(blocked)?;
    if let Err(e) = fs::rename(&new, &exe).and_then(|()| Command::new(&exe).spawn()) {
        // Replaces whatever stands there by now.
        let _ = fs::rename(&old, &exe);
        return Err(format!("The new version did not start, so this one stays: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.1.10", "0.1.9") && is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0") && !is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("", "0.1.0") && !is_newer("9.9.9-beta", "0.1.0"));
    }

    #[test]
    fn known_checksum() {
        assert_eq!(Some(sha256(b"abc").to_vec()), from_hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(from_hex("zz"), None);
    }

    /// Signed once with the real key, for a version that will never exist.
    #[test]
    fn only_the_signed_version_and_file_pass() {
        let real = Update {
            version: "0.0.0".into(),
            url: String::new(),
            sha256: "00".into(),
            signature: include_str!("../assets/update-test.txt").trim().into(),
        };
        assert!(real.is_genuine());
        assert!(!Update { version: "9.9.9".into(), ..real.clone() }.is_genuine());
        assert!(!Update { sha256: "01".into(), ..real.clone() }.is_genuine());
        assert!(!Update { signature: "00".repeat(64), ..real.clone() }.is_genuine());
        assert!(!Update { signature: String::new(), ..real }.is_genuine());
    }

    /// A copy of this test program updates itself from a server on this PC.
    #[test]
    fn a_running_copy_replaces_itself() {
        use std::io::{Read, Write};
        if let Ok(url) = std::env::var("XENON_TEST_URL") {
            let update = |sha256: String| Update { version: "9.9.9".into(), url: url.clone(), sha256, signature: String::new() };
            assert!(install(&update("00".repeat(32))).unwrap_err().contains("damaged"));
            install(&update(std::env::var("XENON_TEST_SHA").unwrap())).unwrap();
            return;
        }
        // Any small program that ends by itself will do.
        let next = fs::read(crate::edge::windows_folder().join(r"System32\whoami.exe")).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/app", server.local_addr().unwrap());
        let body = next.clone();
        std::thread::spawn(move || {
            for mut client in server.incoming().flatten() {
                let _ = client.read(&mut [0; 4096]);
                let _ = write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = client.write_all(&body);
            }
        });
        let dir = std::env::temp_dir().join(format!("xenon-swap-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let app = dir.join("App.exe");
        fs::copy(std::env::current_exe().unwrap(), &app).unwrap();
        let sha: String = sha256(&next).iter().map(|b| format!("{b:02x}")).collect();
        let done = Command::new(&app)
            .args(["update::tests::a_running_copy_replaces_itself", "--exact"])
            .envs([("XENON_TEST_URL", url), ("XENON_TEST_SHA", sha)])
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
        assert!(fs::read(&app).unwrap() == next && app.with_extension("old").exists() && !app.with_extension("new").exists());
        // The new program may still be closing.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn real_download() {
        assert!(download("https://github.com/robots.txt").unwrap().len() > 100);
        assert!(download("https://github.com/no-such-user-xyz/none/releases/latest/download/latest.json").is_err());
        println!("{LATEST}: {:?}", check());
    }
}
