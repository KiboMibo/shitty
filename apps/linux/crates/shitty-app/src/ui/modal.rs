//! Reusable confirmation modal dialog and transient toast banner.

use iced::widget::{button, column, container, mouse_area, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Vector};

use crate::app::{Message, Toast};

/// Bottom-right transient toast banner for bookmark/config/portal feedback.
pub fn toast<'a>(toast: &'a Toast) -> Element<'a, Message> {
    let (bg, border, fg) = if toast.error {
        (
            Color::from_rgba(0.28, 0.08, 0.08, 0.95),
            Color::from_rgba(0.95, 0.32, 0.30, 0.7),
            Color::from_rgb(1.0, 0.85, 0.85),
        )
    } else {
        (
            Color::from_rgba(0.10, 0.24, 0.14, 0.95),
            Color::from_rgba(0.32, 0.82, 0.45, 0.6),
            Color::from_rgb(0.84, 0.98, 0.88),
        )
    };
    let card = container(text(&toast.text).size(12).color(fg))
        .padding([8, 14])
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border { color: border, width: 1.0, radius: 8.0.into() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..Default::default()
        });
    container(column![space::vertical(), row![space::horizontal(), card]])
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub struct ModalAction<M> {
    pub label: String,
    pub message: M,
    pub destructive: bool,
    pub primary: bool,
}

/// Centered confirmation dialog over a dimmed scrim.
pub fn confirm<'a, M: Clone + 'a>(
    title: impl Into<String>,
    body: impl Into<String>,
    actions: Vec<ModalAction<M>>,
    dismiss: M,
    panel_bg: Color,
    fg: Color,
    dim: Color,
    border_color: Color,
) -> Element<'a, M> {
    let mut btn_row = row![].spacing(8).align_y(Alignment::Center);
    btn_row = btn_row.push(space::horizontal());
    for act in actions {
        let (bg, txt) = if act.destructive {
            (Color::from_rgb(0.85, 0.22, 0.20), Color::WHITE)
        } else if act.primary {
            (Color::from_rgb(0.14, 0.48, 0.95), Color::WHITE)
        } else {
            (Color { a: 0.14, ..fg }, fg)
        };
        let b = button(text(act.label).size(13).color(txt))
            .padding([6, 14])
            .on_press(act.message)
            .style(move |_, status| {
                let mult = match status {
                    button::Status::Hovered => 1.08,
                    button::Status::Pressed => 0.92,
                    _ => 1.0,
                };
                button::Style {
                    background: Some(Background::Color(Color {
                        r: (bg.r * mult).min(1.0),
                        g: (bg.g * mult).min(1.0),
                        b: (bg.b * mult).min(1.0),
                        a: bg.a,
                    })),
                    text_color: txt,
                    border: Border { radius: 6.0.into(), ..Default::default() },
                    ..Default::default()
                }
            });
        btn_row = btn_row.push(b);
    }

    let card = container(
        column![
            text(title.into()).size(15).color(fg),
            text(body.into()).size(13).color(dim),
            btn_row,
        ]
        .spacing(12),
    )
    .width(Length::Fixed(400.0))
    .padding(18)
    .style(move |_| container::Style {
        background: Some(Background::Color(Color { a: 0.98, ..panel_bg })),
        border: Border { color: border_color, width: 1.0, radius: 12.0.into() },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    });

    let scrim = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.45))),
            ..Default::default()
        });

    mouse_area(scrim).on_press(dismiss).into()
}
