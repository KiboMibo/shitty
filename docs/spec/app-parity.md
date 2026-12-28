# Shitty Cross-Platform App Parity Specification (`master` ↔ `macos` ↔ `linux`)

This document is the single source of truth for keeping the native **macOS** (`macos` branch, AppKit/Metal) and **Linux** (`linux` branch, Rust/`iced`/wgpu) applications synchronized on top of the shared **`master`** core (`lib/vterm`, `lib/embed`, `bin/st/shitty.toml`, `lib/shitty/terminal_colors.json`).

## 1. Branch Topology & Sync Flow

- **`master`**: Clean VT core (`lib/vterm`), C embedding ABI (`lib/embed/shitty_vt.h`), shared C++ core/CLI `st`, `bin/st/shitty.toml` (canonical option schema), `lib/shitty/terminal_colors.json` (canonical color schemes), and core tests. No `pretty` (`pt`), no platform app chrome, no app packaging/release workflows.
- **`macos`**: Direct descendant of `master`. Adds stabilized native macOS AppKit UI (`lib/shitty/ui_*.mm`, `settings_store.mm`), `Shitty.app` packaging (`dev/make_app.sh`, `dev/package_darwin_apps.sh`, `dev/build_brew_macos.sh`), and macOS CI/release workflows (`macos-ci.yml`, `macos-release.yml`).
- **`linux`**: Direct descendant of `master`. Adds Rust/`iced` desktop application (`apps/linux/`), statically linked against `libshitty_vt.a`, Linux packaging (`dev/package_linux_app.sh`), and Linux CI/release workflows (`linux-ci.yml`, `linux-release.yml`).

### Sync Rule
1. Upstream merges from `origin/master` (`pg83/shitty`) land in **`master`** first.
2. Any new config option lands in **`master`** (`bin/st/shitty.toml` + `lib/shitty/options.{h,cpp}`) first; any new VT capability lands in **`master`** (`lib/vterm/` + `lib/embed/shitty_vt.h`).
3. Both `macos` and `linux` regularly run `git merge master`.
4. CI on `macos` (`test_config.py`) and `linux` (`shitty-config/tests/parity.rs`) enforces 100% key parity against `bin/st/shitty.toml`.

## 2. Shared File Format Contracts

| File | Location | Format Contract |
|---|---|---|
| Main config | `$XDG_CONFIG_HOME/shitty/shitty.toml` (fallback `~/.config/shitty/shitty.toml`) | Canonical keys in `bin/st/shitty.toml`; atomic `0600` writes with `fsync` + `rename` |
| Bookmarks & folders | `bookmarks.toml` beside config (or `-bookmarksFile`) | `[[bookmark]]` (`title`, `command`, `dir`, `folder`) and `[[folder]]` (`name`, `icon`); atomic `0600` writes |
| Quick window frame | `shitty-quick-frame` beside config | Geometry in logical points; atomic `0600` writes |
| Color schemes | `lib/shitty/terminal_colors.json` | Embedded identically in `master`/`macos` and `linux` (`shitty-config`) |

## 3. Feature & Action Parity Matrix

| Feature | macOS (`macos`) | Linux (`linux`, `iced`) |
|---|---|---|
| **Tabs & Binary Split Panes** | `⌘T`, `⌘W`, `⌘1..9`, `⌘⇧[`/`]`, `⌘D`, `⌘⇧D`, `⌃⇧HJKL` / `⌥⌘Arrows` | `Ctrl+Shift+T`, `Ctrl+Shift+W`, `Alt+1..9`, `Ctrl+Shift+[`/`]`, `Ctrl+Shift+D`, `Ctrl+Shift+E`/`O`, `Ctrl+Shift+HJKL` / `Alt+Shift+Arrows` |
| **Scrollable Sidebar & Layered Window** | `⌘B`, scroll, split mini-map, CWD + git branch, bookmarks + TCP probe, collapsible folders with icons & hover popover, drag&drop, inline rename, edge-peek | `Ctrl+Shift+B`, full parity in `iced` `ui/sidebar.rs` |
| **Top Tab Bar & Auto-Hide Chrome** | `tabBar = "top"`, `autoHideChrome` (overlay without grid reflow) | `tabBar = "top"`, `autoHideChrome` in `ui/tab_bar.rs` |
| **Command Palette** | `⌘⇧K`: Bookmarks, SSH (`~/.ssh/config`), Teleport (`tsh ls`), Folders, Apps, Env, Actions; clickable mode chips, `↵` / `⌥↵` / `⌘B` / `⇥` | `Ctrl+Shift+K`: identical sources, clickable chips, `↵` / `Alt+↵` / `Ctrl+B` / `⇥` in `ui/palette.rs` |
| **Command Snippets** | `⌘K`: search, `↵` run, `⇧↵` paste | `Ctrl+Shift+P`: search, `↵` run, `⇧↵` paste in `ui/snippets.rs` |
| **Native Settings Window** | `⌘,`: 5 categories, search, live reload, font stack picker, reset, destructive confirmations | `Ctrl+,`: secondary `iced` window, 5 categories, search, live reload, comment-preserving `toml_edit` save, font stack picker, reset |
| **Quick Terminal** | Carbon global hotkey (live reload + error alert), `quickGeometry`, `quickRememberFrame`, fullscreen toggle, companion | Wayland `iced_layershell` + X11 floating fallback, XDG Portal `GlobalShortcuts` + Unix socket IPC `st --toggle-quick` / `SIGUSR2`, `quickGeometry`, `quickRememberFrame` |
| **Graphics & Protocols** | Metal + Sixel + OSC 8 hyperlinks + OSC 52 + Kitty keyboard + IME | `wgpu` WGSL cell shader + Sixel texture cache + OSC 8 + OSC 52 + Kitty keyboard + IME via `libshitty_vt.a` |
| **Accessibility & Appearance** | Full HIG Menu Bar, VoiceOver (`NSAccessibility`), Reduce Transparency / Motion / Increase Contrast, adaptive light/dark contrast | AT-SPI2 (`accesskit`), Reduce Transparency / Motion / High Contrast, adaptive light/dark contrast |
