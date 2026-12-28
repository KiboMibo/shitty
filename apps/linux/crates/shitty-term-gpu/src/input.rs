//! Translate iced events into VT input. Everything goes through
//! `Session::with_core`, which drains terminal replies into the pty.
//!
//! iced's mouse events carry neither position nor modifiers, so the caller
//! keeps an [`InputState`] tracking the last cursor position and the live
//! modifier mask (updated from keyboard events).

use std::time::Instant;

use iced::advanced::input_method::Event as ImEvent;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Location, Modifiers};
use iced::mouse::{Button, ScrollDelta};
use iced::{Event, Point, Rectangle, window};
use shitty_vt::ffi;
use shitty_vt::{KeyEvent, Session};

use crate::metrics::{CellMetrics, cell_at};

/// Per-terminal input tracking the caller owns.
#[derive(Debug, Default)]
pub struct InputState {
    pub cursor: Option<Point>,
    pub modifiers: u16,
}

/// Handle one event; `true` when consumed.
pub fn handle_event(
    session: &Session,
    state: &mut InputState,
    event: &Event,
    bounds: Rectangle,
    m: CellMetrics,
    epoch: Instant,
) -> bool {
    match event {
        Event::Keyboard(keyboard) => handle_keyboard(session, state, keyboard),
        Event::Mouse(mouse) => handle_mouse(session, state, mouse, bounds, m, epoch),
        Event::InputMethod(im) => handle_input_method(session, im),
        Event::Window(window::Event::FileDropped(path)) => {
            let text = path.to_string_lossy();
            let quoted = shitty_config::bookmarks::shell_command_line(&[text.as_ref()]);
            session.with_core(|vt| vt.paste(quoted.as_bytes()));
            true
        }
        _ => false,
    }
}

fn handle_keyboard(session: &Session, state: &mut InputState, event: &iced::keyboard::Event) -> bool {
    use iced::keyboard::Event;
    match event {
        Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
            text,
            repeat,
        } => {
            state.modifiers = map_modifiers(*modifiers);
            let ev = KeyEvent {
                key: map_key(key, physical_key, *location),
                action: if *repeat { ffi::KEY_REPEAT } else { ffi::KEY_PRESS },
                modifiers: state.modifiers,
                layout_codepoint: codepoint(key),
                base_codepoint: key.to_latin(*physical_key).map(u32::from).unwrap_or(0),
                shifted_codepoint: codepoint(modified_key),
            };
            let mods = state.modifiers;
            session.with_core(|vt| {
                vt.key(&ev);
                if let Some(text) = text {
                    for c in text.chars() {
                        vt.text(c, mods);
                    }
                }
                vt.input_flush();
            });
            true
        }
        Event::KeyReleased {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
        } => {
            state.modifiers = map_modifiers(*modifiers);
            let ev = KeyEvent {
                key: map_key(key, physical_key, *location),
                action: ffi::KEY_RELEASE,
                modifiers: state.modifiers,
                layout_codepoint: codepoint(key),
                base_codepoint: key.to_latin(*physical_key).map(u32::from).unwrap_or(0),
                shifted_codepoint: codepoint(modified_key),
            };
            session.with_core(|vt| {
                vt.key(&ev);
                vt.input_flush();
            });
            true
        }
        Event::ModifiersChanged(modifiers) => {
            state.modifiers = map_modifiers(*modifiers);
            false
        }
    }
}

fn handle_mouse(
    session: &Session,
    state: &mut InputState,
    event: &iced::mouse::Event,
    bounds: Rectangle,
    m: CellMetrics,
    epoch: Instant,
) -> bool {
    use iced::mouse::Event;
    match event {
        Event::CursorMoved { position } => {
            state.cursor = Some(*position);
            let (col, row) = cell_at(bounds, m, *position);
            let mods = state.modifiers;
            session.with_core(|vt| vt.mouse_motion(col, row, mods));
            true
        }
        Event::CursorLeft => {
            state.cursor = None;
            let mods = state.modifiers;
            session.with_core(|vt| vt.mouse_motion(-1, -1, mods));
            true
        }
        Event::ButtonPressed(button) => button_event(session, state, *button, true, bounds, m, epoch),
        Event::ButtonReleased(button) => {
            button_event(session, state, *button, false, bounds, m, epoch)
        }
        Event::WheelScrolled { delta } => {
            let Some(pos) = state.cursor else {
                return false;
            };
            let (col, row) = cell_at(bounds, m, pos);
            // iced positive y = down; the C ABI positive = up: negate.
            let (dx, dy) = match delta {
                ScrollDelta::Lines { x, y } => (f64::from(*x), -f64::from(*y)),
                ScrollDelta::Pixels { x, y } => (
                    f64::from(*x) / f64::from(m.width),
                    -f64::from(*y) / f64::from(m.height),
                ),
            };
            let mods = state.modifiers;
            session.with_core(|vt| vt.mouse_scroll(dx, dy, col, row, mods));
            true
        }
        Event::CursorEntered => false,
    }
}

fn button_event(
    session: &Session,
    state: &InputState,
    button: Button,
    pressed: bool,
    bounds: Rectangle,
    m: CellMetrics,
    epoch: Instant,
) -> bool {
    let Some(pos) = state.cursor else {
        return false;
    };
    let (col, row) = cell_at(bounds, m, pos);
    let button = map_button(button);
    let time = epoch.elapsed().as_secs_f64();
    let mods = state.modifiers;
    session.with_core(|vt| vt.mouse_button(button, pressed, col, row, mods, time));
    true
}

fn handle_input_method(session: &Session, event: &ImEvent) -> bool {
    match event {
        ImEvent::Preedit(content, selection) => {
            let (begin, end) = match selection {
                Some(range) => (range.start as i32, range.end as i32),
                None => (-1, -1),
            };
            session.with_core(|vt| vt.preedit(content, begin, end));
            true
        }
        ImEvent::Commit(text) => {
            session.with_core(|vt| {
                for c in text.chars() {
                    vt.text(c, 0);
                }
                vt.input_flush();
            });
            true
        }
        ImEvent::Closed => {
            session.with_core(|vt| vt.preedit("", -1, -1));
            true
        }
        ImEvent::Opened => false,
    }
}

fn codepoint(key: &Key) -> u32 {
    match key.as_ref() {
        Key::Character(s) => s.chars().next().map(u32::from).unwrap_or(0),
        _ => 0,
    }
}

fn map_button(button: Button) -> i32 {
    match button {
        Button::Left => ffi::MOUSE_LEFT,
        Button::Right => ffi::MOUSE_RIGHT,
        Button::Middle => ffi::MOUSE_MIDDLE,
        Button::Back => ffi::MOUSE_AUX1,
        Button::Forward => ffi::MOUSE_AUX2,
        Button::Other(n) => (3 + i32::from(n) - 1).min(ffi::MOUSE_AUX5),
    }
}

/// Logical key + physical location → the C ABI key code.
pub fn map_key(key: &Key, physical: &Physical, location: Location) -> u16 {
    if let Physical::Code(code) = physical {
        let keypad = match code {
            Code::Numpad0 => ffi::KEY_KEYPAD_0,
            Code::Numpad1 => ffi::KEY_KEYPAD_1,
            Code::Numpad2 => ffi::KEY_KEYPAD_2,
            Code::Numpad3 => ffi::KEY_KEYPAD_3,
            Code::Numpad4 => ffi::KEY_KEYPAD_4,
            Code::Numpad5 => ffi::KEY_KEYPAD_5,
            Code::Numpad6 => ffi::KEY_KEYPAD_6,
            Code::Numpad7 => ffi::KEY_KEYPAD_7,
            Code::Numpad8 => ffi::KEY_KEYPAD_8,
            Code::Numpad9 => ffi::KEY_KEYPAD_9,
            Code::NumpadDecimal => ffi::KEY_KEYPAD_DECIMAL,
            Code::NumpadDivide => ffi::KEY_KEYPAD_DIVIDE,
            Code::NumpadMultiply => ffi::KEY_KEYPAD_MULTIPLY,
            Code::NumpadSubtract => ffi::KEY_KEYPAD_SUBTRACT,
            Code::NumpadAdd => ffi::KEY_KEYPAD_ADD,
            Code::NumpadEnter => ffi::KEY_KEYPAD_ENTER,
            Code::NumpadEqual => ffi::KEY_KEYPAD_EQUAL,
            Code::NumpadComma => ffi::KEY_KEYPAD_SEPARATOR,
            _ => ffi::KEY_UNKNOWN,
        };
        if keypad != ffi::KEY_UNKNOWN {
            return keypad;
        }
    }
    match key.as_ref() {
        Key::Named(named) => map_named(named, location),
        Key::Character(" ") => ffi::KEY_SPACE,
        Key::Character(_) => ffi::KEY_PRINTABLE,
        Key::Unidentified => ffi::KEY_UNKNOWN,
    }
}

fn map_named(named: Named, location: Location) -> u16 {
    let right = location == Location::Right;
    match named {
        Named::Escape => ffi::KEY_ESCAPE,
        Named::Enter => ffi::KEY_ENTER,
        Named::Backspace => ffi::KEY_BACKSPACE,
        Named::Tab => ffi::KEY_TAB,
        Named::Insert => ffi::KEY_INSERT,
        Named::Delete => ffi::KEY_DELETE,
        Named::Home => ffi::KEY_HOME,
        Named::End => ffi::KEY_END,
        Named::ArrowUp => ffi::KEY_UP,
        Named::ArrowDown => ffi::KEY_DOWN,
        Named::ArrowLeft => ffi::KEY_LEFT,
        Named::ArrowRight => ffi::KEY_RIGHT,
        Named::PageUp => ffi::KEY_PAGE_UP,
        Named::PageDown => ffi::KEY_PAGE_DOWN,
        Named::Clear => ffi::KEY_CLEAR,
        Named::Space => ffi::KEY_SPACE,
        Named::F1 => ffi::KEY_F1,
        Named::F2 => ffi::KEY_F2,
        Named::F3 => ffi::KEY_F3,
        Named::F4 => ffi::KEY_F4,
        Named::F5 => ffi::KEY_F5,
        Named::F6 => ffi::KEY_F6,
        Named::F7 => ffi::KEY_F7,
        Named::F8 => ffi::KEY_F8,
        Named::F9 => ffi::KEY_F9,
        Named::F10 => ffi::KEY_F10,
        Named::F11 => ffi::KEY_F11,
        Named::F12 => ffi::KEY_F12,
        Named::F13 => ffi::KEY_F13,
        Named::F14 => ffi::KEY_F14,
        Named::F15 => ffi::KEY_F15,
        Named::F16 => ffi::KEY_F16,
        Named::F17 => ffi::KEY_F17,
        Named::F18 => ffi::KEY_F18,
        Named::F19 => ffi::KEY_F19,
        Named::F20 => ffi::KEY_F20,
        Named::F21 => ffi::KEY_F21,
        Named::F22 => ffi::KEY_F22,
        Named::F23 => ffi::KEY_F23,
        Named::F24 => ffi::KEY_F24,
        Named::F25 => ffi::KEY_F25,
        Named::F26 => ffi::KEY_F26,
        Named::F27 => ffi::KEY_F27,
        Named::F28 => ffi::KEY_F28,
        Named::F29 => ffi::KEY_F29,
        Named::F30 => ffi::KEY_F30,
        Named::F31 => ffi::KEY_F31,
        Named::F32 => ffi::KEY_F32,
        Named::F33 => ffi::KEY_F33,
        Named::F34 => ffi::KEY_F34,
        Named::F35 => ffi::KEY_F35,
        Named::CapsLock => ffi::KEY_CAPS_LOCK,
        Named::ScrollLock => ffi::KEY_SCROLL_LOCK,
        Named::NumLock => ffi::KEY_NUM_LOCK,
        Named::PrintScreen => ffi::KEY_PRINT_SCREEN,
        Named::Pause => ffi::KEY_PAUSE,
        Named::ContextMenu => ffi::KEY_MENU,
        Named::Shift => {
            if right { ffi::KEY_RIGHT_SHIFT } else { ffi::KEY_LEFT_SHIFT }
        }
        Named::Control => {
            if right { ffi::KEY_RIGHT_CONTROL } else { ffi::KEY_LEFT_CONTROL }
        }
        Named::Alt => {
            if right { ffi::KEY_RIGHT_ALT } else { ffi::KEY_LEFT_ALT }
        }
        Named::Super | Named::Meta => {
            if right { ffi::KEY_RIGHT_SUPER } else { ffi::KEY_LEFT_SUPER }
        }
        Named::MediaPlay => ffi::KEY_MEDIA_PLAY,
        Named::MediaPause => ffi::KEY_MEDIA_PAUSE,
        Named::MediaPlayPause => ffi::KEY_MEDIA_PLAY_PAUSE,
        Named::MediaStop => ffi::KEY_MEDIA_STOP,
        Named::MediaFastForward => ffi::KEY_MEDIA_FAST_FORWARD,
        Named::MediaRewind => ffi::KEY_MEDIA_REWIND,
        Named::MediaTrackNext => ffi::KEY_MEDIA_TRACK_NEXT,
        Named::MediaTrackPrevious => ffi::KEY_MEDIA_TRACK_PREVIOUS,
        Named::MediaRecord => ffi::KEY_MEDIA_RECORD,
        Named::AudioVolumeDown => ffi::KEY_VOLUME_DOWN,
        Named::AudioVolumeUp => ffi::KEY_VOLUME_UP,
        Named::AudioVolumeMute => ffi::KEY_VOLUME_MUTE,
        _ => ffi::KEY_UNKNOWN,
    }
}

/// iced modifier mask → the C ABI modifier bits.
pub fn map_modifiers(m: Modifiers) -> u16 {
    let mut out = 0;
    if m.shift() {
        out |= ffi::MOD_SHIFT;
    }
    if m.control() {
        out |= ffi::MOD_CONTROL;
    }
    if m.alt() {
        out |= ffi::MOD_ALT;
    }
    if m.logo() {
        out |= ffi::MOD_SUPER;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_key_named_and_character() {
        assert_eq!(
            map_key(
                &Key::Named(Named::ArrowLeft),
                &Physical::Code(Code::ArrowLeft),
                Location::Standard
            ),
            13
        );
        assert_eq!(
            map_key(&Key::Named(Named::F5), &Physical::Code(Code::F5), Location::Standard),
            22
        );
        assert_eq!(
            map_key(
                &Key::Character("a".into()),
                &Physical::Code(Code::KeyA),
                Location::Standard
            ),
            1
        );
        assert_eq!(
            map_key(
                &Key::Character(" ".into()),
                &Physical::Code(Code::Space),
                Location::Standard
            ),
            2
        );
    }

    #[test]
    fn map_key_keypad_and_sides() {
        assert_eq!(
            map_key(
                &Key::Named(Named::Enter),
                &Physical::Code(Code::NumpadEnter),
                Location::Numpad
            ),
            ffi::KEY_KEYPAD_ENTER
        );
        assert_eq!(
            map_key(
                &Key::Named(Named::Shift),
                &Physical::Code(Code::ShiftRight),
                Location::Right
            ),
            ffi::KEY_RIGHT_SHIFT
        );
        assert_eq!(
            map_key(
                &Key::Named(Named::Shift),
                &Physical::Code(Code::ShiftLeft),
                Location::Left
            ),
            ffi::KEY_LEFT_SHIFT
        );
    }

    #[test]
    fn map_modifiers_bits() {
        assert_eq!(map_modifiers(Modifiers::CTRL | Modifiers::SHIFT), 3);
        assert_eq!(map_modifiers(Modifiers::ALT), ffi::MOD_ALT);
        assert_eq!(map_modifiers(Modifiers::LOGO), ffi::MOD_SUPER);
        assert_eq!(map_modifiers(Modifiers::NONE), 0);
    }

    #[test]
    fn map_button_codes() {
        assert_eq!(map_button(Button::Left), 0);
        assert_eq!(map_button(Button::Right), 1);
        assert_eq!(map_button(Button::Middle), 2);
        assert_eq!(map_button(Button::Other(1)), 3);
        assert_eq!(map_button(Button::Other(99)), 7);
    }
}
