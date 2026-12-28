//! A cloneable picture of the terminal for the renderer. Rows are cached
//! by their never-repeating generation, so an unchanged row is never
//! re-read; the whole snapshot is reused while `grid_generation` holds.

use crate::core::{Cell, CursorState, PreeditCell, SixelImage, VtCore};

#[derive(Clone, Debug)]
pub struct PositionedCell {
    pub column: u16,
    pub cell: Cell,
}

#[derive(Clone, Debug)]
pub struct SnapshotRow {
    pub generation: u64,
    pub cells: Vec<PositionedCell>,
}

#[derive(Clone, Debug)]
pub struct TerminalSnapshot {
    pub columns: u16,
    pub rows: u16,
    pub rows_data: Vec<SnapshotRow>,
    pub cursor: CursorState,
    pub modes: u32,
    pub title: String,
    pub scroll_offset: u32,
    pub history_rows: u32,
    pub has_selection: bool,
    pub preedit: Vec<PreeditCell>,
    pub images: Vec<SixelImage>,
    pub grid_generation: u64,
}

/// Owned by whoever reads the terminal (the session reader thread, shared
/// with `Session::with_core` behind a mutex).
#[derive(Default)]
pub struct SnapshotBuilder {
    cache: Vec<SnapshotRow>,
    last: Option<TerminalSnapshot>,
}

impl SnapshotBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn build(&mut self, vt: &VtCore) -> TerminalSnapshot {
        let generation = vt.grid_generation();
        if let Some(last) = &self.last {
            if last.grid_generation == generation {
                return last.clone();
            }
        }
        let rows = vt.rows();
        // Absolute index of view row 0: retained history above the live
        // bottom, minus whatever the view scrolled back.
        let base = vt.total_rows() - rows as u32 - vt.scroll_offset();
        let mut rows_data = Vec::with_capacity(rows as usize);
        for r in 0..rows {
            let row_generation = vt.row_generation(r);
            let cells = match self.cache.get(r as usize) {
                Some(cached) if row_generation != 0 && cached.generation == row_generation => {
                    cached.cells.clone()
                }
                _ => vt
                    .row_cells(base + r as u32)
                    .into_iter()
                    .map(|(column, cell)| PositionedCell { column, cell })
                    .collect(),
            };
            rows_data.push(SnapshotRow {
                generation: row_generation,
                cells,
            });
        }
        let snapshot = TerminalSnapshot {
            columns: vt.columns(),
            rows,
            rows_data,
            cursor: vt.cursor_state(),
            modes: vt.modes(),
            title: vt.title(),
            scroll_offset: vt.scroll_offset(),
            history_rows: vt.history_rows(),
            has_selection: vt.has_selection(),
            preedit: vt.preedit_cells(),
            images: vt.each_image(),
            grid_generation: generation,
        };
        self.cache = snapshot.rows_data.clone();
        self.last = Some(snapshot.clone());
        snapshot
    }
}
