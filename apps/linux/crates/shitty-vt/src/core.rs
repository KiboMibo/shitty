//! Safe owner of one `shitty_vt`. The C side keeps the callbacks pointer,
//! so the callbacks struct lives in a `Box<Inner>` at a stable address.
//! Callbacks fire on the thread that feeds the terminal; they only push
//! into a mutex-guarded queue, drained by `take_events`.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr;
use std::slice;
use std::sync::Mutex;

use crate::ffi;

/// What the terminal asked of its embedder since the last drain.
#[derive(Clone, Debug)]
pub enum VtEvent {
    TitleChanged(String),
    Bell,
    Damaged,
    OpenUri(String),
    ClipboardSet { clipboard: i32, bytes: Vec<u8> },
    ResizeRequest { columns: u16, rows: u16 },
}

/// One resolved color. The C ABI packs it as `0x00BBGGRR`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn from_resolved(value: u32) -> Rgb {
        Rgb(
            (value & 0xff) as u8,
            ((value >> 8) & 0xff) as u8,
            ((value >> 16) & 0xff) as u8,
        )
    }

    pub const fn to_resolved(self) -> u32 {
        self.0 as u32 | (self.1 as u32) << 8 | (self.2 as u32) << 16
    }
}

/// Where a resolved color came from, before the palette resolved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorSource {
    DefaultForeground,
    DefaultBackground,
    Indexed(u8),
    Direct,
}

impl ColorSource {
    fn decode(source: u16) -> ColorSource {
        match ffi::color_kind(source) {
            ffi::COLOR_DEFAULT_FOREGROUND => ColorSource::DefaultForeground,
            ffi::COLOR_DEFAULT_BACKGROUND => ColorSource::DefaultBackground,
            ffi::COLOR_INDEXED => ColorSource::Indexed(ffi::color_index(source) as u8),
            _ => ColorSource::Direct,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub text: String,
    pub foreground: Rgb,
    pub background: Rgb,
    pub underline_color: Rgb,
    pub attributes: u16,
    /// 0 none, 1 straight, 2 double, 3 curly, 4 dotted, 5 dashed
    pub underline_style: u8,
    /// 1 or 2; wide-cell continuations are not reported
    pub width: u8,
    pub foreground_source: ColorSource,
    pub background_source: ColorSource,
    pub underline_source: ColorSource,
}

impl Cell {
    pub fn is_selected(&self) -> bool {
        self.attributes as u32 & ffi::ATTR_SELECTED != 0
    }
    pub fn is_hyperlink(&self) -> bool {
        self.attributes as u32 & ffi::ATTR_HYPERLINK != 0
    }
    pub fn is_bold(&self) -> bool {
        self.attributes as u32 & ffi::ATTR_BOLD != 0
    }
    pub fn is_inverse(&self) -> bool {
        self.attributes as u32 & ffi::ATTR_INVERSE != 0
    }
    pub fn is_conceal(&self) -> bool {
        self.attributes as u32 & ffi::ATTR_CONCEAL != 0
    }
    pub fn is_faint(&self) -> bool {
        self.attributes as u32 & ffi::ATTR_FAINT != 0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CursorState {
    pub column: u16,
    /// A row of the current view; at or past `rows` while scrolled back.
    pub row: u16,
    /// 0 hidden, 1 filled block, 2 hollow block, 3 underline, 4 bar
    pub style: u8,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct KeyEvent {
    pub key: u16,
    pub action: u8,
    pub modifiers: u16,
    pub layout_codepoint: u32,
    pub base_codepoint: u32,
    pub shifted_codepoint: u32,
}

#[derive(Clone, Debug)]
pub struct SixelImage {
    /// Content hash: identical pixels hash identically across frames.
    pub id: u64,
    pub row: u16,
    pub column: u16,
    pub cell_rows: u16,
    pub cell_columns: u16,
    pub width_px: u32,
    pub height_px: u32,
    /// Straight (non-premultiplied) RGBA, `width_px * height_px * 4`.
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct PreeditCell {
    pub row: u16,
    pub column: u16,
    pub cell: Cell,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryUsage {
    pub allocated_rows: u32,
    pub capacity_rows: u32,
    pub columns: u32,
    pub cell_size: u32,
    pub cell_bytes: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection_fg: Rgb,
    pub selection_bg: Rgb,
}

struct Inner {
    vt: *mut ffi::shitty_vt,
    callbacks: ffi::shitty_vt_callbacks,
    sink: Mutex<VecDeque<VtEvent>>,
}

/// One terminal. `Send` but not `Sync`: share it behind a mutex.
pub struct VtCore {
    inner: Box<Inner>,
    columns: u16,
    rows: u16,
}

// The raw pointer makes VtCore !Send/!Sync by default; the C core is
// safe to move between threads and is externally synchronized by Session.
unsafe impl Send for VtCore {}

impl VtCore {
    pub fn new(columns: u16, rows: u16, save_lines: u16) -> VtCore {
        let mut inner = Box::new(Inner {
            vt: ptr::null_mut(),
            callbacks: ffi::shitty_vt_callbacks {
                user: ptr::null_mut(),
                title_changed: Some(on_title),
                bell: Some(on_bell),
                damaged: Some(on_damaged),
                open_uri: Some(on_open_uri),
                clipboard_set: Some(on_clipboard_set),
                resize_request: Some(on_resize_request),
            },
            sink: Mutex::new(VecDeque::new()),
        });
        // The Box keeps Inner at a stable address; the C side keeps this
        // pointer for the terminal's whole life.
        inner.callbacks.user = &*inner as *const Inner as *mut c_void;
        let vt = unsafe { ffi::shitty_vt_new(columns, rows, save_lines, &inner.callbacks) };
        assert!(!vt.is_null(), "shitty_vt_new failed");
        inner.vt = vt;
        VtCore {
            inner,
            columns,
            rows,
        }
    }

    fn vt(&self) -> *mut ffi::shitty_vt {
        self.inner.vt
    }

    pub fn columns(&self) -> u16 {
        self.columns
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    pub fn take_events(&self) -> Vec<VtEvent> {
        self.inner.sink.lock().unwrap().drain(..).collect()
    }

    pub fn feed(&self, bytes: &[u8]) {
        unsafe { ffi::shitty_vt_feed(self.vt(), bytes.as_ptr(), bytes.len()) }
    }

    pub fn resize(&mut self, columns: u16, rows: u16) {
        unsafe { ffi::shitty_vt_resize(self.vt(), columns, rows) }
        self.columns = columns;
        self.rows = rows;
    }

    pub fn take_replies(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { ffi::shitty_vt_take_replies(self.vt(), buf.as_mut_ptr(), buf.len()) };
            out.extend_from_slice(&buf[..n]);
            if n < buf.len() {
                return out;
            }
        }
    }

    pub fn scroll(&self, rows: i32) -> u32 {
        unsafe { ffi::shitty_vt_scroll(self.vt(), rows) }
    }

    pub fn scroll_to(&self, offset: u32) -> u32 {
        unsafe { ffi::shitty_vt_scroll_to(self.vt(), offset) }
    }

    pub fn scroll_offset(&self) -> u32 {
        unsafe { ffi::shitty_vt_scroll_offset(self.vt()) }
    }

    pub fn history_rows(&self) -> u32 {
        unsafe { ffi::shitty_vt_history_rows(self.vt()) }
    }

    pub fn total_rows(&self) -> u32 {
        unsafe { ffi::shitty_vt_total_rows(self.vt()) }
    }

    pub fn memory_usage(&self) -> MemoryUsage {
        let mut out = ffi::shitty_vt_memory::default();
        unsafe { ffi::shitty_vt_memory_usage(self.vt(), &mut out) };
        MemoryUsage {
            allocated_rows: out.allocated_rows,
            capacity_rows: out.capacity_rows,
            columns: out.columns,
            cell_size: out.cell_size,
            cell_bytes: out.cell_bytes,
        }
    }

    pub fn set_save_lines(&self, save_lines: u16) {
        unsafe { ffi::shitty_vt_set_save_lines(self.vt(), save_lines) }
    }

    /// One row by absolute index (0 = oldest retained), as
    /// `(column, cell)` pairs; wide-cell continuations are skipped.
    pub fn row_cells(&self, index: u32) -> Vec<(u16, Cell)> {
        let mut out: Vec<(u16, Cell)> = Vec::new();
        unsafe {
            ffi::shitty_vt_row_cells(
                self.vt(),
                index,
                Some(push_cell),
                &mut out as *mut _ as *mut c_void,
            );
        }
        out
    }

    pub fn row_wrap_length(&self, index: u32) -> u16 {
        unsafe { ffi::shitty_vt_row_wrap_length(self.vt(), index) }
    }

    pub fn cursor_state(&self) -> CursorState {
        let c = unsafe { ffi::shitty_vt_cursor_state(self.vt()) };
        CursorState {
            column: c.column,
            row: c.row,
            style: c.style,
            visible: c.visible != 0,
        }
    }

    pub fn modes(&self) -> u32 {
        unsafe { ffi::shitty_vt_modes(self.vt()) }
    }

    pub fn key(&self, event: &KeyEvent) -> bool {
        let e = ffi::shitty_vt_key_event {
            key: event.key,
            action: event.action,
            modifiers: event.modifiers,
            layout_codepoint: event.layout_codepoint,
            base_codepoint: event.base_codepoint,
            shifted_codepoint: event.shifted_codepoint,
        };
        unsafe { ffi::shitty_vt_key(self.vt(), &e) != 0 }
    }

    pub fn text(&self, codepoint: char, modifiers: u16) -> bool {
        unsafe { ffi::shitty_vt_text(self.vt(), codepoint as u32, modifiers) != 0 }
    }

    pub fn input_flush(&self) {
        unsafe { ffi::shitty_vt_input_flush(self.vt()) }
    }

    pub fn mouse_button(
        &self,
        button: i32,
        pressed: bool,
        column: i32,
        row: i32,
        modifiers: u16,
        time: f64,
    ) -> bool {
        unsafe {
            ffi::shitty_vt_mouse_button(
                self.vt(),
                button,
                pressed as i32,
                column,
                row,
                modifiers,
                time,
            ) != 0
        }
    }

    pub fn mouse_motion(&self, column: i32, row: i32, modifiers: u16) -> bool {
        unsafe { ffi::shitty_vt_mouse_motion(self.vt(), column, row, modifiers) != 0 }
    }

    pub fn mouse_scroll(&self, dx: f64, dy: f64, column: i32, row: i32, modifiers: u16) -> bool {
        unsafe { ffi::shitty_vt_mouse_scroll(self.vt(), dx, dy, column, row, modifiers) != 0 }
    }

    pub fn paste(&self, bytes: &[u8]) {
        unsafe { ffi::shitty_vt_paste(self.vt(), bytes.as_ptr(), bytes.len()) }
    }

    pub fn focus(&self, focused: bool) {
        unsafe { ffi::shitty_vt_focus(self.vt(), focused as i32) }
    }

    /// Select the command line at a zsh prompt. False when there is none.
    pub fn select_command_line(&self) -> bool {
        unsafe { ffi::shitty_vt_select_command_line(self.vt()) != 0 }
    }

    /// Undo (or redo) an edit of the command line through zsh's own undo.
    /// False when there is no line to edit.
    pub fn command_line_undo(&self, redo: bool) -> bool {
        unsafe { ffi::shitty_vt_command_line_undo(self.vt(), redo as i32) != 0 }
    }

    /// Whether a command line is editable now: the chords that act on one
    /// are the program's whenever there is not.
    pub fn command_line_editable(&self) -> bool {
        unsafe { ffi::shitty_vt_command_line_editable(self.vt()) != 0 }
    }

    pub fn preedit(&self, text: &str, cursor_begin: i32, cursor_end: i32) {
        unsafe {
            ffi::shitty_vt_preedit(self.vt(), text.as_ptr(), text.len(), cursor_begin, cursor_end)
        }
    }

    pub fn preedit_cells(&self) -> Vec<PreeditCell> {
        let mut out: Vec<PreeditCell> = Vec::new();
        unsafe {
            ffi::shitty_vt_preedit_cells(
                self.vt(),
                Some(push_preedit),
                &mut out as *mut _ as *mut c_void,
            );
        }
        out
    }

    pub fn has_selection(&self) -> bool {
        unsafe { ffi::shitty_vt_has_selection(self.vt()) != 0 }
    }

    pub fn clear_selection(&self) {
        unsafe { ffi::shitty_vt_clear_selection(self.vt()) }
    }

    /// The OSC 8 URI of one cell in view coordinates.
    pub fn cell_hyperlink(&self, row: u16, column: u16) -> Option<String> {
        unsafe {
            let len = ffi::shitty_vt_cell_hyperlink(self.vt(), row, column, ptr::null_mut(), 0);
            if len == 0 {
                return None;
            }
            let mut buf = vec![0u8; len];
            ffi::shitty_vt_cell_hyperlink(self.vt(), row, column, buf.as_mut_ptr(), len);
            Some(String::from_utf8_lossy(&buf).into_owned())
        }
    }

    pub fn set_default_colors(&self, foreground: Rgb, background: Rgb, cursor: Rgb) {
        unsafe {
            ffi::shitty_vt_set_default_colors(
                self.vt(),
                foreground.to_resolved(),
                background.to_resolved(),
                cursor.to_resolved(),
            )
        }
    }

    pub fn set_palette_color(&self, index: u8, color: Rgb) {
        unsafe { ffi::shitty_vt_set_palette_color(self.vt(), index, color.to_resolved()) }
    }

    pub fn colors_get(&self) -> Colors {
        let mut out = unsafe { std::mem::zeroed::<ffi::shitty_vt_colors>() };
        unsafe { ffi::shitty_vt_colors_get(self.vt(), &mut out) };
        Colors {
            foreground: Rgb::from_resolved(out.foreground),
            background: Rgb::from_resolved(out.background),
            cursor: Rgb::from_resolved(out.cursor),
            selection_fg: Rgb::from_resolved(out.selection_fg),
            selection_bg: Rgb::from_resolved(out.selection_bg),
        }
    }

    pub fn row_generation(&self, row: u16) -> u64 {
        unsafe { ffi::shitty_vt_row_generation(self.vt(), row) }
    }

    pub fn grid_generation(&self) -> u64 {
        unsafe { ffi::shitty_vt_grid_generation(self.vt()) }
    }

    pub fn each_image(&self) -> Vec<SixelImage> {
        let mut out: Vec<SixelImage> = Vec::new();
        unsafe {
            ffi::shitty_vt_each_image(self.vt(), Some(push_image), &mut out as *mut _ as *mut c_void);
        }
        out
    }

    pub fn set_cell_pixel_size(&self, width_px: u16, height_px: u16) {
        unsafe { ffi::shitty_vt_set_cell_pixel_size(self.vt(), width_px, height_px) }
    }

    pub fn title(&self) -> String {
        unsafe {
            let len = ffi::shitty_vt_title(self.vt(), ptr::null_mut(), 0);
            let mut buf = vec![0u8; len];
            ffi::shitty_vt_title(self.vt(), buf.as_mut_ptr(), len);
            String::from_utf8_lossy(&buf).into_owned()
        }
    }
}

impl Drop for VtCore {
    fn drop(&mut self) {
        unsafe { ffi::shitty_vt_free(self.inner.vt) }
    }
}

unsafe fn string_from(ptr: *const u8, len: usize) -> String {
    String::from_utf8_lossy(unsafe { slice::from_raw_parts(ptr, len) }).into_owned()
}

unsafe fn cell_from(c: &ffi::shitty_vt_cell) -> Cell {
    let text = if c.grapheme_len == 0 {
        String::new()
    } else {
        unsafe { slice::from_raw_parts(c.grapheme, c.grapheme_len) }
            .iter()
            .map(|&cp| char::from_u32(cp).unwrap_or('\u{fffd}'))
            .collect()
    };
    Cell {
        text,
        foreground: Rgb::from_resolved(c.foreground),
        background: Rgb::from_resolved(c.background),
        underline_color: Rgb::from_resolved(c.underline_color),
        attributes: c.attributes,
        underline_style: c.underline_style,
        width: c.width,
        foreground_source: ColorSource::decode(c.foreground_source),
        background_source: ColorSource::decode(c.background_source),
        underline_source: ColorSource::decode(c.underline_source),
    }
}

unsafe extern "C" fn push_cell(
    user: *mut c_void,
    _row: u16,
    column: u16,
    cell: *const ffi::shitty_vt_cell,
) {
    unsafe {
        let out = &mut *(user as *mut Vec<(u16, Cell)>);
        out.push((column, cell_from(&*cell)));
    }
}

unsafe extern "C" fn push_preedit(
    user: *mut c_void,
    row: u16,
    column: u16,
    cell: *const ffi::shitty_vt_cell,
) {
    unsafe {
        let out = &mut *(user as *mut Vec<PreeditCell>);
        out.push(PreeditCell {
            row,
            column,
            cell: cell_from(&*cell),
        });
    }
}

unsafe extern "C" fn push_image(user: *mut c_void, image: *const ffi::shitty_vt_image) {
    unsafe {
        let out = &mut *(user as *mut Vec<SixelImage>);
        let img = &*image;
        let len = img.width_px as usize * img.height_px as usize * 4;
        out.push(SixelImage {
            id: img.id,
            row: img.row,
            column: img.column,
            cell_rows: img.cell_rows,
            cell_columns: img.cell_columns,
            width_px: img.width_px,
            height_px: img.height_px,
            rgba: slice::from_raw_parts(img.rgba, len).to_vec(),
        });
    }
}

unsafe extern "C" fn on_title(user: *mut c_void, title: *const u8, len: usize) {
    unsafe {
        let inner = &*(user as *const Inner);
        let event = VtEvent::TitleChanged(string_from(title, len));
        inner.sink.lock().unwrap().push_back(event);
    }
}

unsafe extern "C" fn on_bell(user: *mut c_void) {
    unsafe {
        let inner = &*(user as *const Inner);
        inner.sink.lock().unwrap().push_back(VtEvent::Bell);
    }
}

unsafe extern "C" fn on_damaged(user: *mut c_void) {
    unsafe {
        let inner = &*(user as *const Inner);
        inner.sink.lock().unwrap().push_back(VtEvent::Damaged);
    }
}

unsafe extern "C" fn on_open_uri(user: *mut c_void, uri: *const u8, len: usize) {
    unsafe {
        let inner = &*(user as *const Inner);
        let event = VtEvent::OpenUri(string_from(uri, len));
        inner.sink.lock().unwrap().push_back(event);
    }
}

unsafe extern "C" fn on_clipboard_set(
    user: *mut c_void,
    clipboard: i32,
    bytes: *const u8,
    len: usize,
) {
    unsafe {
        let inner = &*(user as *const Inner);
        let event = VtEvent::ClipboardSet {
            clipboard,
            bytes: slice::from_raw_parts(bytes, len).to_vec(),
        };
        inner.sink.lock().unwrap().push_back(event);
    }
}

unsafe extern "C" fn on_resize_request(user: *mut c_void, columns: u16, rows: u16) {
    unsafe {
        let inner = &*(user as *const Inner);
        inner
            .sink
            .lock()
            .unwrap()
            .push_back(VtEvent::ResizeRequest { columns, rows });
    }
}
