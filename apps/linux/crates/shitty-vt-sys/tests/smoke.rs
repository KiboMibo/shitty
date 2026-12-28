//! Link proof against the real C archives: feed bytes, walk cells,
//! read the cursor and the title back.

use std::ffi::c_void;
use std::ptr;

use shitty_vt_sys::*;

unsafe extern "C" fn collect(
    user: *mut c_void,
    row: u16,
    column: u16,
    cell: *const shitty_vt_cell,
) {
    unsafe {
        let out = &mut *(user as *mut Vec<(u16, u16, String)>);
        let c = &*cell;
        if c.grapheme_len == 0 {
            return;
        }
        let text: String = std::slice::from_raw_parts(c.grapheme, c.grapheme_len)
            .iter()
            .map(|&cp| char::from_u32(cp).unwrap_or('\u{fffd}'))
            .collect();
        out.push((row, column, text));
    }
}

#[test]
fn feed_walk_cursor_title() {
    unsafe {
        let vt = shitty_vt_new(80, 24, 100, ptr::null());
        assert!(!vt.is_null());

        shitty_vt_feed(vt, b"hi".as_ptr(), 2);
        let mut cells: Vec<(u16, u16, String)> = Vec::new();
        shitty_vt_each_cell(
            vt,
            Some(collect),
            &mut cells as *mut _ as *mut c_void,
        );
        assert_eq!(
            cells,
            vec![(0, 0, "h".to_string()), (0, 1, "i".to_string())]
        );
        assert_eq!(shitty_vt_cursor_state(vt).column, 2);

        let osc = b"\x1b]0;T\x07";
        shitty_vt_feed(vt, osc.as_ptr(), osc.len());
        let len = shitty_vt_title(vt, ptr::null_mut(), 0);
        assert_eq!(len, 1);
        let mut buf = vec![0u8; len];
        shitty_vt_title(vt, buf.as_mut_ptr(), len);
        assert_eq!(&buf, b"T");

        shitty_vt_free(vt);
    }
}
