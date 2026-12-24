//! Loading a file for viewing: text (tabs expanded), or a notice for
//! folders, binaries, images and files over the size limit.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Files larger than this are not loaded.
pub const MAX_SIZE: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Text,
    Markdown,
    Dir {
        entries: usize,
    },
    Binary,
    TooLarge,
    Image {
        format: &'static str,
        dims: Option<(u32, u32)>,
    },
    Missing,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct Doc {
    pub path: PathBuf,
    pub kind: Kind,
    /// Text lines (tabs expanded, control characters replaced).
    pub lines: Vec<String>,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdx" | "mkd"
        )
    })
}

fn image_format(path: &Path, head: &[u8]) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("PNG");
    }
    if head.starts_with(b"GIF8") {
        return Some("GIF");
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("JPEG");
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some("WebP");
    }
    if head.starts_with(b"BM") && ext == "bmp" {
        return Some("BMP");
    }
    match ext.as_str() {
        "ico" => Some("ICO"),
        "avif" => Some("AVIF"),
        "heic" => Some("HEIC"),
        "tif" | "tiff" => Some("TIFF"),
        _ => None,
    }
}

/// Pixel size from the image header (PNG, GIF, JPEG, BMP).
pub fn image_dims(format: &str, b: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let le16 = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as u32);
    let be16 = |i: usize| Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as u32);
    let le32 =
        |i: usize| Some(i32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?).unsigned_abs());
    match format {
        "PNG" => Some((be32(16)?, be32(20)?)),
        "GIF" => Some((le16(6)?, le16(8)?)),
        "BMP" => Some((le32(18)?, le32(22)?)),
        "JPEG" => {
            let mut i = 2;
            while i + 9 < b.len() {
                if b[i] != 0xFF {
                    i += 1;
                    continue;
                }
                let m = b[i + 1];
                if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                    return Some((be16(i + 7)?, be16(i + 5)?));
                }
                if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                    i += 2;
                    continue;
                }
                i += 2 + be16(i + 2)? as usize;
            }
            None
        }
        _ => None,
    }
}

impl Doc {
    pub fn load(path: &Path) -> Doc {
        let mut d = Doc {
            path: path.to_path_buf(),
            kind: Kind::Missing,
            lines: Vec::new(),
            size: 0,
            mtime: None,
        };
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return d,
            Err(e) => {
                d.kind = Kind::Error(e.to_string());
                return d;
            }
        };
        d.size = meta.len();
        d.mtime = meta.modified().ok();
        if meta.is_dir() {
            let entries = std::fs::read_dir(path).map(|r| r.count()).unwrap_or(0);
            d.kind = Kind::Dir { entries };
            return d;
        }
        let mut head = Vec::new();
        if let Err(e) =
            std::fs::File::open(path).and_then(|f| f.take(64 * 1024).read_to_end(&mut head))
        {
            d.kind = Kind::Error(e.to_string());
            return d;
        }
        if let Some(format) = image_format(path, &head) {
            d.kind = Kind::Image {
                format,
                dims: image_dims(format, &head),
            };
            return d;
        }
        if head[..head.len().min(8192)].contains(&0) {
            d.kind = Kind::Binary;
            return d;
        }
        if d.size > MAX_SIZE {
            d.kind = Kind::TooLarge;
            return d;
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                d.kind = Kind::Error(e.to_string());
                return d;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        d.lines = text.lines().map(crate::text::sanitize).collect();
        d.kind = if is_markdown(path) {
            Kind::Markdown
        } else {
            Kind::Text
        };
        d
    }

    pub fn is_text(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::Markdown)
    }
}

/// `1.2 KiB` style sizes.
pub fn human_size(n: u64) -> String {
    const U: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        std::fs::write(p("a.rs"), "fn a() {\n\tx\n}\n").unwrap();
        std::fs::write(p("r.md"), "# hi\n").unwrap();
        std::fs::write(p("b.bin"), [1u8, 0, 2, 3]).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(640u32.to_be_bytes());
        png.extend(480u32.to_be_bytes());
        std::fs::write(p("i.png"), &png).unwrap();
        let big = vec![b'x'; (MAX_SIZE + 1) as usize];
        std::fs::write(p("big.txt"), big).unwrap();
        let a = Doc::load(&p("a.rs"));
        assert_eq!(a.kind, Kind::Text);
        assert_eq!(a.lines, ["fn a() {", "    x", "}"]);
        assert_eq!(Doc::load(&p("r.md")).kind, Kind::Markdown);
        assert_eq!(Doc::load(&p("b.bin")).kind, Kind::Binary);
        assert_eq!(
            Doc::load(&p("i.png")).kind,
            Kind::Image {
                format: "PNG",
                dims: Some((640, 480))
            }
        );
        assert_eq!(Doc::load(&p("big.txt")).kind, Kind::TooLarge);
        assert_eq!(Doc::load(&p("nope")).kind, Kind::Missing);
        assert!(matches!(Doc::load(d.path()).kind, Kind::Dir { .. }));
        assert_eq!(human_size(2048), "2.0 KiB");
    }
}
