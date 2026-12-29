//! Reusable floating context menu widget.

use iced::widget::{button, column, container, mouse_area, row, rule, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Shadow, Vector};

#[derive(Clone, Debug)]
pub enum MenuItem<M> {
    Action {
        label: String,
        message: M,
        checked: bool,
        destructive: bool,
        indented: bool,
    },
    Heading(String),
    Separator,
}

/// Render a floating menu anchored near `at` with click-outside dismissal.
pub fn popup<'a, M: Clone + 'a>(
    items: Vec<MenuItem<M>>,
    at: Point,
    dismiss: M,
    surface: Color,
    fg: Color,
    dim: Color,
    hover_fill: Color,
    border_color: Color,
) -> Element<'a, M> {
    let mut list = column![].spacing(2);
    for item in items {
        match item {
            MenuItem::Separator => {
                list = list.push(container(rule::horizontal(1)).padding([3, 8]));
            }
            MenuItem::Heading(label) => {
                list = list.push(
                    container(text(label).size(11).color(dim)).padding([4, 10]),
                );
            }
            MenuItem::Action { label, message, checked, destructive, indented } => {
                let text_color = if destructive {
                    Color::from_rgb(0.95, 0.35, 0.32)
                } else {
                    fg
                };
                let prefix = if checked { "● " } else if indented { "   " } else { "" };
                let btn = button(
                    row![text(format!("{prefix}{label}")).size(12.5).color(text_color)]
                        .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([5, 10])
                .on_press(message)
                .style(move |_, status| {
                    let bg = match status {
                        button::Status::Hovered | button::Status::Pressed => {
                            Some(Background::Color(hover_fill))
                        }
                        _ => None,
                    };
                    button::Style {
                        background: bg,
                        text_color,
                        border: Border { radius: 5.0.into(), ..Default::default() },
                        ..Default::default()
                    }
                });
                list = list.push(btn);
            }
        }
    }

    let card = container(list)
        .width(Length::Fixed(210.0))
        .padding(5)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.98, ..surface })),
            border: Border { color: border_color, width: 1.0, radius: 8.0.into() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.40),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        });

    let left = at.x.max(4.0);
    let top = at.y.max(4.0);
    let positioned = column![
        space::vertical().height(Length::Fixed(top)),
        row![space::horizontal().width(Length::Fixed(left)), card],
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    mouse_area(positioned)
        .on_press(dismiss.clone())
        .on_right_press(dismiss)
        .into()
}
