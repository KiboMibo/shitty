//! Secondary native Settings window (`Ctrl+,`, opened via `window::open`):
//! 5 categories (Appearance, Window & Tabs, Behavior, Quick Terminal, Palette),
//! search (`Ctrl+F`), comment-preserving atomic save via `ConfigStore`,
//! conflict Reload banner, per-row Reset, Font Stack picker (B3/B4 safe),
//! optional Color clear-to-Automatic, and unsaved-draft close confirmation.

use std::collections::BTreeMap;

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{
    button, column, container, pick_list, row, scrollable, space, text, text_input, toggler,
};
use iced::{Alignment, Background, Border, Element, Event, Length, Size, Task, window};
use shitty_config::{BackgroundBlur, Color as Rgb, Osc52Select, ShittyConfig, TabBar, TitleFallback, schemes};
use toml_edit::{Array, Value};

use crate::app::{App, Message as AppMessage};
use crate::theme::SettingsTheme;
use crate::ui::color_picker::color_field;
use crate::ui::font_picker::{self, FontMessage, FontPickerState};
use crate::ui::modal::{self, ModalAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Appearance,
    WindowTabs,
    Behavior,
    QuickTerminal,
    Palette,
}

impl Category {
    const ALL: [Category; 5] = [
        Category::Appearance,
        Category::WindowTabs,
        Category::Behavior,
        Category::QuickTerminal,
        Category::Palette,
    ];

    fn title(self) -> &'static str {
        match self {
            Category::Appearance => "Appearance",
            Category::WindowTabs => "Window & Tabs",
            Category::Behavior => "Behavior",
            Category::QuickTerminal => "Quick Terminal",
            Category::Palette => "Palette",
        }
    }
}

pub struct Window {
    pub id: window::Id,
    pub category: Category,
    pub search: String,
    pub drafts: BTreeMap<String, String>,
    pub font_picker: FontPickerState,
    pub status: Option<(String, bool)>,
    pub conflict: bool,
    pub confirm_close: bool,
    pub dirty_drafts: bool,
}

#[derive(Clone, Debug)]
pub enum Message {
    SelectCategory(Category),
    SearchChanged(String),
    SetBool(&'static str, bool),
    SetInt(&'static str, i64),
    SetString(&'static str, String),
    SetDraft(String, String),
    CommitInt(&'static str),
    CommitColor(&'static str, bool),
    CommitString(&'static str, bool),
    CommitList(&'static str),
    Reset(&'static str),
    Font(FontMessage),
    ReloadFromDisk,
    ConfirmDiscardClose,
    CancelClose,
}

pub fn toggle(app: &mut App) -> Task<AppMessage> {
    if let Some(s) = &app.settings {
        return window::gain_focus(s.id);
    }
    let settings = window::Settings {
        size: Size::new(820.0, 620.0),
        min_size: Some(Size::new(620.0, 420.0)),
        decorations: true,
        transparent: false,
        ..window::Settings::default()
    };
    let (id, task) = window::open(settings);
    let mut win = Window {
        id,
        category: Category::Appearance,
        search: String::new(),
        drafts: BTreeMap::new(),
        font_picker: FontPickerState::default(),
        status: None,
        conflict: false,
        confirm_close: false,
        dirty_drafts: false,
    };
    seed_drafts(&mut win, &app.cfg);
    app.settings = Some(win);
    task.map(|_| AppMessage::Ignore)
}

pub fn synchronize(app: &mut App, _id: window::Id) {
    let cfg = app.cfg.clone();
    if let Some(s) = &mut app.settings {
        seed_drafts(s, &cfg);
        s.conflict = false;
        s.dirty_drafts = false;
    }
}

pub fn close_requested(app: &mut App) -> Task<AppMessage> {
    let Some(s) = &mut app.settings else {
        return Task::none();
    };
    if s.dirty_drafts && !s.confirm_close {
        s.confirm_close = true;
        return Task::none();
    }
    let id = s.id;
    app.settings = None;
    window::close(id)
}

pub fn route_event(app: &mut App, _id: window::Id, event: &Event) -> Task<AppMessage> {
    if let Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }) =
        event
        && let Some(s) = &mut app.settings
    {
        if s.confirm_close {
            s.confirm_close = false;
        } else if s.font_picker.open {
            s.font_picker.open = false;
        }
    }
    Task::none()
}

fn seed_drafts(win: &mut Window, cfg: &ShittyConfig) {
    let d = &mut win.drafts;
    d.insert("fontsize".into(), cfg.fontsize.to_string());
    d.insert("border".into(), cfg.border.to_string());
    d.insert("soft".into(), cfg.soft.to_string());
    d.insert("backgroundOpacity".into(), cfg.background_opacity.to_string());
    d.insert("sidebarWidth".into(), cfg.sidebar_width.to_string());
    d.insert("sidebarOpacity".into(), cfg.sidebar_opacity.to_string());
    d.insert("sidebarTabOpacity".into(), cfg.sidebar_tab_opacity.to_string());
    d.insert("sidebarTabTint".into(), cfg.sidebar_tab_tint.to_string());
    d.insert("panelGap".into(), cfg.panel_gap.to_string());
    d.insert("panelRadius".into(), cfg.panel_radius.to_string());
    d.insert("paneDividerWidth".into(), cfg.pane_divider_width.to_string());
    d.insert("saveLines".into(), cfg.save_lines.to_string());
    d.insert("geometry".into(), cfg.geometry.clone());
    d.insert("quickHotkey".into(), cfg.quick_hotkey.clone());
    d.insert("quickGeometry".into(), cfg.quick_geometry.clone());
    d.insert("quickCornerRadius".into(), cfg.quick_corner_radius.to_string());
    d.insert(
        "quickFullscreenHotkey".into(),
        cfg.quick_fullscreen_hotkey.clone().unwrap_or_default(),
    );
    d.insert("quickCompanion".into(), cfg.quick_companion.clone().unwrap_or_default());
    d.insert("cloneDirectory".into(), cfg.clone_directory.clone());
    d.insert("teleportLogin".into(), cfg.teleport_login.clone().unwrap_or_default());
    d.insert("shell".into(), cfg.shell.clone().unwrap_or_default());
    d.insert("directory".into(), cfg.directory.clone().unwrap_or_default());
    d.insert("title".into(), cfg.title.clone().unwrap_or_default());
    d.insert("bg".into(), cfg.bg.map(|c| c.to_string()).unwrap_or_default());
    d.insert("fg".into(), cfg.fg.map(|c| c.to_string()).unwrap_or_default());
    d.insert("cr".into(), cfg.cr.map(|c| c.to_string()).unwrap_or_default());
    d.insert(
        "sidebarColor".into(),
        cfg.sidebar_color.map(|c| c.to_string()).unwrap_or_default(),
    );
    d.insert(
        "sidebarTabColor".into(),
        cfg.sidebar_tab_color.map(|c| c.to_string()).unwrap_or_default(),
    );
    d.insert("paneDividerColor".into(), cfg.pane_divider_color.to_string());
    d.insert("remap".into(), cfg.remap.join("\n"));
    d.insert("snippet".into(), cfg.snippet.join("\n"));
    d.insert("uriScheme".into(), cfg.uri_scheme.join("\n"));

    let colors = [
        ("color0", cfg.color0),
        ("color1", cfg.color1),
        ("color2", cfg.color2),
        ("color3", cfg.color3),
        ("color4", cfg.color4),
        ("color5", cfg.color5),
        ("color6", cfg.color6),
        ("color7", cfg.color7),
        ("color8", cfg.color8),
        ("color9", cfg.color9),
        ("color10", cfg.color10),
        ("color11", cfg.color11),
        ("color12", cfg.color12),
        ("color13", cfg.color13),
        ("color14", cfg.color14),
        ("color15", cfg.color15),
    ];
    for (k, v) in colors {
        d.insert(k.into(), v.map(|c| c.to_string()).unwrap_or_default());
    }
}

fn persist(app: &mut App, op: Result<(), shitty_config::ConfigError>) {
    match op {
        Ok(()) => match app.store.save() {
            Ok(()) => {
                app.sync_config();
                for id in app.windows.keys().copied().collect::<Vec<_>>() {
                    crate::terminal::reconfigure(app, id);
                }
                let cfg = app.cfg.clone();
                if let Some(s) = &mut app.settings {
                    seed_drafts(s, &cfg);
                    s.dirty_drafts = false;
                    s.conflict = false;
                    s.status = Some(("Saved".into(), false));
                }
            }
            Err(shitty_config::SaveError::Conflict) => {
                if let Some(s) = &mut app.settings {
                    s.conflict = true;
                    s.status =
                        Some(("Config changed on disk. Click Reload to sync.".into(), true));
                }
            }
            Err(e) => {
                if let Some(s) = &mut app.settings {
                    s.status = Some((format!("Save failed: {e}"), true));
                }
            }
        },
        Err(e) => {
            if let Some(s) = &mut app.settings {
                s.status = Some((e.to_string(), true));
            }
        }
    }
}

pub fn update(app: &mut App, msg: Message) -> Task<AppMessage> {
    match msg {
        Message::SelectCategory(cat) => {
            if let Some(s) = &mut app.settings {
                s.category = cat;
            }
            Task::none()
        }
        Message::SearchChanged(q) => {
            if let Some(s) = &mut app.settings {
                s.search = q;
            }
            Task::none()
        }
        Message::SetBool(key, val) => {
            let res = app.store.set(key, Value::from(val));
            persist(app, res);
            Task::none()
        }
        Message::SetInt(key, val) => {
            let res = app.store.set(key, Value::from(val));
            persist(app, res);
            Task::none()
        }
        Message::SetString(key, val) => {
            let res = app.store.set(key, Value::from(val));
            persist(app, res);
            Task::none()
        }
        Message::SetDraft(key, val) => {
            if let Some(s) = &mut app.settings {
                s.drafts.insert(key, val);
                s.dirty_drafts = true;
            }
            Task::none()
        }
        Message::CommitInt(key) => {
            let raw = app
                .settings
                .as_ref()
                .and_then(|s| s.drafts.get(key))
                .cloned()
                .unwrap_or_default();
            match raw.trim().parse::<i64>() {
                Ok(n) => persist(app, app.store.set(key, Value::from(n))),
                Err(_) => {
                    if let Some(s) = &mut app.settings {
                        s.status = Some((format!("{key}: expected an integer"), true));
                    }
                }
            }
            Task::none()
        }
        Message::CommitColor(key, optional) => {
            let raw = app
                .settings
                .as_ref()
                .and_then(|s| s.drafts.get(key))
                .cloned()
                .unwrap_or_default();
            let trimmed = raw.trim();
            if trimmed.is_empty() && optional {
                let res = app.store.remove(key);
                persist(app, res);
                return Task::none();
            }
            match trimmed.parse::<Rgb>() {
                Ok(c) => persist(app, app.store.set(key, Value::from(c.to_string()))),
                Err(e) => {
                    if let Some(s) = &mut app.settings {
                        s.status = Some((format!("{key}: {e}"), true));
                    }
                }
            }
            Task::none()
        }
        Message::CommitString(key, optional) => {
            let raw = app
                .settings
                .as_ref()
                .and_then(|s| s.drafts.get(key))
                .cloned()
                .unwrap_or_default();
            let trimmed = raw.trim();
            let res = if trimmed.is_empty() && optional {
                app.store.remove(key)
            } else {
                app.store.set(key, Value::from(trimmed))
            };
            persist(app, res);
            Task::none()
        }
        Message::CommitList(key) => {
            let raw = app
                .settings
                .as_ref()
                .and_then(|s| s.drafts.get(key))
                .cloned()
                .unwrap_or_default();
            let mut arr = Array::new();
            for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
                arr.push(line);
            }
            let res = if arr.is_empty() {
                app.store.remove(key)
            } else {
                app.store.set(key, Value::Array(arr))
            };
            persist(app, res);
            Task::none()
        }
        Message::Reset(key) => {
            let res = app.store.remove(key);
            persist(app, res);
            Task::none()
        }
        Message::Font(fm) => {
            match fm {
                FontMessage::ToggleOpen => {
                    if let Some(s) = &mut app.settings {
                        s.font_picker.open = !s.font_picker.open;
                        if s.font_picker.open {
                            s.font_picker.load_system_fonts();
                        }
                    }
                }
                FontMessage::FilterChanged(q) => {
                    if let Some(s) = &mut app.settings {
                        s.font_picker.filter = q;
                    }
                }
                FontMessage::ToggleMonospace(on) => {
                    if let Some(s) = &mut app.settings {
                        s.font_picker.monospace_only = on;
                    }
                }
                FontMessage::SelectPrimary(fam) => {
                    let next = font_picker::set_primary_preserving_fallbacks(&app.cfg.font, &fam);
                    if next != app.cfg.font {
                        let mut arr = Array::new();
                        for f in &next {
                            arr.push(f.as_str());
                        }
                        let res = app.store.set("font", Value::Array(arr));
                        persist(app, res);
                    }
                }
                FontMessage::AddFallback(fam) => {
                    let next = font_picker::add_fallback(&app.cfg.font, &fam);
                    let mut arr = Array::new();
                    for f in &next {
                        arr.push(f.as_str());
                    }
                    let res = app.store.set("font", Value::Array(arr));
                    persist(app, res);
                }
                FontMessage::RemoveFallback(idx) => {
                    let next = font_picker::remove_fallback(&app.cfg.font, idx);
                    let mut arr = Array::new();
                    for f in &next {
                        arr.push(f.as_str());
                    }
                    let res = app.store.set("font", Value::Array(arr));
                    persist(app, res);
                }
            }
            Task::none()
        }
        Message::ReloadFromDisk => {
            app.store.reload();
            app.sync_config();
            let cfg = app.cfg.clone();
            if let Some(s) = &mut app.settings {
                seed_drafts(s, &cfg);
                s.conflict = false;
                s.dirty_drafts = false;
                s.status = Some(("Reloaded from disk".into(), false));
            }
            Task::none()
        }
        Message::ConfirmDiscardClose => {
            if let Some(s) = app.settings.take() {
                return window::close(s.id);
            }
            Task::none()
        }
        Message::CancelClose => {
            if let Some(s) = &mut app.settings {
                s.confirm_close = false;
            }
            Task::none()
        }
    }
}

fn matches_search(search: &str, label: &str, key: &str) -> bool {
    let q = search.trim().to_ascii_lowercase();
    q.is_empty()
        || label.to_ascii_lowercase().contains(&q)
        || key.to_ascii_lowercase().contains(&q)
}

fn setting_row<'a>(
    st: SettingsTheme,
    label: &'static str,
    key: &'static str,
    badge: Option<&'static str>,
    control: Element<'a, AppMessage>,
) -> Element<'a, AppMessage> {
    let mut left = row![text(label).size(13).color(st.text)]
        .spacing(8)
        .align_y(Alignment::Center);
    if let Some(b) = badge {
        let (bg, fg) = if b == "Restart" {
            (st.restart_bg, st.restart_fg)
        } else {
            (st.session_bg, st.session_fg)
        };
        left = left.push(
            container(text(b).size(10.5).color(fg))
                .padding([2, 6])
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 6.0.into(), ..Default::default() },
                    ..Default::default()
                }),
        );
    }

    let reset = button(text("↺").size(12).color(st.dim_text))
        .padding([3, 6])
        .on_press(AppMessage::Settings(Message::Reset(key)))
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Hovered => Some(Background::Color(st.reset_hover_bg)),
                _ => None,
            },
            border: Border { radius: 5.0.into(), ..Default::default() },
            ..Default::default()
        });

    container(
        row![left, space::horizontal(), control, reset]
            .spacing(10)
            .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(st.card_bg)),
        border: Border { color: st.card_border, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    })
    .into()
}

pub fn view<'a>(app: &'a App, _id: window::Id) -> Element<'a, AppMessage> {
    let Some(win) = &app.settings else {
        return container(space()).into();
    };
    let st = SettingsTheme::new(&app.prefs);
    let cfg = app.config();

    // Left navigation sidebar
    let search_box = text_input("Search settings…", &win.search)
        .on_input(|q| AppMessage::Settings(Message::SearchChanged(q)))
        .padding([6, 8])
        .size(12.5);

    let mut nav = column![search_box].spacing(6);
    for cat in Category::ALL {
        let active = win.category == cat && win.search.trim().is_empty();
        let btn = button(text(cat.title()).size(13).color(if active {
            st.tab_text
        } else {
            st.text
        }))
        .width(Length::Fill)
        .padding([7, 10])
        .on_press(AppMessage::Settings(Message::SelectCategory(cat)))
        .style(move |_, status| button::Style {
            background: if active {
                Some(Background::Color(st.tab_fill))
            } else if matches!(status, button::Status::Hovered) {
                Some(Background::Color(st.tab_hover))
            } else {
                None
            },
            text_color: if active { st.tab_text } else { st.text },
            border: Border { radius: 6.0.into(), ..Default::default() },
            ..Default::default()
        });
        nav = nav.push(btn);
    }

    if let Some((msg, err)) = &win.status {
        let (bg, border, fg) = if *err {
            (st.status_err_bg, st.status_err_border, st.status_err_text)
        } else {
            (st.status_ok_bg, st.status_ok_border, st.status_ok_text)
        };
        nav = nav.push(
            container(text(msg).size(11.5).color(fg))
                .padding([6, 8])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { color: border, width: 1.0, radius: 6.0.into() },
                    ..Default::default()
                }),
        );
    }

    if win.conflict {
        nav = nav.push(
            button(text("Reload from disk").size(12).color(st.tab_text))
                .padding([5, 10])
                .on_press(AppMessage::Settings(Message::ReloadFromDisk)),
        );
    }

    nav = nav.push(space::vertical());
    nav = nav.push(
        text(app.config_path.display().to_string())
            .size(10.5)
            .color(st.dim_text),
    );

    let left_pane = container(nav)
        .width(Length::Fixed(210.0))
        .height(Length::Fill)
        .padding(12)
        .style(move |_| container::Style {
            background: Some(Background::Color(st.sidebar_coat)),
            border: Border { color: st.panel_edge, width: 0.5, ..Default::default() },
            ..Default::default()
        });

    // Right settings list
    let search = win.search.as_str();
    let show_all = !search.trim().is_empty();
    let mut rows = column![].spacing(8).padding(16);

    let draft_of = |k: &str| win.drafts.get(k).map(String::as_str).unwrap_or("");

    let int_ctrl = |key: &'static str, val: i64| -> Element<'a, AppMessage> {
        row![
            button(text("−").size(12)).padding([3, 8]).on_press(AppMessage::Settings(Message::SetInt(key, val - 1))),
            text_input("", draft_of(key))
                .on_input(move |s| AppMessage::Settings(Message::SetDraft(key.into(), s)))
                .on_submit(AppMessage::Settings(Message::CommitInt(key)))
                .width(Length::Fixed(72.0))
                .padding([4, 6])
                .size(12.5),
            button(text("+").size(12)).padding([3, 8]).on_press(AppMessage::Settings(Message::SetInt(key, val + 1))),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    };

    let bool_ctrl = |key: &'static str, val: bool| -> Element<'a, AppMessage> {
        toggler(val)
            .on_toggle(move |b| AppMessage::Settings(Message::SetBool(key, b)))
            .into()
    };

    let text_ctrl = |key: &'static str, optional: bool, placeholder: &'static str| -> Element<'a, AppMessage> {
        text_input(placeholder, draft_of(key))
            .on_input(move |s| AppMessage::Settings(Message::SetDraft(key.into(), s)))
            .on_submit(AppMessage::Settings(Message::CommitString(key, optional)))
            .width(Length::Fixed(220.0))
            .padding([4, 8])
            .size(12.5)
            .into()
    };

    if show_all || win.category == Category::Appearance {
        if matches_search(search, "Color Scheme", "colorScheme") {
            let names: Vec<String> = schemes::names().into_iter().map(str::to_string).collect();
            let picker = pick_list(names, Some(cfg.color_scheme.clone()), |v| {
                AppMessage::Settings(Message::SetString("colorScheme", v))
            })
            .width(Length::Fixed(220.0));
            rows = rows.push(setting_row(st, "Color Scheme", "colorScheme", None, picker.into()));
        }
        if matches_search(search, "Font Stack", "font") {
            let fp = font_picker::view(&win.font_picker, &cfg.font, st, |m| {
                AppMessage::Settings(Message::Font(m))
            });
            rows = rows.push(setting_row(st, "Font Stack", "font", None, fp));
        }
        if matches_search(search, "Font Size", "fontsize") {
            rows = rows.push(setting_row(
                st,
                "Font Size",
                "fontsize",
                None,
                int_ctrl("fontsize", cfg.fontsize as i64),
            ));
        }
        if matches_search(search, "Background Opacity (%)", "backgroundOpacity") {
            rows = rows.push(setting_row(
                st,
                "Background Opacity (%)",
                "backgroundOpacity",
                Some("Restart"),
                int_ctrl("backgroundOpacity", cfg.background_opacity as i64),
            ));
        }
        if matches_search(search, "Background Blur", "backgroundBlur") {
            let cur = match cfg.background_blur {
                BackgroundBlur::Off => "off",
                BackgroundBlur::Blur => "blur",
                BackgroundBlur::Glass => "glass",
            };
            let picker = pick_list(["off", "blur", "glass"], Some(cur), |v| {
                AppMessage::Settings(Message::SetString("backgroundBlur", v.to_string()))
            });
            rows = rows.push(setting_row(
                st,
                "Background Blur",
                "backgroundBlur",
                Some("Restart"),
                picker.into(),
            ));
        }
        if matches_search(search, "Border Padding (px)", "border") {
            rows = rows.push(setting_row(
                st,
                "Border Padding (px)",
                "border",
                None,
                int_ctrl("border", cfg.border as i64),
            ));
        }
        if matches_search(search, "Background Color", "bg") {
            rows = rows.push(setting_row(
                st,
                "Background Color",
                "bg",
                None,
                color_field(
                    draft_of("bg"),
                    cfg.bg,
                    "Scheme",
                    |s| AppMessage::Settings(Message::SetDraft("bg".into(), s)),
                    AppMessage::Settings(Message::CommitColor("bg", true)),
                    st.input_border,
                ),
            ));
        }
        if matches_search(search, "Foreground Color", "fg") {
            rows = rows.push(setting_row(
                st,
                "Foreground Color",
                "fg",
                None,
                color_field(
                    draft_of("fg"),
                    cfg.fg,
                    "Scheme",
                    |s| AppMessage::Settings(Message::SetDraft("fg".into(), s)),
                    AppMessage::Settings(Message::CommitColor("fg", true)),
                    st.input_border,
                ),
            ));
        }
        if matches_search(search, "Cursor Color", "cr") {
            rows = rows.push(setting_row(
                st,
                "Cursor Color",
                "cr",
                None,
                color_field(
                    draft_of("cr"),
                    cfg.cr,
                    "Scheme",
                    |s| AppMessage::Settings(Message::SetDraft("cr".into(), s)),
                    AppMessage::Settings(Message::CommitColor("cr", true)),
                    st.input_border,
                ),
            ));
        }
        if matches_search(search, "Bold Bright Colors", "boldColors") {
            rows = rows.push(setting_row(
                st,
                "Bold Bright Colors",
                "boldColors",
                None,
                bool_ctrl("boldColors", cfg.bold_colors),
            ));
        }
        if matches_search(search, "Soft Rendering (-1..100)", "soft") {
            rows = rows.push(setting_row(
                st,
                "Soft Rendering (-1..100)",
                "soft",
                None,
                int_ctrl("soft", cfg.soft as i64),
            ));
        }
    }

    if show_all || win.category == Category::WindowTabs {
        if matches_search(search, "Enable Tabs", "tabs") {
            rows = rows.push(setting_row(st, "Enable Tabs", "tabs", None, bool_ctrl("tabs", cfg.tabs)));
        }
        if matches_search(search, "Tab Bar Placement", "tabBar") {
            let cur = match cfg.tab_bar {
                TabBar::Sidebar => "sidebar",
                TabBar::Top => "top",
            };
            let picker = pick_list(["sidebar", "top"], Some(cur), |v| {
                AppMessage::Settings(Message::SetString("tabBar", v.to_string()))
            });
            rows = rows.push(setting_row(st, "Tab Bar Placement", "tabBar", None, picker.into()));
        }
        if matches_search(search, "Layered Window", "layeredWindow") {
            rows = rows.push(setting_row(
                st,
                "Layered Window",
                "layeredWindow",
                None,
                bool_ctrl("layeredWindow", cfg.layered_window),
            ));
        }
        if matches_search(search, "Sidebar Width (px)", "sidebarWidth") {
            rows = rows.push(setting_row(
                st,
                "Sidebar Width (px)",
                "sidebarWidth",
                None,
                int_ctrl("sidebarWidth", cfg.sidebar_width as i64),
            ));
        }
        if matches_search(search, "Sidebar Opacity (%)", "sidebarOpacity") {
            rows = rows.push(setting_row(
                st,
                "Sidebar Opacity (%)",
                "sidebarOpacity",
                None,
                int_ctrl("sidebarOpacity", cfg.sidebar_opacity as i64),
            ));
        }
        if matches_search(search, "Sidebar Color (optional)", "sidebarColor") {
            rows = rows.push(setting_row(
                st,
                "Sidebar Color (optional)",
                "sidebarColor",
                None,
                color_field(
                    draft_of("sidebarColor"),
                    cfg.sidebar_color,
                    "Automatic",
                    |s| AppMessage::Settings(Message::SetDraft("sidebarColor".into(), s)),
                    AppMessage::Settings(Message::CommitColor("sidebarColor", true)),
                    st.input_border,
                ),
            ));
        }
        if matches_search(search, "Sidebar Tab Color (optional)", "sidebarTabColor") {
            rows = rows.push(setting_row(
                st,
                "Sidebar Tab Color (optional)",
                "sidebarTabColor",
                None,
                color_field(
                    draft_of("sidebarTabColor"),
                    cfg.sidebar_tab_color,
                    "Automatic",
                    |s| AppMessage::Settings(Message::SetDraft("sidebarTabColor".into(), s)),
                    AppMessage::Settings(Message::CommitColor("sidebarTabColor", true)),
                    st.input_border,
                ),
            ));
        }
        if matches_search(search, "Panel Gap (px)", "panelGap") {
            rows = rows.push(setting_row(
                st,
                "Panel Gap (px)",
                "panelGap",
                None,
                int_ctrl("panelGap", cfg.panel_gap as i64),
            ));
        }
        if matches_search(search, "Panel Radius (px)", "panelRadius") {
            rows = rows.push(setting_row(
                st,
                "Panel Radius (px)",
                "panelRadius",
                None,
                int_ctrl("panelRadius", cfg.panel_radius as i64),
            ));
        }
        if matches_search(search, "Auto-Hide Chrome", "autoHideChrome") {
            rows = rows.push(setting_row(
                st,
                "Auto-Hide Chrome",
                "autoHideChrome",
                None,
                bool_ctrl("autoHideChrome", cfg.auto_hide_chrome),
            ));
        }
        if matches_search(search, "Enable Split Panes", "panes") {
            rows = rows.push(setting_row(st, "Enable Split Panes", "panes", None, bool_ctrl("panes", cfg.panes)));
        }
        if matches_search(search, "Pane Divider Width (px)", "paneDividerWidth") {
            rows = rows.push(setting_row(
                st,
                "Pane Divider Width (px)",
                "paneDividerWidth",
                None,
                int_ctrl("paneDividerWidth", cfg.pane_divider_width as i64),
            ));
        }
        if matches_search(search, "Pane Divider Color", "paneDividerColor") {
            rows = rows.push(setting_row(
                st,
                "Pane Divider Color",
                "paneDividerColor",
                None,
                color_field(
                    draft_of("paneDividerColor"),
                    Some(cfg.pane_divider_color),
                    "#00cd00",
                    |s| AppMessage::Settings(Message::SetDraft("paneDividerColor".into(), s)),
                    AppMessage::Settings(Message::CommitColor("paneDividerColor", false)),
                    st.input_border,
                ),
            ));
        }
        if matches_search(search, "Window Geometry", "geometry") {
            rows = rows.push(setting_row(
                st,
                "Window Geometry",
                "geometry",
                Some("Restart"),
                text_ctrl("geometry", false, "80x24"),
            ));
        }
        if matches_search(search, "No Decorations", "no-decorations") {
            rows = rows.push(setting_row(
                st,
                "No Decorations",
                "no-decorations",
                Some("Restart"),
                bool_ctrl("no-decorations", cfg.no_decorations),
            ));
        }
    }

    if show_all || win.category == Category::Behavior {
        if matches_search(search, "Scrollback Lines", "saveLines") {
            rows = rows.push(setting_row(
                st,
                "Scrollback Lines",
                "saveLines",
                Some("New session"),
                int_ctrl("saveLines", cfg.save_lines as i64),
            ));
        }
        if matches_search(search, "Shell", "shell") {
            rows = rows.push(setting_row(
                st,
                "Shell",
                "shell",
                Some("New session"),
                text_ctrl("shell", true, "$SHELL"),
            ));
        }
        if matches_search(search, "Login Shell", "login") {
            rows = rows.push(setting_row(
                st,
                "Login Shell",
                "login",
                Some("New session"),
                bool_ctrl("login", cfg.login),
            ));
        }
        if matches_search(search, "Shell Integration (zsh)", "shellIntegration") {
            rows = rows.push(setting_row(
                st,
                "Shell Integration (zsh)",
                "shellIntegration",
                Some("New session"),
                bool_ctrl("shellIntegration", cfg.shell_integration),
            ));
        }
        if matches_search(search, "Prompt Editor", "promptEditor") {
            rows = rows.push(setting_row(
                st,
                "Prompt Editor",
                "promptEditor",
                None,
                bool_ctrl("promptEditor", cfg.prompt_editor),
            ));
        }
        if matches_search(search, "Natural Editing", "naturalEditing") {
            rows = rows.push(setting_row(
                st,
                "Natural Editing",
                "naturalEditing",
                None,
                bool_ctrl("naturalEditing", cfg.natural_editing),
            ));
        }
        if matches_search(search, "Auto Copy Selection", "autoCopy") {
            rows = rows.push(setting_row(
                st,
                "Auto Copy Selection",
                "autoCopy",
                None,
                bool_ctrl("autoCopy", cfg.auto_copy),
            ));
        }
        if matches_search(search, "Alternate Screen Scroll", "altScroll") {
            rows = rows.push(setting_row(
                st,
                "Alternate Screen Scroll",
                "altScroll",
                None,
                bool_ctrl("altScroll", cfg.alt_scroll),
            ));
        }
        if matches_search(search, "Title Fallback", "titleFallback") {
            let cur = match cfg.title_fallback {
                TitleFallback::Process => "process",
                TitleFallback::None => "none",
            };
            let picker = pick_list(["process", "none"], Some(cur), |v| {
                AppMessage::Settings(Message::SetString("titleFallback", v.to_string()))
            });
            rows = rows.push(setting_row(st, "Title Fallback", "titleFallback", None, picker.into()));
        }
        if matches_search(search, "OSC 52 Target", "osc52Select") {
            let cur = match cfg.osc52_select {
                Osc52Select::Clipboard => "clipboard",
                Osc52Select::Primary => "primary",
            };
            let picker = pick_list(["clipboard", "primary"], Some(cur), |v| {
                AppMessage::Settings(Message::SetString("osc52Select", v.to_string()))
            });
            rows = rows.push(setting_row(st, "OSC 52 Target", "osc52Select", None, picker.into()));
        }
        if matches_search(search, "Clone Directory", "cloneDirectory") {
            rows = rows.push(setting_row(
                st,
                "Clone Directory",
                "cloneDirectory",
                None,
                text_ctrl("cloneDirectory", false, "~/Projects"),
            ));
        }
        if matches_search(search, "Teleport Login", "teleportLogin") {
            rows = rows.push(setting_row(
                st,
                "Teleport Login",
                "teleportLogin",
                None,
                text_ctrl("teleportLogin", true, "default"),
            ));
        }
        if matches_search(search, "Snippets (name=cmd)", "snippet") {
            let editor = row![
                text_input("name=command (Enter to save)", draft_of("snippet"))
                    .on_input(|s| AppMessage::Settings(Message::SetDraft("snippet".into(), s)))
                    .on_submit(AppMessage::Settings(Message::CommitList("snippet")))
                    .width(Length::Fixed(240.0))
                    .padding([4, 8])
                    .size(12.5),
            ];
            rows = rows.push(setting_row(st, "Snippets (name=cmd)", "snippet", None, editor.into()));
        }
    }

    if show_all || win.category == Category::QuickTerminal {
        if let Some(status) = &app.portal_status {
            rows = rows.push(
                container(text(status).size(12).color(st.dim_text))
                    .padding([8, 12])
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(st.card_bg)),
                        border: Border { color: st.card_border, width: 1.0, radius: 8.0.into() },
                        ..Default::default()
                    }),
            );
        }
        if matches_search(search, "Quick Hotkey", "quickHotkey") {
            rows = rows.push(setting_row(
                st,
                "Quick Hotkey",
                "quickHotkey",
                None,
                text_ctrl("quickHotkey", false, "ctrl+grave"),
            ));
        }
        if matches_search(search, "Quick Geometry", "quickGeometry") {
            rows = rows.push(setting_row(
                st,
                "Quick Geometry",
                "quickGeometry",
                None,
                text_ctrl("quickGeometry", false, "90%x75%+5%+10%"),
            ));
        }
        if matches_search(search, "Quick Corner Radius", "quickCornerRadius") {
            rows = rows.push(setting_row(
                st,
                "Quick Corner Radius",
                "quickCornerRadius",
                None,
                int_ctrl("quickCornerRadius", cfg.quick_corner_radius as i64),
            ));
        }
        if matches_search(search, "Remember Quick Frame", "quickRememberFrame") {
            rows = rows.push(setting_row(
                st,
                "Remember Quick Frame",
                "quickRememberFrame",
                None,
                bool_ctrl("quickRememberFrame", cfg.quick_remember_frame),
            ));
        }
        if matches_search(search, "Quick Fullscreen Hotkey", "quickFullscreenHotkey") {
            rows = rows.push(setting_row(
                st,
                "Quick Fullscreen Hotkey",
                "quickFullscreenHotkey",
                None,
                text_ctrl("quickFullscreenHotkey", true, "disabled"),
            ));
        }
        if matches_search(search, "Quick Companion Config", "quickCompanion") {
            rows = rows.push(setting_row(
                st,
                "Quick Companion Config",
                "quickCompanion",
                Some("Restart"),
                text_ctrl("quickCompanion", true, "disabled"),
            ));
        }
    }

    if show_all || win.category == Category::Palette {
        let entries: [(&'static str, &'static str, Option<Rgb>); 16] = [
            ("Color 0 (Black)", "color0", cfg.color0),
            ("Color 1 (Red)", "color1", cfg.color1),
            ("Color 2 (Green)", "color2", cfg.color2),
            ("Color 3 (Yellow)", "color3", cfg.color3),
            ("Color 4 (Blue)", "color4", cfg.color4),
            ("Color 5 (Magenta)", "color5", cfg.color5),
            ("Color 6 (Cyan)", "color6", cfg.color6),
            ("Color 7 (White)", "color7", cfg.color7),
            ("Color 8 (Bright Black)", "color8", cfg.color8),
            ("Color 9 (Bright Red)", "color9", cfg.color9),
            ("Color 10 (Bright Green)", "color10", cfg.color10),
            ("Color 11 (Bright Yellow)", "color11", cfg.color11),
            ("Color 12 (Bright Blue)", "color12", cfg.color12),
            ("Color 13 (Bright Magenta)", "color13", cfg.color13),
            ("Color 14 (Bright Cyan)", "color14", cfg.color14),
            ("Color 15 (Bright White)", "color15", cfg.color15),
        ];
        for (label, key, val) in entries {
            if matches_search(search, label, key) {
                rows = rows.push(setting_row(
                    st,
                    label,
                    key,
                    None,
                    color_field(
                        draft_of(key),
                        val,
                        "Scheme",
                        move |s| AppMessage::Settings(Message::SetDraft(key.into(), s)),
                        AppMessage::Settings(Message::CommitColor(key, true)),
                        st.input_border,
                    ),
                ));
            }
        }
    }

    let right_pane = container(scrollable(rows).height(Length::Fill).width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(st.panel_bg)),
            ..Default::default()
        });

    let layout = row![left_pane, right_pane].width(Length::Fill).height(Length::Fill);

    if win.confirm_close {
        let dialog = modal::confirm(
            "Discard uncommitted edits?",
            "You have edited settings fields that have not been submitted yet.",
            vec![
                ModalAction {
                    label: "Keep Editing".into(),
                    message: AppMessage::Settings(Message::CancelClose),
                    destructive: false,
                    primary: true,
                },
                ModalAction {
                    label: "Discard".into(),
                    message: AppMessage::Settings(Message::ConfirmDiscardClose),
                    destructive: true,
                    primary: false,
                },
            ],
            AppMessage::Settings(Message::CancelClose),
            st.panel_bg,
            st.text,
            st.dim_text,
            st.panel_edge,
        );
        iced::widget::Stack::from_vec(vec![layout.into(), dialog])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        layout.into()
    }
}
