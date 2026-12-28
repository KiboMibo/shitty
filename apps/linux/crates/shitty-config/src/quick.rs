//! Quick-terminal geometry and frame persistence, ported from
//! `lib/shitty/quick_geometry.cpp`, `quick_frame_store.cpp` and the
//! `parseU64` / `parseI64` semantics of `lib/vterm/num.cpp`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::atomic::atomic_write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickDim {
    pub value: u32,
    pub percent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickGeometry {
    pub width: QuickDim,
    pub height: QuickDim,
    pub x: QuickDim,
    pub y: QuickDim,
}

/// `parseU64`: one optional leading `+`, non-empty ASCII digits only,
/// overflow-checked.
fn parse_u64(text: &str) -> Option<u64> {
    let text = text.strip_prefix('+').unwrap_or(text);
    if text.is_empty() {
        return None;
    }
    let mut value = 0u64;
    for b in text.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add((b - b'0') as u64)?;
    }
    Some(value)
}

/// `parseI64`: optional sign, digits, i64 range.
fn parse_i64(text: &str) -> Option<i64> {
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() {
        return None;
    }
    let limit: u64 = if negative { 1 << 63 } else { (1 << 63) - 1 };
    let mut value = 0u64;
    for b in digits.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        let d = (b - b'0') as u64;
        if value > (limit - d) / 10 {
            return None;
        }
        value = value * 10 + d;
    }
    Some(if negative {
        0u64.wrapping_sub(value) as i64
    } else {
        value as i64
    })
}

fn parse_dim(text: &str, min: u32) -> Option<QuickDim> {
    if text.is_empty() {
        return None;
    }
    let percent = text.ends_with('%');
    let digits = if percent { &text[..text.len() - 1] } else { text };
    let value = parse_u64(digits)?;
    if percent && value > 100 {
        return None;
    }
    if !percent && value > u16::MAX as u64 {
        return None;
    }
    if value < min as u64 {
        return None;
    }
    Some(QuickDim { value: value as u32, percent })
}

/// `<W>x<H>+<X>+<Y>`, split at the first `x`, then `+`, then `+`.
pub fn parse_quick_geometry(text: &str) -> Option<QuickGeometry> {
    let (w, rest) = text.split_once('x')?;
    let (h, rest) = rest.split_once('+')?;
    let (x, y) = rest.split_once('+')?;
    Some(QuickGeometry {
        width: parse_dim(w, 1)?,
        height: parse_dim(h, 1)?,
        x: parse_dim(x, 0)?,
        y: parse_dim(y, 0)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickFrame {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The config path minus its extension (last `.` after the last `/`),
/// plus `-quick-frame`.
pub fn default_quick_frame_path(config_path: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let s = config_path.as_os_str().as_bytes();
    if s.is_empty() {
        return None;
    }
    let after_slash = s.iter().rposition(|&c| c == b'/').map(|p| p + 1).unwrap_or(0);
    let extension_at = s[after_slash..]
        .iter()
        .rposition(|&c| c == b'.')
        .map(|p| after_slash + p)
        .unwrap_or(s.len());
    let mut out = std::ffi::OsString::from_vec(s[..extension_at].to_vec());
    out.push("-quick-frame");
    Some(PathBuf::from(out))
}

pub fn load_quick_frame(path: &Path) -> Option<QuickFrame> {
    let text = fs::read_to_string(path).ok()?;
    let (mut x, mut y, mut w, mut h) = (None, None, None, None);
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line).trim_matches(' ');
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(v) = parse_i64(value.trim_matches(' ')) else {
            continue;
        };
        match key.trim_matches(' ') {
            "x-points" => x = Some(v as i32),
            "y-points" => y = Some(v as i32),
            "width-points" if v >= 0 => w = Some(v as u32),
            "height-points" if v >= 0 => h = Some(v as u32),
            _ => {}
        }
    }
    Some(QuickFrame { x: x?, y: y?, width: w?, height: h? })
}

pub fn save_quick_frame(path: &Path, frame: &QuickFrame) -> io::Result<()> {
    let content = format!(
        "x-points={}\ny-points={}\nwidth-points={}\nheight-points={}\n",
        frame.x, frame.y, frame.width, frame.height
    );
    atomic_write(path, content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_percent_and_pixels() {
        let g = parse_quick_geometry("90%x75%+5%+10%").unwrap();
        assert_eq!(g.width, QuickDim { value: 90, percent: true });
        assert_eq!(g.height, QuickDim { value: 75, percent: true });
        assert_eq!(g.x, QuickDim { value: 5, percent: true });
        assert_eq!(g.y, QuickDim { value: 10, percent: true });
        let p = parse_quick_geometry("800x600+0+0").unwrap();
        assert_eq!(p.width, QuickDim { value: 800, percent: false });
        assert_eq!(p.x, QuickDim { value: 0, percent: false });
    }

    #[test]
    fn geometry_rejects_bad_shapes() {
        assert!(parse_quick_geometry("80x24").is_none()); // missing offsets
        assert!(parse_quick_geometry("0x24+0+0").is_none()); // zero width
        assert!(parse_quick_geometry("80x24+0+0+0").is_none()); // extra part
        assert!(parse_quick_geometry("101%x75%+0+0").is_none()); // percent > 100
        assert!(parse_quick_geometry("65536x24+0+0").is_none()); // pixels > u16
        assert!(parse_quick_geometry("-1x24+0+0").is_none()); // sign
        assert!(parse_quick_geometry("8.5x24+0+0").is_none()); // decimal
        assert!(parse_quick_geometry("80x24+ +0").is_none()); // stray space
        assert!(parse_quick_geometry("+80x24+0+0").is_some()); // leading + ok
    }

    #[test]
    fn frame_round_trip_and_path() {
        let dir = std::env::temp_dir().join(format!("shitty-frame-{}", std::process::id()));
        let path = dir.join("shitty-quick-frame");
        let frame = QuickFrame { x: -5, y: 10, width: 800, height: 600 };
        save_quick_frame(&path, &frame).unwrap();
        assert_eq!(load_quick_frame(&path).unwrap(), frame);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "x-points=-5\ny-points=10\nwidth-points=800\nheight-points=600\n"
        );
        assert_eq!(
            default_quick_frame_path(Path::new("/a.b/shitty.toml")).unwrap(),
            PathBuf::from("/a.b/shitty-quick-frame")
        );
        assert_eq!(
            default_quick_frame_path(Path::new("noext")).unwrap(),
            PathBuf::from("noext-quick-frame")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn frame_requires_all_four_and_skips_junk() {
        let dir = std::env::temp_dir().join(format!("shitty-frame2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f");
        std::fs::write(&path, "x-points = 1\ny-points=2\nwidth-points=3\n").unwrap();
        assert!(load_quick_frame(&path).is_none()); // height missing
        std::fs::write(
            &path,
            "junk\nx-points=1\ny-points = 2\nwidth-points=3\nheight-points=4\nwidth-points=-9\n",
        )
        .unwrap();
        let f = load_quick_frame(&path).unwrap();
        assert_eq!(f, QuickFrame { x: 1, y: 2, width: 3, height: 4 }); // negative width ignored
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn i64_bounds() {
        assert_eq!(parse_i64("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(parse_i64("9223372036854775807"), Some(i64::MAX));
        assert!(parse_i64("9223372036854775808").is_none());
        assert!(parse_i64("-9223372036854775809").is_none());
        assert!(parse_i64("").is_none());
        assert!(parse_i64("+").is_none());
    }
}
