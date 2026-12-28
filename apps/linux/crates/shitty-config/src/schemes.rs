//! Terminal color schemes: the embedded catalog (`terminal_colors.json`)
//! plus the two builtins from `lib/shitty/terminal_colors.cpp:26-73`.
//! Lookup is ASCII-case-insensitive, builtins first.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::schema::Color;

#[derive(Debug, Clone, PartialEq)]
pub struct ColorScheme {
    pub name: String,
    pub foreground: Color,
    pub background: Color,
    pub ansi: [Color; 16],
}

#[derive(Deserialize)]
struct Catalog {
    schemes: Vec<Raw>,
}

#[derive(Deserialize)]
struct Raw {
    name: String,
    foreground: String,
    background: String,
    ansi: [String; 16],
}

fn hex(s: &str) -> Color {
    s.parse().expect("catalog color")
}

fn builtin(name: &str, ansi: [&str; 16]) -> ColorScheme {
    ColorScheme {
        name: name.into(),
        foreground: hex("#ffffff"),
        background: hex("#000000"),
        ansi: ansi.map(hex),
    }
}

static CATALOG: LazyLock<Vec<ColorScheme>> = LazyLock::new(|| {
    // Exact values from terminal_colors.cpp builtinSchemes[].
    let mut out = vec![
            builtin("default", [
                "#000000", "#de5454", "#45eb45", "#f7bf2b", "#4066f2", "#bf4cf2", "#40d9e6",
                "#d9d9d9", "#555555", "#ff6666", "#59ff59", "#ffd933", "#4c80ff", "#e666ff",
                "#59e6ff", "#fbfbfb",
            ]),
        builtin("classic", [
            "#000000", "#cd0000", "#00cd00", "#cdcd00", "#0000ee", "#cd00cd", "#00cdcd",
            "#e5e5e5", "#7f7f7f", "#ff0000", "#00ff00", "#ffff00", "#5c5cff", "#ff00ff",
            "#00ffff", "#ffffff",
        ]),
    ];
    let raw: Catalog = serde_json::from_str(include_str!(
        "../../../../../lib/shitty/terminal_colors.json"
    ))
    .expect("terminal_colors.json");
    for r in raw.schemes {
        out.push(ColorScheme {
            name: r.name,
            foreground: hex(&r.foreground),
            background: hex(&r.background),
            ansi: r.ansi.map(|s| hex(&s)),
        });
    }
    out
});

/// Find a scheme by name, ASCII-case-insensitive; builtins win over the
/// catalog when names collide.
pub fn find(name: &str) -> Option<&'static ColorScheme> {
    CATALOG.iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

/// Every scheme name, builtins first.
pub fn names() -> Vec<&'static str> {
    CATALOG.iter().map(|s| s.name.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_and_count() {
        assert_eq!(find("catppuccin mocha"), find("Catppuccin Mocha"));
        assert!(find("catppuccin mocha").is_some());
        assert_eq!(names().len(), 1720);
        assert_eq!(names()[0], "default");
        assert_eq!(names()[1], "classic");
        assert!(find("no such scheme").is_none());
    }

    #[test]
    fn builtins_exact() {
        let d = find("default").unwrap();
        assert_eq!(d.foreground, Color::new(255, 255, 255));
        assert_eq!(d.background, Color::new(0, 0, 0));
        assert_eq!(d.ansi[1], Color::new(0xde, 0x54, 0x54));
        assert_eq!(d.ansi[15], Color::new(0xfb, 0xfb, 0xfb));
        let c = find("classic").unwrap();
        assert_eq!(c.ansi[4], Color::new(0x00, 0x00, 0xee));
        assert_eq!(c.ansi[12], Color::new(0x5c, 0x5c, 0xff));
        assert_eq!(c.ansi[15], Color::new(255, 255, 255));
    }
}
