//! Font stack picker for Settings:
//! - Preserves fallback fonts when clicking the current primary font (B3 parity).
//! - Filter input ONLY filters the visible list and NEVER mutates config while
//!   typing or clearing (B4 parity).

use iced::widget::{button, column, container, row, scrollable, space, text, text_input};
use iced::{Alignment, Background, Border, Element, Length};

use crate::theme::SettingsTheme;

#[derive(Clone, Debug, Default)]
pub struct FontPickerState {
    pub open: bool,
    pub filter: String,
    pub monospace_only: bool,
    pub families: Vec<(String, bool)>,
}

impl FontPickerState {
    pub fn load_system_fonts(&mut self) {
        if !self.families.is_empty() {
            return;
        }
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut seen = std::collections::BTreeMap::<String, bool>::new();
        for face in db.faces() {
            if let Some((name, _)) = face.families.first() {
                let entry = seen.entry(name.clone()).or_insert(false);
                if face.monospaced {
                    *entry = true;
                }
            }
        }
        self.families = seen.into_iter().collect();
        self.monospace_only = true;
    }

    pub fn filtered(&self) -> Vec<&str> {
        let q = self.filter.trim().to_ascii_lowercase();
        self.families
            .iter()
            .filter(|(name, mono)| {
                (!self.monospace_only || *mono)
                    && (q.is_empty() || name.to_ascii_lowercase().contains(&q))
            })
            .map(|(name, _)| name.as_str())
            .collect()
    }
}

/// Replace the primary font cleanly WITHOUT losing existing fallback fonts
/// (parity with macOS B3 fix).
pub fn set_primary_preserving_fallbacks(current: &[String], family: &str) -> Vec<String> {
    if current.first().is_some_and(|f| f == family) {
        return current.to_vec();
    }
    let mut out = Vec::with_capacity(current.len().max(1));
    out.push(family.to_string());
    for f in current.iter().skip(1) {
        if f != family {
            out.push(f.clone());
        }
    }
    out
}

pub fn add_fallback(current: &[String], family: &str) -> Vec<String> {
    let mut out = current.to_vec();
    if !out.iter().any(|f| f == family) {
        out.push(family.to_string());
    }
    out
}

pub fn remove_fallback(current: &[String], index: usize) -> Vec<String> {
    let mut out = current.to_vec();
    if index > 0 && index < out.len() {
        out.remove(index);
    }
    out
}

#[derive(Clone, Debug)]
pub enum FontMessage {
    ToggleOpen,
    FilterChanged(String),
    ToggleMonospace(bool),
    SelectPrimary(String),
    AddFallback(String),
    RemoveFallback(usize),
}

pub fn view<'a, M: Clone + 'a>(
    state: &'a FontPickerState,
    current: &'a [String],
    st: SettingsTheme,
    map: impl Fn(FontMessage) -> M + Copy + 'a,
) -> Element<'a, M> {
    let primary = current.first().map(String::as_str).unwrap_or("monospace");
    let mut col = column![].spacing(6);

    let toggle_btn = button(
        row![
            text(primary).size(13).color(st.text),
            space::horizontal(),
            text(if state.open { "Close" } else { "Choose…" }).size(12).color(st.dim_text),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fixed(240.0))
    .padding([5, 10])
    .on_press(map(FontMessage::ToggleOpen))
    .style(move |_, _| button::Style {
        background: Some(Background::Color(st.list_bg)),
        text_color: st.text,
        border: Border { color: st.input_border, width: 1.0, radius: 6.0.into() },
        ..Default::default()
    });
    col = col.push(toggle_btn);

    if current.len() > 1 {
        let mut fb_row = row![text("Fallbacks:").size(11.5).color(st.dim_text)].spacing(6);
        for (idx, fb) in current.iter().enumerate().skip(1) {
            let chip = button(text(format!("{fb} ×")).size(11.5).color(st.text))
                .padding([2, 7])
                .on_press(map(FontMessage::RemoveFallback(idx)))
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(st.card_bg)),
                    border: Border { color: st.input_border, width: 1.0, radius: 8.0.into() },
                    ..Default::default()
                });
            fb_row = fb_row.push(chip);
        }
        col = col.push(fb_row);
    }

    if state.open {
        let filter = text_input("Filter fonts…", &state.filter)
            .on_input(move |s| map(FontMessage::FilterChanged(s)))
            .padding([5, 8])
            .size(12.5);
        let mono_btn = button(
            text(if state.monospace_only { "Monospace ✓" } else { "All Fonts" })
                .size(11.5)
                .color(st.text),
        )
        .padding([4, 8])
        .on_press(map(FontMessage::ToggleMonospace(!state.monospace_only)));

        let mut list = column![].spacing(2);
        for fam in state.filtered().into_iter().take(120) {
            let fam_str = fam.to_string();
            let fam_fb = fam.to_string();
            let is_primary = fam == primary;
            let row_el = row![
                button(text(fam).size(12.5).color(if is_primary { st.tab_fill } else { st.text }))
                    .width(Length::Fill)
                    .padding([4, 8])
                    .on_press(map(FontMessage::SelectPrimary(fam_str))),
                button(text("+ Fallback").size(11).color(st.dim_text))
                    .padding([4, 6])
                    .on_press(map(FontMessage::AddFallback(fam_fb))),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            list = list.push(row_el);
        }
        let picker_box = container(
            column![
                row![filter, mono_btn].spacing(6).align_y(Alignment::Center),
                scrollable(list).height(Length::Fixed(180.0)),
            ]
            .spacing(6),
        )
        .width(Length::Fixed(340.0))
        .padding(8)
        .style(move |_| container::Style {
            background: Some(Background::Color(st.list_bg)),
            border: Border { color: st.input_border, width: 1.0, radius: 8.0.into() },
            ..Default::default()
        });
        col = col.push(picker_box);
    }

    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_current_primary_preserves_fallbacks() {
        let cur = vec!["Menlo".into(), "Monaco".into(), "JetBrains Mono".into()];
        assert_eq!(set_primary_preserving_fallbacks(&cur, "Menlo"), cur);
        assert_eq!(
            set_primary_preserving_fallbacks(&cur, "Fira Code"),
            vec!["Fira Code", "Monaco", "JetBrains Mono"]
        );
    }
}
