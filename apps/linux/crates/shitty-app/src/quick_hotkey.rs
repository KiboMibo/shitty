//! Quick-terminal chord grammar and pure geometry/frame helpers.
//!
//! The chord parser ports `lib/shitty/quick_hotkey_chord.cpp` (the Carbon
//! keycodes are replaced by the canonical key names the XDG portal wants).
//! The geometry helpers live here too — one file for the quick terminal's
//! pure logic: `resolve_geometry` resolves a parsed `quickGeometry` against
//! an output's logical size, `clamp_frame` ports `quickFrameTarget()` from
//! `lib/shitty/quick_frame_store.cpp` for a single monitor at origin (0,0)
//! with no titlebar (the Linux floating quick window has no chrome).
//! Parsing and persistence stay in `shitty_config::quick`.

use shitty_config::quick::{QuickDim, QuickFrame, QuickGeometry};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickChord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
    pub key: String,
}

/// Every accepted key spelling's canonical name. Case-sensitive, exactly
/// like the C++ table: "CTRL+grave" and "ctrl+GRAVE" are not chords.
const KEY_NAMES: &[&str] = &[
    "grave",
    "minus",
    "equal",
    "leftbracket",
    "rightbracket",
    "semicolon",
    "quote",
    "comma",
    "period",
    "slash",
    "backslash",
    "space",
    "tab",
    "escape",
    "enter",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
];

fn canonical_key(token: &str) -> Option<&'static str> {
    // The two aliases the C++ table carries (esc/return) normalize to the
    // canonical name so the portal trigger never emits a non-keysym spelling.
    let token = match token {
        "esc" => "escape",
        "return" => "enter",
        _ => token,
    };
    KEY_NAMES.iter().copied().find(|&name| name == token)
}

/// "mod+mod+…+key": every token but the last is a modifier keyword, the
/// last one is the key. A bare key parses with all modifiers false — the
/// grammar itself does not reject it; `portal_trigger` is where a
/// modifier-less chord is refused (parity with the S1 caller check).
pub fn parse(text: &str) -> Option<QuickChord> {
    let mut chord = QuickChord {
        ctrl: false,
        shift: false,
        alt: false,
        super_key: false,
        key: String::new(),
    };
    let mut tokens = text.split('+').peekable();
    while let Some(token) = tokens.next() {
        if tokens.peek().is_some() {
            match token {
                "ctrl" | "control" => chord.ctrl = true,
                "shift" => chord.shift = true,
                "alt" | "opt" | "option" => chord.alt = true,
                "super" | "cmd" | "command" | "meta" => chord.super_key = true,
                _ => return None,
            }
        } else {
            chord.key = canonical_key(token)?.to_string();
            return Some(chord);
        }
    }
    None
}

/// XDG portal trigger string, e.g. "CTRL+grave". None when the chord has
/// no modifier — a bare-key global hotkey is refused by the caller.
pub fn portal_trigger(chord: &QuickChord) -> Option<String> {
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if chord.ctrl {
        parts.push("CTRL");
    }
    if chord.shift {
        parts.push("SHIFT");
    }
    if chord.alt {
        parts.push("ALT");
    }
    if chord.super_key {
        parts.push("SUPER");
    }
    if parts.is_empty() {
        return None;
    }
    parts.push(&chord.key);
    Some(parts.join("+"))
}

/// One geometry component against an output extent: percent scales the
/// extent (integer floor), absolute passes through.
fn extent(dim: QuickDim, output: u32) -> u32 {
    if dim.percent {
        (output as u64 * dim.value as u64 / 100) as u32
    } else {
        dim.value
    }
}

/// Resolve `quickGeometry` against an output's logical size in pixels,
/// top-left origin (y counts from the top). Size is clamped into the
/// output (floor 1), position so the whole window stays on it.
pub fn resolve_geometry(geometry: &QuickGeometry, output: (u32, u32)) -> QuickFrame {
    let (ow, oh) = (output.0.max(1), output.1.max(1));
    let width = extent(geometry.width, ow).clamp(1, ow);
    let height = extent(geometry.height, oh).clamp(1, oh);
    let x = extent(geometry.x, ow).min(ow - width);
    let y = extent(geometry.y, oh).min(oh - height);
    QuickFrame { x: x as i32, y: y as i32, width, height }
}

/// Clamp a remembered frame to a monitor at origin (0,0): size into the
/// monitor (floor 1), then position computed from the clamped size so a
/// stale off-screen placement comes back fully visible.
pub fn clamp_frame(frame: &QuickFrame, monitor: (u32, u32)) -> QuickFrame {
    let (mw, mh) = (monitor.0.max(1), monitor.1.max(1));
    let width = frame.width.max(1).min(mw);
    let height = frame.height.max(1).min(mh);
    let x = frame.x.max(0).min((mw - width) as i32);
    let y = frame.y.max(0).min((mh - height) as i32);
    QuickFrame { x, y, width, height }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shitty_config::quick::{load_quick_frame, parse_quick_geometry, save_quick_frame};

    fn chord(ctrl: bool, shift: bool, alt: bool, super_key: bool, key: &str) -> QuickChord {
        QuickChord { ctrl, shift, alt, super_key, key: key.to_string() }
    }

    #[test]
    fn default_chord_parses_to_ctrl_grave() {
        assert_eq!(parse("ctrl+grave"), Some(chord(true, false, false, false, "grave")));
    }

    #[test]
    fn multiple_modifiers_and_named_key_parse() {
        assert_eq!(parse("cmd+shift+t"), Some(chord(false, true, false, true, "t")));
        let all = parse("ctrl+alt+shift+super+f12").unwrap();
        // Premise: all four flags really set and the key non-empty, so the
        // trigger assertion below cannot pass on a degenerate chord.
        assert!(all.ctrl && all.shift && all.alt && all.super_key && !all.key.is_empty());
        assert_eq!(all, chord(true, true, true, true, "f12"));
    }

    #[test]
    fn modifier_aliases_parse() {
        assert_eq!(parse("control+grave"), Some(chord(true, false, false, false, "grave")));
        assert_eq!(parse("opt+a"), Some(chord(false, false, true, false, "a")));
        assert_eq!(parse("option+a"), Some(chord(false, false, true, false, "a")));
        assert_eq!(parse("command+1"), Some(chord(false, false, false, true, "1")));
        assert_eq!(parse("meta+1"), Some(chord(false, false, false, true, "1")));
    }

    #[test]
    fn key_aliases_normalize_to_canonical_names() {
        assert_eq!(parse("ctrl+esc"), Some(chord(true, false, false, false, "escape")));
        assert_eq!(parse("ctrl+return"), Some(chord(true, false, false, false, "enter")));
    }

    #[test]
    fn chord_is_case_sensitive() {
        // Each half checked with the other half spelled correctly, so a
        // case laxity introduced on either side alone is caught.
        assert_eq!(parse("CTRL+grave"), None);
        assert_eq!(parse("ctrl+GRAVE"), None);
    }

    #[test]
    fn unknown_modifier_is_rejected() {
        assert_eq!(parse("foo+grave"), None);
    }

    #[test]
    fn unknown_key_name_is_rejected() {
        assert_eq!(parse("ctrl+nonsense"), None);
    }

    #[test]
    fn empty_string_is_rejected() {
        assert_eq!(parse(""), None);
    }

    #[test]
    fn modifiers_without_a_trailing_key_are_rejected() {
        assert_eq!(parse("ctrl+shift"), None);
    }

    #[test]
    fn trailing_plus_with_no_key_is_rejected() {
        assert_eq!(parse("ctrl+"), None);
    }

    #[test]
    fn garbage_is_rejected() {
        assert_eq!(parse("!!!garbage!!!"), None);
        assert_eq!(parse("ctrl++grave"), None);
        assert_eq!(parse("+grave"), None);
    }

    #[test]
    fn bare_key_parses_with_zero_modifiers_and_portal_refuses_it() {
        // The load-bearing S1 case: the grammar accepts a bare key, and
        // zero modifiers is exactly the signal the portal caller refuses.
        let bare = parse("grave").unwrap();
        assert_eq!(bare, chord(false, false, false, false, "grave"));
        assert_eq!(portal_trigger(&bare), None);
    }

    #[test]
    fn portal_trigger_exact_strings() {
        let grave = parse("ctrl+grave").unwrap();
        let space = parse("ctrl+shift+space").unwrap();
        assert_ne!(grave.key, space.key);
        assert_eq!(portal_trigger(&grave).as_deref(), Some("CTRL+grave"));
        assert_eq!(portal_trigger(&space).as_deref(), Some("CTRL+SHIFT+space"));
        let all = parse("alt+cmd+ctrl+shift+f12").unwrap();
        assert_eq!(portal_trigger(&all).as_deref(), Some("CTRL+SHIFT+ALT+SUPER+f12"));
        assert_eq!(portal_trigger(&parse("super+1").unwrap()).as_deref(), Some("SUPER+1"));
        assert_eq!(portal_trigger(&parse("alt+return").unwrap()).as_deref(), Some("ALT+enter"));
    }

    #[test]
    fn resolve_mixed_percent_and_absolute() {
        let geometry = parse_quick_geometry("50%x800+10%+20").unwrap();
        // Premise: the percent/absolute split differs per axis, so a
        // handler that treats every dim the same cannot pass, and the
        // output extents differ so an x/y or w/h swap is caught.
        assert!(geometry.width.percent && !geometry.height.percent);
        assert!(geometry.x.percent && !geometry.y.percent);
        let output = (1920u32, 1080u32);
        assert_ne!(output.0, output.1);
        assert_eq!(
            resolve_geometry(&geometry, output),
            QuickFrame { x: 192, y: 20, width: 960, height: 800 }
        );
    }

    #[test]
    fn resolve_absolute_geometry_passes_through() {
        let geometry = parse_quick_geometry("800x600+100+50").unwrap();
        assert!(!geometry.width.percent && !geometry.x.percent);
        assert_eq!(
            resolve_geometry(&geometry, (1920, 1080)),
            QuickFrame { x: 100, y: 50, width: 800, height: 600 }
        );
    }

    #[test]
    fn resolve_clamps_oversize_and_offscreen_position() {
        let geometry = parse_quick_geometry("5000x3000+5000+5000").unwrap();
        // Premise: every requested quantity really exceeds the output,
        // so the clamp is exercised on all four fields, not just some.
        assert!(geometry.width.value > 1920 && geometry.height.value > 1080);
        assert!(geometry.x.value > 1920 && geometry.y.value > 1080);
        assert_eq!(
            resolve_geometry(&geometry, (1920, 1080)),
            QuickFrame { x: 0, y: 0, width: 1920, height: 1080 }
        );
        // Position clamps against the clamped size, not the requested one.
        let geometry = parse_quick_geometry("800x600+5000+5000").unwrap();
        assert_eq!(
            resolve_geometry(&geometry, (1920, 1080)),
            QuickFrame { x: 1120, y: 480, width: 800, height: 600 }
        );
    }

    #[test]
    fn resolve_percent_floors_and_hundred_fills() {
        let geometry = parse_quick_geometry("33%x100%+0+0").unwrap();
        assert!(geometry.width.percent && geometry.height.percent);
        assert_eq!(
            resolve_geometry(&geometry, (1001, 1001)),
            QuickFrame { x: 0, y: 0, width: 330, height: 1001 }
        );
    }

    #[test]
    fn resolve_degenerate_output_floors_to_one() {
        let geometry = parse_quick_geometry("90%x75%+5%+10%").unwrap();
        assert_eq!(
            resolve_geometry(&geometry, (0, 0)),
            QuickFrame { x: 0, y: 0, width: 1, height: 1 }
        );
    }

    #[test]
    fn frame_round_trips_through_the_config_store() {
        let path = std::env::temp_dir().join(format!("shitty-qhk-frame-{}.toml", std::process::id()));
        let frame = QuickFrame { x: 123, y: -45, width: 800, height: 600 };
        // Premise: the fields are distinct and non-zero, so a store that
        // drops or swaps one cannot round-trip to the same value.
        assert!(frame.x != frame.y && frame.width != frame.height && frame.width > 0);
        save_quick_frame(&path, &frame).unwrap();
        assert_eq!(load_quick_frame(&path), Some(frame));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn clamp_frame_to_a_smaller_monitor() {
        let frame = QuickFrame { x: 1500, y: 900, width: 800, height: 600 };
        // Premise: the saved origin really is off the smaller monitor on
        // both axes while the size still fits, so only position clamps.
        assert!(frame.x > 1280 - frame.width as i32 && frame.y > 720 - frame.height as i32);
        assert!(frame.width < 1280 && frame.height < 720);
        assert_eq!(
            clamp_frame(&frame, (1280, 720)),
            QuickFrame { x: 480, y: 120, width: 800, height: 600 }
        );
    }

    #[test]
    fn clamp_frame_negative_origin_and_oversize() {
        let frame = QuickFrame { x: -50, y: -60, width: 4000, height: 3000 };
        assert!(frame.x < 0 && frame.y < 0 && frame.x != frame.y);
        assert_eq!(
            clamp_frame(&frame, (1920, 1080)),
            QuickFrame { x: 0, y: 0, width: 1920, height: 1080 }
        );
    }

    #[test]
    fn clamp_frame_fits_verbatim_and_floors_degenerate() {
        let frame = QuickFrame { x: 100, y: 50, width: 800, height: 600 };
        assert_eq!(clamp_frame(&frame, (1920, 1080)), frame);
        assert_eq!(
            clamp_frame(&QuickFrame { x: 7, y: 9, width: 0, height: 0 }, (1920, 1080)),
            QuickFrame { x: 7, y: 9, width: 1, height: 1 }
        );
        assert_eq!(
            clamp_frame(&frame, (0, 0)),
            QuickFrame { x: 0, y: 0, width: 1, height: 1 }
        );
    }
}
