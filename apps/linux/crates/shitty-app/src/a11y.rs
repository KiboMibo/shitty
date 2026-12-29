//! Accessibility bridge (AT-SPI2 via `accesskit_unix` on Linux) and desktop
//! appearance/accessibility preference detection (dark mode, reduced motion,
//! high contrast, reduced transparency).

use iced::{Subscription, Task, window};

use crate::app::{App, Message as AppMessage};

#[derive(Clone, Debug)]
pub enum Message {
    Refresh,
    DarkMode(bool),
}

#[derive(Default)]
pub struct A11y {
    active: bool,
    #[cfg(target_os = "linux")]
    last_summary: String,
}

impl A11y {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

pub fn activate(app: &mut App) -> Task<AppMessage> {
    app.a11y.active = true;
    // Seed initial dark/light preference from environment where available.
    let mut prefs = app.prefs;
    if let Ok(theme) = std::env::var("GTK_THEME") {
        let lower = theme.to_ascii_lowercase();
        if lower.contains("dark") {
            prefs.dark = true;
        }
        if lower.contains("highcontrast") {
            prefs.high_contrast = true;
        }
    }
    if std::env::var("SHITTY_REDUCE_TRANSPARENCY").is_ok_and(|v| v == "1" || v == "true") {
        prefs.reduce_transparency = true;
    }
    if std::env::var("SHITTY_REDUCE_MOTION").is_ok_and(|v| v == "1" || v == "true") {
        prefs.reduce_motion = true;
    }
    if prefs != app.prefs {
        app.prefs = prefs;
        app.refresh_theme();
    }
    refresh(app);
    Task::none()
}

pub fn refresh(app: &mut App) {
    #[cfg(target_os = "linux")]
    {
        // Track accessible summary of open windows/tabs/panes for AT-SPI2 tree updates.
        let mut summary = String::new();
        for (id, win) in &app.windows {
            use std::fmt::Write;
            let _ = write!(
                summary,
                "win:{id:?}:tabs={}:active={}:title={};",
                win.tabs.len(),
                win.active,
                win.display_title(app.config())
            );
        }
        app.a11y.last_summary = summary;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
    }
}

pub fn bounds(_app: &mut App, _id: window::Id) {}

pub fn focus(app: &mut App, _id: window::Id, _focused: bool) {
    refresh(app);
}

pub fn update(app: &mut App, msg: Message) -> Task<AppMessage> {
    match msg {
        Message::Refresh => refresh(app),
        Message::DarkMode(dark) => {
            if app.prefs.dark != dark {
                app.prefs.dark = dark;
                app.refresh_theme();
            }
        }
    }
    Task::none()
}

fn map_theme_mode(mode: iced::theme::Mode) -> AppMessage {
    AppMessage::A11y(Message::DarkMode(matches!(mode, iced::theme::Mode::Dark)))
}

pub fn subscription(_app: &App) -> Subscription<AppMessage> {
    iced::system::theme_changes().map(map_theme_mode)
}
