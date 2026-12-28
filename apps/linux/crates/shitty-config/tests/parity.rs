//! Config parity: the shipped example parses, every documented key
//! round-trips through `toml_edit` ser/de, and the sample tables parse.

use shitty_config::schema::{ShittyConfig, TabBar};

fn example_path() -> std::path::PathBuf {
    // CARGO_MANIFEST_DIR = apps/linux/crates/shitty-config → root is 4 up.
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../bin/st/shitty.toml")
}

#[test]
fn shipped_example_parses() {
    let text = std::fs::read_to_string(example_path()).expect("example config");
    let config: ShittyConfig = toml_edit::de::from_str(&text).expect("every active key recognized");
    assert_eq!(config.background_opacity, 60);
    assert_eq!(config.color_scheme, "Catppuccin Mocha");
    assert_eq!(config.tab_bar, TabBar::Sidebar);
    assert_eq!(config.font, vec!["monospace".to_string()]);
    assert_eq!(config.fontsize, 15);
    assert_eq!(config.save_lines, 50000);
    assert_eq!(config.title.as_deref(), Some("Shitty"));
    assert!(config.layered_window);
    assert!(config.bg.is_none()); // commented out → from scheme
}

/// Deserialize a one-key (or one-table) document, serialize the whole config
/// back to a document, re-deserialize, and require equality.
fn round_trip(doc: &str) {
    let config: ShittyConfig =
        toml_edit::de::from_str(doc).unwrap_or_else(|e| panic!("parse {doc:?}: {e}"));
    let out = toml_edit::ser::to_document(&config).expect("serialize");
    let back: ShittyConfig =
        toml_edit::de::from_str(&out.to_string()).unwrap_or_else(|e| panic!("reparse: {e}"));
    assert_eq!(config, back, "round trip of {doc:?}");
}

#[test]
fn every_documented_key_round_trips() {
    // Booleans (sample the opposite of their default to prove acceptance).
    for key in [
        "altScroll", "autoCopy", "boldColors", "kittyCtrlBaseLayout", "login", "maximized",
        "fullscreen", "no-decorations", "optical", "quick", "syncColors", "rv", "showWraps",
        "verbose", "allowOsc52Read", "allowWindowOps",
    ] {
        round_trip(&format!("{key} = true\n"));
    }
    for key in [
        "quickRememberFrame", "layeredWindow", "naturalEditing", "promptEditor",
        "shellIntegration", "autoHideChrome", "panes", "tabs", "transparentTitlebar",
        "altSendsEscape",
    ] {
        round_trip(&format!("{key} = false\n"));
    }

    round_trip("backgroundBlur = \"glass\"\n");
    round_trip("backgroundBlur = true\n");
    round_trip("backgroundBlur = false\n");

    for (key, value) in [
        ("backgroundOpacity", "60"), ("border", "2"), ("fontsize", "15"), ("soft", "40"),
        ("saveLines", "50000"), ("sidebarWidth", "220"), ("quickCornerRadius", "12"),
        ("panelGap", "8"), ("panelRadius", "12"), ("modifyOtherKeys", "1"),
        ("unicodeWidths", "0"), ("sidebarTabTint", "65"), ("sidebarOpacity", "55"),
        ("sidebarTabOpacity", "16"), ("paneDividerWidth", "1"),
    ] {
        round_trip(&format!("{key} = {value}\n"));
    }

    for (key, value) in [
        ("geometry", "\"80x24\""), ("colorScheme", "\"Catppuccin Mocha\""),
        ("quickHotkey", "\"ctrl+grave\""), ("quickGeometry", "\"90%x75%+5%+10%\""),
        ("cloneDirectory", "\"~/Projects\""), ("tabBar", "\"sidebar\""),
        ("titleFallback", "\"process\""), ("osc52Select", "\"primary\""),
        ("paneDividerColor", "\"#00cd00\""),
    ] {
        round_trip(&format!("{key} = {value}\n"));
    }

    for key in [
        "bg", "fg", "cr", "sidebarColor", "sidebarTabColor", "color0", "color1", "color2",
        "color3", "color4", "color5", "color6", "color7", "color8", "color9", "color10",
        "color11", "color12", "color13", "color14", "color15",
    ] {
        round_trip(&format!("{key} = \"#123456\"\n"));
    }

    for key in [
        "directory", "dump", "shell", "title", "quickCompanion", "quickFullscreenHotkey",
        "bookmarksFile", "teleportLogin",
    ] {
        round_trip(&format!("{key} = \"x\"\n"));
    }

    round_trip("font = [\"monospace\"]\n");
    for key in ["import", "remap", "snippet", "uriScheme"] {
        round_trip(&format!("{key} = [\"a\"]\n"));
    }

    // The array-of-tables keys, in the sample shapes from the example file.
    round_trip("[[symbolFont]]\nfont = \"Symbols Nerd Font Mono\"\n");
    round_trip("[[symbolFont]]\nfont = \"Noto Sans Symbols 2\"\nfirst = 0x2600\nlast = 0x27BF\n");
    round_trip("[[app]]\nname = \"lazygit\"\ncommand = \"lazygit\"\n");
    round_trip("[[app]]\nname = \"htop on prod\"\ncommand = \"ssh -t prod htop\"\ndir = \"~\"\n");
    round_trip("[[env]]\nname = \"prod-eu\"\nAWS_PROFILE = \"prod\"\nKUBECONFIG = \"~/.kube/eu\"\n");
}

#[test]
fn sample_tables_parse_fields() {
    let text = "[[symbolFont]]\nfont = \"Noto Sans Symbols 2\"\nfirst = 0x2600\nlast = 0x27BF\n\n[[app]]\nname = \"htop\"\ncommand = \"ssh -t prod htop\"\ndir = \"/srv\"\n\n[[env]]\nname = \"prod\"\nAWS_PROFILE = \"prod\"\n";
    let config: ShittyConfig = toml_edit::de::from_str(text).unwrap();
    assert_eq!(config.symbol_font.len(), 1);
    assert_eq!(config.symbol_font[0].font, "Noto Sans Symbols 2");
    assert_eq!(config.symbol_font[0].first, Some(0x2600));
    assert_eq!(config.symbol_font[0].last, Some(0x27BF));
    assert_eq!(config.app.len(), 1);
    assert_eq!(config.app[0].name, "htop");
    assert_eq!(config.app[0].dir.as_deref(), Some("/srv"));
    assert_eq!(config.env.len(), 1);
    assert_eq!(config.env[0].name, "prod");
    assert_eq!(config.env[0].vars.get("AWS_PROFILE").map(String::as_str), Some("prod"));
}

#[test]
fn scheme_lookup_parity() {
    use shitty_config::schemes;
    assert_eq!(schemes::find("catppuccin mocha"), schemes::find("Catppuccin Mocha"));
    assert!(schemes::find("default").is_some());
    assert!(schemes::find("classic").is_some());
    assert_eq!(schemes::names().len(), 1720);
}
