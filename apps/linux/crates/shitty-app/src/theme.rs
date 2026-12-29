//! Chrome palette for the app's non-terminal surfaces (sidebar, tab bar,
//! layered panels, dialogs) and the settings-window palette. The terminal
//! grid itself is colored by `shitty_term_gpu::theme::TerminalTheme`; this
//! module derives the surrounding chrome from the same config so the two
//! read as one surface.
//!
//! The shade ramp is the macOS C10 ramp (`ui_sidebar_tabs.mm`): the panel is
//! `sidebarColor` or a 6% lift of the terminal background toward the
//! foreground, and the seven shades are fractions of the foreground. With an
//! own `sidebarColor` the fractions are re-based onto the panel→foreground
//! ray as `(k - 0.06) / 0.94`.

use iced::Color;
use shitty_config::{ColorScheme, ShittyConfig};
use shitty_term_gpu::theme::{to_iced, TerminalTheme};

/// Desktop accessibility / appearance preferences the chrome reacts to.
/// Filled from the portals + `iced::system` theme detection (Step 8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemPrefs {
    pub dark: bool,
    pub reduce_transparency: bool,
    pub high_contrast: bool,
    pub reduce_motion: bool,
}

/// Resolved chrome colors. All fields are opaque sRGB-normalized `iced::Color`
/// by construction (config colors carry no alpha); the view applies surface
/// opacity when painting. `reduce_transparency` additionally forces every
/// alpha to 1 so a translucent input can never leak through.
#[derive(Clone, Copy, Debug)]
pub struct Chrome {
    pub fg: Color,
    pub bg: Color,
    pub accent: Color,
    pub panel: Color,
    pub separator: Color,
    pub active_fill: Color,
    pub hover_fill: Color,
    pub idle_text: Color,
    pub dim_text: Color,
    pub group_fill: Color,
    pub group_edge: Color,
}

/// Linear per-channel lerp from `a` toward `b` by `t` (0..1). Alpha is kept
/// from `a`: the ramp mixes opaque colors and preserves the panel's alpha.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a,
    }
}

impl Chrome {
    /// Build the chrome palette from the live config, its resolved color
    /// scheme, and the desktop preferences.
    ///
    /// `bg`/`fg`/`accent` come from `TerminalTheme::from_config` (accent is the
    /// resolved `cr`). The panel is `sidebarColor` or `mix(bg, fg, 0.06)`.
    /// Each shade is `mix(panel, fg, k)`; with an own `sidebarColor` the
    /// fraction is re-based to `(k - 0.06) / 0.94`.
    ///
    /// `high_contrast` emphasizes the two edge shades (separator, group_edge)
    /// by doubling their foreground fraction, capped at 1. `reduce_transparency`
    /// forces every alpha to 1.
    pub fn from_config(config: &ShittyConfig, scheme: &ColorScheme, prefs: &SystemPrefs) -> Self {
        let term = TerminalTheme::from_config(config, scheme);
        let bg = term.default_bg;
        let fg = term.default_fg;
        let accent = term.cursor;
        let own = config.sidebar_color.is_some();
        let panel = config
            .sidebar_color
            .map(to_iced)
            .unwrap_or_else(|| mix(bg, fg, 0.06));

        let shade = |k: f32| {
            if own {
                mix(panel, fg, (k - 0.06) / 0.94)
            } else {
                mix(panel, fg, k)
            }
        };
        let edge = |k: f32| shade(if prefs.high_contrast { (k * 2.0).min(1.0) } else { k });

        let chrome = Chrome {
            fg,
            bg,
            accent,
            panel,
            separator: edge(0.30),
            active_fill: shade(0.20),
            hover_fill: shade(0.12),
            idle_text: shade(0.62),
            dim_text: shade(0.42),
            group_fill: shade(0.10),
            group_edge: edge(0.22),
        };
        if prefs.reduce_transparency {
            chrome.opaque()
        } else {
            chrome
        }
    }

    /// Force every field opaque (Reduce Transparency).
    fn opaque(mut self) -> Self {
        for c in [
            &mut self.fg,
            &mut self.bg,
            &mut self.accent,
            &mut self.panel,
            &mut self.separator,
            &mut self.active_fill,
            &mut self.hover_fill,
            &mut self.idle_text,
            &mut self.dim_text,
            &mut self.group_fill,
            &mut self.group_edge,
        ] {
            c.a = 1.0;
        }
        self
    }
}

/// Settings-window palette (dark/light), ported from `ui_settings.mm
/// applyTheme` at revision e573aebc. The sRGB triples are that method's
/// constants; dynamic AppKit colors are approximated by their standard macOS
/// sRGB equivalents (noted per field). The key-window variant is used for the
/// category tabs (accent fill, white text) since the settings window is
/// interactive when shown.
///
/// `reduce_transparency` forces the sidebar coat and panel background opaque,
/// exactly as `applyTheme` does. `high_contrast` and `reduce_motion` do not
/// alter these constants (`applyTheme` reads only dark + reduce transparency).
#[derive(Clone, Copy, Debug)]
pub struct SettingsTheme {
    pub dark: bool,
    /// Sidebar surface coat: dark (0.11,0.11,0.12) α0.44 / light (0.95,0.95,0.96) α0.66.
    pub sidebar_coat: Color,
    /// Panel background: dark (0.12,0.12,0.13) α0.94 / light (0.961,0.961,0.969) α0.97.
    pub panel_bg: Color,
    /// Panel outer edge: label α0.12 dark / α0.10 light.
    pub panel_edge: Color,
    /// Card background: white α0.055 dark / opaque white light (controlBackgroundColor).
    pub card_bg: Color,
    /// Card border: label α0.09 dark / α0.08 light.
    pub card_border: Color,
    /// Input / list-frame border: label α0.14 dark / α0.16 light.
    pub input_border: Color,
    /// List editor background: textBackgroundColor (#1e1e1e) dark / (0.988,0.988,0.992) light.
    pub list_bg: Color,
    /// Row separator / footer rule: label α0.075 dark / α0.07 light.
    pub row_divider: Color,
    /// Primary text (labelColor): white dark / black light.
    pub text: Color,
    /// Secondary text (secondaryLabelColor): label α0.55 dark / α0.50 light.
    pub dim_text: Color,
    /// Tertiary text (tertiaryLabelColor; reset at rest): label α0.25.
    pub faint_text: Color,
    /// Active category tab fill (controlAccentColor ≈ systemBlue).
    pub tab_fill: Color,
    /// Tab hover fill: label α0.07.
    pub tab_hover: Color,
    /// Active tab text (key window): white.
    pub tab_text: Color,
    /// Panel drop-shadow opacity: 0.28 dark / 0.10 light.
    pub shadow_opacity: f32,
    /// Success banner: systemGreen α0.16/0.10 bg, α0.30/0.22 border.
    pub status_ok_bg: Color,
    pub status_ok_border: Color,
    /// Success text: dark (0.52,0.90,0.62) / light (0.10,0.48,0.20).
    pub status_ok_text: Color,
    /// Error banner: systemRed α0.18/0.10 bg, α0.35/0.25 border.
    pub status_err_bg: Color,
    pub status_err_border: Color,
    /// Error text: systemRed.
    pub status_err_text: Color,
    /// "Restart" badge: systemOrange α0.18/0.13 bg.
    pub restart_bg: Color,
    /// "Restart" text: dark (1.0,0.74,0.38) / light (0.68,0.38,0.02).
    pub restart_fg: Color,
    /// "New session" badge: systemBlue α0.18/0.11 bg.
    pub session_bg: Color,
    /// "New session" text: dark (0.50,0.78,1.0) / light (0.06,0.36,0.72).
    pub session_fg: Color,
    /// Reset button hover background: label α0.08.
    pub reset_hover_bg: Color,
}

/// Normalized sRGBA color (the `applyTheme` constants are already normalized).
fn srgb(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color { r, g, b, a }
}

impl SettingsTheme {
    pub fn new(prefs: &SystemPrefs) -> Self {
        let dark = prefs.dark;
        let reduce = prefs.reduce_transparency;
        let label = if dark { Color::WHITE } else { Color::BLACK };
        let tint = |c: Color, a: f32| Color { a, ..c };
        // Standard macOS system colors (sRGB approximations of the dynamic
        // NSColor.system* values used by applyTheme).
        let red = srgb(1.0, 0.231, 0.188, 1.0);
        let green = srgb(0.204, 0.780, 0.349, 1.0);
        let orange = srgb(1.0, 0.584, 0.0, 1.0);
        let blue = srgb(0.0, 0.478, 1.0, 1.0);
        SettingsTheme {
            dark,
            sidebar_coat: if dark {
                srgb(0.11, 0.11, 0.12, if reduce { 1.0 } else { 0.44 })
            } else {
                srgb(0.95, 0.95, 0.96, if reduce { 1.0 } else { 0.66 })
            },
            panel_bg: if dark {
                srgb(0.12, 0.12, 0.13, if reduce { 1.0 } else { 0.94 })
            } else {
                srgb(0.961, 0.961, 0.969, if reduce { 1.0 } else { 0.97 })
            },
            panel_edge: tint(label, if dark { 0.12 } else { 0.10 }),
            card_bg: if dark { tint(Color::WHITE, 0.055) } else { Color::WHITE },
            card_border: tint(label, if dark { 0.09 } else { 0.08 }),
            input_border: tint(label, if dark { 0.14 } else { 0.16 }),
            list_bg: if dark { srgb(0.118, 0.118, 0.118, 1.0) } else { srgb(0.988, 0.988, 0.992, 1.0) },
            row_divider: tint(label, if dark { 0.075 } else { 0.07 }),
            text: label,
            dim_text: tint(label, if dark { 0.55 } else { 0.50 }),
            faint_text: tint(label, 0.25),
            tab_fill: blue,
            tab_hover: tint(label, 0.07),
            tab_text: Color::WHITE,
            shadow_opacity: if dark { 0.28 } else { 0.10 },
            status_ok_bg: tint(green, if dark { 0.16 } else { 0.10 }),
            status_ok_border: tint(green, if dark { 0.30 } else { 0.22 }),
            status_ok_text: if dark { srgb(0.52, 0.90, 0.62, 1.0) } else { srgb(0.10, 0.48, 0.20, 1.0) },
            status_err_bg: tint(red, if dark { 0.18 } else { 0.10 }),
            status_err_border: tint(red, if dark { 0.35 } else { 0.25 }),
            status_err_text: red,
            restart_bg: tint(orange, if dark { 0.18 } else { 0.13 }),
            restart_fg: if dark { srgb(1.0, 0.74, 0.38, 1.0) } else { srgb(0.68, 0.38, 0.02, 1.0) },
            session_bg: tint(blue, if dark { 0.18 } else { 0.11 }),
            session_fg: if dark { srgb(0.50, 0.78, 1.0, 1.0) } else { srgb(0.06, 0.36, 0.72, 1.0) },
            reset_hover_bg: tint(label, 0.08),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shitty_config::{schemes, Color as RgbColor};

    const EPS: f32 = 1e-4;

    fn close(a: Color, b: Color) {
        assert!(
            (a.r - b.r).abs() < EPS
                && (a.g - b.g).abs() < EPS
                && (a.b - b.b).abs() < EPS
                && (a.a - b.a).abs() < EPS,
            "{a:?} != {b:?}"
        );
    }

    /// Config with distinct, non-trivial bg/fg/cr so every ramp quantity is
    /// distinguishable (degenerate-fixture rule).
    fn fixture() -> ShittyConfig {
        let mut c = ShittyConfig::default();
        c.bg = Some(RgbColor { r: 20, g: 30, b: 40 });
        c.fg = Some(RgbColor { r: 220, g: 230, b: 240 });
        c.cr = Some(RgbColor { r: 255, g: 100, b: 50 });
        c
    }

    fn scheme() -> &'static ColorScheme {
        schemes::find("default").unwrap()
    }

    #[test]
    fn mix_lerps_rgb_and_keeps_alpha() {
        let a = Color { r: 0.0, g: 0.2, b: 0.4, a: 0.5 };
        let b = Color { r: 1.0, g: 0.8, b: 0.6, a: 1.0 };
        // Premise: endpoints differ.
        assert_ne!(a.r, b.r);
        close(mix(a, b, 0.0), Color { a: 0.5, ..a });
        close(mix(a, b, 1.0), Color { a: 0.5, ..b });
        close(mix(a, b, 0.5), Color { r: 0.5, g: 0.5, b: 0.5, a: 0.5 });
    }

    #[test]
    fn default_panel_ramp_is_numeric() {
        let c = fixture();
        let chrome = Chrome::from_config(&c, scheme(), &SystemPrefs::default());
        let bg = to_iced(c.bg.unwrap());
        let fg = to_iced(c.fg.unwrap());
        let panel = mix(bg, fg, 0.06);
        // Premise: the reference quantities are distinct and non-zero.
        assert_ne!(bg, fg);
        assert_ne!(panel, bg);
        assert_ne!(panel, fg);
        close(chrome.bg, bg);
        close(chrome.fg, fg);
        close(chrome.accent, to_iced(c.cr.unwrap()));
        close(chrome.panel, panel);
        // Default ramp: each shade is mix(panel, fg, k).
        for (got, k) in [
            (chrome.separator, 0.30),
            (chrome.active_fill, 0.20),
            (chrome.hover_fill, 0.12),
            (chrome.idle_text, 0.62),
            (chrome.dim_text, 0.42),
            (chrome.group_fill, 0.10),
            (chrome.group_edge, 0.22),
        ] {
            close(got, mix(panel, fg, k));
        }
        // The seven shades are distinct points on the ray.
        let shades = [
            chrome.separator, chrome.active_fill, chrome.hover_fill,
            chrome.idle_text, chrome.dim_text, chrome.group_fill, chrome.group_edge,
        ];
        for i in 0..shades.len() {
            for j in i + 1..shades.len() {
                assert_ne!(shades[i], shades[j]);
            }
        }
    }

    #[test]
    fn own_sidebar_color_rebases_and_differs() {
        let base = fixture();
        let mut own_cfg = fixture();
        own_cfg.sidebar_color = Some(RgbColor { r: 90, g: 40, b: 120 });
        let default = Chrome::from_config(&base, scheme(), &SystemPrefs::default());
        let own = Chrome::from_config(&own_cfg, scheme(), &SystemPrefs::default());
        // Premise: the two panels are NOT equal before comparing the ramps.
        assert_ne!(default.panel, own.panel);
        close(own.panel, to_iced(own_cfg.sidebar_color.unwrap()));
        let fg = to_iced(own_cfg.fg.unwrap());
        for (got, k) in [
            (own.separator, 0.30),
            (own.active_fill, 0.20),
            (own.hover_fill, 0.12),
            (own.idle_text, 0.62),
            (own.dim_text, 0.42),
            (own.group_fill, 0.10),
            (own.group_edge, 0.22),
        ] {
            close(got, mix(own.panel, fg, (k - 0.06) / 0.94));
        }
        // The re-based ramp differs from the default ramp.
        assert_ne!(default.separator, own.separator);
        assert_ne!(default.idle_text, own.idle_text);
    }

    #[test]
    fn reduce_transparency_forces_alpha_one() {
        // Non-vacuous fixture: every field starts translucent and distinct.
        let translucent = Chrome {
            fg: Color { r: 0.1, g: 0.1, b: 0.1, a: 0.10 },
            bg: Color { r: 0.2, g: 0.2, b: 0.2, a: 0.20 },
            accent: Color { r: 0.3, g: 0.3, b: 0.3, a: 0.30 },
            panel: Color { r: 0.4, g: 0.4, b: 0.4, a: 0.40 },
            separator: Color { r: 0.5, g: 0.5, b: 0.5, a: 0.50 },
            active_fill: Color { r: 0.6, g: 0.6, b: 0.6, a: 0.60 },
            hover_fill: Color { r: 0.7, g: 0.7, b: 0.7, a: 0.70 },
            idle_text: Color { r: 0.8, g: 0.8, b: 0.8, a: 0.80 },
            dim_text: Color { r: 0.9, g: 0.9, b: 0.9, a: 0.90 },
            group_fill: Color { r: 0.15, g: 0.15, b: 0.15, a: 0.15 },
            group_edge: Color { r: 0.25, g: 0.25, b: 0.25, a: 0.25 },
        };
        let before = [
            translucent.fg, translucent.bg, translucent.accent, translucent.panel,
            translucent.separator, translucent.active_fill, translucent.hover_fill,
            translucent.idle_text, translucent.dim_text, translucent.group_fill,
            translucent.group_edge,
        ];
        assert!(before.iter().all(|c| c.a < 1.0));
        let opaque = translucent.opaque();
        let after = [
            opaque.fg, opaque.bg, opaque.accent, opaque.panel, opaque.separator,
            opaque.active_fill, opaque.hover_fill, opaque.idle_text, opaque.dim_text,
            opaque.group_fill, opaque.group_edge,
        ];
        assert!(after.iter().all(|c| c.a == 1.0));

        // End to end: from_config with reduce_transparency yields opaque chrome.
        let prefs = SystemPrefs { reduce_transparency: true, ..SystemPrefs::default() };
        let chrome = Chrome::from_config(&fixture(), scheme(), &prefs);
        let fields = [
            chrome.fg, chrome.bg, chrome.accent, chrome.panel, chrome.separator,
            chrome.active_fill, chrome.hover_fill, chrome.idle_text, chrome.dim_text,
            chrome.group_fill, chrome.group_edge,
        ];
        assert!(fields.iter().all(|c| c.a == 1.0));
    }

    #[test]
    fn high_contrast_doubles_edge_fractions() {
        let c = fixture();
        let normal = Chrome::from_config(&c, scheme(), &SystemPrefs::default());
        let hc = Chrome::from_config(
            &c,
            scheme(),
            &SystemPrefs { high_contrast: true, ..SystemPrefs::default() },
        );
        let panel = normal.panel;
        let fg = normal.fg;
        // Premise: the edge shades actually move.
        assert_ne!(normal.separator, hc.separator);
        assert_ne!(normal.group_edge, hc.group_edge);
        close(hc.separator, mix(panel, fg, 0.60));
        close(hc.group_edge, mix(panel, fg, 0.44));
        // Non-edge shades are unchanged.
        close(hc.active_fill, normal.active_fill);
        close(hc.idle_text, normal.idle_text);
    }

    #[test]
    fn settings_theme_dark_light_and_reduce() {
        let dark = SettingsTheme::new(&SystemPrefs { dark: true, ..SystemPrefs::default() });
        let light = SettingsTheme::new(&SystemPrefs::default());
        assert!(dark.dark);
        assert!(!light.dark);
        // Premise: dark and light panels differ.
        assert_ne!(dark.panel_bg.r, light.panel_bg.r);
        close(dark.panel_bg, srgb(0.12, 0.12, 0.13, 0.94));
        close(light.panel_bg, srgb(0.961, 0.961, 0.969, 0.97));
        close(dark.sidebar_coat, srgb(0.11, 0.11, 0.12, 0.44));
        close(dark.status_ok_text, srgb(0.52, 0.90, 0.62, 1.0));
        close(light.restart_fg, srgb(0.68, 0.38, 0.02, 1.0));
        assert_eq!(dark.shadow_opacity, 0.28);
        assert_eq!(light.shadow_opacity, 0.10);
        // Reduce transparency forces coat + panel opaque (applyTheme behavior).
        let reduced = SettingsTheme::new(&SystemPrefs {
            dark: true,
            reduce_transparency: true,
            ..SystemPrefs::default()
        });
        assert_eq!(reduced.sidebar_coat.a, 1.0);
        assert_eq!(reduced.panel_bg.a, 1.0);
        assert_eq!(dark.sidebar_coat.a, 0.44);
    }
}
