//! Minimal INI editor that leaves every line it does not change byte-identical.
use std::{fs, io, path::Path};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
}

pub struct Ini {
    lines: Vec<String>,
    encoding: Encoding,
}

fn bad_data(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

impl Ini {
    pub fn load(path: &Path) -> io::Result<Self> {
        Self::parse(&fs::read(path)?)
    }

    fn parse(bytes: &[u8]) -> io::Result<Self> {
        let (text, encoding) = match bytes {
            [0xFF, 0xFE, rest @ ..] => {
                if rest.len() % 2 != 0 {
                    return Err(bad_data("config is damaged UTF-16"));
                }
                let wide: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let text = String::from_utf16(&wide).map_err(|_| bad_data("config is damaged UTF-16"))?;
                (text, Encoding::Utf16Le)
            }
            [0xEF, 0xBB, 0xBF, rest @ ..] => (utf8(rest)?, Encoding::Utf8Bom),
            _ => (utf8(bytes)?, Encoding::Utf8),
        };
        Ok(Self { lines: text.split_inclusive('\n').map(str::to_owned).collect(), encoding })
    }

    fn bytes(&self) -> Vec<u8> {
        let text = self.lines.concat();
        match self.encoding {
            Encoding::Utf8 => text.into_bytes(),
            Encoding::Utf8Bom => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
            Encoding::Utf16Le => {
                let mut out = vec![0xFF, 0xFE];
                out.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                out
            }
        }
    }

    /// Writes through a temp file, so a crash cannot leave a half-written config.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &self.bytes())
    }

    /// Line range of a section's body.
    fn section(&self, section: &str) -> Option<std::ops::Range<usize>> {
        let header = format!("[{section}]");
        let start = self.lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&header))? + 1;
        let len = self.lines[start..].iter().take_while(|l| !l.trim_start().starts_with('[')).count();
        Some(start..start + len)
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.section(section).is_some()
    }

    fn find(&self, section: &str, key: &str) -> Option<usize> {
        self.section(section)?.find(|&i| {
            self.lines[i].split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        })
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        let line = &self.lines[self.find(section, key)?];
        line.split_once('=').map(|(_, v)| v.trim())
    }

    /// `None` removes the key.
    pub fn set(&mut self, section: &str, key: &str, value: Option<&str>) {
        let eol = if self.lines.first().is_some_and(|l| !l.ends_with("\r\n")) { "\n" } else { "\r\n" };
        match (self.find(section, key), value) {
            (Some(i), Some(v)) => self.lines[i] = format!("{key}={v}{eol}"),
            (Some(i), None) => {
                self.lines.remove(i);
            }
            (None, None) => {}
            (None, Some(v)) => {
                if let Some(last) = self.lines.last_mut()
                    && !last.ends_with('\n')
                {
                    last.push_str(eol);
                }
                let at = match self.section(section) {
                    // Insert after the last non-blank line, so blank separators stay at the end.
                    Some(body) => body.clone().rev().find(|&i| !self.lines[i].trim().is_empty()).map_or(body.start, |i| i + 1),
                    None => {
                        self.lines.push(format!("{eol}[{section}]{eol}"));
                        self.lines.len()
                    }
                };
                self.lines.insert(at, format!("{key}={v}{eol}"));
            }
        }
    }
}

fn utf8(bytes: &[u8]) -> io::Result<String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| bad_data("config uses an unknown text encoding"))
}

/// Replaces `path` in one step. A read-only flag is lifted for the swap, then put back.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("xenon-tmp");
    fs::write(&tmp, bytes)?;
    let read_only = fs::metadata(path).map(|m| m.permissions()).ok().filter(|p| p.readonly());
    if let Some(p) = &read_only {
        let mut open = p.clone();
        #[allow(clippy::permissions_set_readonly_false)]
        open.set_readonly(false);
        fs::set_permissions(path, open)?;
    }
    let swapped = fs::rename(&tmp, path);
    if swapped.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    if let Some(p) = read_only {
        fs::set_permissions(path, p)?;
    }
    swapped
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\r\n[A]\r\nx=1\r\nName=(\"a=b\", 2)\r\n\r\n[B]\r\nx=9\r\n";

    #[test]
    fn untouched_file_round_trips() {
        for bytes in [SAMPLE.as_bytes().to_vec(), [b"\xEF\xBB\xBF", SAMPLE.as_bytes()].concat()] {
            assert_eq!(Ini::parse(&bytes).unwrap().bytes(), bytes);
        }
        let mut wide = vec![0xFF, 0xFE];
        wide.extend(SAMPLE.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(Ini::parse(&wide).unwrap().bytes(), wide);
    }

    #[test]
    fn set_only_changes_its_own_section() {
        let mut ini = Ini::parse(SAMPLE.as_bytes()).unwrap();
        ini.set("A", "x", Some("5"));
        assert_eq!((ini.get("A", "X"), ini.get("B", "x")), (Some("5"), Some("9")));
        assert_eq!(ini.get("A", "Name"), Some("(\"a=b\", 2)"));
    }

    #[test]
    fn add_then_remove_restores_the_original() {
        let mut ini = Ini::parse(SAMPLE.as_bytes()).unwrap();
        ini.set("A", "new", Some("1"));
        assert_eq!(ini.get("A", "new"), Some("1"));
        assert_eq!(ini.get("B", "new"), None);
        ini.set("A", "new", None);
        assert_eq!(ini.bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn missing_section_and_final_newline() {
        let mut ini = Ini::parse(b"[A]\nx=1").unwrap();
        ini.set("C", "y", Some("2"));
        assert_eq!((ini.get("A", "x"), ini.get("C", "y")), (Some("1"), Some("2")));
    }

    #[test]
    fn unknown_encoding_is_refused() {
        assert!(Ini::parse(&[b'[', 0xFF, b']']).is_err());
    }
}
