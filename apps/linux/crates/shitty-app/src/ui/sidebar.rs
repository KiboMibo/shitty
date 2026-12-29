//! Vertical scrollable sidebar tab list, split-group mini-map, bookmarks,
//! collapsible folders with semantic icons, inline rename, context menu
//! (addressed by stable IDs, never row indices), delete-folder confirmation,
//! layered window header, and 6px left-edge reveal peek.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::widget::{
    button, column, container, mouse_area, row, scrollable, space, svg, text, text_input,
};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Point, Shadow, Task, Vector, window,
};
use shitty_config::{Bookmark, FolderIcon, TabBar};
use shitty_vt::{git_branch, process_cwd};

use crate::action::Action;
use crate::app::{App, Message as AppMessage, new_tab, shellexpand};
use crate::pane_tree::PaneId;
use crate::terminal::{self, PANEL_HEADER_HEIGHT};
use crate::ui::icons;
use crate::ui::menu::{self, MenuItem};
use crate::ui::modal::{self, ModalAction};

const PEEK_EDGE_WIDTH: f32 = 6.0;
const PEEK_HIDE_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone, Debug)]
pub enum MenuTarget {
    Tab { tab_id: u64, bookmark_id: Option<u64>, folder: String },
    Bookmark { bookmark_id: u64, folder: String },
    Folder { name: String },
    Empty,
}

#[derive(Clone, Debug)]
pub struct ContextMenu {
    pub at: Point,
    pub target: MenuTarget,
}

#[derive(Clone, Debug)]
pub enum RenameTarget {
    Tab(u64),
    Bookmark(u64),
    Folder(String),
}

#[derive(Clone, Debug)]
pub struct State {
    pub shown: bool,
    pub peeking: bool,
    pub peek_leave_at: Option<Instant>,
    pub top_bar_hovered: bool,
    pub collapsed: BTreeSet<String>,
    pub menu: Option<ContextMenu>,
    pub renaming: Option<(RenameTarget, String)>,
    pub delete_folder: Option<String>,
    pub dragging_tab: Option<u64>,
    pub scroll_id: iced::widget::Id,
}

impl Default for State {
    fn default() -> Self {
        Self {
            shown: true,
            peeking: false,
            peek_leave_at: None,
            top_bar_hovered: false,
            collapsed: BTreeSet::new(),
            menu: None,
            renaming: None,
            delete_folder: None,
            dragging_tab: None,
            scroll_id: iced::widget::Id::unique(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    SelectTab(u64),
    SelectPane(u64, PaneId),
    OpenBookmark(u64),
    PinTab(u64),
    UnpinBookmark(u64),
    CloseTab(u64),
    NewTab,
    ToggleFolder(String),
    NewFolder,
    MoveTabToFolder(u64, String),
    MoveBookmarkToFolder(u64, String),
    SetFolderIcon(String, String),
    StartRename(RenameTarget, String),
    RenameDraft(String),
    CommitRename,
    CancelRename,
    RequestDeleteFolder(String),
    ConfirmDeleteFolder(String, bool),
    CancelDeleteFolder,
    OpenMenu(MenuTarget),
    CloseMenu,
    ToggleSidebar,
    DragWindow,
    MinimizeWindow,
    MaximizeWindow,
    CloseWindow,
}

pub fn is_layered(app: &App, _id: window::Id) -> bool {
    let cfg = app.config();
    cfg.tabs && cfg.tab_bar == TabBar::Sidebar && cfg.layered_window
}

pub fn is_docked(app: &App, id: window::Id) -> bool {
    let cfg = app.config();
    if !cfg.tabs || cfg.tab_bar != TabBar::Sidebar {
        return false;
    }
    app.windows.get(&id).is_some_and(|w| w.sidebar.shown)
}

pub fn toggle(app: &mut App, id: window::Id) {
    if let Some(win) = app.windows.get_mut(&id) {
        win.sidebar.shown = !win.sidebar.shown;
        win.sidebar.peeking = false;
        win.sidebar.peek_leave_at = None;
    }
}

pub fn scroll_to_active(_app: &mut App, _id: window::Id) {
    // Scrollable keeps the active row reachable; explicit snap handled on demand.
}

pub fn cancel_transient(app: &mut App, id: window::Id) {
    if let Some(win) = app.windows.get_mut(&id) {
        win.sidebar.menu = None;
        win.sidebar.peeking = false;
        win.sidebar.peek_leave_at = None;
        win.sidebar.dragging_tab = None;
    }
}

pub fn pointer_moved(app: &mut App, id: window::Id, pos: Point) {
    if !is_layered(app, id) {
        return;
    }
    let sw = app.cfg.sidebar_width as f32;
    let Some(win) = app.windows.get_mut(&id) else {
        return;
    };
    if win.sidebar.shown {
        win.sidebar.peeking = false;
        win.sidebar.peek_leave_at = None;
        return;
    }
    if !win.sidebar.peeking && pos.x <= PEEK_EDGE_WIDTH {
        win.sidebar.peeking = true;
        win.sidebar.peek_leave_at = None;
    } else if win.sidebar.peeking {
        if pos.x <= sw + 12.0 || win.sidebar.dragging_tab.is_some() || win.sidebar.menu.is_some() {
            win.sidebar.peek_leave_at = None;
        } else if win.sidebar.peek_leave_at.is_none() {
            win.sidebar.peek_leave_at = Some(Instant::now());
        }
    }
}

pub fn tick(app: &mut App, id: window::Id) {
    let Some(win) = app.windows.get_mut(&id) else {
        return;
    };
    if win.sidebar.peeking
        && win.sidebar.dragging_tab.is_none()
        && win.sidebar.menu.is_none()
        && let Some(left) = win.sidebar.peek_leave_at
        && left.elapsed() >= PEEK_HIDE_DELAY
    {
        win.sidebar.peeking = false;
        win.sidebar.peek_leave_at = None;
    }
}

pub fn update(app: &mut App, id: window::Id, msg: Message) -> Task<AppMessage> {
    match msg {
        Message::SelectTab(tab_id) => {
            if let Some(win) = app.windows.get_mut(&id)
                && let Some(idx) = win.tabs.iter().position(|t| t.id == tab_id)
            {
                win.active = idx;
                win.sidebar.peeking = false;
                win.sidebar.menu = None;
                terminal::relayout(app, id);
                crate::a11y::refresh(app);
            }
            Task::none()
        }
        Message::SelectPane(tab_id, pane_id) => {
            if let Some(win) = app.windows.get_mut(&id)
                && let Some(idx) = win.tabs.iter().position(|t| t.id == tab_id)
            {
                win.active = idx;
                win.tabs[idx].focused = pane_id;
                win.sidebar.peeking = false;
                win.sidebar.menu = None;
                terminal::relayout(app, id);
                crate::a11y::refresh(app);
            }
            Task::none()
        }
        Message::OpenBookmark(bookmark_id) => {
            // Focus existing tab for this bookmark if open (and reconnect if exited).
            let existing = app
                .windows
                .get(&id)
                .and_then(|w| w.tabs.iter().position(|t| t.bookmark == Some(bookmark_id)));
            if let Some(idx) = existing {
                if let Some(win) = app.windows.get_mut(&id) {
                    win.active = idx;
                    win.sidebar.peeking = false;
                }
                terminal::relayout(app, id);
                return Task::none();
            }
            let bm = app.shelf.lock().unwrap().find(bookmark_id).cloned();
            if let Some(bm) = bm {
                let cfg = app.cfg.clone();
                let reg = app.registry.clone();
                let dir = if bm.directory.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(shellexpand(&bm.directory)))
                };
                let prog = if bm.command.is_empty() {
                    None
                } else {
                    let sh = cfg
                        .shell
                        .clone()
                        .or_else(|| std::env::var("SHELL").ok())
                        .unwrap_or_else(|| "/bin/sh".into());
                    Some(vec![sh, "-c".into(), bm.command.clone()])
                };
                if let Some(win) = app.windows.get_mut(&id) {
                    let mut tab =
                        new_tab(&reg, &cfg, win, dir, prog, Some(bm.title), bm.folder);
                    tab.bookmark = Some(bm.id);
                    win.tabs.push(tab);
                    win.active = win.tabs.len() - 1;
                    win.sidebar.peeking = false;
                }
                terminal::relayout(app, id);
                crate::a11y::refresh(app);
            }
            Task::none()
        }
        Message::PinTab(tab_id) => {
            let info = app.windows.get(&id).and_then(|w| {
                let tab = w.tabs.iter().find(|t| t.id == tab_id)?;
                let title = tab
                    .title
                    .clone()
                    .or_else(|| w.panes.get(&tab.focused).map(|p| p.title.clone()))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Shell".into());
                let dir = w
                    .panes
                    .get(&tab.focused)
                    .and_then(|p| p.session.foreground_pid())
                    .and_then(process_cwd)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Some((title, dir, tab.folder.clone()))
            });
            if let Some((title, directory, folder)) = info {
                let pinned_id = app.shelf.lock().unwrap().pin(&Bookmark {
                    id: 0,
                    title,
                    command: String::new(),
                    directory,
                    folder,
                });
                app.shelf_failed(pinned_id.is_some());
                if let Some(bm_id) = pinned_id {
                    if let Some(win) = app.windows.get_mut(&id)
                        && let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id)
                    {
                        tab.bookmark = Some(bm_id);
                    }
                    app.reload_shelf();
                }
            }
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = None;
            }
            Task::none()
        }
        Message::UnpinBookmark(bm_id) => {
            let ok = app.shelf.lock().unwrap().unpin(bm_id);
            app.shelf_failed(ok);
            if ok {
                if let Some(win) = app.windows.get_mut(&id) {
                    for tab in &mut win.tabs {
                        if tab.bookmark == Some(bm_id) {
                            tab.bookmark = None;
                        }
                    }
                    win.sidebar.menu = None;
                }
                app.reload_shelf();
            }
            Task::none()
        }
        Message::CloseTab(tab_id) => {
            let empty = {
                let Some(win) = app.windows.get_mut(&id) else {
                    return Task::none();
                };
                win.sidebar.menu = None;
                let Some(idx) = win.tabs.iter().position(|t| t.id == tab_id) else {
                    return Task::none();
                };
                let removed = win.tabs.remove(idx);
                for pid in removed.tree.leaves() {
                    if let Some(pane) = win.panes.remove(&pid) {
                        app.registry.remove(pid);
                        pane.session.kill(libc::SIGHUP);
                    }
                }
                if win.tabs.is_empty() {
                    true
                } else {
                    win.active = win.active.min(win.tabs.len() - 1);
                    false
                }
            };
            if empty {
                return window::close(id);
            }
            terminal::relayout(app, id);
            crate::a11y::refresh(app);
            Task::none()
        }
        Message::NewTab => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = None;
            }
            crate::app::perform(app, id, Action::NewTab)
        }
        Message::ToggleFolder(name) => {
            if let Some(win) = app.windows.get_mut(&id) {
                if !win.sidebar.collapsed.remove(&name) {
                    win.sidebar.collapsed.insert(name);
                }
                win.sidebar.menu = None;
            }
            Task::none()
        }
        Message::NewFolder => {
            let name = {
                let shelf = app.shelf.lock().unwrap();
                let mut n = 1usize;
                loop {
                    let cand = if n == 1 { "Folder".into() } else { format!("Folder {n}") };
                    if shelf.style(&cand).is_none() {
                        break cand;
                    }
                    n += 1;
                }
            };
            let ok = app.shelf.lock().unwrap().save_folder(&name);
            app.shelf_failed(ok);
            if ok {
                app.reload_shelf();
                if let Some(win) = app.windows.get_mut(&id) {
                    win.sidebar.menu = None;
                    win.sidebar.renaming = Some((RenameTarget::Folder(name.clone()), name));
                }
            }
            Task::none()
        }
        Message::MoveTabToFolder(tab_id, folder) => {
            let bm_id = app
                .windows
                .get(&id)
                .and_then(|w| w.tabs.iter().find(|t| t.id == tab_id))
                .and_then(|t| t.bookmark);
            if let Some(bm_id) = bm_id {
                let ok = app.shelf.lock().unwrap().set_folder(bm_id, &folder);
                app.shelf_failed(ok);
                if ok {
                    app.reload_shelf();
                }
            }
            if let Some(win) = app.windows.get_mut(&id) {
                if let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.folder = folder;
                }
                win.sidebar.menu = None;
            }
            Task::none()
        }
        Message::MoveBookmarkToFolder(bm_id, folder) => {
            let ok = app.shelf.lock().unwrap().set_folder(bm_id, &folder);
            app.shelf_failed(ok);
            if ok {
                app.reload_shelf();
            }
            if let Some(win) = app.windows.get_mut(&id) {
                for tab in &mut win.tabs {
                    if tab.bookmark == Some(bm_id) {
                        tab.folder = folder.clone();
                    }
                }
                win.sidebar.menu = None;
            }
            Task::none()
        }
        Message::SetFolderIcon(folder, icon_name) => {
            let ok = app.shelf.lock().unwrap().set_folder_icon(&folder, &icon_name);
            app.shelf_failed(ok);
            if ok {
                app.reload_shelf();
            }
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = None;
            }
            Task::none()
        }
        Message::StartRename(target, current) => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = None;
                win.sidebar.renaming = Some((target, current));
            }
            Task::none()
        }
        Message::RenameDraft(text) => {
            if let Some(win) = app.windows.get_mut(&id)
                && let Some((_, draft)) = &mut win.sidebar.renaming
            {
                *draft = text;
            }
            Task::none()
        }
        Message::CommitRename => {
            let pending = app
                .windows
                .get_mut(&id)
                .and_then(|w| w.sidebar.renaming.take());
            if let Some((target, draft)) = pending {
                let name = draft.trim().to_string();
                match target {
                    RenameTarget::Tab(tab_id) => {
                        let bm = app
                            .windows
                            .get(&id)
                            .and_then(|w| w.tabs.iter().find(|t| t.id == tab_id))
                            .and_then(|t| t.bookmark);
                        if let Some(bm_id) = bm && !name.is_empty() {
                            let ok = app.shelf.lock().unwrap().set_title(bm_id, &name);
                            app.shelf_failed(ok);
                        }
                        if let Some(win) = app.windows.get_mut(&id)
                            && let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id)
                        {
                            tab.title = if name.is_empty() { None } else { Some(name) };
                        }
                    }
                    RenameTarget::Bookmark(bm_id) => {
                        if !name.is_empty() {
                            let ok = app.shelf.lock().unwrap().set_title(bm_id, &name);
                            app.shelf_failed(ok);
                        }
                    }
                    RenameTarget::Folder(old) => {
                        if !name.is_empty() && name != old {
                            let ok = app.shelf.lock().unwrap().rename_folder(&old, &name);
                            app.shelf_failed(ok);
                            if ok {
                                app.reload_shelf();
                                if let Some(win) = app.windows.get_mut(&id) {
                                    for tab in &mut win.tabs {
                                        if tab.folder == old {
                                            tab.folder = name.clone();
                                        }
                                    }
                                    if win.sidebar.collapsed.remove(&old) {
                                        win.sidebar.collapsed.insert(name);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Task::none()
        }
        Message::CancelRename => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.renaming = None;
            }
            Task::none()
        }
        Message::RequestDeleteFolder(folder) => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = None;
                win.sidebar.delete_folder = Some(folder);
            }
            Task::none()
        }
        Message::ConfirmDeleteFolder(folder, close_tabs) => {
            let ok = app.shelf.lock().unwrap().delete_folder(&folder, close_tabs);
            app.shelf_failed(ok);
            app.reload_shelf();
            let empty = {
                let Some(win) = app.windows.get_mut(&id) else {
                    return Task::none();
                };
                win.sidebar.delete_folder = None;
                win.sidebar.collapsed.remove(&folder);
                if close_tabs {
                    let mut i = 0;
                    while i < win.tabs.len() {
                        if win.tabs[i].folder == folder {
                            let removed = win.tabs.remove(i);
                            for pid in removed.tree.leaves() {
                                if let Some(pane) = win.panes.remove(&pid) {
                                    app.registry.remove(pid);
                                    pane.session.kill(libc::SIGHUP);
                                }
                            }
                        } else {
                            i += 1;
                        }
                    }
                } else {
                    for tab in &mut win.tabs {
                        if tab.folder == folder {
                            tab.folder.clear();
                        }
                    }
                }
                if win.tabs.is_empty() {
                    true
                } else {
                    win.active = win.active.min(win.tabs.len() - 1);
                    false
                }
            };
            if empty {
                return window::close(id);
            }
            terminal::relayout(app, id);
            crate::a11y::refresh(app);
            Task::none()
        }
        Message::CancelDeleteFolder => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.delete_folder = None;
            }
            Task::none()
        }
        Message::OpenMenu(target) => {
            let at = app.cursor;
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = Some(ContextMenu { at, target });
            }
            Task::none()
        }
        Message::CloseMenu => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.sidebar.menu = None;
            }
            Task::none()
        }
        Message::ToggleSidebar => {
            toggle(app, id);
            terminal::relayout(app, id);
            Task::none()
        }
        Message::DragWindow => window::drag(id),
        Message::MinimizeWindow => window::minimize(id, true),
        Message::MaximizeWindow => window::toggle_maximize(id),
        Message::CloseWindow => window::close(id),
    }
}

fn is_light(c: Color) -> bool {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b > 0.55
}

fn status_colors(panel: Color) -> (Color, Color, Color) {
    if is_light(panel) {
        (
            Color::from_rgb(0.08, 0.52, 0.24), // open green
            Color::from_rgb(0.68, 0.42, 0.02), // exited amber
            Color::from_rgb(0.76, 0.14, 0.14), // unreachable red
        )
    } else {
        (
            Color::from_rgb(0.50, 0.88, 0.66),
            Color::from_rgb(0.91, 0.74, 0.43),
            Color::from_rgb(0.86, 0.42, 0.40),
        )
    }
}

fn short_cwd_and_branch(pid: Option<i32>) -> (String, String) {
    let Some(pid) = pid else {
        return (String::new(), String::new());
    };
    let Some(cwd) = process_cwd(pid) else {
        return (String::new(), String::new());
    };
    let branch = git_branch(&cwd).unwrap_or_default();
    let label = cwd
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| cwd.to_string_lossy().into_owned());
    (label, branch)
}

fn render_sidebar_column<'a>(
    app: &'a App,
    id: window::Id,
    floating: bool,
) -> Element<'a, AppMessage> {
    let Some(win) = app.windows.get(&id) else {
        return container(space()).into();
    };
    let cfg = app.config();
    let chrome = app.chrome;
    let sw = cfg.sidebar_width as f32;
    let (dot_ok, dot_exited, dot_unreach) = status_colors(chrome.panel);
    let active_alpha = if win.focused { 1.0 } else { 0.55 };

    let shelf = app.shelf.lock().unwrap();
    let bookmarks = shelf.items.clone();
    let folder_styles = shelf.folders.clone();
    drop(shelf);

    // Collect ordered folder names (folders from bookmarks.toml + any live tab folders)
    let mut folders: Vec<String> = folder_styles.iter().map(|f| f.name.clone()).collect();
    for bm in &bookmarks {
        if !bm.folder.is_empty() && !folders.contains(&bm.folder) {
            folders.push(bm.folder.clone());
        }
    }
    for tab in &win.tabs {
        if !tab.folder.is_empty() && !folders.contains(&tab.folder) {
            folders.push(tab.folder.clone());
        }
    }

    let mut list = column![].spacing(4).padding([6, 8]);

    // 1. Loose bookmarks (not in a folder) not currently open as tabs
    for bm in bookmarks.iter().filter(|b| b.folder.is_empty()) {
        if win.tabs.iter().any(|t| t.bookmark == Some(bm.id)) {
            continue;
        }
        list = list.push(render_bookmark_row(
            app, id, win, bm, dot_unreach, chrome,
        ));
    }

    // 2. Folders (each with header + bookmarks + live tabs when expanded)
    for folder in &folders {
        let collapsed = win.sidebar.collapsed.contains(folder);
        let style = folder_styles.iter().find(|f| &f.name == folder);
        let icon_enum = style
            .map(|s| FolderIcon::from_sf_symbol(&s.icon))
            .unwrap_or(FolderIcon::Folder);
        let member_count = win.tabs.iter().filter(|t| &t.folder == folder).count()
            + bookmarks
                .iter()
                .filter(|b| &b.folder == folder && !win.tabs.iter().any(|t| t.bookmark == Some(b.id)))
                .count();
        let active_inside = win.tabs.get(win.active).is_some_and(|t| &t.folder == folder);

        let is_renaming = matches!(
            &win.sidebar.renaming,
            Some((RenameTarget::Folder(f), _)) if f == folder
        );

        let header_el: Element<'a, AppMessage> = if is_renaming {
            let draft = win
                .sidebar
                .renaming
                .as_ref()
                .map(|(_, d)| d.as_str())
                .unwrap_or("");
            text_input("Folder name", draft)
                .on_input(move |s| AppMessage::Sidebar(id, Message::RenameDraft(s)))
                .on_submit(AppMessage::Sidebar(id, Message::CommitRename))
                .padding([3, 6])
                .size(12.5)
                .into()
        } else {
            let chev = if collapsed { "chevron-right" } else { "chevron-down" };
            let dim = chrome.dim_text;
            let fg = chrome.fg;
            let hover = chrome.hover_fill;
            let f_toggle = folder.clone();
            let f_menu = folder.clone();
            let mut hrow = row![
                svg(icons::icon(chev))
                    .width(12)
                    .height(12)
                    .style(move |_, _| svg::Style { color: Some(dim) }),
                svg(icons::folder_icon(&icon_enum))
                    .width(14)
                    .height(14)
                    .style(move |_, _| svg::Style { color: Some(fg) }),
                text(folder.clone()).size(12.5).color(fg),
                space::horizontal(),
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            if active_inside && collapsed {
                hrow = hrow.push(text("●").size(9).color(chrome.accent));
            }
            hrow = hrow.push(text(format!("{member_count}")).size(11).color(dim));

            let btn = button(hrow)
                .width(Length::Fill)
                .padding([4, 6])
                .on_press(AppMessage::Sidebar(id, Message::ToggleFolder(f_toggle)))
                .style(move |_, status| button::Style {
                    background: match status {
                        button::Status::Hovered => Some(Background::Color(hover)),
                        _ => None,
                    },
                    text_color: fg,
                    border: Border { radius: 6.0.into(), ..Default::default() },
                    ..Default::default()
                });
            mouse_area(btn)
                .on_right_press(AppMessage::Sidebar(
                    id,
                    Message::OpenMenu(MenuTarget::Folder { name: f_menu }),
                ))
                .into()
        };
        list = list.push(header_el);

        if !collapsed {
            for bm in bookmarks.iter().filter(|b| &b.folder == folder) {
                if win.tabs.iter().any(|t| t.bookmark == Some(bm.id)) {
                    continue;
                }
                list = list.push(
                    container(render_bookmark_row(app, id, win, bm, dot_unreach, chrome))
                        .padding(iced::Padding { left: 10.0, ..Default::default() }),
                );
            }
            for (idx, tab) in win.tabs.iter().enumerate() {
                if &tab.folder == folder {
                    list = list.push(
                        container(render_tab_row(
                            app,
                            id,
                            win,
                            idx,
                            tab,
                            dot_ok,
                            dot_exited,
                            dot_unreach,
                            active_alpha,
                            chrome,
                        ))
                        .padding(iced::Padding { left: 10.0, ..Default::default() }),
                    );
                }
            }
        }
    }

    // 3. Loose live tabs (not in any folder)
    for (idx, tab) in win.tabs.iter().enumerate() {
        if tab.folder.is_empty() {
            list = list.push(render_tab_row(
                app,
                id,
                win,
                idx,
                tab,
                dot_ok,
                dot_exited,
                dot_unreach,
                active_alpha,
                chrome,
            ));
        }
    }

    // Scrollable list + pinned `+ New Tab` footer (fixes macOS/Linux non-scrolling overflow!)
    let scroll_list = scrollable(list)
        .id(win.sidebar.scroll_id.clone())
        .height(Length::Fill)
        .width(Length::Fill);

    let fg = chrome.fg;
    let dim = chrome.dim_text;
    let hover = chrome.hover_fill;
    let sep = chrome.separator;
    let new_tab_btn = button(
        row![
            svg(icons::icon("plus"))
                .width(14)
                .height(14)
                .style(move |_, _| svg::Style { color: Some(fg) }),
            text("New Tab").size(12.5).color(fg),
            space::horizontal(),
            text("Ctrl+Shift+T").size(10.5).color(dim),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .on_press(AppMessage::Sidebar(id, Message::NewTab))
    .style(move |_, status| button::Style {
        background: match status {
            button::Status::Hovered => Some(Background::Color(hover)),
            _ => None,
        },
        text_color: fg,
        border: Border { radius: 6.0.into(), ..Default::default() },
        ..Default::default()
    });

    let footer = container(new_tab_btn)
        .padding([6, 8])
        .width(Length::Fill)
        .style(move |_| container::Style {
            border: Border { color: sep, width: 0.5, ..Default::default() },
            ..Default::default()
        });

    let base_alpha = if app.prefs.reduce_transparency {
        1.0
    } else if floating {
        0.96
    } else {
        (cfg.sidebar_opacity as f32 / 100.0).clamp(0.15, 1.0)
    };
    let bg = Color { a: base_alpha, ..chrome.panel };

    let content = mouse_area(
        column![scroll_list, footer]
            .width(Length::Fixed(sw))
            .height(Length::Fill),
    )
    .on_right_press(AppMessage::Sidebar(id, Message::OpenMenu(MenuTarget::Empty)));

    container(content)
        .width(Length::Fixed(sw))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: if floating {
                Border { color: sep, width: 1.0, radius: 10.0.into() }
            } else {
                Border::default()
            },
            shadow: if floating {
                Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.42),
                    offset: Vector::new(4.0, 0.0),
                    blur_radius: 20.0,
                }
            } else {
                Shadow::default()
            },
            ..Default::default()
        })
        .into()
}

fn render_bookmark_row<'a>(
    app: &'a App,
    id: window::Id,
    win: &'a crate::app::TerminalWindow,
    bm: &Bookmark,
    dot_unreach: Color,
    chrome: crate::theme::Chrome,
) -> Element<'a, AppMessage> {
    let bm_id = bm.id;
    let is_renaming = matches!(
        &win.sidebar.renaming,
        Some((RenameTarget::Bookmark(bid), _)) if *bid == bm_id
    );
    if is_renaming {
        let draft = win
            .sidebar
            .renaming
            .as_ref()
            .map(|(_, d)| d.as_str())
            .unwrap_or("");
        return text_input("Bookmark title", draft)
            .on_input(move |s| AppMessage::Sidebar(id, Message::RenameDraft(s)))
            .on_submit(AppMessage::Sidebar(id, Message::CommitRename))
            .padding([4, 6])
            .size(12.5)
            .into();
    }

    let unreachable = app.probe.unreachable(bm_id);
    let fg = chrome.idle_text;
    let dim = chrome.dim_text;
    let hover = chrome.hover_fill;
    let sub = if !bm.command.is_empty() {
        bm.command.clone()
    } else {
        bm.directory.clone()
    };

    let mut top = row![
        svg(icons::icon("pin"))
            .width(12)
            .height(12)
            .style(move |_, _| svg::Style { color: Some(dim) }),
        text(bm.title.clone()).size(12.5).color(fg),
        space::horizontal(),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if unreachable {
        top = top.push(text("●").size(9).color(dot_unreach));
    }

    let row_el = column![top, text(sub).size(11).color(dim)].spacing(2);
    let btn = button(row_el)
        .width(Length::Fill)
        .padding([6, 8])
        .on_press(AppMessage::Sidebar(id, Message::OpenBookmark(bm_id)))
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Hovered => Some(Background::Color(hover)),
                _ => None,
            },
            text_color: fg,
            border: Border { radius: 7.0.into(), ..Default::default() },
            ..Default::default()
        });

    mouse_area(btn)
        .on_right_press(AppMessage::Sidebar(
            id,
            Message::OpenMenu(MenuTarget::Bookmark {
                bookmark_id: bm_id,
                folder: bm.folder.clone(),
            }),
        ))
        .into()
}

#[allow(clippy::too_many_arguments)]
fn render_tab_row<'a>(
    app: &'a App,
    id: window::Id,
    win: &'a crate::app::TerminalWindow,
    idx: usize,
    tab: &'a crate::app::Tab,
    dot_ok: Color,
    dot_exited: Color,
    dot_unreach: Color,
    active_alpha: f32,
    chrome: crate::theme::Chrome,
) -> Element<'a, AppMessage> {
    let tab_id = tab.id;
    let active = idx == win.active;
    let leaves = tab.tree.leaves();
    let is_renaming = matches!(
        &win.sidebar.renaming,
        Some((RenameTarget::Tab(tid), _)) if *tid == tab_id
    );
    if is_renaming {
        let draft = win
            .sidebar
            .renaming
            .as_ref()
            .map(|(_, d)| d.as_str())
            .unwrap_or("");
        return text_input("Tab name", draft)
            .on_input(move |s| AppMessage::Sidebar(id, Message::RenameDraft(s)))
            .on_submit(AppMessage::Sidebar(id, Message::CommitRename))
            .padding([4, 6])
            .size(12.5)
            .into();
    }

    let fg = if active { chrome.fg } else { chrome.idle_text };
    let dim = chrome.dim_text;
    let active_bg = Color { a: chrome.active_fill.a * active_alpha, ..chrome.active_fill };
    let hover = chrome.hover_fill;

    let focused_pane = win.panes.get(&tab.focused);
    let title = tab
        .title
        .clone()
        .or_else(|| focused_pane.map(|p| p.title.clone()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| format!("Tab {}", idx + 1));
    let (cwd, branch) = short_cwd_and_branch(focused_pane.and_then(|p| p.session.foreground_pid()));
    let subtitle = match (cwd.is_empty(), branch.is_empty()) {
        (false, false) => format!("{cwd}  {branch}"),
        (false, true) => cwd,
        (true, false) => branch,
        (true, true) => String::new(),
    };

    let gutter = if idx < 9 { format!("{}", idx + 1) } else { "·".into() };
    let exited = focused_pane.is_some_and(|p| p.exited.is_some());
    let unreach = tab.bookmark.is_some_and(|b| app.probe.unreachable(b));
    let dot_color = if unreach {
        dot_unreach
    } else if exited {
        dot_exited
    } else {
        dot_ok
    };

    let mut top = row![
        text(gutter).size(11).color(dim),
        text(title).size(12.5).color(fg),
        space::horizontal(),
        text(if exited { "○" } else { "●" }).size(9).color(dot_color),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // Split-group miniature layout preview indicator when tab has > 1 pane
    if leaves.len() > 1 {
        let count_tag = format!("{}p", leaves.len());
        top = top.push(text(count_tag).size(10).color(chrome.accent));
    }

    let mut col = column![top].spacing(2);
    if !subtitle.is_empty() {
        col = col.push(text(subtitle).size(11).color(dim));
    }

    // Multi-pane split group sub-rows
    if leaves.len() > 1 {
        for &pid in &leaves {
            let p_active = active && tab.focused == pid;
            let p_title = win
                .panes
                .get(&pid)
                .map(|p| {
                    if p.title.is_empty() {
                        format!("Pane {pid}")
                    } else {
                        p.title.clone()
                    }
                })
                .unwrap_or_else(|| format!("Pane {pid}"));
            let p_color = if p_active { chrome.accent } else { dim };
            col = col.push(
                button(text(format!("↳ {p_title}")).size(11).color(p_color))
                    .width(Length::Fill)
                    .padding([2, 6])
                    .on_press(AppMessage::Sidebar(id, Message::SelectPane(tab_id, pid)))
                    .style(move |_, _| button::Style {
                        background: None,
                        text_color: p_color,
                        ..Default::default()
                    }),
            );
        }
    }

    let bg = if active {
        Some(Background::Color(active_bg))
    } else if leaves.len() > 1 {
        Some(Background::Color(chrome.group_fill))
    } else {
        None
    };
    let border = if leaves.len() > 1 {
        Border { color: chrome.group_edge, width: 1.0, radius: 7.0.into() }
    } else {
        Border { radius: 7.0.into(), ..Default::default() }
    };

    let btn = button(col)
        .width(Length::Fill)
        .padding([6, 8])
        .on_press(AppMessage::Sidebar(id, Message::SelectTab(tab_id)))
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Hovered if !active => Some(Background::Color(hover)),
                _ => bg,
            },
            text_color: fg,
            border,
            ..Default::default()
        });

    mouse_area(btn)
        .on_right_press(AppMessage::Sidebar(
            id,
            Message::OpenMenu(MenuTarget::Tab {
                tab_id,
                bookmark_id: tab.bookmark,
                folder: tab.folder.clone(),
            }),
        ))
        .into()
}

/// Non-layered docked sidebar (used when `layeredWindow = false`).
pub fn view<'a>(app: &'a App, id: window::Id) -> Option<Element<'a, AppMessage>> {
    if !is_docked(app, id) || is_layered(app, id) {
        return None;
    }
    Some(render_sidebar_column(app, id, false))
}

/// Layered window chrome overlay: docked sidebar (when shown) + floating rounded
/// terminal panel header bar.
pub fn panel<'a>(app: &'a App, id: window::Id) -> Option<Element<'a, AppMessage>> {
    if !is_layered(app, id) {
        return None;
    }
    let win = app.windows.get(&id)?;
    let cfg = app.config();
    let chrome = app.chrome;
    let gap = cfg.panel_gap as f32;
    let fg = chrome.fg;
    let dim = chrome.dim_text;
    let hover = chrome.hover_fill;

    let toggle_btn = button(
        svg(icons::icon("terminal"))
            .width(14)
            .height(14)
            .style(move |_, _| svg::Style { color: Some(fg) }),
    )
    .padding([4, 7])
    .on_press(AppMessage::Sidebar(id, Message::ToggleSidebar))
    .style(move |_, status| button::Style {
        background: match status {
            button::Status::Hovered => Some(Background::Color(hover)),
            _ => None,
        },
        border: Border { radius: 5.0.into(), ..Default::default() },
        ..Default::default()
    });

    let title_str = win.display_title(cfg);
    let mut header_row = row![
        toggle_btn,
        space::horizontal(),
        text(title_str).size(12.5).color(fg),
        space::horizontal(),
    ]
    .align_y(Alignment::Center)
    .padding([0, 10])
    .height(Length::Fixed(PANEL_HEADER_HEIGHT));

    if cfg.no_decorations {
        let mk_ctrl = |label: &'static str, msg: Message| {
            button(text(label).size(11).color(dim))
                .padding([2, 6])
                .on_press(AppMessage::Sidebar(id, msg))
                .style(move |_, status| button::Style {
                    background: match status {
                        button::Status::Hovered => Some(Background::Color(hover)),
                        _ => None,
                    },
                    border: Border { radius: 4.0.into(), ..Default::default() },
                    ..Default::default()
                })
        };
        header_row = header_row
            .push(mk_ctrl("—", Message::MinimizeWindow))
            .push(mk_ctrl("□", Message::MaximizeWindow))
            .push(mk_ctrl("×", Message::CloseWindow));
    }

    let header = mouse_area(container(header_row).width(Length::Fill))
        .on_press(AppMessage::Sidebar(id, Message::DragWindow));

    let right_col = column![
        space::vertical().height(Length::Fixed(gap)),
        header,
        space::vertical(),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    if win.sidebar.shown {
        let sb = render_sidebar_column(app, id, false);
        Some(row![sb, right_col].width(Length::Fill).height(Length::Fill).into())
    } else {
        Some(right_col.into())
    }
}

/// Edge-reveal floating sidebar overlay when hidden in layered mode.
pub fn peek<'a>(app: &'a App, id: window::Id) -> Option<Element<'a, AppMessage>> {
    if !is_layered(app, id) {
        return None;
    }
    let win = app.windows.get(&id)?;
    if win.sidebar.shown || !win.sidebar.peeking {
        return None;
    }
    let sb = render_sidebar_column(app, id, true);
    Some(
        row![container(sb).padding(6), space::horizontal()]
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    )
}

/// Context menu popup (uses stable IDs from `MenuTarget`, never row indices).
pub fn menu<'a>(app: &'a App, id: window::Id) -> Option<Element<'a, AppMessage>> {
    let win = app.windows.get(&id)?;
    let ctx = win.sidebar.menu.as_ref()?;
    let chrome = app.chrome;
    let folders: Vec<String> = app
        .shelf
        .lock()
        .unwrap()
        .folders
        .iter()
        .map(|f| f.name.clone())
        .collect();

    let mut items = Vec::new();
    match &ctx.target {
        MenuTarget::Tab { tab_id, bookmark_id, folder } => {
            let tid = *tab_id;
            let current_title = win
                .tabs
                .iter()
                .find(|t| t.id == tid)
                .and_then(|t| t.title.clone())
                .unwrap_or_default();
            items.push(MenuItem::Action {
                label: "Rename Tab…".into(),
                message: AppMessage::Sidebar(
                    id,
                    Message::StartRename(RenameTarget::Tab(tid), current_title),
                ),
                checked: false,
                destructive: false,
                indented: false,
            });
            if let Some(bm_id) = bookmark_id {
                items.push(MenuItem::Action {
                    label: "Unpin Bookmark".into(),
                    message: AppMessage::Sidebar(id, Message::UnpinBookmark(*bm_id)),
                    checked: false,
                    destructive: false,
                    indented: false,
                });
            } else {
                items.push(MenuItem::Action {
                    label: "Pin as Bookmark".into(),
                    message: AppMessage::Sidebar(id, Message::PinTab(tid)),
                    checked: false,
                    destructive: false,
                    indented: false,
                });
            }
            if !folders.is_empty() {
                items.push(MenuItem::Separator);
                items.push(MenuItem::Heading("Move to Folder".into()));
                for f in &folders {
                    items.push(MenuItem::Action {
                        label: f.clone(),
                        message: AppMessage::Sidebar(id, Message::MoveTabToFolder(tid, f.clone())),
                        checked: f == folder,
                        destructive: false,
                        indented: true,
                    });
                }
                if !folder.is_empty() {
                    items.push(MenuItem::Action {
                        label: "Remove from Folder".into(),
                        message: AppMessage::Sidebar(
                            id,
                            Message::MoveTabToFolder(tid, String::new()),
                        ),
                        checked: false,
                        destructive: false,
                        indented: true,
                    });
                }
            }
            items.push(MenuItem::Separator);
            items.push(MenuItem::Action {
                label: "Close Tab".into(),
                message: AppMessage::Sidebar(id, Message::CloseTab(tid)),
                checked: false,
                destructive: true,
                indented: false,
            });
        }
        MenuTarget::Bookmark { bookmark_id, folder } => {
            let bid = *bookmark_id;
            let title = app
                .shelf
                .lock()
                .unwrap()
                .find(bid)
                .map(|b| b.title.clone())
                .unwrap_or_default();
            items.push(MenuItem::Action {
                label: "Open Bookmark".into(),
                message: AppMessage::Sidebar(id, Message::OpenBookmark(bid)),
                checked: false,
                destructive: false,
                indented: false,
            });
            items.push(MenuItem::Action {
                label: "Rename Bookmark…".into(),
                message: AppMessage::Sidebar(
                    id,
                    Message::StartRename(RenameTarget::Bookmark(bid), title),
                ),
                checked: false,
                destructive: false,
                indented: false,
            });
            if !folders.is_empty() {
                items.push(MenuItem::Separator);
                items.push(MenuItem::Heading("Move to Folder".into()));
                for f in &folders {
                    items.push(MenuItem::Action {
                        label: f.clone(),
                        message: AppMessage::Sidebar(
                            id,
                            Message::MoveBookmarkToFolder(bid, f.clone()),
                        ),
                        checked: f == folder,
                        destructive: false,
                        indented: true,
                    });
                }
            }
            items.push(MenuItem::Separator);
            items.push(MenuItem::Action {
                label: "Unpin Bookmark".into(),
                message: AppMessage::Sidebar(id, Message::UnpinBookmark(bid)),
                checked: false,
                destructive: true,
                indented: false,
            });
        }
        MenuTarget::Folder { name } => {
            items.push(MenuItem::Action {
                label: "Rename Folder…".into(),
                message: AppMessage::Sidebar(
                    id,
                    Message::StartRename(RenameTarget::Folder(name.clone()), name.clone()),
                ),
                checked: false,
                destructive: false,
                indented: false,
            });
            items.push(MenuItem::Separator);
            items.push(MenuItem::Heading("Icon".into()));
            for (label, icon_key) in [
                ("Folder", "folder"),
                ("Terminal", "terminal"),
                ("Server", "server"),
                ("Cloud", "cloud"),
                ("Code", "code"),
                ("Database", "database"),
                ("Globe", "globe"),
                ("Star", "star"),
            ] {
                items.push(MenuItem::Action {
                    label: label.into(),
                    message: AppMessage::Sidebar(
                        id,
                        Message::SetFolderIcon(name.clone(), icon_key.into()),
                    ),
                    checked: false,
                    destructive: false,
                    indented: true,
                });
            }
            items.push(MenuItem::Separator);
            items.push(MenuItem::Action {
                label: "Delete Folder…".into(),
                message: AppMessage::Sidebar(id, Message::RequestDeleteFolder(name.clone())),
                checked: false,
                destructive: true,
                indented: false,
            });
        }
        MenuTarget::Empty => {
            items.push(MenuItem::Action {
                label: "New Tab".into(),
                message: AppMessage::Sidebar(id, Message::NewTab),
                checked: false,
                destructive: false,
                indented: false,
            });
            items.push(MenuItem::Action {
                label: "New Folder".into(),
                message: AppMessage::Sidebar(id, Message::NewFolder),
                checked: false,
                destructive: false,
                indented: false,
            });
        }
    }

    Some(menu::popup(
        items,
        ctx.at,
        AppMessage::Sidebar(id, Message::CloseMenu),
        chrome.panel,
        chrome.fg,
        chrome.dim_text,
        chrome.hover_fill,
        chrome.separator,
    ))
}

/// Delete-folder confirmation modal naming the actual `bookmarks.toml` file.
pub fn modal<'a>(app: &'a App, id: window::Id) -> Option<Element<'a, AppMessage>> {
    let win = app.windows.get(&id)?;
    let folder = win.sidebar.delete_folder.as_ref()?;
    let chrome = app.chrome;
    let bm_file = app
        .bookmarks_path()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "bookmarks.toml".into());

    Some(modal::confirm(
        format!("Delete folder “{folder}”?"),
        format!(
            "Ungroup keeps open tabs and bookmarks; Close Tabs closes live sessions in this folder and removes its bookmarks from {bm_file}."
        ),
        vec![
            ModalAction {
                label: "Cancel".into(),
                message: AppMessage::Sidebar(id, Message::CancelDeleteFolder),
                destructive: false,
                primary: false,
            },
            ModalAction {
                label: "Ungroup".into(),
                message: AppMessage::Sidebar(
                    id,
                    Message::ConfirmDeleteFolder(folder.clone(), false),
                ),
                destructive: false,
                primary: true,
            },
            ModalAction {
                label: "Close Tabs".into(),
                message: AppMessage::Sidebar(
                    id,
                    Message::ConfirmDeleteFolder(folder.clone(), true),
                ),
                destructive: true,
                primary: false,
            },
        ],
        AppMessage::Sidebar(id, Message::CancelDeleteFolder),
        chrome.panel,
        chrome.fg,
        chrome.dim_text,
        chrome.separator,
    ))
}
