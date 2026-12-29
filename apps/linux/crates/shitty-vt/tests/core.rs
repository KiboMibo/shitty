//! VT semantics over the real C core: feed/snapshot, selection, OSC 8,
//! palette sync, sixel pixels, and row-generation caching.

use shitty_vt::{ColorSource, Rgb, SnapshotBuilder, TerminalSnapshot, VtCore, ffi};

fn row_text(snapshot: &TerminalSnapshot, row: usize) -> String {
    snapshot.rows_data[row]
        .cells
        .iter()
        .map(|c| c.cell.text.as_str())
        .collect()
}

#[test]
fn feed_and_snapshot() {
    let vt = VtCore::new(80, 24, 100);
    vt.feed(b"hi");
    let mut builder = SnapshotBuilder::new();
    let snapshot = builder.build(&vt);
    assert_eq!(snapshot.columns, 80);
    assert_eq!(snapshot.rows, 24);
    assert!(row_text(&snapshot, 0).starts_with("hi"));
    assert_eq!(snapshot.cursor.column, 2);
    assert_eq!(snapshot.cursor.row, 0);
    assert!(snapshot.cursor.visible);
}

#[test]
fn selection_marks_cells() {
    let vt = VtCore::new(80, 24, 100);
    vt.feed(b"abcdef");
    vt.mouse_button(ffi::MOUSE_LEFT, true, 0, 0, 0, 0.0);
    vt.mouse_motion(2, 0, 0);
    vt.mouse_button(ffi::MOUSE_LEFT, false, 2, 0, 0, 0.1);
    assert!(vt.has_selection());
    let mut builder = SnapshotBuilder::new();
    let snapshot = builder.build(&vt);
    assert!(snapshot.has_selection);
    let cells = &snapshot.rows_data[0].cells;
    let at = |col: u16| cells.iter().find(|c| c.column == col).unwrap();
    assert!(at(0).cell.is_selected());
    assert!(at(1).cell.is_selected());
    vt.clear_selection();
    assert!(!vt.has_selection());
}

#[test]
fn osc8_hyperlink() {
    let vt = VtCore::new(80, 24, 100);
    vt.feed(b"\x1b]8;;https://x\x07AB\x1b]8;;\x07");
    let mut builder = SnapshotBuilder::new();
    let snapshot = builder.build(&vt);
    let cells = &snapshot.rows_data[0].cells;
    let a = cells.iter().find(|c| c.column == 0).unwrap();
    let b = cells.iter().find(|c| c.column == 1).unwrap();
    // A and B landed in columns 0 and 1 as linked cells, text intact:
    // emitCell falls back to uc_pt for single-codepoint extra cells.
    assert_eq!(a.cell.text, "A");
    assert_eq!(b.cell.text, "B");
    assert!(a.cell.is_hyperlink());
    assert!(b.cell.is_hyperlink());
    assert_eq!(vt.cell_hyperlink(0, 0).as_deref(), Some("https://x"));
    assert_eq!(vt.cell_hyperlink(0, 1).as_deref(), Some("https://x"));
}

#[test]
fn palette_sync_resolves_cells() {
    let vt = VtCore::new(80, 24, 100);
    vt.set_palette_color(1, Rgb(1, 2, 3));
    vt.feed(b"\x1b[31mX");
    let mut builder = SnapshotBuilder::new();
    let snapshot = builder.build(&vt);
    let cell = &snapshot.rows_data[0].cells[0].cell;
    assert_eq!(cell.text, "X");
    assert_eq!(cell.foreground, Rgb(1, 2, 3));
    assert_eq!(cell.foreground_source, ColorSource::Indexed(1));
}

#[test]
fn sixel_red_cell_fixture() {
    let vt = VtCore::new(80, 24, 100);
    // tst/test_sixel.py's known-good fixture: one 6x12 red image, 1x1 cells.
    vt.feed(b"\x1bPq#1;2;100;0;0#1!6~-!6~\x1b\\");
    let images = vt.each_image();
    assert_eq!(images.len(), 1);
    let image = &images[0];
    assert_eq!(image.width_px, 6);
    assert_eq!(image.height_px, 12);
    assert_eq!(image.cell_columns, 1);
    assert_eq!(image.cell_rows, 1);
    assert_eq!(image.rgba.len(), 6 * 12 * 4);
    for pixel in image.rgba.chunks_exact(4) {
        assert_eq!(pixel, [255, 0, 0, 255]);
    }

    // '@' is sixel bit 0 only: the first row paints, the rest stays
    // transparent (0,0,0,0) and keeps the cell background underneath.
    let vt = VtCore::new(80, 24, 100);
    vt.feed(b"\x1bPq#1;2;100;0;0#1!6@\x1b\\");
    let images = vt.each_image();
    assert_eq!(images.len(), 1);
    let image = &images[0];
    assert_eq!(image.width_px, 6);
    for x in 0..6 {
        assert_eq!(&image.rgba[x * 4..x * 4 + 4], &[255, 0, 0, 255]);
        let y1 = (6 + x) * 4;
        assert_eq!(&image.rgba[y1..y1 + 4], &[0, 0, 0, 0]);
    }
}

#[test]
fn row_generation_caching() {
    let vt = VtCore::new(80, 24, 100);
    vt.feed(b"hello");
    let mut builder = SnapshotBuilder::new();
    let first = builder.build(&vt);
    let second = builder.build(&vt);
    assert_eq!(first.grid_generation, second.grid_generation);
    assert_eq!(first.rows_data[0].generation, second.rows_data[0].generation);

    vt.feed(b"X");
    let third = builder.build(&vt);
    assert_ne!(third.grid_generation, first.grid_generation);
    assert_ne!(third.rows_data[0].generation, first.rows_data[0].generation);
    // A row nothing touched keeps its identity.
    assert_eq!(third.rows_data[1].generation, first.rows_data[1].generation);
    assert!(row_text(&third, 0).starts_with("helloX"));
}

#[test]
fn prompt_editor_absent_without_a_line() {
    let vt = VtCore::new(80, 24, 100);
    // A fresh core has no zsh command line: every entry point declines
    // without touching the grid or crashing.
    assert!(!vt.command_line_editable());
    assert!(!vt.select_command_line());
    assert!(!vt.command_line_undo(false));
    assert!(!vt.command_line_undo(true));
    vt.feed(b"hello");
    assert!(!vt.command_line_editable());
    assert!(!vt.select_command_line());
}
