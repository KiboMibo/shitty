//! Embedded SVG icons for the chrome (sidebar, tab bar, menus, palette).
//!
//! Every glyph is a hand-authored 24×24 SVG using `currentColor`, so the view
//! tints it through the `svg` widget style. Assets live in `icons/` beside this
//! module and are embedded with `include_str!` — no icon-font dependency, no
//! external references, no scripts. They stay legible at the 18px the sidebar
//! uses.
//!
//! [`icon`] resolves a name to a handle; an unknown name yields a blank
//! placeholder (renders nothing) rather than panicking. [`folder_icon`] maps a
//! [`FolderIcon`] to its semantic asset; `Custom(_)` falls back to the folder
//! glyph.

use iced::widget::svg::Handle;
use shitty_config::FolderIcon;

/// Blank 24×24 placeholder returned for unknown names.
const BLANK: &str = include_str!("icons/blank.svg");

/// Name → embedded SVG. The single source of truth shared by [`icon`] and the
/// tests, so a name can never resolve to an asset the tests did not verify.
const ASSETS: &[(&str, &str)] = &[
    ("pin", include_str!("icons/pin.svg")),
    ("pin-slash", include_str!("icons/pin-slash.svg")),
    ("folder", include_str!("icons/folder.svg")),
    ("folder-open", include_str!("icons/folder-open.svg")),
    ("chevron-right", include_str!("icons/chevron-right.svg")),
    ("chevron-down", include_str!("icons/chevron-down.svg")),
    ("terminal", include_str!("icons/terminal.svg")),
    ("branch", include_str!("icons/branch.svg")),
    ("plus", include_str!("icons/plus.svg")),
    ("close", include_str!("icons/close.svg")),
    ("search", include_str!("icons/search.svg")),
    ("settings", include_str!("icons/settings.svg")),
    ("folderfill", include_str!("icons/folderfill.svg")),
    ("server", include_str!("icons/server.svg")),
    ("cloud", include_str!("icons/cloud.svg")),
    ("code", include_str!("icons/code.svg")),
    ("globe", include_str!("icons/globe.svg")),
    ("star", include_str!("icons/star.svg")),
    ("home", include_str!("icons/home.svg")),
    ("briefcase", include_str!("icons/briefcase.svg")),
    ("database", include_str!("icons/database.svg")),
    ("lock", include_str!("icons/lock.svg")),
];

/// Resolve an icon name to an SVG handle. Unknown names return a blank
/// placeholder handle (a valid, empty 24×24 SVG) so callers never panic.
pub fn icon(name: &str) -> Handle {
    let text = ASSETS.iter().find(|(n, _)| *n == name).map_or(BLANK, |(_, t)| *t);
    Handle::from_memory(text.as_bytes())
}

/// The asset for a folder's chosen icon. `Custom(_)` (an SF Symbol name with no
/// built-in glyph) falls back to the plain folder.
pub fn folder_icon(icon: &FolderIcon) -> Handle {
    match icon {
        FolderIcon::Custom(_) => self::icon("folder"),
        other => self::icon(&other.semantic_name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name the chrome and the `FolderIcon` semantics require.
    const REQUIRED: &[&str] = &[
        "pin", "pin-slash", "folder", "folder-open", "chevron-right",
        "chevron-down", "terminal", "branch", "plus", "close", "search",
        "settings", "folderfill", "server", "cloud", "code", "globe", "star",
        "home", "briefcase", "database", "lock",
    ];

    #[test]
    fn every_asset_is_valid_svg_and_distinct() {
        // Premise: the table covers all required names and is non-degenerate.
        assert_eq!(ASSETS.len(), REQUIRED.len());
        for name in REQUIRED {
            assert!(ASSETS.iter().any(|(n, _)| n == name), "missing {name}");
        }
        for (name, text) in ASSETS {
            assert!(text.starts_with("<svg"), "{name} is not an SVG");
            assert!(text.contains("viewBox=\"0 0 24 24\""), "{name} lacks the viewBox");
            // The handle carries exactly this verified text.
            assert_eq!(icon(name), Handle::from_memory(text.as_bytes()), "{name}");
        }
        // All assets are pairwise distinct (no two names share a glyph).
        for i in 0..ASSETS.len() {
            for j in i + 1..ASSETS.len() {
                assert_ne!(ASSETS[i].1, ASSETS[j].1, "{} == {}", ASSETS[i].0, ASSETS[j].0);
                assert_ne!(icon(ASSETS[i].0), icon(ASSETS[j].0));
            }
        }
    }

    #[test]
    fn required_names_are_not_blank() {
        let blank = Handle::from_memory(BLANK.as_bytes());
        for name in REQUIRED {
            assert_ne!(icon(name), blank, "{name} resolved to the placeholder");
        }
    }

    #[test]
    fn unknown_name_is_blank_placeholder() {
        assert!(BLANK.starts_with("<svg"));
        assert_eq!(icon("does-not-exist"), Handle::from_memory(BLANK.as_bytes()));
        assert_eq!(icon(""), Handle::from_memory(BLANK.as_bytes()));
    }

    #[test]
    fn folder_icon_maps_each_variant_and_custom() {
        let variants = [
            FolderIcon::Folder, FolderIcon::FolderFill, FolderIcon::Terminal,
            FolderIcon::Server, FolderIcon::Cloud, FolderIcon::Code,
            FolderIcon::Globe, FolderIcon::Star, FolderIcon::Home,
            FolderIcon::Briefcase, FolderIcon::Database, FolderIcon::Lock,
        ];
        for v in &variants {
            assert_eq!(folder_icon(v), icon(&v.semantic_name()), "{v:?}");
        }
        // Custom falls back to the folder glyph.
        assert_eq!(folder_icon(&FolderIcon::Custom("anything".into())), icon("folder"));
        assert_eq!(folder_icon(&FolderIcon::Custom(String::new())), icon("folder"));
        // Premise: distinct variants really map to distinct assets.
        assert_ne!(folder_icon(&FolderIcon::Folder), folder_icon(&FolderIcon::FolderFill));
        assert_ne!(folder_icon(&FolderIcon::Terminal), folder_icon(&FolderIcon::Server));
    }
}
