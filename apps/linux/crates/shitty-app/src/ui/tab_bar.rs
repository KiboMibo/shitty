//! Top tab bar (`tabBar = "top"`) with `autoHideChrome` hover overlay.

use iced::widget::{button, column, container, row, space, svg, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Task, window};
use shitty_config::TabBar;

use crate::action::Action;
use crate::app::{App, Message as AppMessage};
use crate::terminal::{self, TOP_TAB_BAR_HEIGHT};
use crate::ui::icons;

#[derive(Clone, Debug)]
pub enum Message {
    Select(usize),
    Close(usize),
    NewTab,
}

/// Update auto-hide hover visibility when the cursor moves near the top edge.
pub fn pointer_moved(app: &mut App, id: window::Id, pos: Point) {
    if !app.cfg.auto_hide_chrome || app.cfg.tab_bar != TabBar::Top {
        return;
    }
    if let Some(win) = app.windows.get_mut(&id) {
        win.sidebar.top_bar_hovered = pos.y <= TOP_TAB_BAR_HEIGHT + 6.0;
    }
}

pub fn update(app: &mut App, id: window::Id, msg: Message) -> Task<AppMessage> {
    match msg {
        Message::Select(index) => {
            if let Some(win) = app.windows.get_mut(&id)
                && index < win.tabs.len()
            {
                win.active = index;
                terminal::relayout(app, id);
                crate::a11y::refresh(app);
            }
            Task::none()
        }
        Message::Close(index) => {
            let empty = {
                let Some(win) = app.windows.get_mut(&id) else {
                    return Task::none();
                };
                if index >= win.tabs.len() {
                    return Task::none();
                }
                let removed = win.tabs.remove(index);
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
        Message::NewTab => crate::app::perform(app, id, Action::NewTab),
    }
}

pub fn view<'a>(app: &'a App, id: window::Id) -> Option<Element<'a, AppMessage>> {
    let cfg = app.config();
    if !cfg.tabs || cfg.tab_bar != TabBar::Top {
        return None;
    }
    let win = app.windows.get(&id)?;
    if win.tabs.len() < 2 {
        return None;
    }
    if cfg.auto_hide_chrome && !win.sidebar.top_bar_hovered {
        return None;
    }
    let chrome = app.chrome;
    let accent = if win.focused {
        chrome.accent
    } else {
        Color { a: 0.45, ..chrome.accent }
    };

    let mut strip = row![].spacing(1).height(Length::Fixed(TOP_TAB_BAR_HEIGHT));
    for (idx, tab) in win.tabs.iter().enumerate() {
        let active = idx == win.active;
        let label = tab
            .title
            .clone()
            .or_else(|| {
                win.panes
                    .get(&tab.focused)
                    .map(|p| p.title.clone())
                    .filter(|t| !t.is_empty())
            })
            .unwrap_or_else(|| format!("Tab {}", idx + 1));
        let shortcut = if idx < 9 { format!("Alt+{}", idx + 1) } else { String::new() };
        let fg = if active { chrome.fg } else { chrome.idle_text };
        let dim = chrome.dim_text;
        let bg = if active { chrome.active_fill } else { chrome.panel };
        let hover = chrome.hover_fill;

        let close_btn = button(
            svg(icons::icon("close"))
                .width(12)
                .height(12)
                .style(move |_, _| svg::Style { color: Some(dim) }),
        )
        .padding([2, 4])
        .on_press(AppMessage::TabBar(id, Message::Close(idx)))
        .style(|_, status| button::Style {
            background: match status {
                button::Status::Hovered => Some(Background::Color(Color { a: 0.14, ..Color::WHITE })),
                _ => None,
            },
            border: Border { radius: 4.0.into(), ..Default::default() },
            ..Default::default()
        });

        let cell_content = row![
            close_btn,
            space::horizontal(),
            text(label).size(12.5).color(fg),
            space::horizontal(),
            text(shortcut).size(10.5).color(dim),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .padding([0, 8]);

        let accent_bar = container(space())
            .width(Length::Fill)
            .height(Length::Fixed(if active { 2.0 } else { 0.0 }))
            .style(move |_| container::Style {
                background: Some(Background::Color(accent)),
                ..Default::default()
            });

        let tab_btn = button(column![cell_content, accent_bar].height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(0)
            .on_press(AppMessage::TabBar(id, Message::Select(idx)))
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Hovered if !active => hover,
                    _ => bg,
                })),
                text_color: fg,
                ..Default::default()
            });
        strip = strip.push(tab_btn);
    }

    let fg = chrome.fg;
    let panel = chrome.panel;
    let hover = chrome.hover_fill;
    let plus = button(
        svg(icons::icon("plus"))
            .width(14)
            .height(14)
            .style(move |_, _| svg::Style { color: Some(fg) }),
    )
    .width(Length::Fixed(34.0))
    .height(Length::Fill)
    .on_press(AppMessage::TabBar(id, Message::NewTab))
    .style(move |_, status| button::Style {
        background: Some(Background::Color(match status {
            button::Status::Hovered => hover,
            _ => panel,
        })),
        ..Default::default()
    });
    strip = strip.push(plus);

    let bar_bg = if cfg.auto_hide_chrome {
        Color { a: if app.prefs.reduce_transparency { 1.0 } else { 0.94 }, ..chrome.panel }
    } else {
        chrome.panel
    };
    let sep = chrome.separator;
    let bar = container(strip)
        .width(Length::Fill)
        .height(Length::Fixed(TOP_TAB_BAR_HEIGHT))
        .style(move |_| container::Style {
            background: Some(Background::Color(bar_bg)),
            border: Border { color: sep, width: 0.5, ..Default::default() },
            ..Default::default()
        });

    if cfg.auto_hide_chrome {
        Some(column![bar, space::vertical()].width(Length::Fill).height(Length::Fill).into())
    } else {
        Some(bar.into())
    }
}
