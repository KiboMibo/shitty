//! Hand-written FFI mirror of `lib/embed/shitty_vt.h` — the pinned C ABI
//! of the shitty VT core. Field order, constants and signatures follow
//! the header exactly; see its comments for semantics.

#![allow(non_camel_case_types)]

use std::ffi::{c_int, c_void};

pub enum shitty_vt {}

/* shitty_vt_cell.attributes bits */
pub const ATTR_BOLD: u32 = 1 << 0;
pub const ATTR_FAINT: u32 = 1 << 1;
pub const ATTR_ITALIC: u32 = 1 << 2;
pub const ATTR_BLINK: u32 = 1 << 3;
pub const ATTR_INVERSE: u32 = 1 << 4;
pub const ATTR_CONCEAL: u32 = 1 << 5;
pub const ATTR_STRIKE: u32 = 1 << 6;
pub const ATTR_OVERLINE: u32 = 1 << 7;
pub const ATTR_SELECTED: u32 = 1 << 8;
pub const ATTR_HYPERLINK: u32 = 1 << 9;

/* shitty_vt_modes() bits */
pub const MODE_ALT_SCREEN: u32 = 1 << 0;
pub const MODE_BRACKETED_PASTE: u32 = 1 << 1;
pub const MODE_APP_CURSOR_KEYS: u32 = 1 << 2;
pub const MODE_APP_KEYPAD: u32 = 1 << 3;
pub const MODE_FOCUS_EVENTS: u32 = 1 << 4;
pub const MODE_AUTO_WRAP: u32 = 1 << 5;
pub const MODE_ORIGIN: u32 = 1 << 6;
pub const MODE_INSERT: u32 = 1 << 7;
pub const MODE_CURSOR_VISIBLE: u32 = 1 << 8;
pub const MODE_SCREEN_REVERSE: u32 = 1 << 9;
pub const MODE_SYNCHRONIZED_OUTPUT: u32 = 1 << 10;
pub const MODE_MOUSE_CLICK: u32 = 1 << 11;
pub const MODE_MOUSE_DRAG: u32 = 1 << 12;
pub const MODE_MOUSE_MOTION: u32 = 1 << 13;
pub const MODE_MOUSE_SGR: u32 = 1 << 14;
pub const MODE_ALTERNATE_SCROLL: u32 = 1 << 15;

/* Color source kinds (low byte) and palette index (high byte). */
pub const COLOR_DEFAULT_FOREGROUND: u16 = 0;
pub const COLOR_DEFAULT_BACKGROUND: u16 = 1;
pub const COLOR_INDEXED: u16 = 2;
pub const COLOR_DIRECT: u16 = 3;

pub const fn color_kind(source: u16) -> u16 {
    source & 0xff
}

pub const fn color_index(source: u16) -> u16 {
    (source >> 8) & 0xff
}

#[repr(C)]
pub struct shitty_vt_cell {
    pub grapheme: *const u32,
    pub grapheme_len: usize,
    pub foreground: u32,
    pub background: u32,
    pub underline_color: u32,
    pub attributes: u16,
    /* 0 none, 1 straight, 2 double, 3 curly, 4 dotted, 5 dashed */
    pub underline_style: u8,
    /* 1 or 2; the continuation of a wide cell is not reported */
    pub width: u8,
    pub foreground_source: u16,
    pub background_source: u16,
    pub underline_source: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct shitty_vt_cursor {
    pub column: u16,
    pub row: u16,
    /* 0 hidden, 1 filled block, 2 hollow block, 3 underline, 4 bar */
    pub style: u8,
    pub visible: u8,
}

pub type shitty_vt_cell_fn =
    Option<unsafe extern "C" fn(*mut c_void, u16, u16, *const shitty_vt_cell)>;

/* The terminal keeps the pointer, not a copy — the struct must outlive it. */
#[repr(C)]
pub struct shitty_vt_callbacks {
    pub user: *mut c_void,
    pub title_changed: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
    pub bell: Option<unsafe extern "C" fn(*mut c_void)>,
    pub damaged: Option<unsafe extern "C" fn(*mut c_void)>,
    pub open_uri: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
    pub clipboard_set: Option<unsafe extern "C" fn(*mut c_void, c_int, *const u8, usize)>,
    pub resize_request: Option<unsafe extern "C" fn(*mut c_void, u16, u16)>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct shitty_vt_memory {
    pub allocated_rows: u32,
    pub capacity_rows: u32,
    pub columns: u32,
    pub cell_size: u32,
    pub cell_bytes: u64,
}

/* Key codes, pinned ABI. PRINTABLE is every character key: the identity
 * travels in the codepoints of the event, not the code. */
pub const KEY_UNKNOWN: u16 = 0;
pub const KEY_PRINTABLE: u16 = 1;
pub const KEY_SPACE: u16 = 2;
pub const KEY_ESCAPE: u16 = 3;
pub const KEY_ENTER: u16 = 4;
pub const KEY_BACKSPACE: u16 = 5;
pub const KEY_TAB: u16 = 6;
pub const KEY_INSERT: u16 = 7;
pub const KEY_DELETE: u16 = 8;
pub const KEY_HOME: u16 = 9;
pub const KEY_END: u16 = 10;
pub const KEY_UP: u16 = 11;
pub const KEY_DOWN: u16 = 12;
pub const KEY_LEFT: u16 = 13;
pub const KEY_RIGHT: u16 = 14;
pub const KEY_PAGE_UP: u16 = 15;
pub const KEY_PAGE_DOWN: u16 = 16;
pub const KEY_CLEAR: u16 = 17;
pub const KEY_F1: u16 = 18;
pub const KEY_F2: u16 = 19;
pub const KEY_F3: u16 = 20;
pub const KEY_F4: u16 = 21;
pub const KEY_F5: u16 = 22;
pub const KEY_F6: u16 = 23;
pub const KEY_F7: u16 = 24;
pub const KEY_F8: u16 = 25;
pub const KEY_F9: u16 = 26;
pub const KEY_F10: u16 = 27;
pub const KEY_F11: u16 = 28;
pub const KEY_F12: u16 = 29;
pub const KEY_F13: u16 = 30;
pub const KEY_F14: u16 = 31;
pub const KEY_F15: u16 = 32;
pub const KEY_F16: u16 = 33;
pub const KEY_F17: u16 = 34;
pub const KEY_F18: u16 = 35;
pub const KEY_F19: u16 = 36;
pub const KEY_F20: u16 = 37;
pub const KEY_F21: u16 = 38;
pub const KEY_F22: u16 = 39;
pub const KEY_F23: u16 = 40;
pub const KEY_F24: u16 = 41;
pub const KEY_F25: u16 = 42;
pub const KEY_F26: u16 = 43;
pub const KEY_F27: u16 = 44;
pub const KEY_F28: u16 = 45;
pub const KEY_F29: u16 = 46;
pub const KEY_F30: u16 = 47;
pub const KEY_F31: u16 = 48;
pub const KEY_F32: u16 = 49;
pub const KEY_F33: u16 = 50;
pub const KEY_F34: u16 = 51;
pub const KEY_F35: u16 = 52;
pub const KEY_KEYPAD_0: u16 = 53;
pub const KEY_KEYPAD_1: u16 = 54;
pub const KEY_KEYPAD_2: u16 = 55;
pub const KEY_KEYPAD_3: u16 = 56;
pub const KEY_KEYPAD_4: u16 = 57;
pub const KEY_KEYPAD_5: u16 = 58;
pub const KEY_KEYPAD_6: u16 = 59;
pub const KEY_KEYPAD_7: u16 = 60;
pub const KEY_KEYPAD_8: u16 = 61;
pub const KEY_KEYPAD_9: u16 = 62;
pub const KEY_KEYPAD_DECIMAL: u16 = 63;
pub const KEY_KEYPAD_DIVIDE: u16 = 64;
pub const KEY_KEYPAD_MULTIPLY: u16 = 65;
pub const KEY_KEYPAD_SUBTRACT: u16 = 66;
pub const KEY_KEYPAD_ADD: u16 = 67;
pub const KEY_KEYPAD_ENTER: u16 = 68;
pub const KEY_KEYPAD_EQUAL: u16 = 69;
pub const KEY_KEYPAD_SEPARATOR: u16 = 70;
pub const KEY_KEYPAD_F1: u16 = 71;
pub const KEY_KEYPAD_F2: u16 = 72;
pub const KEY_KEYPAD_F3: u16 = 73;
pub const KEY_KEYPAD_F4: u16 = 74;
pub const KEY_KEYPAD_INSERT: u16 = 75;
pub const KEY_KEYPAD_DELETE: u16 = 76;
pub const KEY_KEYPAD_UP: u16 = 77;
pub const KEY_KEYPAD_DOWN: u16 = 78;
pub const KEY_KEYPAD_LEFT: u16 = 79;
pub const KEY_KEYPAD_RIGHT: u16 = 80;
pub const KEY_KEYPAD_HOME: u16 = 81;
pub const KEY_KEYPAD_END: u16 = 82;
pub const KEY_KEYPAD_PAGE_UP: u16 = 83;
pub const KEY_KEYPAD_PAGE_DOWN: u16 = 84;
pub const KEY_KEYPAD_BEGIN: u16 = 85;
pub const KEY_KEYPAD_SPACE: u16 = 86;
pub const KEY_KEYPAD_TAB: u16 = 87;
pub const KEY_CAPS_LOCK: u16 = 88;
pub const KEY_SCROLL_LOCK: u16 = 89;
pub const KEY_NUM_LOCK: u16 = 90;
pub const KEY_PRINT_SCREEN: u16 = 91;
pub const KEY_PAUSE: u16 = 92;
pub const KEY_MENU: u16 = 93;
pub const KEY_LEFT_SHIFT: u16 = 94;
pub const KEY_LEFT_CONTROL: u16 = 95;
pub const KEY_LEFT_ALT: u16 = 96;
pub const KEY_LEFT_SUPER: u16 = 97;
pub const KEY_RIGHT_SHIFT: u16 = 98;
pub const KEY_RIGHT_CONTROL: u16 = 99;
pub const KEY_RIGHT_ALT: u16 = 100;
pub const KEY_RIGHT_SUPER: u16 = 101;
pub const KEY_MEDIA_PLAY: u16 = 102;
pub const KEY_MEDIA_PAUSE: u16 = 103;
pub const KEY_MEDIA_PLAY_PAUSE: u16 = 104;
pub const KEY_MEDIA_REVERSE: u16 = 105;
pub const KEY_MEDIA_STOP: u16 = 106;
pub const KEY_MEDIA_FAST_FORWARD: u16 = 107;
pub const KEY_MEDIA_REWIND: u16 = 108;
pub const KEY_MEDIA_TRACK_NEXT: u16 = 109;
pub const KEY_MEDIA_TRACK_PREVIOUS: u16 = 110;
pub const KEY_MEDIA_RECORD: u16 = 111;
pub const KEY_VOLUME_DOWN: u16 = 112;
pub const KEY_VOLUME_UP: u16 = 113;
pub const KEY_VOLUME_MUTE: u16 = 114;
pub const KEY_COUNT: u16 = 115;

/* shitty_vt_key_event.modifiers bits */
pub const MOD_SHIFT: u16 = 1 << 0;
pub const MOD_CONTROL: u16 = 1 << 1;
pub const MOD_ALT: u16 = 1 << 2;
pub const MOD_SUPER: u16 = 1 << 3;
pub const MOD_CAPS_LOCK: u16 = 1 << 4;
pub const MOD_NUM_LOCK: u16 = 1 << 5;
pub const MOD_ALT_GRAPH: u16 = 1 << 6;

/* shitty_vt_key_event.action values */
pub const KEY_PRESS: u8 = 0;
pub const KEY_REPEAT: u8 = 1;
pub const KEY_RELEASE: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct shitty_vt_key_event {
    pub key: u16,
    pub action: u8,
    pub modifiers: u16,
    pub layout_codepoint: u32,
    pub base_codepoint: u32,
    pub shifted_codepoint: u32,
}

/* Mouse buttons. */
pub const MOUSE_LEFT: c_int = 0;
pub const MOUSE_RIGHT: c_int = 1;
pub const MOUSE_MIDDLE: c_int = 2;
pub const MOUSE_AUX1: c_int = 3;
pub const MOUSE_AUX2: c_int = 4;
pub const MOUSE_AUX3: c_int = 5;
pub const MOUSE_AUX4: c_int = 6;
pub const MOUSE_AUX5: c_int = 7;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct shitty_vt_colors {
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub selection_fg: u32,
    pub selection_bg: u32,
}

#[repr(C)]
pub struct shitty_vt_image {
    pub id: u64,
    pub row: u16,
    pub column: u16,
    pub cell_rows: u16,
    pub cell_columns: u16,
    pub width_px: u32,
    pub height_px: u32,
    pub rgba: *const u8,
}

pub type shitty_vt_image_fn = Option<unsafe extern "C" fn(*mut c_void, *const shitty_vt_image)>;

unsafe extern "C" {
    pub fn shitty_vt_new(
        columns: u16,
        rows: u16,
        save_lines: u16,
        callbacks: *const shitty_vt_callbacks,
    ) -> *mut shitty_vt;
    pub fn shitty_vt_free(vt: *mut shitty_vt);
    pub fn shitty_vt_feed(vt: *mut shitty_vt, bytes: *const u8, len: usize);
    pub fn shitty_vt_resize(vt: *mut shitty_vt, columns: u16, rows: u16);
    pub fn shitty_vt_take_replies(vt: *mut shitty_vt, out: *mut u8, cap: usize) -> usize;
    pub fn shitty_vt_each_cell(vt: *mut shitty_vt, f: shitty_vt_cell_fn, user: *mut c_void);
    pub fn shitty_vt_scroll(vt: *mut shitty_vt, rows: i32) -> u32;
    pub fn shitty_vt_scroll_to(vt: *mut shitty_vt, offset: u32) -> u32;
    pub fn shitty_vt_scroll_offset(vt: *const shitty_vt) -> u32;
    pub fn shitty_vt_history_rows(vt: *const shitty_vt) -> u32;
    pub fn shitty_vt_total_rows(vt: *const shitty_vt) -> u32;
    pub fn shitty_vt_memory_usage(vt: *const shitty_vt, out: *mut shitty_vt_memory);
    pub fn shitty_vt_set_save_lines(vt: *mut shitty_vt, save_lines: u16);
    pub fn shitty_vt_row_cells(
        vt: *mut shitty_vt,
        index: u32,
        f: shitty_vt_cell_fn,
        user: *mut c_void,
    );
    pub fn shitty_vt_row_wrap_length(vt: *const shitty_vt, index: u32) -> u16;
    pub fn shitty_vt_cursor_state(vt: *const shitty_vt) -> shitty_vt_cursor;
    pub fn shitty_vt_modes(vt: *const shitty_vt) -> u32;
    pub fn shitty_vt_key(vt: *mut shitty_vt, event: *const shitty_vt_key_event) -> c_int;
    pub fn shitty_vt_text(vt: *mut shitty_vt, codepoint: u32, modifiers: u16) -> c_int;
    pub fn shitty_vt_input_flush(vt: *mut shitty_vt);
    pub fn shitty_vt_mouse_button(
        vt: *mut shitty_vt,
        button: c_int,
        pressed: c_int,
        column: i32,
        row: i32,
        modifiers: u16,
        time: f64,
    ) -> c_int;
    pub fn shitty_vt_mouse_motion(
        vt: *mut shitty_vt,
        column: i32,
        row: i32,
        modifiers: u16,
    ) -> c_int;
    pub fn shitty_vt_mouse_scroll(
        vt: *mut shitty_vt,
        dx: f64,
        dy: f64,
        column: i32,
        row: i32,
        modifiers: u16,
    ) -> c_int;
    pub fn shitty_vt_paste(vt: *mut shitty_vt, bytes: *const u8, len: usize);
    pub fn shitty_vt_focus(vt: *mut shitty_vt, focused: c_int);
    pub fn shitty_vt_select_command_line(vt: *mut shitty_vt) -> c_int;
    pub fn shitty_vt_command_line_undo(vt: *mut shitty_vt, redo: c_int) -> c_int;
    pub fn shitty_vt_command_line_editable(vt: *const shitty_vt) -> c_int;
    pub fn shitty_vt_preedit(
        vt: *mut shitty_vt,
        text: *const u8,
        len: usize,
        cursor_begin: i32,
        cursor_end: i32,
    );
    pub fn shitty_vt_preedit_cells(vt: *mut shitty_vt, f: shitty_vt_cell_fn, user: *mut c_void);
    pub fn shitty_vt_has_selection(vt: *const shitty_vt) -> c_int;
    pub fn shitty_vt_clear_selection(vt: *mut shitty_vt);
    pub fn shitty_vt_cell_hyperlink(
        vt: *const shitty_vt,
        row: u16,
        column: u16,
        out: *mut u8,
        cap: usize,
    ) -> usize;
    pub fn shitty_vt_set_default_colors(vt: *mut shitty_vt, fg: u32, bg: u32, cursor: u32);
    pub fn shitty_vt_set_palette_color(vt: *mut shitty_vt, index: u8, rgb: u32);
    pub fn shitty_vt_colors_get(vt: *const shitty_vt, out: *mut shitty_vt_colors);
    pub fn shitty_vt_row_generation(vt: *const shitty_vt, row: u16) -> u64;
    pub fn shitty_vt_grid_generation(vt: *const shitty_vt) -> u64;
    pub fn shitty_vt_each_image(vt: *const shitty_vt, f: shitty_vt_image_fn, user: *mut c_void);
    pub fn shitty_vt_set_cell_pixel_size(vt: *mut shitty_vt, width_px: u16, height_px: u16);
    pub fn shitty_vt_title(vt: *const shitty_vt, out: *mut u8, cap: usize) -> usize;
}
