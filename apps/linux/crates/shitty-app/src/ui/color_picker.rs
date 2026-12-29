//! Reusable hex color input + live swatch for Settings.
//! Optional colors (e.g. `sidebarColor`, `sidebarTabColor`) accept empty input
//! to reset cleanly to Automatic instead of raising a validation error.

use iced::widget::{container, row, space, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length};
use shitty_config::Color as Rgb;
use shitty_term_gpu::theme::to_iced;

pub fn color_field<'a, M: Clone + 'a>(
    draft: &'a str,
    resolved: Option<Rgb>,
    placeholder: &'a str,
    on_input: impl Fn(String) -> M + 'a,
    on_submit: M,
    border_color: Color,
) -> Element<'a, M> {
    let swatch_color = draft
        .trim()
        .parse::<Rgb>()
        .ok()
        .or(resolved)
        .map(to_iced)
        .unwrap_or(Color::from_rgba(0.5, 0.5, 0.5, 0.25));

    let swatch = container(space())
        .width(Length::Fixed(22.0))
        .height(Length::Fixed(22.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(swatch_color)),
            border: Border { color: border_color, width: 1.0, radius: 5.0.into() },
            ..Default::default()
        });

    let input = text_input(placeholder, draft)
        .on_input(on_input)
        .on_submit(on_submit)
        .width(Length::Fixed(110.0))
        .padding([4, 8])
        .size(12.5);

    row![swatch, input].spacing(8).align_y(Alignment::Center).into()
}
