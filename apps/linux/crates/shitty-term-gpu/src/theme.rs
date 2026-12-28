//! Resolved terminal colors for the renderer. Config colors are sRGB
//! bytes; iced wants normalized `f32` rgba, so the conversion is `/255`
//! (via `Color::from_rgb8`). Cell colors arrive already resolved by the
//! VT core; the theme supplies selection colors, the bright palette for
//! `boldColors`, and the background opacity.

use iced::Color;
use shitty_config::{ColorScheme, ShittyConfig};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerminalTheme {
    pub default_fg: Color,
    pub default_bg: Color,
    pub cursor: Color,
    pub palette: [Color; 16],
    pub selection_fg: Option<Color>,
    pub selection_bg: Option<Color>,
    /// 0..1
    pub background_opacity: f32,
    pub reduce_transparency: bool,
    pub bold_colors: bool,
}

impl TerminalTheme {
    /// Background alpha actually used: opaque when transparency is reduced.
    pub fn effective_bg_alpha(&self) -> f32 {
        if self.reduce_transparency {
            1.0
        } else {
            self.background_opacity
        }
    }

    /// Build from a config plus its resolved color scheme. Explicit config
    /// colors override the scheme; the palette falls back to scheme ANSI.
    pub fn from_config(config: &ShittyConfig, scheme: &ColorScheme) -> Self {
        let pick = |override_color: Option<shitty_config::Color>, fallback: shitty_config::Color| {
            to_iced(override_color.unwrap_or(fallback))
        };
        let overrides = [
            config.color0, config.color1, config.color2, config.color3, config.color4,
            config.color5, config.color6, config.color7, config.color8, config.color9,
            config.color10, config.color11, config.color12, config.color13, config.color14,
            config.color15,
        ];
        let mut palette = [Color::BLACK; 16];
        for (slot, (override_color, ansi)) in
            palette.iter_mut().zip(overrides.into_iter().zip(scheme.ansi))
        {
            *slot = pick(override_color, ansi);
        }
        TerminalTheme {
            default_fg: pick(config.fg, scheme.foreground),
            default_bg: pick(config.bg, scheme.background),
            cursor: pick(config.cr, scheme.foreground),
            palette,
            selection_fg: None,
            selection_bg: None,
            background_opacity: config.background_opacity as f32 / 100.0,
            reduce_transparency: false,
            bold_colors: config.bold_colors,
        }
    }
}

/// sRGB config color → normalized iced color.
pub fn to_iced(c: shitty_config::Color) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_alpha_respects_reduce_transparency() {
        let mut theme = TerminalTheme {
            default_fg: Color::WHITE,
            default_bg: Color::BLACK,
            cursor: Color::WHITE,
            palette: [Color::BLACK; 16],
            selection_fg: None,
            selection_bg: None,
            background_opacity: 0.6,
            reduce_transparency: false,
            bold_colors: false,
        };
        assert_eq!(theme.effective_bg_alpha(), 0.6);
        theme.reduce_transparency = true;
        assert_eq!(theme.effective_bg_alpha(), 1.0);
    }

    #[test]
    fn srgb_conversion_divides_by_255() {
        let c = to_iced(shitty_config::Color {
            r: 255,
            g: 128,
            b: 0,
        });
        assert_eq!(c.r, 1.0);
        assert!((c.g - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(c.b, 0.0);
        assert_eq!(c.a, 1.0);
    }
}
