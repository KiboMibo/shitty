//! Terminal pane layout, rendering, selection extraction, and input routing.

use iced::widget::{column, container, row, shader, space};
use iced::{Background, Color, Element, Event, Length, Point, Rectangle, Task, mouse, window};
use shitty_config::{ShittyConfig, TabBar};
use shitty_term_gpu::atlas::FontSystem;
use shitty_term_gpu::metrics::{cell_at, grid_size};
use shitty_term_gpu::render::TerminalProgram;
use shitty_term_gpu::theme::to_iced;
use shitty_vt::{TerminalSnapshot, ffi};

use crate::app::{App, DividerDrag, Message, cell_metrics};
use crate::pane_tree::{PaneId, PaneNode, SHARE_SCALE, SplitDirection};
use crate::ui;

/// Grab half-width around a split seam in logical pixels.
const DIVIDER_GRAB_HALF: f32 = 4.0;
/// Height of the layered panel header bar.
pub const PANEL_HEADER_HEIGHT: f32 = 34.0;
/// Height of the top tab bar when shown.
pub const TOP_TAB_BAR_HEIGHT: f32 = 34.0;

/// Compute the rectangle available to the active tab's pane tree inside `window`.
pub fn content_rect(app: &App, id: window::Id) -> Rectangle {
    let Some(win) = app.windows.get(&id) else {
        return Rectangle::new(Point::ORIGIN, iced::Size::new(320.0, 200.0));
    };
    let cfg = app.config();
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut w = win.inner_size.width.max(1.0);
    let mut h = win.inner_size.height.max(1.0);

    let sidebar_docked = ui::sidebar::is_docked(app, id);
    let layered = ui::sidebar::is_layered(app, id);
    let sw = cfg.sidebar_width as f32;

    if sidebar_docked {
        x += sw;
        w = (w - sw).max(1.0);
    }
    if layered {
        let gap = cfg.panel_gap as f32;
        x += if sidebar_docked { 0.0 } else { gap };
        y += gap + PANEL_HEADER_HEIGHT;
        w = (w - if sidebar_docked { gap } else { gap * 2.0 }).max(1.0);
        h = (h - gap * 2.0 - PANEL_HEADER_HEIGHT).max(1.0);
    } else if !cfg.auto_hide_chrome && cfg.tabs && cfg.tab_bar == TabBar::Top && win.tabs.len() >= 2
    {
        y += TOP_TAB_BAR_HEIGHT;
        h = (h - TOP_TAB_BAR_HEIGHT).max(1.0);
    }
    Rectangle { x, y, width: w, height: h }
}

/// Lay out all panes of the active tab and resize their PTY/VT grids to match.
pub fn relayout(app: &mut App, id: window::Id) {
    let area = content_rect(app, id);
    let divider = app.cfg.pane_divider_width as f32;
    let border = app.cfg.border as f32;
    let Some(win) = app.windows.get_mut(&id) else {
        return;
    };
    let (rects, dividers) = win.tab().tree.layout(area, divider);
    win.pane_rects.clear();
    win.dividers = dividers;
    let metrics = win.metrics;
    let scale = win.scale.max(0.5);
    let cell_w = (metrics.width * scale).round().max(1.0) as u16;
    let cell_h = (metrics.height * scale).round().max(1.0) as u16;
    for (pane_id, rect) in rects {
        win.pane_rects.insert(pane_id, rect);
        let inner = Rectangle {
            x: rect.x + border,
            y: rect.y + border,
            width: (rect.width - border * 2.0).max(metrics.width),
            height: (rect.height - border * 2.0).max(metrics.height),
        };
        let (cols, rows) = grid_size(inner, metrics);
        if let Some(pane) = win.panes.get_mut(&pane_id) {
            pane.session.resize(cols.max(2), rows.max(1), cell_w, cell_h);
            pane.snapshot = pane.session.snapshot();
        }
    }
}

/// Reapply font, metrics, and palette colors to a window after config or zoom change.
pub fn reconfigure(app: &mut App, id: window::Id) {
    let cfg = app.cfg.clone();
    let theme = app.term_theme.clone();
    if let Some(win) = app.windows.get_mut(&id) {
        let fonts = std::sync::Arc::new(std::sync::Mutex::new(FontSystem::new(
            &cfg.font,
            &cfg.symbol_font,
            win.font_size as f32,
        )));
        win.metrics = cell_metrics(&fonts, win.font_size);
        win.fonts = fonts;
        let to_rgb = |c: Color| {
            shitty_vt::Rgb(
                (c.r * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.b * 255.0).round() as u8,
            )
        };
        let fg = to_rgb(theme.default_fg);
        let bg = to_rgb(theme.default_bg);
        let cr = to_rgb(theme.cursor);
        for pane in win.panes.values_mut() {
            pane.session.with_core(|vt| {
                vt.set_default_colors(fg, bg, cr);
                for (i, c) in theme.palette.iter().enumerate() {
                    vt.set_palette_color(i as u8, to_rgb(*c));
                }
            });
            pane.snapshot = pane.session.snapshot();
        }
    }
    relayout(app, id);
}

/// Extract text currently marked with `SHITTY_VT_ATTR_SELECTED` in `snapshot`.
pub fn selected_text(snapshot: &TerminalSnapshot) -> Option<String> {
    if !snapshot.has_selection {
        return None;
    }
    let mut lines: Vec<String> = Vec::new();
    let mut any = false;
    for row in &snapshot.rows_data {
        let mut line = String::new();
        let mut row_has = false;
        for pc in &row.cells {
            if (pc.cell.attributes & ffi::ATTR_SELECTED as u16) != 0 {
                row_has = true;
                any = true;
                if pc.cell.text.is_empty() {
                    line.push(' ');
                } else {
                    line.push_str(&pc.cell.text);
                }
            }
        }
        if row_has {
            lines.push(line.trim_end().to_string());
        }
    }
    if any { Some(lines.join("\n")) } else { None }
}

/// Route non-chord, non-overlay window events into dividers, chrome edges, or the target pane.
pub fn route(app: &mut App, id: window::Id, event: &Event) -> Task<Message> {
    // 1. Track cursor globally and drive active divider drag.
    if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
        app.cursor = *position;
        ui::sidebar::pointer_moved(app, id, *position);
        ui::tab_bar::pointer_moved(app, id, *position);
        if let Some(drag) = app.drag.clone()
            && drag.window == id
        {
            update_divider_drag(app, &drag, *position);
            return Task::none();
        }
        update_hover_link(app, id, *position);
    }

    if let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) = event
        && app.drag.as_ref().is_some_and(|d| d.window == id)
    {
        app.drag = None;
        return Task::none();
    }

    // 2. Check divider hit-test and pane click-to-focus on Left press.
    if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
        let pos = app.cursor;
        if let Some(drag) = hit_divider(app, id, pos) {
            app.drag = Some(drag);
            return Task::none();
        }
        if let Some(target_pane) = pane_at(app, id, pos) {
            let mut changed = false;
            if let Some(win) = app.windows.get_mut(&id)
                && win.tab().focused != target_pane
            {
                if let Some(prev) = win.focused_pane() {
                    prev.session.with_core(|vt| vt.focus(false));
                }
                win.tab_mut().focused = target_pane;
                if let Some(next) = win.focused_pane() {
                    next.session.with_core(|vt| vt.focus(true));
                }
                changed = true;
            }
            // Ctrl+Click on an OSC 8 hyperlink opens it.
            if let Some(win) = app.windows.get(&id)
                && let Some(pane) = win.panes.get(&target_pane)
                && (pane.input.modifiers & ffi::MOD_CONTROL) != 0
                && let Some(rect) = win.pane_rects.get(&target_pane)
            {
                let (col, row) = cell_at(inner_pane_rect(*rect, app.cfg.border), win.metrics, pos);
                if col >= 0
                    && row >= 0
                    && let Some(uri) = pane.session.with_core(|vt| vt.cell_hyperlink(row as u16, col as u16))
                {
                    open_allowed_uri(&app.cfg, &uri);
                    return Task::none();
                }
            }
            if changed {
                crate::a11y::refresh(app);
            }
        }
    }

    // 3. Deliver the event to the focused pane (or pane under pointer for mouse events).
    let epoch = app.epoch;
    let border = app.cfg.border;
    let target_id = match event {
        Event::Mouse(_) => pane_at(app, id, app.cursor)
            .or_else(|| app.windows.get(&id).map(|w| w.tab().focused)),
        _ => app.windows.get(&id).map(|w| w.tab().focused),
    };
    let Some(pane_id) = target_id else {
        return Task::none();
    };
    if let Some(win) = app.windows.get_mut(&id) {
        let metrics = win.metrics;
        let rect = win
            .pane_rects
            .get(&pane_id)
            .copied()
            .unwrap_or_else(|| Rectangle::new(Point::ORIGIN, win.inner_size));
        let bounds = inner_pane_rect(rect, border);
        if let Some(pane) = win.panes.get_mut(&pane_id)
            && shitty_term_gpu::handle_event(
                &pane.session,
                &mut pane.input,
                event,
                bounds,
                metrics,
                epoch,
            )
        {
            pane.snapshot = pane.session.snapshot();
        }
    }
    Task::none()
}

fn inner_pane_rect(rect: Rectangle, border: u32) -> Rectangle {
    let b = border as f32;
    Rectangle {
        x: rect.x + b,
        y: rect.y + b,
        width: (rect.width - b * 2.0).max(1.0),
        height: (rect.height - b * 2.0).max(1.0),
    }
}

fn pane_at(app: &App, id: window::Id, pos: Point) -> Option<PaneId> {
    let win = app.windows.get(&id)?;
    win.pane_rects.iter().find(|(_, r)| r.contains(pos)).map(|(pid, _)| *pid)
}

fn hit_divider(app: &App, id: window::Id, pos: Point) -> Option<DividerDrag> {
    let win = app.windows.get(&id)?;
    let area = content_rect(app, id);
    for div in &win.dividers {
        let grab = Rectangle {
            x: div.rect.x - DIVIDER_GRAB_HALF,
            y: div.rect.y - DIVIDER_GRAB_HALF,
            width: div.rect.width + DIVIDER_GRAB_HALF * 2.0,
            height: div.rect.height + DIVIDER_GRAB_HALF * 2.0,
        };
        if grab.contains(pos) {
            let start_near = match div.direction {
                SplitDirection::Vertical => div.rect.x - area.x,
                SplitDirection::Horizontal => div.rect.y - area.y,
            };
            return Some(DividerDrag {
                window: id,
                path: div.path.clone(),
                direction: div.direction,
                origin: pos,
                area,
                start_near,
            });
        }
    }
    None
}

fn update_divider_drag(app: &mut App, drag: &DividerDrag, pos: Point) {
    let Some(win) = app.windows.get_mut(&drag.window) else {
        return;
    };
    let (span, target, min_cell) = match drag.direction {
        SplitDirection::Vertical => (
            drag.area.width,
            drag.start_near + (pos.x - drag.origin.x),
            win.metrics.width * 4.0,
        ),
        SplitDirection::Horizontal => (
            drag.area.height,
            drag.start_near + (pos.y - drag.origin.y),
            win.metrics.height * 2.0,
        ),
    };
    if span <= 1.0 {
        return;
    }
    let clamped = target.clamp(min_cell, (span - min_cell).max(min_cell));
    let ratio = ((clamped / span) * SHARE_SCALE as f32).round() as u32;
    if win.tab_mut().tree.set_share(&drag.path, ratio) {
        relayout(app, drag.window);
    }
}

fn update_hover_link(app: &mut App, id: window::Id, pos: Point) {
    let border = app.cfg.border;
    let Some(win) = app.windows.get_mut(&id) else {
        return;
    };
    let focused = win.tab().focused;
    let Some(rect) = win.pane_rects.get(&focused).copied() else {
        win.hover_link = None;
        return;
    };
    let (col, row) = cell_at(inner_pane_rect(rect, border), win.metrics, pos);
    if col >= 0
        && row >= 0
        && let Some(pane) = win.panes.get(&focused)
        && pane.session.with_core(|vt| vt.cell_hyperlink(row as u16, col as u16)).is_some()
    {
        win.hover_link = Some((col as u16, row as u16));
    } else {
        win.hover_link = None;
    }
}

fn open_allowed_uri(cfg: &ShittyConfig, uri: &str) {
    let allowed: Vec<String> = if cfg.uri_scheme.is_empty() {
        shitty_config::DEFAULT_URI_SCHEMES.iter().map(|s| (*s).to_string()).collect()
    } else {
        cfg.uri_scheme.clone()
    };
    let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
    if allowed.iter().any(|s| s.eq_ignore_ascii_case(&scheme)) {
        let _ = std::process::Command::new("xdg-open").arg(uri).spawn();
    }
}

/// Render the active tab's binary pane tree.
pub fn view<'a>(app: &'a App, id: window::Id) -> Element<'a, Message> {
    let Some(win) = app.windows.get(&id) else {
        return container(space()).width(Length::Fill).height(Length::Fill).into();
    };
    let Some(root) = &win.tab().tree.root else {
        return container(space()).width(Length::Fill).height(Length::Fill).into();
    };
    render_node(app, win, root)
}

fn render_node<'a>(
    app: &'a App,
    win: &'a crate::app::TerminalWindow,
    node: &'a PaneNode,
) -> Element<'a, Message> {
    match node {
        PaneNode::Leaf(pane_id) => {
            let Some(pane) = win.panes.get(pane_id) else {
                return container(space()).width(Length::Fill).height(Length::Fill).into();
            };
            let focused = win.focused && win.tab().focused == *pane_id;
            let program = TerminalProgram {
                snapshot: pane.snapshot.clone(),
                theme: app.term_theme.clone(),
                metrics: win.metrics,
                fonts: win.fonts.clone(),
                atlas: app.atlas.clone(),
                focused,
                blink_on: win.blink_on,
                hover_link: if focused { win.hover_link } else { None },
            };
            let border = app.cfg.border as f32;
            container(shader(program).width(Length::Fill).height(Length::Fill))
                .padding(border)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        PaneNode::Split { direction, ratio, first, second } => {
            let p1 = ((*ratio).max(1) as u16).max(1);
            let p2 = (SHARE_SCALE.saturating_sub(*ratio).max(1) as u16).max(1);
            let div_px = app.cfg.pane_divider_width as f32;
            let div_color = to_iced(app.cfg.pane_divider_color);
            let a = container(render_node(app, win, first))
                .width(if *direction == SplitDirection::Vertical {
                    Length::FillPortion(p1)
                } else {
                    Length::Fill
                })
                .height(if *direction == SplitDirection::Horizontal {
                    Length::FillPortion(p1)
                } else {
                    Length::Fill
                });
            let b = container(render_node(app, win, second))
                .width(if *direction == SplitDirection::Vertical {
                    Length::FillPortion(p2)
                } else {
                    Length::Fill
                })
                .height(if *direction == SplitDirection::Horizontal {
                    Length::FillPortion(p2)
                } else {
                    Length::Fill
                });
            if *direction == SplitDirection::Vertical {
                let seam = container(space())
                    .width(Length::Fixed(div_px))
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(div_color)),
                        ..Default::default()
                    });
                row![a, seam, b].width(Length::Fill).height(Length::Fill).into()
            } else {
                let seam = container(space())
                    .width(Length::Fill)
                    .height(Length::Fixed(div_px))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(div_color)),
                        ..Default::default()
                    });
                column![a, seam, b].width(Length::Fill).height(Length::Fill).into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shitty_vt::{Cell, PositionedCell, SnapshotRow};

    #[test]
    fn selected_text_extracts_marked_cells_only() {
        let mk = |ch: &str, selected: bool| Cell {
            text: ch.into(),
            foreground: shitty_vt::Rgb::default(),
            background: shitty_vt::Rgb::default(),
            underline_color: shitty_vt::Rgb::default(),
            attributes: if selected { ffi::ATTR_SELECTED as u16 } else { 0 },
            underline_style: 0,
            width: 1,
            foreground_source: shitty_vt::ColorSource::DefaultForeground,
            background_source: shitty_vt::ColorSource::DefaultBackground,
            underline_source: shitty_vt::ColorSource::DefaultForeground,
        };
        let snap = TerminalSnapshot {
            columns: 5,
            rows: 2,
            rows_data: vec![
                SnapshotRow {
                    generation: 1,
                    cells: vec![
                        PositionedCell { column: 0, cell: mk("a", false) },
                        PositionedCell { column: 1, cell: mk("h", true) },
                        PositionedCell { column: 2, cell: mk("i", true) },
                    ],
                },
                SnapshotRow {
                    generation: 2,
                    cells: vec![
                        PositionedCell { column: 0, cell: mk("!", true) },
                        PositionedCell { column: 1, cell: mk(" ", true) },
                    ],
                },
            ],
            cursor: shitty_vt::CursorState { column: 0, row: 0, style: 0, visible: false },
            modes: 0,
            title: String::new(),
            scroll_offset: 0,
            history_rows: 0,
            has_selection: true,
            preedit: vec![],
            images: vec![],
            grid_generation: 1,
        };
        assert_eq!(selected_text(&snap).as_deref(), Some("hi\n!"));
    }
}
