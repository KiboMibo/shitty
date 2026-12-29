//! Command Palette overlay (`Ctrl+Shift+K`): unified search over Bookmarks,
//! SSH Config Hosts, Teleport Hosts, Folders, Apps, Environments, and Actions,
//! with clickable mode filter chips, adaptive light/dark highlight contrast,
//! detail pane (>= 600px), and `Enter` / `Alt+Enter` / `Ctrl+B` / `Tab`.

use std::path::PathBuf;

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, space, text, text_input,
};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Shadow, Task, Vector, window,
};
use shitty_config::{Bookmark, SshHost, TeleportHost};

use crate::app::{App, Message as AppMessage, Overlay, new_tab, shellexpand};
use crate::palette_engine::{self, Action as PAction, Item, Kind, Mode, PER_SECTION, Row, Sources, Target};
use crate::terminal;

#[derive(Clone, Debug, Default)]
pub struct State {
    pub query: String,
    pub selected: usize,
    pub items: Vec<Item>,
    pub rows: Vec<Row>,
    pub recents: Vec<String>,
    pub ssh_hosts: Vec<SshHost>,
    pub teleport: Vec<TeleportHost>,
    pub current_env: String,
}

#[derive(Clone, Debug)]
pub enum Message {
    QueryChanged(String),
    SelectMode(Mode),
    Activate(usize, bool),
    BookmarkSelected,
    Close,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn opened(app: &mut App, id: window::Id) {
    let home = home_dir();
    let ssh_hosts = shitty_config::ssh::ssh_config_hosts_from_home(&home);
    let recents = palette_engine::recents_path(&app.bookmarks_path())
        .map(|p| palette_engine::load_recents(&p))
        .unwrap_or_default();
    if let Some(Overlay::Palette(s)) = app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut()) {
        s.ssh_hosts = ssh_hosts;
        s.recents = recents;
        s.query.clear();
    }
    rebuild(app, id);
}

fn rebuild(app: &mut App, id: window::Id) {
    let home = home_dir();
    let shelf = app.shelf.lock().unwrap();
    let cfg = app.cfg.clone();
    let Some(Overlay::Palette(s)) = app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
    else {
        return;
    };
    let sources = Sources {
        home: &home,
        shelf: Some(&*shelf),
        ssh_hosts: &s.ssh_hosts,
        teleport: &s.teleport,
        apps: &cfg.app,
        envs: &cfg.env,
        current_env: &s.current_env,
        teleport_login: cfg.teleport_login.as_deref().unwrap_or(""),
        recents: &s.recents,
    };
    let mut items = palette_engine::collect(&sources);
    let clone_dir = shellexpand(&cfg.clone_directory);
    if let Some(clone) = palette_engine::clone_item(&s.query, &clone_dir) {
        items.push(clone);
    }
    let (m, rest) = palette_engine::mode(&s.query);
    if m == Mode::Folders && (rest.starts_with('/') || rest.starts_with('~')) {
        items.extend(palette_engine::directory_items(rest, &home));
    }
    let rows = palette_engine::query(&items, &s.query, &s.recents, PER_SECTION);
    s.items = items;
    s.rows = rows;
    s.selected = palette_engine::first_item(&s.rows);
}

pub fn route_event(app: &mut App, id: window::Id, event: &Event) -> Task<AppMessage> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return Task::none();
    };
    match key {
        Key::Named(Named::Escape) => update(app, id, Message::Close),
        Key::Named(Named::ArrowDown) => {
            if let Some(Overlay::Palette(s)) =
                app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
            {
                s.selected = palette_engine::step(&s.rows, s.selected, 1);
            }
            Task::none()
        }
        Key::Named(Named::ArrowUp) => {
            if let Some(Overlay::Palette(s)) =
                app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
            {
                s.selected = palette_engine::step(&s.rows, s.selected, -1);
            }
            Task::none()
        }
        Key::Named(Named::Tab) => {
            let home = home_dir();
            let completed = {
                let Some(Overlay::Palette(s)) =
                    app.windows.get(&id).and_then(|w| w.overlay.as_ref())
                else {
                    return Task::none();
                };
                let sel = selected_item(s);
                palette_engine::complete_text(&s.query, &home, sel)
            };
            if let Some(next) = completed {
                return update(app, id, Message::QueryChanged(next));
            }
            Task::none()
        }
        Key::Named(Named::Enter) => {
            let sel = match app.windows.get(&id).and_then(|w| w.overlay.as_ref()) {
                Some(Overlay::Palette(s)) => s.selected,
                _ => return Task::none(),
            };
            update(app, id, Message::Activate(sel, modifiers.alt()))
        }
        Key::Character(c) if modifiers.control() && c.eq_ignore_ascii_case("b") => {
            update(app, id, Message::BookmarkSelected)
        }
        _ => Task::none(),
    }
}

fn selected_item(s: &State) -> Option<&Item> {
    match s.rows.get(s.selected)? {
        Row::Item { index, .. } => s.items.get(*index),
        Row::Heading(_) => None,
    }
}

pub fn update(app: &mut App, id: window::Id, msg: Message) -> Task<AppMessage> {
    match msg {
        Message::QueryChanged(q) => {
            if let Some(Overlay::Palette(s)) =
                app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
            {
                s.query = q;
            }
            rebuild(app, id);
            Task::none()
        }
        Message::SelectMode(target_mode) => {
            let next_query = {
                let Some(Overlay::Palette(s)) =
                    app.windows.get(&id).and_then(|w| w.overlay.as_ref())
                else {
                    return Task::none();
                };
                let (_, rest) = palette_engine::mode(&s.query);
                let prefix = target_mode.prefix();
                if prefix.is_empty() {
                    rest.to_string()
                } else if rest.is_empty() {
                    format!("{prefix} ")
                } else {
                    format!("{prefix} {rest}")
                }
            };
            update(app, id, Message::QueryChanged(next_query))
        }
        Message::BookmarkSelected => {
            let item = match app.windows.get(&id).and_then(|w| w.overlay.as_ref()) {
                Some(Overlay::Palette(s)) => selected_item(s).cloned(),
                _ => None,
            };
            if let Some(item) = item
                && item.kind != Kind::Action
                && item.kind != Kind::Bookmark
            {
                let plan = palette_engine::plan(
                    &item,
                    Target::NewTab,
                    app.cfg.teleport_login.as_deref().unwrap_or(""),
                );
                let ok = app
                    .shelf
                    .lock()
                    .unwrap()
                    .pin(&Bookmark {
                        id: 0,
                        title: item.title,
                        command: plan.command,
                        directory: plan.directory,
                        folder: String::new(),
                    })
                    .is_some();
                app.shelf_failed(ok);
                if ok {
                    app.reload_shelf();
                    rebuild(app, id);
                }
            }
            Task::none()
        }
        Message::Activate(row_idx, current_tab) => {
            let recents_path = palette_engine::recents_path(&app.bookmarks_path());
            let item = {
                let Some(Overlay::Palette(s)) =
                    app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
                else {
                    return Task::none();
                };
                let Some(&Row::Item { index, .. }) = s.rows.get(row_idx) else {
                    return Task::none();
                };
                let Some(item) = s.items.get(index).cloned() else {
                    return Task::none();
                };
                palette_engine::remember(recents_path.as_deref(), &item.key, &mut s.recents);
                item
            };
            // Two actions pivot the palette into a sub-mode instead of closing it.
            match item.action {
                PAction::OpenFolder => return update(app, id, Message::QueryChanged("/ ".into())),
                PAction::Clone => return update(app, id, Message::QueryChanged("> clone ".into())),
                PAction::NewTab => {
                    if let Some(win) = app.windows.get_mut(&id) {
                        win.overlay = None;
                    }
                    return crate::app::perform(app, id, crate::action::Action::NewTab);
                }
                _ => {}
            }
            if let Some(win) = app.windows.get_mut(&id) {
                win.overlay = None;
            }
            let at_prompt = app
                .windows
                .get(&id)
                .and_then(|w| w.focused_pane())
                .is_some_and(|p| p.session.foreground_pid() == Some(p.session.child_pid()));
            let target = palette_engine::effective_target(
                if current_tab { Target::CurrentTab } else { Target::NewTab },
                at_prompt,
            );
            let plan = palette_engine::plan(
                &item,
                target,
                app.cfg.teleport_login.as_deref().unwrap_or(""),
            );
            if target == Target::CurrentTab && !plan.typed.is_empty() {
                if let Some(pane) = app.windows.get_mut(&id).and_then(|w| w.focused_pane_mut()) {
                    let mut bytes = plan.typed.into_bytes();
                    bytes.push(b'\r');
                    pane.session.with_core(|vt| vt.paste(&bytes));
                    pane.snapshot = pane.session.snapshot();
                }
                return Task::none();
            }
            let cfg = app.cfg.clone();
            let reg = app.registry.clone();
            let dir = if plan.directory.is_empty() {
                None
            } else {
                Some(PathBuf::from(shellexpand(&plan.directory)))
            };
            let prog = if plan.command.is_empty() {
                None
            } else {
                let sh = cfg
                    .shell
                    .clone()
                    .or_else(|| std::env::var("SHELL").ok())
                    .unwrap_or_else(|| "/bin/sh".into());
                Some(vec![sh, "-c".into(), plan.command])
            };
            let title = if plan.title.is_empty() { None } else { Some(plan.title) };
            if let Some(win) = app.windows.get_mut(&id) {
                let mut tab = new_tab(&reg, &cfg, win, dir, prog, title, String::new());
                if item.bookmark != 0 {
                    tab.bookmark = Some(item.bookmark);
                }
                win.tabs.push(tab);
                win.active = win.tabs.len() - 1;
            }
            terminal::relayout(app, id);
            crate::ui::sidebar::scroll_to_active(app, id);
            crate::a11y::refresh(app);
            Task::none()
        }
        Message::Close => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.overlay = None;
            }
            Task::none()
        }
    }
}

fn is_light(c: Color) -> bool {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b > 0.55
}

pub fn view<'a>(app: &'a App, id: window::Id) -> Element<'a, AppMessage> {
    let Some(win) = app.windows.get(&id) else {
        return container(space()).into();
    };
    let Some(Overlay::Palette(state)) = &win.overlay else {
        return container(space()).into();
    };
    let chrome = app.chrome;
    let light = is_light(chrome.panel);
    let match_color = if light {
        Color::from_rgb(0.60, 0.36, 0.0)
    } else {
        Color::from_rgb(0.94, 0.78, 0.45)
    };
    let badge_color = if light {
        Color::from_rgb(0.12, 0.38, 0.78)
    } else {
        Color::from_rgb(0.48, 0.64, 0.97)
    };

    // Clickable mode filter chips
    let (active_mode, _) = palette_engine::mode(&state.query);
    let modes = [
        (Mode::All, "All"),
        (Mode::Hosts, "@ Hosts"),
        (Mode::Folders, "/ Folders"),
        (Mode::Actions, "> Actions"),
        (Mode::Apps, "! Apps"),
        (Mode::Env, "$ Env"),
    ];
    let mut chips = row![].spacing(6).align_y(Alignment::Center);
    for (m, label) in modes {
        let on = m == active_mode;
        let fill = if on { chrome.active_fill } else { Color::TRANSPARENT };
        let hover = chrome.hover_fill;
        let fg = if on { chrome.fg } else { chrome.dim_text };
        let border_c = if on { chrome.accent } else { chrome.separator };
        let chip = button(text(label).size(11.5).color(fg))
            .padding([3, 8])
            .on_press(AppMessage::Palette(id, Message::SelectMode(m)))
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Hovered if !on => hover,
                    _ => fill,
                })),
                text_color: fg,
                border: Border { color: border_c, width: 1.0, radius: 10.0.into() },
                ..Default::default()
            });
        chips = chips.push(chip);
    }

    let sel = state.selected;
    let input = text_input("Search bookmarks, SSH hosts, folders, apps, actions…", &state.query)
        .on_input(move |q| AppMessage::Palette(id, Message::QueryChanged(q)))
        .on_submit(AppMessage::Palette(id, Message::Activate(sel, false)))
        .padding([8, 10])
        .size(14);

    // Result rows
    let mut list_col = column![].spacing(2);
    if state.rows.is_empty() {
        list_col = list_col.push(
            container(text("No matching items.").size(12.5).color(chrome.dim_text)).padding(14),
        );
    } else {
        for (row_idx, entry) in state.rows.iter().enumerate() {
            match entry {
                Row::Heading(h) => {
                    list_col = list_col.push(
                        container(text(*h).size(11).color(chrome.dim_text)).padding(
                            iced::Padding { top: 6.0, right: 8.0, bottom: 2.0, left: 8.0 },
                        ),
                    );
                }
                Row::Item { index, marks } => {
                    let Some(item) = state.items.get(*index) else { continue };
                    let is_sel = row_idx == state.selected;
                    let bg = if is_sel { chrome.active_fill } else { Color::TRANSPARENT };
                    let hover = chrome.hover_fill;
                    let fg = chrome.fg;
                    let dim = chrome.dim_text;
                    let title_color = if !marks.is_empty() { match_color } else { fg };
                    let star = if item.star { "★ " } else { "" };

                    let mut r = row![
                        column![
                            text(format!("{star}{}", item.title)).size(13).color(title_color),
                            text(&item.subtitle).size(11).color(dim),
                        ]
                        .spacing(1),
                        space::horizontal(),
                    ]
                    .align_y(Alignment::Center);
                    if !item.badge.is_empty() {
                        r = r.push(text(&item.badge).size(10.5).color(badge_color));
                    }
                    let btn = button(r)
                        .width(Length::Fill)
                        .padding([6, 10])
                        .on_press(AppMessage::Palette(id, Message::Activate(row_idx, false)))
                        .style(move |_, status| button::Style {
                            background: Some(Background::Color(match status {
                                button::Status::Hovered if !is_sel => hover,
                                _ => bg,
                            })),
                            text_color: fg,
                            border: Border { radius: 6.0.into(), ..Default::default() },
                            ..Default::default()
                        });
                    list_col = list_col.push(btn);
                }
            }
        }
    }

    let list_scroll = scrollable(list_col).height(Length::Fixed(320.0)).width(Length::Fill);

    // Optional right-hand detail pane when window width >= 600
    let body: Element<'a, AppMessage> = if win.inner_size.width >= 600.0 {
        let mut detail_col = column![].spacing(6);
        if let Some(item) = selected_item(state) {
            detail_col = detail_col.push(text(&item.title).size(14).color(chrome.fg));
            if !item.subtitle.is_empty() {
                detail_col = detail_col.push(text(&item.subtitle).size(12).color(chrome.dim_text));
            }
            for (k, v) in &item.details {
                detail_col = detail_col.push(
                    column![
                        text(k).size(10.5).color(chrome.dim_text),
                        text(v).size(12).color(chrome.fg),
                    ]
                    .spacing(1),
                );
            }
        } else {
            detail_col = detail_col.push(text("Select an item").size(12).color(chrome.dim_text));
        }
        let sep = chrome.separator;
        let detail = container(scrollable(detail_col))
            .width(Length::Fixed(220.0))
            .height(Length::Fixed(320.0))
            .padding([8, 12])
            .style(move |_| container::Style {
                border: Border { color: sep, width: 0.5, radius: 8.0.into() },
                ..Default::default()
            });
        row![list_scroll, detail].spacing(10).into()
    } else {
        list_scroll.into()
    };

    let footer = container(
        text("↵ new tab · Alt+↵ this tab · Ctrl+B bookmark · Tab complete · Esc close")
            .size(11)
            .color(chrome.dim_text),
    )
    .padding([4, 8]);

    let panel_bg = Color { a: 0.98, ..chrome.panel };
    let border = chrome.separator;
    let card_width = if win.inner_size.width >= 600.0 { 640.0 } else { 460.0 };
    let card = container(column![chips, input, body, footer].spacing(8))
        .width(Length::Fixed(card_width))
        .padding(12)
        .style(move |_| container::Style {
            background: Some(Background::Color(panel_bg)),
            border: Border { color: border, width: 1.0, radius: 12.0.into() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: Vector::new(0.0, 12.0),
                blur_radius: 30.0,
            },
            ..Default::default()
        });

    let backdrop = container(
        column![space::vertical().height(Length::Fixed(56.0)), card]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.35))),
        ..Default::default()
    });

    mouse_area(backdrop)
        .on_press(AppMessage::Palette(id, Message::Close))
        .into()
}
