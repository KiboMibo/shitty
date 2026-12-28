//! The full configuration schema, ported from `lib/shitty/options.cpp`
//! (key tables + `hardDefault` column, lines 151-256) and the example
//! `bin/st/shitty.toml`. Defaults below are the `hardDefault` column, not
//! the inert `struct Options` initializers (see CLAUDE.md).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The schemes a plain URI may use when none are configured
/// (`options.cpp` uriScheme help text).
pub const DEFAULT_URI_SCHEMES: [&str; 5] = ["http", "https", "file", "mailto", "gemini"];

/// An RGB color. `FromStr` accepts `#rgb` / `#rrggbb` (and, as the C++
/// `convColor` at `options.cpp:1294` does, the same without the leading
/// `#`); exactly 3 or 6 case-insensitive hex digits, anything else fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

fn hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

impl Color {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

impl FromStr for Color {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let hex = s.strip_prefix('#').unwrap_or(s);
        let d: Vec<u8> = hex
            .bytes()
            .map(|c| hex_digit(c).ok_or_else(|| format!("illegal hex digit in color {s:?}")))
            .collect::<Result<_, _>>()?;
        match d.len() {
            3 => Ok(Color::new(17 * d[0], 17 * d[1], 17 * d[2])),
            6 => Ok(Color::new(
                (d[0] << 4) + d[1],
                (d[2] << 4) + d[3],
                (d[4] << 4) + d[5],
            )),
            _ => Err(format!("expected hex RGB color, got {s:?}")),
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::from_str(&s).map_err(serde::de::Error::custom)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

/// What sits behind a translucent background (`backgroundBlur`). The older
/// boolean spellings still read: `true` → blur, `false` → off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundBlur {
    Off,
    Blur,
    Glass,
}

impl<'de> Deserialize<'de> for BackgroundBlur {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = BackgroundBlur;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a boolean or one of \"off\", \"blur\", \"glass\"")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<BackgroundBlur, E> {
                Ok(if v { BackgroundBlur::Blur } else { BackgroundBlur::Off })
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<BackgroundBlur, E> {
                match v {
                    "off" => Ok(BackgroundBlur::Off),
                    "blur" => Ok(BackgroundBlur::Blur),
                    "glass" => Ok(BackgroundBlur::Glass),
                    _ => Err(E::custom(format!("unknown backgroundBlur {v:?}"))),
                }
            }
        }
        d.deserialize_any(V)
    }
}

impl Serialize for BackgroundBlur {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self {
            BackgroundBlur::Off => "off",
            BackgroundBlur::Blur => "blur",
            BackgroundBlur::Glass => "glass",
        })
    }
}

macro_rules! lower_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name { $($variant),+ }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                match s.as_str() {
                    $($text => Ok($name::$variant),)+
                    _ => Err(serde::de::Error::custom(format!(
                        "unknown {} {s:?}", stringify!($name)))),
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(match self { $($name::$variant => $text),+ })
            }
        }
    };
}

lower_enum!(TabBar { Top => "top", Sidebar => "sidebar" });
lower_enum!(TitleFallback { Process => "process", None => "none" });
lower_enum!(Osc52Select { Primary => "primary", Clipboard => "clipboard" });

/// Bounded integer deserializers; the ranges come from the option getters
/// in `options.cpp`.
mod bounded {
    use serde::{Deserialize, Deserializer};

    fn check<'de, D: Deserializer<'de>>(d: D, min: i64, max: i64) -> Result<i64, D::Error> {
        let v = i64::deserialize(d)?;
        if v < min || v > max {
            return Err(serde::de::Error::custom(format!(
                "value {v} out of range {min}..={max}"
            )));
        }
        Ok(v)
    }

    pub fn percent<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        check(d, 0, 100).map(|v| v as u32)
    }
    pub fn px3000<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        check(d, 0, 3000).map(|v| v as u32)
    }
    pub fn fontsize<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        check(d, 1, 255).map(|v| v as u32)
    }
    pub fn soft<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
        check(d, -1, 100).map(|v| v as i32)
    }
    pub fn save_lines<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        check(d, 0, 50000).map(|v| v as u32)
    }
    pub fn level2<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        check(d, 0, 2).map(|v| v as u32)
    }
}

/// A `[[symbolFont]]` table: a font given priority inside a codepoint range.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolFont {
    pub font: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<u32>,
}

/// A `[[app]]` table: a program the command palette opens by name.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AppEntry {
    pub name: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

/// A `[[env]]` table: a name plus any number of environment variables.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct EnvEntry {
    pub name: String,
    #[serde(flatten)]
    pub vars: BTreeMap<String, String>,
}

/// Every configurable key. `deny_unknown_fields` makes an unrecognized key
/// a parse error; `default` fills absent keys from the `hardDefault` column.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct ShittyConfig {
    pub alt_scroll: bool,
    pub auto_copy: bool,
    pub background_blur: BackgroundBlur,
    #[serde(deserialize_with = "bounded::percent")]
    pub background_opacity: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<Color>,
    pub bold_colors: bool,
    #[serde(deserialize_with = "bounded::px3000")]
    pub border: u32,
    pub color_scheme: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cr: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dump: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<Color>,
    pub font: Vec<String>,
    #[serde(deserialize_with = "bounded::fontsize")]
    pub fontsize: u32,
    pub fullscreen: bool,
    #[serde(deserialize_with = "bounded::soft")]
    pub soft: i32,
    pub geometry: String,
    pub kitty_ctrl_base_layout: bool,
    pub login: bool,
    pub maximized: bool,
    pub natural_editing: bool,
    pub prompt_editor: bool,
    pub shell_integration: bool,
    #[serde(rename = "no-decorations")]
    pub no_decorations: bool,
    pub optical: bool,
    pub quick: bool,
    pub quick_hotkey: String,
    pub quick_geometry: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quick_companion: Option<String>,
    pub quick_corner_radius: u32,
    pub quick_remember_frame: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quick_fullscreen_hotkey: Option<String>,
    pub tab_bar: TabBar,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_color: Option<Color>,
    pub sync_colors: bool,
    #[serde(deserialize_with = "bounded::percent")]
    pub sidebar_tab_tint: u32,
    pub sidebar_width: u32,
    pub layered_window: bool,
    #[serde(deserialize_with = "bounded::percent")]
    pub sidebar_opacity: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_tab_color: Option<Color>,
    #[serde(deserialize_with = "bounded::percent")]
    pub sidebar_tab_opacity: u32,
    #[serde(deserialize_with = "bounded::percent")]
    pub panel_gap: u32,
    #[serde(deserialize_with = "bounded::percent")]
    pub panel_radius: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmarks_file: Option<String>,
    pub clone_directory: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub teleport_login: Option<String>,
    pub auto_hide_chrome: bool,
    pub panes: bool,
    pub tabs: bool,
    #[serde(deserialize_with = "bounded::px3000")]
    pub pane_divider_width: u32,
    pub pane_divider_color: Color,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remap: Vec<String>,
    pub rv: bool,
    #[serde(deserialize_with = "bounded::save_lines")]
    pub save_lines: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub snippet: Vec<String>,
    pub show_wraps: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub title_fallback: TitleFallback,
    pub transparent_titlebar: bool,
    pub unicode_widths: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uri_scheme: Vec<String>,
    pub verbose: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub import: Vec<String>,
    pub alt_sends_escape: bool,
    #[serde(deserialize_with = "bounded::level2")]
    pub modify_other_keys: u32,
    pub allow_osc52_read: bool,
    pub allow_window_ops: bool,
    pub osc52_select: Osc52Select,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color0: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color1: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color2: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color3: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color4: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color5: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color6: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color7: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color8: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color9: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color10: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color11: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color12: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color13: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color14: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color15: Option<Color>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub symbol_font: Vec<SymbolFont>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub app: Vec<AppEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<EnvEntry>,
}

impl Default for ShittyConfig {
    fn default() -> Self {
        Self {
            alt_scroll: false,
            auto_copy: false,
            background_blur: BackgroundBlur::Glass,
            background_opacity: 60,
            bg: None,
            bold_colors: false,
            border: 2,
            color_scheme: "Catppuccin Mocha".into(),
            cr: None,
            directory: None,
            dump: None,
            fg: None,
            font: vec!["monospace".into()],
            fontsize: 15,
            fullscreen: false,
            soft: -1,
            geometry: "80x24".into(),
            kitty_ctrl_base_layout: false,
            login: false,
            maximized: false,
            natural_editing: true,
            prompt_editor: true,
            shell_integration: true,
            no_decorations: false,
            optical: false,
            quick: false,
            quick_hotkey: "ctrl+grave".into(),
            quick_geometry: "90%x75%+5%+10%".into(),
            quick_companion: None,
            quick_corner_radius: 12,
            quick_remember_frame: true,
            quick_fullscreen_hotkey: None,
            tab_bar: TabBar::Sidebar,
            sidebar_color: None,
            sync_colors: false,
            sidebar_tab_tint: 65,
            sidebar_width: 220,
            layered_window: true,
            sidebar_opacity: 55,
            sidebar_tab_color: None,
            sidebar_tab_opacity: 16,
            panel_gap: 8,
            panel_radius: 12,
            bookmarks_file: None,
            clone_directory: "~/Projects".into(),
            teleport_login: None,
            auto_hide_chrome: true,
            panes: true,
            tabs: true,
            pane_divider_width: 1,
            pane_divider_color: Color::new(0x00, 0xcd, 0x00),
            remap: vec![],
            rv: false,
            save_lines: 50000,
            shell: None,
            snippet: vec![],
            show_wraps: false,
            title: None,
            title_fallback: TitleFallback::Process,
            transparent_titlebar: true,
            unicode_widths: 0,
            uri_scheme: vec![],
            verbose: false,
            import: vec![],
            alt_sends_escape: true,
            modify_other_keys: 1,
            allow_osc52_read: false,
            allow_window_ops: false,
            osc52_select: Osc52Select::Primary,
            color0: None,
            color1: None,
            color2: None,
            color3: None,
            color4: None,
            color5: None,
            color6: None,
            color7: None,
            color8: None,
            color9: None,
            color10: None,
            color11: None,
            color12: None,
            color13: None,
            color14: None,
            color15: None,
            symbol_font: vec![],
            app: vec![],
            env: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_forms() {
        assert_eq!(Color::from_str("#abc").unwrap(), Color::new(0xaa, 0xbb, 0xcc));
        assert_eq!(Color::from_str("#A1B2C3").unwrap(), Color::new(0xa1, 0xb2, 0xc3));
        assert_eq!(Color::from_str("fff").unwrap(), Color::new(255, 255, 255));
        assert!(Color::from_str("#ab").is_err());
        assert!(Color::from_str("#abcd").is_err());
        assert!(Color::from_str("#ggg").is_err());
        assert!(Color::from_str("").is_err());
    }

    #[test]
    fn bounded_rejects_out_of_range() {
        assert!(toml_edit::de::from_str::<ShittyConfig>("backgroundOpacity = 101").is_err());
        assert!(toml_edit::de::from_str::<ShittyConfig>("fontsize = 0").is_err());
        assert!(toml_edit::de::from_str::<ShittyConfig>("soft = -2").is_err());
        assert!(toml_edit::de::from_str::<ShittyConfig>("modifyOtherKeys = 3").is_err());
        assert!(toml_edit::de::from_str::<ShittyConfig>("saveLines = 50001").is_err());
        let ok: ShittyConfig = toml_edit::de::from_str("soft = -1").unwrap();
        assert_eq!(ok.soft, -1);
    }

    #[test]
    fn blur_accepts_bool_and_string() {
        let b: ShittyConfig = toml_edit::de::from_str("backgroundBlur = true").unwrap();
        assert_eq!(b.background_blur, BackgroundBlur::Blur);
        let o: ShittyConfig = toml_edit::de::from_str("backgroundBlur = false").unwrap();
        assert_eq!(o.background_blur, BackgroundBlur::Off);
        let g: ShittyConfig = toml_edit::de::from_str("backgroundBlur = \"glass\"").unwrap();
        assert_eq!(g.background_blur, BackgroundBlur::Glass);
        assert!(toml_edit::de::from_str::<ShittyConfig>("backgroundBlur = \"nope\"").is_err());
    }

    #[test]
    fn unknown_key_rejected() {
        assert!(toml_edit::de::from_str::<ShittyConfig>("bogusKey = 1").is_err());
    }

    #[test]
    fn defaults_match_hard_default() {
        let d = ShittyConfig::default();
        assert_eq!(d.background_opacity, 60);
        assert_eq!(d.sidebar_tab_tint, 65);
        assert_eq!(d.sidebar_opacity, 55);
        assert_eq!(d.sidebar_tab_opacity, 16);
        assert_eq!(d.border, 2);
        assert_eq!(d.save_lines, 50000);
        assert_eq!(d.color_scheme, "Catppuccin Mocha");
        assert_eq!(d.tab_bar, TabBar::Sidebar);
        assert!(d.layered_window && d.panes && d.tabs);
    }
}
