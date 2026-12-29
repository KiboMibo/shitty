//! Keyboard chord resolution for the Linux app (plan Step 1e).
//!
//! Pure logic: no window or session side effects. The caller applies a
//! [`RemapTable`] first (`Unmapped`/`Chord` feed [`resolve`], `Swallow` is
//! consumed), then dispatches the returned [`Action`]. Gates are read from
//! the live config on every keypress so a config reload retunes the chords.
//!
//! The chord table is the plan's Linux table, which overrides the macOS one.
//! Where a gated pane-focus chord shares a key with an ungated action
//! (`Ctrl+Shift+K` = CommandPalette, `Ctrl+Shift+L` = Clear) the ungated
//! action wins so it stays available regardless of config; pane Up/Right
//! remain reachable through `Alt+Shift+arrows` and Left/Down through
//! `Ctrl+Shift+H/J`.

use std::collections::HashMap;

use iced::keyboard::{Key, Modifiers, key::Named};
use shitty_config::{ShittyConfig, TabBar};

const CTRL: Modifiers = Modifiers::CTRL;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const NONE: Modifiers = Modifiers::NONE;
const CS: Modifiers = Modifiers::CTRL.union(Modifiers::SHIFT);
const ALT_SHIFT: Modifiers = Modifiers::ALT.union(Modifiers::SHIFT);

/// An application action a chord can resolve to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Paste,
    PastePrimary,
    PageUp,
    PageDown,
    IncFontSize,
    DecFontSize,
    ResetFontSize,
    NewWindow,
    NewTab,
    CloseTab,
    SplitVertical,
    SplitHorizontal,
    FocusPaneLeft,
    FocusPaneDown,
    FocusPaneUp,
    FocusPaneRight,
    PrevTab,
    NextTab,
    SelectTab1,
    SelectTab2,
    SelectTab3,
    SelectTab4,
    SelectTab5,
    SelectTab6,
    SelectTab7,
    SelectTab8,
    SelectTab9,
    Clear,
    ToggleSidebar,
    QuickAccess,
    CommandPalette,
    Settings,
    Fullscreen,
    SelectCommandLine,
    UndoCommandLine,
    RedoCommandLine,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    KillLine,
    EraseWord,
}

/// A key press: modifiers plus the logical key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub modifiers: Modifiers,
    pub key: Key,
}

/// Resolve a chord against the live config. `command_line_editable` gates the
/// prompt-editor chords. Remapping is applied by the caller beforehand.
pub fn resolve(
    chord: &Chord,
    config: &ShittyConfig,
    command_line_editable: bool,
) -> Option<Action> {
    let mods = chord.modifiers;
    let tabs = config.tabs;
    let panes = config.panes;
    let sidebar_tabs = tabs && config.tab_bar == TabBar::Sidebar;
    let prompt = config.prompt_editor && command_line_editable;
    let natural = config.natural_editing;
    match &chord.key {
        Key::Named(named) => resolve_named(mods, *named, panes, natural),
        Key::Character(_) => {
            let c = base_char(&chord.key, mods)?;
            resolve_char(mods, c, tabs, panes, sidebar_tabs, prompt)
        }
        Key::Unidentified => None,
    }
}

const SELECT_TABS: [Action; 9] = [
    Action::SelectTab1,
    Action::SelectTab2,
    Action::SelectTab3,
    Action::SelectTab4,
    Action::SelectTab5,
    Action::SelectTab6,
    Action::SelectTab7,
    Action::SelectTab8,
    Action::SelectTab9,
];

fn resolve_char(
    mods: Modifiers,
    c: char,
    tabs: bool,
    panes: bool,
    sidebar_tabs: bool,
    prompt: bool,
) -> Option<Action> {
    // Ungated Clear/CommandPalette are matched before the gated pane-focus
    // row so they are never shadowed (see module docs).
    let action = match c {
        'c' if mods == CS => Action::Copy,
        'v' if mods == CS => Action::Paste,
        'l' if mods == CS => Action::Clear,
        'k' if mods == CS => Action::CommandPalette,
        'n' if mods == CS => Action::NewWindow,
        't' if mods == CS && tabs => Action::NewTab,
        'w' if mods == CS => Action::CloseTab,
        '[' if mods == CS && tabs => Action::PrevTab,
        ']' if mods == CS && tabs => Action::NextTab,
        'd' if mods == CS && panes => Action::SplitVertical,
        'e' | 'o' if mods == CS && panes => Action::SplitHorizontal,
        'h' if mods == CS && panes => Action::FocusPaneLeft,
        'j' if mods == CS && panes => Action::FocusPaneDown,
        'b' if mods == CS && sidebar_tabs => Action::ToggleSidebar,
        'p' if mods == CS => Action::QuickAccess,
        'a' if mods == CS && prompt => Action::SelectCommandLine,
        'z' if mods == CS && prompt => Action::UndoCommandLine,
        'y' if mods == CS && prompt => Action::RedoCommandLine,
        '=' if mods == CS || mods == CTRL => Action::IncFontSize,
        '-' if mods == CTRL => Action::DecFontSize,
        '0' if mods == CTRL => Action::ResetFontSize,
        ',' if mods == CTRL => Action::Settings,
        '1'..='9' if mods == ALT && tabs => SELECT_TABS[(c as u8 - b'1') as usize],
        _ => return None,
    };
    Some(action)
}

fn resolve_named(mods: Modifiers, named: Named, panes: bool, natural: bool) -> Option<Action> {
    let action = match named {
        Named::Insert if mods == SHIFT => Action::PastePrimary,
        Named::PageUp if mods == SHIFT => Action::PageUp,
        Named::PageDown if mods == SHIFT => Action::PageDown,
        Named::F11 if mods == NONE => Action::Fullscreen,
        Named::ArrowLeft if mods == ALT_SHIFT && panes => Action::FocusPaneLeft,
        Named::ArrowDown if mods == ALT_SHIFT && panes => Action::FocusPaneDown,
        Named::ArrowUp if mods == ALT_SHIFT && panes => Action::FocusPaneUp,
        Named::ArrowRight if mods == ALT_SHIFT && panes => Action::FocusPaneRight,
        Named::ArrowLeft if mods == ALT && natural => Action::WordLeft,
        Named::ArrowRight if mods == ALT && natural => Action::WordRight,
        Named::ArrowLeft if mods == CTRL && natural => Action::LineStart,
        Named::ArrowRight if mods == CTRL && natural => Action::LineEnd,
        Named::Backspace if mods == CTRL && natural => Action::KillLine,
        Named::Backspace if mods == ALT && natural => Action::EraseWord,
        _ => return None,
    };
    Some(action)
}

/// The bytes each editing action writes to the pty.
pub fn editing_bytes(action: Action) -> Option<&'static [u8]> {
    Some(match action {
        Action::WordLeft => b"\x1bb",
        Action::WordRight => b"\x1bf",
        Action::LineStart => b"\x01",
        Action::LineEnd => b"\x05",
        Action::KillLine => b"\x15",
        Action::EraseWord => b"\x17",
        Action::Clear => b"\x0c",
        _ => return None,
    })
}

/// Outcome of applying the remap table to a chord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemapResult {
    /// No rule matched; resolve the original chord.
    Unmapped,
    /// A `=none` rule matched; consume the key, do nothing.
    Swallow,
    /// A rule rewrote the chord; resolve the returned one.
    Chord(Chord),
}

/// Normalized key identity used to match remap sources: a folded ASCII
/// character or a named key. Mirrors `input_remap.cpp`'s codepoint/named
/// identity split without depending on the layout-specific codepoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum NormKey {
    Char(char),
    Named(Named),
}

enum Target {
    Drop,
    Chord(Chord),
}

/// Parsed `-remap` rules (`from=to`), ported from `input_remap.cpp`.
pub struct RemapTable {
    map: HashMap<(Modifiers, NormKey), Target>,
}

impl RemapTable {
    /// Parse rules; unparsable ones are ignored and reported as warnings.
    pub fn parse(rules: &[String]) -> (Self, Vec<String>) {
        let mut map = HashMap::new();
        let mut warnings = Vec::new();
        for rule in rules {
            match parse_rule(rule) {
                Some((mods, key, target)) => {
                    map.insert((mods, key), target);
                }
                None => warnings.push(format!("remap: ignoring unparsable rule '{rule}'")),
            }
        }
        (Self { map }, warnings)
    }

    /// Apply the table to an incoming chord (stateless; the caller routes
    /// presses/releases).
    pub fn apply(&self, chord: &Chord) -> RemapResult {
        let key = match &chord.key {
            Key::Named(named) => NormKey::Named(*named),
            Key::Character(_) => match base_char(&chord.key, chord.modifiers) {
                Some(c) => NormKey::Char(c),
                None => return RemapResult::Unmapped,
            },
            Key::Unidentified => return RemapResult::Unmapped,
        };
        match self.map.get(&(chord.modifiers, key)) {
            None => RemapResult::Unmapped,
            Some(Target::Drop) => RemapResult::Swallow,
            Some(Target::Chord(c)) => RemapResult::Chord(c.clone()),
        }
    }
}

fn parse_rule(rule: &str) -> Option<(Modifiers, NormKey, Target)> {
    let (from, into) = rule.split_once('=')?;
    if from.is_empty() || into.is_empty() {
        return None;
    }
    let (mods, key) = parse_chord(from)?;
    let target = parse_target(into)?;
    Some((mods, key, target))
}

fn parse_target(into: &str) -> Option<Target> {
    if into == "none" {
        return Some(Target::Drop);
    }
    let (mods, key) = parse_chord(into)?;
    Some(Target::Chord(Chord {
        modifiers: mods,
        key: to_key(key),
    }))
}

/// Split on `+`; every token but the last is a modifier, the last is a key.
fn parse_chord(text: &str) -> Option<(Modifiers, NormKey)> {
    let parts: Vec<&str> = text.split('+').collect();
    let mut mods = Modifiers::empty();
    for (i, token) in parts.iter().enumerate() {
        if i == parts.len() - 1 {
            return Some((mods, key_token(token)?));
        }
        mods |= modifier_token(token)?;
    }
    None
}

fn modifier_token(token: &str) -> Option<Modifiers> {
    Some(match token {
        "ctrl" | "control" => Modifiers::CTRL,
        "shift" => Modifiers::SHIFT,
        "alt" | "opt" | "option" => Modifiers::ALT,
        "super" | "cmd" | "command" | "meta" => Modifiers::LOGO,
        _ => return None,
    })
}

fn key_token(token: &str) -> Option<NormKey> {
    // One printable ASCII character ( > ' ', < 0x7f ), ASCII-case-folded.
    let bytes = token.as_bytes();
    if bytes.len() == 1 && bytes[0] > b' ' && bytes[0] < 0x7f {
        return Some(NormKey::Char((bytes[0] as char).to_ascii_lowercase()));
    }
    named_key(token)
}

fn to_key(key: NormKey) -> Key {
    match key {
        NormKey::Char(c) => Key::Character(c.to_string().into()),
        NormKey::Named(named) => Key::Named(named),
    }
}

const F_KEYS: [Named; 35] = [
    Named::F1, Named::F2, Named::F3, Named::F4, Named::F5, Named::F6, Named::F7,
    Named::F8, Named::F9, Named::F10, Named::F11, Named::F12, Named::F13, Named::F14,
    Named::F15, Named::F16, Named::F17, Named::F18, Named::F19, Named::F20, Named::F21,
    Named::F22, Named::F23, Named::F24, Named::F25, Named::F26, Named::F27, Named::F28,
    Named::F29, Named::F30, Named::F31, Named::F32, Named::F33, Named::F34, Named::F35,
];

/// Named keys addressable in a remap chord, lowercased `plt::InputKey`
/// spellings mapped onto the keys iced can deliver. Keypad and left/right
/// modifier spellings have no iced `Key` identity (no location in `Chord`),
/// so they are unparsable here and warn like any other unknown name.
fn named_key(token: &str) -> Option<NormKey> {
    let named = match token {
        "escape" => Named::Escape,
        "enter" => Named::Enter,
        "backspace" => Named::Backspace,
        "tab" => Named::Tab,
        "insert" => Named::Insert,
        "delete" => Named::Delete,
        "home" => Named::Home,
        "end" => Named::End,
        "up" => Named::ArrowUp,
        "down" => Named::ArrowDown,
        "left" => Named::ArrowLeft,
        "right" => Named::ArrowRight,
        "pageup" => Named::PageUp,
        "pagedown" => Named::PageDown,
        "clear" => Named::Clear,
        "capslock" => Named::CapsLock,
        "scrolllock" => Named::ScrollLock,
        "numlock" => Named::NumLock,
        "printscreen" => Named::PrintScreen,
        "pause" => Named::Pause,
        "menu" => Named::ContextMenu,
        "mediaplay" => Named::MediaPlay,
        "mediapause" => Named::MediaPause,
        "mediaplaypause" => Named::MediaPlayPause,
        "mediastop" => Named::MediaStop,
        "mediafastforward" => Named::MediaFastForward,
        "mediarewind" => Named::MediaRewind,
        "mediatracknext" => Named::MediaTrackNext,
        "mediatrackprevious" => Named::MediaTrackPrevious,
        "mediarecord" => Named::MediaRecord,
        "volumedown" => Named::AudioVolumeDown,
        "volumeup" => Named::AudioVolumeUp,
        "volumemute" => Named::AudioVolumeMute,
        // iced delivers space as a character, not a named key.
        "space" => return Some(NormKey::Char(' ')),
        _ => {
            let n: usize = token.strip_prefix('f')?.parse().ok()?;
            if !(1..=35).contains(&n) {
                return None;
            }
            return Some(NormKey::Named(F_KEYS[n - 1]));
        }
    };
    Some(NormKey::Named(named))
}

/// The unshifted, ASCII-case-folded character a key press stands for, so a
/// chord keeps matching whether the frontend reports the shifted or base
/// form ("shifted letters match both cases"). Non-ASCII / multi-char keys
/// have no chord identity.
fn base_char(key: &Key, mods: Modifiers) -> Option<char> {
    let Key::Character(s) = key else {
        return None;
    };
    let mut chars = s.chars();
    let c = chars.next()?;
    if chars.next().is_some() || !c.is_ascii() {
        return None;
    }
    if c.is_ascii_alphabetic() {
        return Some(c.to_ascii_lowercase());
    }
    if mods.shift() {
        if let Some(base) = unshift(c) {
            return Some(base);
        }
    }
    Some(c)
}

/// US-layout shifted punctuation back to its base key.
fn unshift(c: char) -> Option<char> {
    Some(match c {
        '+' => '=',
        '_' => '-',
        '{' => '[',
        '}' => ']',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '~' => '`',
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '|' => '\\',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(mods: Modifiers, key: Key) -> Chord {
        Chord { modifiers: mods, key }
    }
    fn chr(mods: Modifiers, c: char) -> Chord {
        ch(mods, Key::Character(c.to_string().into()))
    }
    fn nm(mods: Modifiers, named: Named) -> Chord {
        ch(mods, Key::Named(named))
    }
    fn cs(c: char) -> Chord {
        chr(CS, c)
    }
    fn ctrl(c: char) -> Chord {
        chr(CTRL, c)
    }
    fn alt(c: char) -> Chord {
        chr(ALT, c)
    }

    fn config(tabs: bool, panes: bool, sidebar: bool, prompt: bool, natural: bool) -> ShittyConfig {
        let mut c = ShittyConfig::default();
        c.tabs = tabs;
        c.panes = panes;
        c.tab_bar = if sidebar { TabBar::Sidebar } else { TabBar::Top };
        c.prompt_editor = prompt;
        c.natural_editing = natural;
        c
    }
    fn all_on() -> ShittyConfig {
        config(true, true, true, true, true)
    }
    fn all_off() -> ShittyConfig {
        config(false, false, false, false, false)
    }

    /// (chord, action, gated). Pane Up/Right use Alt+Shift+arrows: the
    /// Ctrl+Shift+K/L spellings are claimed by CommandPalette/Clear.
    fn table() -> Vec<(Chord, Action, bool)> {
        vec![
            (cs('c'), Action::Copy, false),
            (cs('v'), Action::Paste, false),
            (nm(SHIFT, Named::Insert), Action::PastePrimary, false),
            (nm(SHIFT, Named::PageUp), Action::PageUp, false),
            (nm(SHIFT, Named::PageDown), Action::PageDown, false),
            (cs('='), Action::IncFontSize, false),
            (ctrl('='), Action::IncFontSize, false),
            (ctrl('-'), Action::DecFontSize, false),
            (ctrl('0'), Action::ResetFontSize, false),
            (cs('l'), Action::Clear, false),
            (cs('n'), Action::NewWindow, false),
            (cs('t'), Action::NewTab, true),
            (cs('w'), Action::CloseTab, false),
            (cs('['), Action::PrevTab, true),
            (cs(']'), Action::NextTab, true),
            (alt('1'), Action::SelectTab1, true),
            (alt('2'), Action::SelectTab2, true),
            (alt('3'), Action::SelectTab3, true),
            (alt('4'), Action::SelectTab4, true),
            (alt('5'), Action::SelectTab5, true),
            (alt('6'), Action::SelectTab6, true),
            (alt('7'), Action::SelectTab7, true),
            (alt('8'), Action::SelectTab8, true),
            (alt('9'), Action::SelectTab9, true),
            (cs('d'), Action::SplitVertical, true),
            (cs('e'), Action::SplitHorizontal, true),
            (cs('o'), Action::SplitHorizontal, true),
            (cs('h'), Action::FocusPaneLeft, true),
            (cs('j'), Action::FocusPaneDown, true),
            (nm(ALT_SHIFT, Named::ArrowLeft), Action::FocusPaneLeft, true),
            (nm(ALT_SHIFT, Named::ArrowDown), Action::FocusPaneDown, true),
            (nm(ALT_SHIFT, Named::ArrowUp), Action::FocusPaneUp, true),
            (nm(ALT_SHIFT, Named::ArrowRight), Action::FocusPaneRight, true),
            (cs('b'), Action::ToggleSidebar, true),
            (cs('k'), Action::CommandPalette, false),
            (cs('p'), Action::QuickAccess, false),
            (ctrl(','), Action::Settings, false),
            (nm(NONE, Named::F11), Action::Fullscreen, false),
            (cs('a'), Action::SelectCommandLine, true),
            (cs('z'), Action::UndoCommandLine, true),
            (cs('y'), Action::RedoCommandLine, true),
            (nm(ALT, Named::ArrowLeft), Action::WordLeft, true),
            (nm(ALT, Named::ArrowRight), Action::WordRight, true),
            (nm(CTRL, Named::ArrowLeft), Action::LineStart, true),
            (nm(CTRL, Named::ArrowRight), Action::LineEnd, true),
            (nm(CTRL, Named::Backspace), Action::KillLine, true),
            (nm(ALT, Named::Backspace), Action::EraseWord, true),
        ]
    }

    #[test]
    fn gate_fixtures_are_distinct() {
        let on = all_on();
        let off = all_off();
        assert!(on.tabs && !off.tabs);
        assert!(on.panes && !off.panes);
        assert_eq!(on.tab_bar, TabBar::Sidebar);
        assert_eq!(off.tab_bar, TabBar::Top);
        assert!(on.prompt_editor && !off.prompt_editor);
        assert!(on.natural_editing && !off.natural_editing);
        assert!(on.tabs && on.tab_bar == TabBar::Sidebar);
        assert!(!(off.tabs && off.tab_bar == TabBar::Sidebar));
    }

    #[test]
    fn every_chord_resolves_with_gates_on() {
        let cfg = all_on();
        for (chord, action, _) in table() {
            assert_eq!(resolve(&chord, &cfg, true), Some(action), "chord {chord:?}");
        }
    }

    #[test]
    fn gated_chords_return_none_with_gates_off() {
        let cfg = all_off();
        for (chord, action, gated) in table() {
            let expected = if gated { None } else { Some(action) };
            assert_eq!(resolve(&chord, &cfg, false), expected, "chord {chord:?}");
        }
    }

    #[test]
    fn ungated_clear_and_palette_win_shared_pane_chords() {
        let cfg = all_on();
        assert_eq!(resolve(&cs('k'), &cfg, true), Some(Action::CommandPalette));
        assert_eq!(resolve(&cs('l'), &cfg, true), Some(Action::Clear));
        assert_eq!(
            resolve(&nm(ALT_SHIFT, Named::ArrowUp), &cfg, true),
            Some(Action::FocusPaneUp)
        );
        assert_eq!(
            resolve(&nm(ALT_SHIFT, Named::ArrowRight), &cfg, true),
            Some(Action::FocusPaneRight)
        );
    }

    #[test]
    fn shifted_letters_and_punctuation_match() {
        let cfg = all_on();
        assert_eq!(resolve(&cs('C'), &cfg, true), Some(Action::Copy));
        assert_eq!(resolve(&cs('T'), &cfg, true), Some(Action::NewTab));
        assert_eq!(resolve(&cs('D'), &cfg, true), Some(Action::SplitVertical));
        assert_eq!(resolve(&cs('{'), &cfg, true), Some(Action::PrevTab));
        assert_eq!(resolve(&cs('}'), &cfg, true), Some(Action::NextTab));
        assert_eq!(resolve(&cs('+'), &cfg, true), Some(Action::IncFontSize));
    }

    #[test]
    fn prompt_editor_chords_need_editable() {
        let mut cfg = all_on();
        cfg.prompt_editor = true;
        assert_eq!(resolve(&cs('a'), &cfg, true), Some(Action::SelectCommandLine));
        assert_eq!(resolve(&cs('a'), &cfg, false), None);
        cfg.prompt_editor = false;
        assert_eq!(resolve(&cs('a'), &cfg, true), None);
    }

    #[test]
    fn toggle_sidebar_needs_tabs_and_sidebar_bar() {
        let mut cfg = all_on();
        cfg.tab_bar = TabBar::Top;
        assert_eq!(resolve(&cs('b'), &cfg, true), None);
        cfg.tab_bar = TabBar::Sidebar;
        cfg.tabs = false;
        assert_eq!(resolve(&cs('b'), &cfg, true), None);
        cfg.tabs = true;
        assert_eq!(resolve(&cs('b'), &cfg, true), Some(Action::ToggleSidebar));
    }

    #[test]
    fn editing_bytes_are_exact() {
        assert_eq!(editing_bytes(Action::WordLeft), Some(b"\x1bb".as_slice()));
        assert_eq!(editing_bytes(Action::WordRight), Some(b"\x1bf".as_slice()));
        assert_eq!(editing_bytes(Action::LineStart), Some(b"\x01".as_slice()));
        assert_eq!(editing_bytes(Action::LineEnd), Some(b"\x05".as_slice()));
        assert_eq!(editing_bytes(Action::KillLine), Some(b"\x15".as_slice()));
        assert_eq!(editing_bytes(Action::EraseWord), Some(b"\x17".as_slice()));
        assert_eq!(editing_bytes(Action::Clear), Some(b"\x0c".as_slice()));
        assert_eq!(editing_bytes(Action::Copy), None);
    }

    #[test]
    fn remap_swallows_none_target() {
        let (table, warnings) = RemapTable::parse(&["ctrl+shift+t=none".to_string()]);
        assert!(warnings.is_empty());
        assert_eq!(table.apply(&cs('t')), RemapResult::Swallow);
        assert_eq!(table.apply(&cs('T')), RemapResult::Swallow);
    }

    #[test]
    fn remap_redirects_to_chord() {
        let (table, warnings) = RemapTable::parse(&["alt+x=ctrl+shift+n".to_string()]);
        assert!(warnings.is_empty());
        let result = table.apply(&alt('x'));
        assert_eq!(result, RemapResult::Chord(cs('n')));
        if let RemapResult::Chord(chord) = result {
            assert_eq!(resolve(&chord, &all_on(), true), Some(Action::NewWindow));
        }
    }

    #[test]
    fn remap_named_keys() {
        let (table, warnings) = RemapTable::parse(&[
            "alt+enter=ctrl+shift+n".to_string(),
            "ctrl+f5=none".to_string(),
            "shift+pageup=none".to_string(),
        ]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(table.apply(&nm(ALT, Named::Enter)), RemapResult::Chord(cs('n')));
        assert_eq!(table.apply(&nm(CTRL, Named::F5)), RemapResult::Swallow);
        assert_eq!(table.apply(&nm(SHIFT, Named::PageUp)), RemapResult::Swallow);
    }

    #[test]
    fn remap_modifier_aliases() {
        let (table, warnings) = RemapTable::parse(&[
            "control+shift+t=none".to_string(),
            "option+x=meta+shift+n".to_string(),
        ]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(table.apply(&cs('t')), RemapResult::Swallow);
        assert_eq!(
            table.apply(&alt('x')),
            RemapResult::Chord(ch(Modifiers::LOGO | Modifiers::SHIFT, Key::Character("n".to_string().into())))
        );
    }

    #[test]
    fn unparsable_rule_warns_and_is_ignored() {
        let (table, warnings) = RemapTable::parse(&[
            "not-a-rule".to_string(),
            "ctrl+shift+t=none".to_string(),
            "bogus+x=ctrl+y".to_string(),
            "ctrl+shift+t=".to_string(),
        ]);
        assert_eq!(warnings.len(), 3);
        assert_eq!(table.apply(&cs('t')), RemapResult::Swallow);
        assert_eq!(table.apply(&alt('x')), RemapResult::Unmapped);
    }

    #[test]
    fn unmapped_chord_passes_through() {
        let (table, warnings) = RemapTable::parse(&[]);
        assert!(warnings.is_empty());
        assert_eq!(table.apply(&cs('c')), RemapResult::Unmapped);
    }
}
