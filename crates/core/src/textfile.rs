//! Text files as the built-in editor reads and saves them. A file keeps the encoding, byte order
//! mark and line ends it had, so the programs that read it see only the lines that were changed.

use crate::sys;
use anyhow::{Context, Result};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

/// Longer files open read-only, with only their end shown: editing gets slow beyond this, and
/// the long ones are logs.
pub const LIMIT: u64 = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// The code page Windows uses for programs that are not Unicode, such as GBK.
    Ansi,
}

impl Encoding {
    pub fn label(self) -> String {
        match self {
            Encoding::Utf8 => "UTF-8".into(),
            Encoding::Utf8Bom => "UTF-8 BOM".into(),
            Encoding::Utf16Le => "UTF-16 LE".into(),
            Encoding::Utf16Be => "UTF-16 BE".into(),
            Encoding::Ansi => sys::ansi_name(),
        }
    }
}

/// What a file on disk was like, to notice that another program changed it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some(Stamp {
        len: m.len(),
        modified: m.modified().ok(),
    })
}

#[derive(Debug)]
pub struct Loaded {
    /// With `\n` only.
    pub text: String,
    pub encoding: Encoding,
    pub crlf: bool,
    /// Only the end of the file was read; its size then.
    pub cut: Option<u64>,
    /// Not text in an encoding that can be written back unchanged.
    pub unreadable: bool,
    pub stamp: Option<Stamp>,
}

impl Loaded {
    /// Saving would lose what is not shown.
    pub fn read_only(&self) -> bool {
        self.cut.is_some() || self.unreadable
    }
}

pub fn read(path: &Path) -> Result<Loaded> {
    let name = || path.display().to_string();
    let stamp = stamp(path);
    let mut f = std::fs::File::open(path).with_context(name)?;
    let len = f.metadata().with_context(name)?.len();
    let mut bytes = vec![];
    let cut = (len > LIMIT).then_some(len);
    if cut.is_some() {
        // The byte order mark is at the start, the rest is read from the end.
        let mut head = [0u8; 2];
        f.read_exact(&mut head).with_context(name)?;
        let wide = head == [0xFF, 0xFE] || head == [0xFE, 0xFF];
        f.seek(SeekFrom::Start(len - LIMIT)).with_context(name)?;
        f.read_to_end(&mut bytes).with_context(name)?;
        let mut tail = tail(&bytes, wide, len - LIMIT);
        if wide {
            let mut b = head.to_vec();
            b.extend_from_slice(tail);
            return Ok(Loaded {
                cut,
                stamp,
                ..decode(&b)
            });
        }
        // The start of the end may still be the UTF-8 byte order mark's.
        if tail.starts_with(&[0xEF, 0xBB, 0xBF]) {
            tail = &tail[3..];
        }
        let tail = tail.to_vec();
        return Ok(Loaded {
            cut,
            stamp,
            ..decode(&tail)
        });
    }
    f.read_to_end(&mut bytes).with_context(name)?;
    Ok(Loaded {
        stamp,
        ..decode(&bytes)
    })
}

/// Starts the end of a file, read from `offset`, at a line or else at a character.
fn tail(bytes: &[u8], wide: bool, offset: u64) -> &[u8] {
    if wide {
        // Two-byte units start at even offsets.
        let skip = (offset % 2) as usize;
        let units = &bytes[skip..];
        let lf = units.chunks(2).position(|u| u == [b'\n', 0] || u == [0, b'\n']);
        return match lf {
            Some(i) => &units[(i + 1) * 2..],
            None => units,
        };
    }
    match bytes.iter().position(|&b| b == b'\n') {
        Some(i) if i + 1 < bytes.len() => &bytes[i + 1..],
        _ => {
            let start = bytes.iter().position(|&b| b & 0xC0 != 0x80).unwrap_or(bytes.len());
            &bytes[start..]
        }
    }
}

pub fn decode(bytes: &[u8]) -> Loaded {
    let (text, encoding, mut unreadable) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        utf8(rest, Encoding::Utf8Bom)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        utf16(rest, u16::from_le_bytes, Encoding::Utf16Le)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        utf16(rest, u16::from_be_bytes, Encoding::Utf16Be)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        (s.to_string(), Encoding::Utf8, false)
    } else if let Some(s) = sys::ansi_decode(bytes) {
        (s, Encoding::Ansi, false)
    } else {
        utf8(bytes, Encoding::Utf8)
    };
    // A program's own data rather than text.
    unreadable |= text.contains('\0');
    let lf = text.matches('\n').count();
    let crlf_count = text.matches("\r\n").count();
    let crlf = match lf {
        0 => cfg!(windows),
        _ => crlf_count * 2 > lf,
    };
    let text = if crlf_count > 0 {
        text.replace("\r\n", "\n")
    } else {
        text
    };
    Loaded {
        text,
        encoding,
        crlf,
        cut: None,
        unreadable,
        stamp: None,
    }
}

fn utf8(bytes: &[u8], encoding: Encoding) -> (String, Encoding, bool) {
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), encoding, false),
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), encoding, true),
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16, encoding: Encoding) -> (String, Encoding, bool) {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&c| unit(c)).collect();
    let odd = bytes.len() % 2 == 1;
    match String::from_utf16(&units) {
        Ok(s) => (s, encoding, odd),
        Err(_) => (String::from_utf16_lossy(&units), encoding, true),
    }
}

/// The text has characters the file's encoding cannot store.
#[derive(Debug)]
pub struct NotEncodable(pub Encoding);

impl std::fmt::Display for NotEncodable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = msg!(
            "有些字符无法用 {} 编码保存",
            "Some characters cannot be saved in {}",
            "Certains caractères ne peuvent pas être enregistrés en {}",
            self.0.label()
        );
        f.write_str(&text)
    }
}

impl std::error::Error for NotEncodable {}

pub fn encode(text: &str, encoding: Encoding, crlf: bool) -> Result<Vec<u8>, NotEncodable> {
    // Pasted text can bring line ends of its own.
    let mut text = text.replace("\r\n", "\n");
    if crlf {
        text = text.replace('\n', "\r\n");
    }
    let wide = |be: bool| {
        let mut out = if be { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
        for u in text.encode_utf16() {
            out.extend_from_slice(&if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        out
    };
    Ok(match encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        Encoding::Utf16Le => wide(false),
        Encoding::Utf16Be => wide(true),
        Encoding::Ansi => sys::ansi_encode(&text).ok_or(NotEncodable(encoding))?,
    })
}

/// Writes over the file itself, so that its permissions, owner and links stay as they were.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

/// [`write`] for a file only an administrator may change. The system asks the user first.
pub fn write_elevated(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!("mserver-save-{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    let r = sys::run_elevated(&["--write-file", &tmp.to_string_lossy(), &path.to_string_lossy()]);
    let _ = std::fs::remove_file(&tmp);
    r
}

/// The elevated half of [`write_elevated`].
pub fn install_from(from: &Path, to: &Path) -> Result<()> {
    let bytes = std::fs::read(from).with_context(|| from.display().to_string())?;
    write(to, &bytes).with_context(|| to.display().to_string())
}

/// Logs are followed rather than edited.
pub fn is_log(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.ends_with(".log") || name.ends_with(".err") || name.contains(".log.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(bytes: &[u8]) -> Vec<u8> {
        let l = decode(bytes);
        assert!(!l.unreadable);
        encode(&l.text, l.encoding, l.crlf).unwrap()
    }

    #[test]
    fn keeps_line_ends_and_byte_order_marks() {
        for b in [
            &b"a\r\nb\r\n"[..],
            b"a\nb\n",
            b"\xEF\xBB\xBFa = 1\r\nb\r\n",
            b"\xFF\xFEa\0\r\0\n\0",
            b"\xFE\xFF\0a\0\n",
            b"",
            "中文\n".as_bytes(),
        ] {
            assert_eq!(round_trip(b), b, "{b:?}");
        }
    }

    #[test]
    fn edits_with_plain_line_ends() {
        let l = decode(b"\xEF\xBB\xBFa\r\nb");
        assert_eq!(l.text, "a\nb");
        assert_eq!((l.encoding, l.crlf), (Encoding::Utf8Bom, true));
        // Pasted lines take the file's own ends.
        assert_eq!(
            encode("a\r\nb\nc", l.encoding, l.crlf).unwrap(),
            b"\xEF\xBB\xBFa\r\nb\r\nc"
        );
    }

    #[test]
    fn mixed_line_ends_follow_most_lines() {
        assert!(decode(b"a\r\nb\r\nc\n").crlf);
        assert!(!decode(b"a\r\nb\nc\n").crlf);
    }

    #[test]
    fn data_is_not_text() {
        assert!(decode(b"\x7FELF\0\0\x01").unreadable);
        assert!(decode(b"\xFF\xFEa").unreadable);
    }

    #[test]
    fn the_end_starts_at_a_line() {
        assert_eq!(tail(b"rt of a line\nnext\n", false, 5), b"next\n");
        assert_eq!(tail("\u{4e2d}x".as_bytes().split_at(1).1, false, 1), b"x");
        // UTF-16 LE: "b\nc", read from an odd and from an even offset.
        assert_eq!(tail(b"\0b\0\n\0c\0", true, 7), b"c\0");
        assert_eq!(tail(b"b\0\n\0c\0", true, 8), b"c\0");
    }

    #[test]
    fn long_files_show_their_end() {
        let dir = std::env::temp_dir().join(format!("mserver-textfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("big.log");
        let line = "0123456789abcdef\n";
        let text = line.repeat(LIMIT as usize / line.len() + 100);
        std::fs::write(&file, &text).unwrap();
        let l = read(&file).unwrap();
        assert_eq!(l.cut, Some(text.len() as u64));
        assert!(l.read_only());
        assert!(l.text.starts_with(line) && l.text.len() < LIMIT as usize);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn logs() {
        assert!(is_log(Path::new("/x/error.log")));
        assert!(is_log(Path::new("/x/mysql-8.0.ERR")));
        assert!(is_log(Path::new("/x/access.log.1")));
        assert!(!is_log(Path::new("/x/nginx.conf")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_code_page() {
        // Only where that code page is the system's.
        if sys::ansi_name() != "GBK" {
            return;
        }
        let gbk = b"# \xd6\xd0\xce\xc4\r\nport=3306\r\n";
        let l = decode(gbk);
        assert_eq!((l.encoding, l.text.as_str()), (Encoding::Ansi, "# 中文\nport=3306\n"));
        assert_eq!(round_trip(gbk), gbk);
        assert!(encode("😀", Encoding::Ansi, false).is_err());
    }
}
