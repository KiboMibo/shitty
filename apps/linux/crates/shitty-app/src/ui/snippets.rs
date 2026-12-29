//! Command Snippets quick-access overlay (`Ctrl+Shift+P` / `QuickAccess`):
//! case-insensitive search over `config.snippet` (`name=command`), Enter runs
//! (pastes + newline), Shift+Enter pastes without submitting, Esc closes.

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{button, column, container, mouse_area, row, scrollable, space, text, text_input};
use iced::{Alignment, Background, Border, Color, Element, Event, Length, Shadow, Task, Vector, window};

use crate::app::{App, Message as AppMessage, Overlay};

#[derive(Clone, Debug, Default)]
pub struct State {
    pub query: String,
    pub selected: usize,
}

#[derive(Clone, Debug)]
pub enum Message {
    QueryChanged(String),
    Run(usize),
    Paste(usize),
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub name: String,
    pub command: String,
}

/// Parse `name=command` entries and filter case-insensitively by `query`.
pub fn filter_snippets(raw: &[String], query: &str) -> Vec<Snippet> {
    let q = query.trim().to_ascii_lowercase();
    raw.iter()
        .filter_map(|entry| {
            let (name, cmd) = entry.split_once('=')?;
            let name = name.trim();
            let cmd = cmd.trim();
            if name.is_empty() || cmd.is_empty() {
                return None;
            }
            if !q.is_empty()
                && !name.to_ascii_lowercase().contains(&q)
                && !cmd.to_ascii_lowercase().contains(&q)
            {
                return None;
            }
            Some(Snippet { name: name.to_string(), command: cmd.to_string() })
        })
        .collect()
}

pub fn route_event(app: &mut App, id: window::Id, event: &Event) -> Task<AppMessage> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return Task::none();
    };
    let matches = {
        let Some(win) = app.windows.get(&id) else {
            return Task::none();
        };
        let Some(Overlay::Snippets(state)) = &win.overlay else {
            return Task::none();
        };
        filter_snippets(&app.cfg.snippet, &state.query)
    };
    match key {
        Key::Named(Named::Escape) => update(app, id, Message::Close),
        Key::Named(Named::ArrowDown) => {
            if let Some(Overlay::Snippets(s)) =
                app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
                && !matches.is_empty()
            {
                s.selected = (s.selected + 1) % matches.len();
            }
            Task::none()
        }
        Key::Named(Named::ArrowUp) => {
            if let Some(Overlay::Snippets(s)) =
                app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
                && !matches.is_empty()
            {
                s.selected = (s.selected + matches.len() - 1) % matches.len();
            }
            Task::none()
        }
        Key::Named(Named::Enter) => {
            let idx = match app.windows.get(&id).and_then(|w| w.overlay.as_ref()) {
                Some(Overlay::Snippets(s)) => s.selected,
                _ => return Task::none(),
            };
            if modifiers.shift() {
                update(app, id, Message::Paste(idx))
            } else {
                update(app, id, Message::Run(idx))
            }
        }
        _ => Task::none(),
    }
}

pub fn update(app: &mut App, id: window::Id, msg: Message) -> Task<AppMessage> {
    match msg {
        Message::QueryChanged(q) => {
            if let Some(Overlay::Snippets(s)) =
                app.windows.get_mut(&id).and_then(|w| w.overlay.as_mut())
            {
                s.query = q;
                s.selected = 0;
            }
            Task::none()
        }
        Message::Run(idx) => apply(app, id, idx, true),
        Message::Paste(idx) => apply(app, id, idx, false),
        Message::Close => {
            if let Some(win) = app.windows.get_mut(&id) {
                win.overlay = None;
            }
            Task::none()
        }
    }
}

fn apply(app: &mut App, id: window::Id, idx: usize, submit: bool) -> Task<AppMessage> {
    let snippet = {
        let Some(win) = app.windows.get(&id) else {
            return Task::none();
        };
        let Some(Overlay::Snippets(s)) = &win.overlay else {
            return Task::none();
        };
        filter_snippets(&app.cfg.snippet, &s.query).get(idx).cloned()
    };
    if let Some(win) = app.windows.get_mut(&id) {
        win.overlay = None;
        if let Some(snip) = snippet
            && let Some(pane) = win.focused_pane_mut()
        {
            let mut payload = snip.command;
            if submit {
                payload.push('\r');
            }
            pane.session.with_core(|vt| vt.paste(payload.as_bytes()));
            pane.snapshot = pane.session.snapshot();
        }
    }
    Task::none()
}

pub fn view<'a>(app: &'a App, id: window::Id) -> Element<'a, AppMessage> {
    let Some(Overlay::Snippets(state)) = app.windows.get(&id).and_then(|w| w.overlay.as_ref())
    else {
        return container(space()).into();
    };
    let chrome = app.chrome;
    let items = filter_snippets(&app.cfg.snippet, &state.query);
    let selected = state.selected.min(items.len().saturating_sub(1));

    let input = text_input("Filter command snippets…", &state.query)
        .on_input(move |q| AppMessage::Snippets(id, Message::QueryChanged(q)))
        .on_submit(AppMessage::Snippets(id, Message::Run(selected)))
        .padding([8, 10])
        .size(13.5);

    let list_el: Element<'a, AppMessage> = if items.is_empty() {
        container(
            text(if app.cfg.snippet.is_empty() {
                "No snippets configured. Add snippet = [\"name=command\"] in shitty.toml."
            } else {
                "No matching snippets."
            })
            .size(12.5)
            .color(chrome.dim_text),
        )
        .padding(16)
        .into()
    } else {
        let mut col = column![].spacing(2);
        for (idx, item) in items.into_iter().enumerate() {
            let is_sel = idx == selected;
            let bg = if is_sel { chrome.active_fill } else { Color::TRANSPARENT };
            let hover = chrome.hover_fill;
            let fg = chrome.fg;
            let dim = chrome.dim_text;
            let row_btn = button(
                row![
                    text(item.name).size(13).color(fg),
                    space::horizontal(),
                    text(item.command).size(11.5).color(dim),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 10])
            .on_press(AppMessage::Snippets(id, Message::Run(idx)))
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Hovered if !is_sel => hover,
                    _ => bg,
                })),
                text_color: fg,
                border: Border { radius: 6.0.into(), ..Default::default() },
                ..Default::default()
            });
            col = col.push(row_btn);
        }
        scrollable(col).height(Length::Fixed(260.0)).into()
    };

    let footer = container(
        text("Enter runs · Shift+Enter pastes · Esc closes")
            .size(11)
            .color(chrome.dim_text),
    )
    .padding([6, 10]);

    let panel_bg = Color { a: 0.98, ..chrome.panel };
    let border = chrome.separator;
    let card = container(column![input, list_el, footer].spacing(6))
        .width(Length::Fixed(520.0))
        .padding(10)
        .style(move |_| container::Style {
            background: Some(Background::Color(panel_bg)),
            border: Border { color: border, width: 1.0, radius: 12.0.into() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: Vector::new(0.0, 10.0),
                blur_radius: 28.0,
            },
            ..Default::default()
        });

    let backdrop = container(
        column![space::vertical().height(Length::Fixed(72.0)), card]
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
        .on_press(AppMessage::Snippets(id, Message::Close))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_snippets_parses_and_matches_case_insensitively() {
        let raw = vec![
            "Deploy=kubectl apply -f .".into(),
            "Logs = docker compose logs -f".into(),
            "invalid-no-equals".into(),
        ];
        assert_eq!(filter_snippets(&raw, "").len(), 2);
        let hits = filter_snippets(&raw, "DOCKER");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "Logs");
    }
}
