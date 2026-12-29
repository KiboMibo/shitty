//! Command-palette engine ported from `lib/shitty/palette.cpp` and
//! `lib/shitty/palette_session.cpp`. Plain data and functions of it — no iced
//! widgets, no window or session access. The view layer (`ui/palette.rs`)
//! feeds it sources and draws the rows it returns.
//!
//! Teleport discovery is async and slow (`shitty_config::ssh::discover_teleport`);
//! the engine never shells out. The caller caches that result (60 s in the
//! macOS session) and injects it through [`Sources::teleport`], so tests run
//! against fixture data.

use std::path::{Path, PathBuf};

use shitty_config::atomic::atomic_write;
use shitty_config::{AppEntry, BookmarkShelf, EnvEntry, SshHost, TeleportHost};

use crate::fuzzy;

/// The recents file keeps at most this many keys, newest first.
const RECENTS_KEPT: usize = 8;
/// A row highlights at most this many matched bytes (`paletteMarksMax`).
const MARKS_MAX: usize = 32;
/// In All mode a section shows at most this many rows (`perSection`).
pub const PER_SECTION: usize = 5;

const SECTION_TITLES: [&str; 6] = [
    "Bookmarks",
    "SSH Hosts",
    "Folders",
    "Apps",
    "Environments",
    "Actions",
];

/// What an item is (`PaletteKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    Bookmark,
    SshHost,
    TeleportHost,
    Folder,
    App,
    Env,
    #[default]
    Action,
}

/// What an Action item does (`PaletteAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Action {
    #[default]
    None,
    NewTab,
    /// Puts the palette in `/` mode: a folder is asked for next.
    OpenFolder,
    /// Puts the palette in `> clone ` mode: the URL is typed next.
    Clone,
    /// A typed `> clone URL`: clones it.
    CloneUrl,
}

/// One openable thing (`PaletteItem`). `key` is stable across runs for the
/// recents (`ssh:prod`, `dir:/home/x`); `details` are the detail pane's rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub kind: Kind,
    pub action: Action,
    pub title: String,
    pub subtitle: String,
    /// "ssh config", "Teleport", "current"; empty for none.
    pub badge: String,
    pub key: String,
    /// A bookmark: drawn with a star and ranked above equals.
    pub star: bool,
    pub bookmark: u64,
    pub command: String,
    pub directory: String,
    /// "K=V" lines for an Env item.
    pub variables: String,
    pub details: Vec<(String, String)>,
}

/// What a prefix narrows the list to (`PaletteMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    All,
    Actions,
    Hosts,
    Folders,
    Apps,
    Env,
}

impl Mode {
    /// The prefix that selects this mode, "" for All.
    pub fn prefix(self) -> &'static str {
        match self {
            Mode::Actions => ">",
            Mode::Hosts => "@",
            Mode::Folders => "/",
            Mode::Apps => "!",
            Mode::Env => "$",
            Mode::All => "",
        }
    }

    /// The chip label.
    pub fn name(self) -> &'static str {
        match self {
            Mode::All => "All",
            Mode::Actions => "Actions",
            Mode::Hosts => "Hosts",
            Mode::Folders => "Folders",
            Mode::Apps => "Apps",
            Mode::Env => "Env",
        }
    }
}

/// The prefix the text starts with and the text after it. Every prefix but `~`
/// is dropped (it is part of the path); blanks after the prefix are skipped.
pub fn mode(text: &str) -> (Mode, &str) {
    let b = text.as_bytes();
    let mut mode = Mode::All;
    let mut skip = 0;
    if let Some(&first) = b.first() {
        mode = match first {
            b'>' => Mode::Actions,
            b'@' => Mode::Hosts,
            b'!' => Mode::Apps,
            b'$' => Mode::Env,
            b'/' | b'~' => Mode::Folders,
            _ => Mode::All,
        };
        if mode != Mode::All && first != b'~' {
            skip = 1;
        }
    }
    while skip < b.len() && b[skip] == b' ' {
        skip += 1;
    }
    (mode, &text[skip..])
}

/// A line of the list as drawn: a section heading, or an item by its index
/// into the items slice with the matched byte offsets of its title.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Heading(&'static str),
    Item { index: usize, marks: Vec<usize> },
}

fn section_of(kind: Kind) -> usize {
    match kind {
        Kind::Bookmark => 0,
        Kind::SshHost | Kind::TeleportHost => 1,
        Kind::Folder => 2,
        Kind::App => 3,
        Kind::Env => 4,
        Kind::Action => 5,
    }
}

fn in_mode(item: &Item, mode: Mode) -> bool {
    match mode {
        Mode::All => true,
        // A bookmark that runs something is most often a host.
        Mode::Hosts => {
            item.kind == Kind::SshHost
                || item.kind == Kind::TeleportHost
                || (item.kind == Kind::Bookmark && !item.command.is_empty())
        }
        Mode::Folders => {
            item.kind == Kind::Folder || (item.kind == Kind::Bookmark && item.command.is_empty())
        }
        Mode::Apps => item.kind == Kind::App,
        Mode::Env => item.kind == Kind::Env,
        Mode::Actions => item.kind == Kind::Action,
    }
}

/// How recent a key is: 0 for none, `RECENTS_KEPT` for the latest.
fn recency(recents: &[String], key: &str) -> usize {
    if key.is_empty() {
        return 0;
    }
    for (at, k) in recents.iter().enumerate() {
        if k == key {
            return RECENTS_KEPT - at.min(RECENTS_KEPT - 1);
        }
    }
    0
}

/// The rows for `text`. Nothing typed in All mode: the recents (by key, newest
/// first) then the actions. Typed: matches sectioned Bookmarks, SSH Hosts,
/// Folders, Apps, Environments, Actions, best first; score is fuzzy(title)
/// else fuzzy(subtitle)-40, star +40, recency ×4; ties go to the shorter title
/// then source order. In All mode each section shows at most `per_section`
/// (typically [`PER_SECTION`]); a prefix shows all its matches. A path typed in
/// `/` mode is matched by the directory items the caller listed, not fuzzily.
pub fn query(items: &[Item], text: &str, recents: &[String], per_section: usize) -> Vec<Row> {
    let mut out = Vec::new();
    let (m, query) = mode(text);
    let path = m == Mode::Folders
        && !query.is_empty()
        && (query.starts_with('/') || query.starts_with('~'));

    if m == Mode::All && query.is_empty() {
        let mut any = false;
        for key in recents {
            if let Some(at) = items.iter().position(|it| &it.key == key) {
                if !any {
                    out.push(Row::Heading("Recent"));
                    any = true;
                }
                out.push(Row::Item { index: at, marks: Vec::new() });
            }
        }
        let mut actions = false;
        for (at, it) in items.iter().enumerate() {
            if it.kind == Kind::Action && it.action != Action::CloneUrl {
                if !actions {
                    out.push(Row::Heading(SECTION_TITLES[5]));
                    actions = true;
                }
                out.push(Row::Item { index: at, marks: Vec::new() });
            }
        }
        return out;
    }

    let mut sections: [Vec<(usize, i32)>; 6] = Default::default();
    for (at, item) in items.iter().enumerate() {
        if !in_mode(item, m) {
            continue;
        }
        let mut score = 0;
        if path {
            if item.kind != Kind::Folder || !item.key.starts_with("path:") {
                continue;
            }
        } else if item.action == Action::CloneUrl {
            // Shown above everything while a clone is being typed.
            score = 1 << 20;
        } else if !query.is_empty() {
            score = fuzzy::score(query, &item.title);
            if score < 0 {
                score = fuzzy::score(query, &item.subtitle);
                if score < 0 {
                    continue;
                }
                score -= 40;
            }
        }
        if item.star {
            score += 40;
        }
        score += recency(recents, &item.key) as i32 * 4;
        sections[section_of(item.kind)].push((at, score));
    }

    for (section, list) in sections.iter_mut().enumerate() {
        if list.is_empty() {
            continue;
        }
        // Stable: equal score and equal title length keep the items' own order.
        list.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| items[a.0].title.len().cmp(&items[b.0].title.len()))
        });
        out.push(Row::Heading(SECTION_TITLES[section]));
        let shown = if m == Mode::All && list.len() > per_section {
            per_section
        } else {
            list.len()
        };
        for &(at, _) in list.iter().take(shown) {
            let item = &items[at];
            let marks = if path || item.action == Action::CloneUrl {
                Vec::new()
            } else {
                fuzzy::match_positions(query, &item.title)
                    .1
                    .into_iter()
                    .take(MARKS_MAX)
                    .collect()
            };
            out.push(Row::Item { index: at, marks });
        }
    }
    out
}

/// The index of the first item row, or `rows.len()` when there is none.
pub fn first_item(rows: &[Row]) -> usize {
    rows.iter()
        .position(|r| matches!(r, Row::Item { .. }))
        .unwrap_or(rows.len())
}

/// The next (`step` > 0) or previous item row from `row`, wrapping the ends and
/// skipping headings.
pub fn step(rows: &[Row], row: usize, step: i32) -> usize {
    let count = rows.len();
    if count == 0 {
        return 0;
    }
    let mut at = if row < count { row } else { 0 };
    for _ in 0..count {
        at = if step > 0 {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        };
        if matches!(rows[at], Row::Item { .. }) {
            return at;
        }
    }
    row
}

/// The palette's own actions, appended to the collected items.
pub fn actions() -> Vec<Item> {
    let mk = |action, title: &str, subtitle: &str, key: &str| Item {
        kind: Kind::Action,
        action,
        title: title.into(),
        subtitle: subtitle.into(),
        key: key.into(),
        ..Default::default()
    };
    vec![
        mk(Action::NewTab, "New Tab", "a shell where this one is", "action:new-tab"),
        mk(Action::OpenFolder, "Open Folder…", "in a new tab", "action:open-folder"),
        mk(Action::Clone, "Clone Repository…", "git clone, then open it", "action:clone"),
    ]
}

/// A typed `> clone URL` as an item: git clone into `clone_directory`/<repo>.
/// `clone_directory` is already `~`-expanded by the caller. None when the text
/// is not a clone or the URL/repo name is empty.
pub fn clone_item(text: &str, clone_directory: &str) -> Option<Item> {
    let (m, rest) = mode(text);
    if m != Mode::Actions || !rest.starts_with("clone ") {
        return None;
    }
    let url = rest[6..].trim_start_matches(' ');
    let url = url.trim_end_matches(|c| c == ' ' || c == '/');
    if url.is_empty() {
        return None;
    }
    // The repository's name: the last part of the URL, less ".git".
    let start = url.rfind(['/', ':']).map(|i| i + 1).unwrap_or(0);
    let mut name = &url[start..];
    if name.len() > 4 && name.ends_with(".git") {
        name = &name[..name.len() - 4];
    }
    if name.is_empty() {
        return None;
    }
    let directory = if clone_directory.is_empty() || clone_directory.ends_with('/') {
        format!("{clone_directory}{name}")
    } else {
        format!("{clone_directory}/{name}")
    };
    Some(Item {
        kind: Kind::Action,
        action: Action::CloneUrl,
        title: format!("git clone {url}"),
        subtitle: format!("into {directory}"),
        command: url.to_string(),
        directory: directory.clone(),
        details: vec![("URL".into(), url.to_string()), ("Into".into(), directory)],
        ..Default::default()
    })
}

/// `~/x` → `home/x`, the rest as it is.
fn expand(typed: &str, home: &Path) -> String {
    if typed.starts_with('~') && (typed.len() == 1 || typed.as_bytes()[1] == b'/') {
        format!("{}{}", home.to_string_lossy(), &typed[1..])
    } else {
        typed.to_string()
    }
}

/// The directories in the directory part of `typed` whose names start with its
/// last part (case-insensitive), byte-sorted: each as the full path and as
/// shown. Hidden entries are skipped unless the base itself starts with '.'.
fn list_matches(typed: &str, home: &Path) -> (Vec<String>, Vec<String>) {
    let expanded = expand(typed, home);
    let Some(slash) = expanded.rfind('/').map(|i| i + 1) else {
        return (vec![], vec![]);
    };
    let directory = &expanded[..slash];
    let base = &expanded[slash..];
    // The typed directory prefix; saturating for a bare "~" whose expansion
    // makes the base longer than what was typed (the C++ underflows there).
    let typed_directory = &typed[..typed.len().saturating_sub(base.len())];
    let Ok(entries) = std::fs::read_dir(directory) else {
        return (vec![], vec![]);
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }
        if name.starts_with('.') && (base.is_empty() || !base.starts_with('.')) {
            continue;
        }
        if name.len() < base.len() {
            continue;
        }
        let fits = name.as_bytes()[..base.len()]
            .iter()
            .zip(base.bytes())
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase());
        if !fits {
            continue;
        }
        // stat (not lstat): a symlink to a directory counts.
        let candidate = format!("{directory}{name}");
        if !std::fs::metadata(&candidate).map(|m| m.is_dir()).unwrap_or(false) {
            continue;
        }
        names.push(name);
    }
    names.sort();
    let full = names.iter().map(|n| format!("{directory}{n}")).collect();
    let shown = names.iter().map(|n| format!("{typed_directory}{n}")).collect();
    (full, shown)
}

/// In `/` mode, the directories a typed path completes to (at most 30), each a
/// Folder item keyed `path:<full>` so [`query`] keeps only these in path mode.
pub fn directory_items(typed: &str, home: &Path) -> Vec<Item> {
    let (full, shown) = list_matches(typed, home);
    full.iter()
        .zip(shown.iter())
        .take(30)
        .map(|(f, s)| Item {
            kind: Kind::Folder,
            title: s.clone(),
            subtitle: "Tab completes".into(),
            key: format!("path:{f}"),
            directory: f.clone(),
            ..Default::default()
        })
        .collect()
}

/// What a typed path completes to on Tab: the longest common start of the
/// matching directories, with a `/` after a single one. None for no match.
pub fn complete_path(typed: &str, home: &Path) -> Option<String> {
    let (_, shown) = list_matches(typed, home);
    let first = shown.first()?;
    let mut common = first.len();
    for name in &shown {
        let mut at = 0;
        while at < common && at < name.len() && name.as_bytes()[at] == first.as_bytes()[at] {
            at += 1;
        }
        common = at;
    }
    let mut out = first[..common].to_string();
    if shown.len() == 1 {
        out.push('/');
    }
    Some(out)
}

/// The whole Tab behavior (`PaletteSession::complete`): in `/` mode a path
/// completes to its directories; otherwise the selected item's title fills the
/// field — never an Action. Returns the new full text, or None when nothing
/// changes. `selected` is the item under the cursor, if any.
pub fn complete_text(text: &str, home: &Path, selected: Option<&Item>) -> Option<String> {
    let (m, rest) = mode(text);
    let prefix = &text[..text.len() - rest.len()];
    if m == Mode::Folders && !rest.is_empty() && (rest.starts_with('/') || rest.starts_with('~')) {
        let completed = complete_path(rest, home)?;
        if completed.is_empty() || completed == rest {
            return None;
        }
        return Some(format!("{prefix}{completed}"));
    }
    let item = selected?;
    if item.kind == Kind::Action {
        return None;
    }
    Some(format!("{prefix}{}", item.title))
}

/// palette.cpp `paletteQuote`: every word single-quoted, `'` → `'\''`. Unlike
/// `shitty_config::bookmarks::shell_command_line` (which leaves plain words
/// bare), the palette always quotes — parity with `palette_ut.cpp`.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// `export K='v' L='w'` from "K=V" lines; a line without a usable `=` is skipped.
fn exports(variables: &str) -> String {
    let mut out = String::from("export");
    for entry in variables.split('\n') {
        let Some(eq) = entry.find('=') else { continue };
        if eq == 0 {
            continue;
        }
        out.push(' ');
        out.push_str(&entry[..eq]);
        out.push('=');
        out.push_str(&quote(&entry[eq + 1..]));
    }
    out
}

/// Where an item is opened (`PaletteTarget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    NewTab,
    /// Typed into the shell at the active tab's prompt.
    CurrentTab,
}

/// What opening an item takes. A new tab runs `command` with the shell in
/// `directory`; the current tab gets `typed` as a line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub command: String,
    pub directory: String,
    pub typed: String,
    pub title: String,
}

/// CurrentTab is honored only when the focused pane sits at a shell prompt
/// (`foreground_pid() == child_pid()` and alive); otherwise fall back to NewTab
/// so the line is not fed to a running program. The caller computes
/// `pane_at_prompt` from the Session — the engine never reaches into it.
pub fn effective_target(requested: Target, pane_at_prompt: bool) -> Target {
    if requested == Target::CurrentTab && !pane_at_prompt {
        Target::NewTab
    } else {
        requested
    }
}

/// The command/line an item opens (`palettePlan`). `teleport_login`, when set,
/// is put before a Teleport host.
pub fn plan(item: &Item, target: Target, teleport_login: &str) -> Plan {
    let mut plan = Plan {
        title: item.title.clone(),
        directory: item.directory.clone(),
        ..Default::default()
    };
    let mut run = String::new();
    match item.kind {
        Kind::SshHost => {
            run.push_str("ssh ");
            run.push_str(&quote(&item.title));
        }
        Kind::TeleportHost => {
            run.push_str("tsh ssh ");
            if teleport_login.is_empty() {
                run.push_str(&quote(&item.title));
            } else {
                run.push_str(&quote(&format!("{teleport_login}@{}", item.title)));
            }
        }
        Kind::Bookmark | Kind::App => run.push_str(&item.command),
        Kind::Folder => {}
        Kind::Env => {
            run.push_str(&exports(&item.variables));
            if target != Target::CurrentTab {
                run.push_str("; exec \"${SHELL:-/bin/sh}\"");
            }
        }
        Kind::Action => {
            if item.action == Action::CloneUrl {
                plan.directory.clear();
                let slash = item.directory.rfind('/').map(|i| i + 1).unwrap_or(0);
                plan.title = item.directory[slash..].to_string();
                run.push_str("git clone ");
                run.push_str(&quote(&item.command));
                run.push(' ');
                run.push_str(&quote(&item.directory));
                run.push_str(" && cd ");
                run.push_str(&quote(&item.directory));
                if target != Target::CurrentTab {
                    run.push_str(" && exec \"${SHELL:-/bin/sh}\"");
                }
            }
        }
    }
    if target == Target::CurrentTab {
        if item.kind == Kind::Folder
            || (item.kind != Kind::Env && item.kind != Kind::Action && !item.directory.is_empty())
        {
            plan.typed.push_str("cd ");
            plan.typed.push_str(&quote(&item.directory));
            if !run.is_empty() {
                plan.typed.push_str(" && ");
            }
        }
        plan.typed.push_str(&run);
        return plan;
    }
    plan.command = run;
    plan
}

/// The recents file beside the bookmarks (`<bookmarks dir>/palette_recent`),
/// or None when the bookmarks path has no directory part.
pub fn recents_path(bookmarks_path: &Path) -> Option<PathBuf> {
    bookmarks_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("palette_recent"))
}

/// One item key a line, most recent first, at most [`RECENTS_KEPT`].
pub fn load_recents(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .take(RECENTS_KEPT)
        .map(str::to_string)
        .collect()
}

/// Move `key` to the front, keep at most [`RECENTS_KEPT`], and persist. Empty
/// keys and `action:*` are never remembered. The write is best-effort (the
/// C++ ignores failure); the in-memory list is authoritative for the session.
pub fn remember(path: Option<&Path>, key: &str, recents: &mut Vec<String>) {
    if key.is_empty() || key.starts_with("action:") {
        return;
    }
    let mut next = vec![key.to_string()];
    for k in recents.iter() {
        if k != key && next.len() < RECENTS_KEPT {
            next.push(k.clone());
        }
    }
    *recents = next;
    if let Some(path) = path {
        let text: String = recents.iter().map(|k| format!("{k}\n")).collect();
        let _ = atomic_write(path, text.as_bytes());
    }
}

/// `path` with the home directory written as `~`.
fn short_path(path: &str, home: &str) -> String {
    if !home.is_empty()
        && path.len() >= home.len()
        && path.starts_with(home)
        && (path.len() == home.len() || path.as_bytes()[home.len()] == b'/')
    {
        format!("~{}", &path[home.len()..])
    } else {
        path.to_string()
    }
}

/// Everything [`collect`] draws from. `ssh_hosts` comes from
/// `shitty_config::ssh::ssh_config_hosts_from_home`; `teleport` is the caller's
/// cached `discover_teleport` result (the engine never shells out);
/// `current_env` is the last picked environment (badge "current").
pub struct Sources<'a> {
    pub home: &'a Path,
    pub shelf: Option<&'a BookmarkShelf>,
    pub ssh_hosts: &'a [SshHost],
    pub teleport: &'a [TeleportHost],
    pub apps: &'a [AppEntry],
    pub envs: &'a [EnvEntry],
    pub current_env: &'a str,
    pub teleport_login: &'a str,
    pub recents: &'a [String],
}

/// The base items in order (`PaletteSession::collect`): bookmarks, ssh hosts,
/// Teleport nodes, folder recents, apps, environments, then the actions.
pub fn collect(s: &Sources<'_>) -> Vec<Item> {
    let home = s.home.to_string_lossy();
    let mut out = Vec::new();

    if let Some(shelf) = s.shelf {
        for b in &shelf.items {
            out.push(Item {
                kind: Kind::Bookmark,
                title: b.title.clone(),
                subtitle: if b.command.is_empty() {
                    short_path(&b.directory, &home)
                } else {
                    b.command.clone()
                },
                star: true,
                bookmark: b.id,
                key: format!("bm:{}", b.title),
                command: b.command.clone(),
                directory: b.directory.clone(),
                details: vec![
                    ("Runs".into(), if b.command.is_empty() { "the shell".into() } else { b.command.clone() }),
                    ("In".into(), if b.directory.is_empty() { "—".into() } else { b.directory.clone() }),
                    ("Folder".into(), if b.folder.is_empty() { "—".into() } else { b.folder.clone() }),
                ],
                ..Default::default()
            });
        }
    }

    for h in s.ssh_hosts {
        let mut subtitle = String::new();
        if !h.user.is_empty() {
            subtitle.push_str(&h.user);
            subtitle.push('@');
        }
        subtitle.push_str(if h.host_name.is_empty() { &h.alias } else { &h.host_name });
        if !h.port.is_empty() {
            subtitle.push(':');
            subtitle.push_str(&h.port);
        }
        out.push(Item {
            kind: Kind::SshHost,
            title: h.alias.clone(),
            subtitle,
            badge: "ssh config".into(),
            key: format!("ssh:{}", h.alias),
            details: vec![
                ("Host".into(), if h.host_name.is_empty() { h.alias.clone() } else { h.host_name.clone() }),
                ("User".into(), if h.user.is_empty() { "—".into() } else { h.user.clone() }),
                ("Port".into(), if h.port.is_empty() { "22".into() } else { h.port.clone() }),
            ],
            ..Default::default()
        });
    }

    for n in s.teleport {
        out.push(Item {
            kind: Kind::TeleportHost,
            title: n.hostname.clone(),
            subtitle: if n.labels.is_empty() { n.address.clone() } else { n.labels.clone() },
            badge: "Teleport".into(),
            key: format!("tsh:{}", n.hostname),
            details: vec![
                ("Address".into(), if n.address.is_empty() { "—".into() } else { n.address.clone() }),
                ("Labels".into(), if n.labels.is_empty() { "—".into() } else { n.labels.clone() }),
                ("Login".into(), if s.teleport_login.is_empty() { "tsh's own".into() } else { s.teleport_login.into() }),
            ],
            ..Default::default()
        });
    }

    // Folders opened lately, remembered by where they are.
    for key in s.recents {
        if key.len() > 4 {
            if let Some(dir) = key.strip_prefix("dir:") {
                out.push(Item {
                    kind: Kind::Folder,
                    directory: dir.to_string(),
                    title: short_path(dir, &home),
                    subtitle: "recent".into(),
                    key: key.clone(),
                    details: vec![("Path".into(), dir.to_string())],
                    ..Default::default()
                });
            }
        }
    }

    for a in s.apps {
        let directory = a.dir.clone().unwrap_or_default();
        out.push(Item {
            kind: Kind::App,
            title: a.name.clone(),
            subtitle: a.command.clone(),
            key: format!("app:{}", a.name),
            command: a.command.clone(),
            directory: directory.clone(),
            details: vec![
                ("Runs".into(), a.command.clone()),
                ("In".into(), if directory.is_empty() { "where the tab is".into() } else { directory }),
            ],
            ..Default::default()
        });
    }

    for e in s.envs {
        let variables = e
            .vars
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");
        let subtitle = variables.replace('\n', " · ");
        out.push(Item {
            kind: Kind::Env,
            title: e.name.clone(),
            subtitle: subtitle.clone(),
            badge: if s.current_env == e.name { "current".into() } else { String::new() },
            key: format!("env:{}", e.name),
            variables,
            details: vec![("Sets".into(), subtitle)],
            ..Default::default()
        });
    }

    out.extend(actions());
    out
}

/// What an empty list says instead (`PaletteHint`): where that kind of row
/// comes from, or that nothing matched. None when there is nothing to say
/// (All/Actions with nothing typed).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hint {
    pub title: String,
    pub lines: [String; 2],
    pub example: [String; 3],
}

/// `config_path` is named with the home as `~`. `query` is the text after the
/// prefix; non-empty means "Nothing matches …".
pub fn empty_hint(mode: Mode, query: &str, config_path: &str, home: &str) -> Option<Hint> {
    let mut hint = Hint::default();
    if !query.is_empty() {
        hint.title = format!("Nothing matches \u{201c}{query}\u{201d}");
        return Some(hint);
    }
    let where_lines = |hint: &mut Hint, table: &str| {
        hint.lines[0] = format!("Add {table} tables to");
        hint.lines[1] = if config_path.is_empty() {
            "the config file".into()
        } else if !home.is_empty()
            && config_path.len() > home.len()
            && config_path.starts_with(home)
            && config_path.as_bytes()[home.len()] == b'/'
        {
            format!("~{}", &config_path[home.len()..])
        } else {
            config_path.to_string()
        };
    };
    match mode {
        Mode::Apps => {
            hint.title = "No apps yet".into();
            where_lines(&mut hint, "[[app]]");
            hint.example = ["[[app]]".into(), "name = \"lazygit\"".into(), "command = \"lazygit\"".into()];
            Some(hint)
        }
        Mode::Env => {
            hint.title = "No environments yet".into();
            where_lines(&mut hint, "[[env]]");
            hint.example = ["[[env]]".into(), "name = \"prod\"".into(), "AWS_PROFILE = \"prod\"".into()];
            Some(hint)
        }
        Mode::Hosts => {
            hint.title = "No hosts".into();
            hint.lines = [
                "Host entries of ~/.ssh/config,".into(),
                "and Teleport nodes when tsh is on PATH".into(),
            ];
            Some(hint)
        }
        Mode::Folders => {
            hint.title = "No folders yet".into();
            hint.lines[0] = "Type a path: / ~/Projects".into();
            Some(hint)
        }
        Mode::Actions | Mode::All => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shitty_config::Bookmark;
    use std::fs;

    fn item(kind: Kind, title: &str, key: &str, star: bool) -> Item {
        Item { kind, title: title.into(), key: key.into(), star, ..Default::default() }
    }

    /// The rows as one line: headings in [brackets], items by title.
    fn render(items: &[Item], rows: &[Row]) -> String {
        let mut out = String::new();
        for r in rows {
            match r {
                Row::Heading(t) => out.push_str(&format!("[{t}]")),
                Row::Item { index, .. } => out.push_str(&format!(" {}", items[*index].title)),
            }
        }
        out
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("shitty_palette_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // Mirrors palette_ut.cpp STD_TEST(PrefixesPickTheMode).
    #[test]
    fn prefixes_pick_the_mode() {
        assert_eq!(mode("@ kub"), (Mode::Hosts, "kub"));
        assert_eq!(mode(">clone x"), (Mode::Actions, "clone x"));
        assert_eq!(mode("/ ~/Pro"), (Mode::Folders, "~/Pro"));
        assert_eq!(mode("~/Pro"), (Mode::Folders, "~/Pro"));
        assert_eq!(mode("!lazy"), (Mode::Apps, "lazy"));
        assert_eq!(mode("$prod"), (Mode::Env, "prod"));
        assert_eq!(mode("prod"), (Mode::All, "prod"));
        assert_eq!(mode(""), (Mode::All, ""));
        assert_eq!(Mode::Hosts.prefix(), "@");
        assert_eq!(Mode::Folders.prefix(), "/");
        assert_eq!(Mode::All.prefix(), "");
        assert_eq!(Mode::Env.name(), "Env");
    }

    // Mirrors STD_TEST(MatchesAreSectionedAndRanked).
    #[test]
    fn matches_are_sectioned_and_ranked() {
        let items = vec![
            item(Kind::Action, "Clone Repository…", "action:clone", false),
            item(Kind::SshHost, "prometheus", "ssh:prometheus", false),
            item(Kind::SshHost, "prod", "ssh:prod", false),
            item(Kind::Folder, "~/Projects/RWB", "dir:/h/Projects/RWB", false),
            item(Kind::Bookmark, "prod box", "bm:prod box", true),
            item(Kind::Env, "prod-eu", "env:prod-eu", false),
            item(Kind::App, "htop", "app:htop", false),
        ];
        // Premise: the two hosts have different titles, so their order is meaningful.
        assert_ne!(items[1].title, items[2].title);
        let rows = query(&items, "pro", &[], PER_SECTION);
        assert_eq!(
            render(&items, &rows),
            "[Bookmarks] prod box[SSH Hosts] prod prometheus[Folders] ~/Projects/RWB[Environments] prod-eu"
        );
        // The matched letters of the first host row.
        match &rows[3] {
            Row::Item { marks, .. } => {
                assert_eq!(marks.len(), 3);
                assert_eq!(marks[0], 0);
            }
            _ => panic!("row 3 is the first host"),
        }
        let rows = query(&items, "@pro", &[], PER_SECTION);
        assert_eq!(render(&items, &rows), "[SSH Hosts] prod prometheus");
        // A recent pick moves ahead of an equal match.
        let recent = vec!["ssh:prometheus".to_string()];
        let rows = query(&items, "@pro", &recent, PER_SECTION);
        assert_eq!(render(&items, &rows), "[SSH Hosts] prometheus prod");
    }

    // Mirrors STD_TEST(NothingTypedShowsRecentsThenActions).
    #[test]
    fn nothing_typed_shows_recents_then_actions() {
        let mut items = vec![
            item(Kind::SshHost, "a", "ssh:a", false),
            item(Kind::SshHost, "b", "ssh:b", false),
        ];
        items.extend(actions());
        let recents = vec!["ssh:b".to_string(), "ssh:gone".to_string(), "ssh:a".to_string()];
        let rows = query(&items, "", &recents, PER_SECTION);
        assert_eq!(
            render(&items, &rows),
            "[Recent] b a[Actions] New Tab Open Folder… Clone Repository…"
        );
        assert_eq!(first_item(&rows), 1);
        assert_eq!(step(&rows, 2, 1), 4);
        assert_eq!(step(&rows, 1, -1), rows.len() - 1);
        assert_eq!(step(&rows, rows.len() - 1, 1), 1);
    }

    #[test]
    fn per_section_caps_all_mode_only() {
        let hosts: Vec<Item> = (0..7)
            .map(|i| item(Kind::SshHost, &format!("prod{i}"), &format!("ssh:prod{i}"), false))
            .collect();
        // Premise: distinct titles.
        assert_ne!(hosts[0].title, hosts[6].title);
        let rows = query(&hosts, "pro", &[], PER_SECTION);
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Item { .. })).count(), 5);
        // A prefix shows all its matches, uncapped.
        let rows = query(&hosts, "@pro", &[], PER_SECTION);
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Item { .. })).count(), 7);
    }

    // Mirrors STD_TEST(ACloneIsTypedAndPlanned).
    #[test]
    fn a_clone_is_typed_and_planned() {
        assert!(clone_item("> clone ", "/h/Projects").is_none());
        assert!(clone_item("clone x", "/h/Projects").is_none());
        let clone = clone_item("> clone git@github.com:pg83/shitty.git", "/h/Projects/").unwrap();
        assert_eq!(clone.directory, "/h/Projects/shitty");
        assert_eq!(clone.command, "git@github.com:pg83/shitty.git");
        let p = plan(&clone, Target::NewTab, "");
        assert_eq!(
            p.command,
            "git clone 'git@github.com:pg83/shitty.git' '/h/Projects/shitty' && cd '/h/Projects/shitty' && exec \"${SHELL:-/bin/sh}\""
        );
        assert_eq!(p.title, "shitty");
        assert!(p.directory.is_empty());
        let p = plan(&clone, Target::CurrentTab, "");
        assert_eq!(
            p.typed,
            "git clone 'git@github.com:pg83/shitty.git' '/h/Projects/shitty' && cd '/h/Projects/shitty'"
        );
        assert!(p.command.is_empty());
    }

    // Mirrors STD_TEST(EachKindIsPlannedForEachTarget).
    #[test]
    fn each_kind_is_planned_for_each_target() {
        let host = item(Kind::SshHost, "prod", "", false);
        assert_eq!(plan(&host, Target::NewTab, "").command, "ssh 'prod'");
        let node = item(Kind::TeleportHost, "db-1", "", false);
        assert_eq!(plan(&node, Target::NewTab, "root").command, "tsh ssh 'root@db-1'");
        let mut folder = item(Kind::Folder, "~/it's", "", false);
        folder.directory = "/h/it's".into();
        let p = plan(&folder, Target::NewTab, "");
        assert!(p.command.is_empty());
        assert_eq!(p.directory, "/h/it's");
        assert_eq!(plan(&folder, Target::CurrentTab, "").typed, "cd '/h/it'\\''s'");
        let mut env = item(Kind::Env, "prod", "", false);
        env.variables = "AWS_PROFILE=prod\nKUBECONFIG=~/.kube/eu\nbroken\n".into();
        assert_eq!(
            plan(&env, Target::NewTab, "").command,
            "export AWS_PROFILE='prod' KUBECONFIG='~/.kube/eu'; exec \"${SHELL:-/bin/sh}\""
        );
        assert_eq!(
            plan(&env, Target::CurrentTab, "").typed,
            "export AWS_PROFILE='prod' KUBECONFIG='~/.kube/eu'"
        );
        let mut app = item(Kind::App, "lazygit", "", false);
        app.command = "lazygit".into();
        app.directory = "/h/p".into();
        assert_eq!(plan(&app, Target::CurrentTab, "").typed, "cd '/h/p' && lazygit");
    }

    #[test]
    fn ssh_alias_with_a_single_quote_stays_quoted() {
        let host = item(Kind::SshHost, "it's", "", false);
        assert_eq!(plan(&host, Target::NewTab, "").command, "ssh 'it'\\''s'");
    }

    #[test]
    fn current_tab_falls_back_when_not_at_prompt() {
        assert_eq!(effective_target(Target::CurrentTab, false), Target::NewTab);
        assert_eq!(effective_target(Target::CurrentTab, true), Target::CurrentTab);
        assert_eq!(effective_target(Target::NewTab, false), Target::NewTab);
        let host = item(Kind::SshHost, "prod", "", false);
        let p = plan(&host, effective_target(Target::CurrentTab, false), "");
        assert_eq!(p.command, "ssh 'prod'");
        assert!(p.typed.is_empty());
    }

    // Mirrors STD_TEST(APathListsAndCompletesDirectories).
    #[test]
    fn a_path_lists_and_completes_directories() {
        let home = temp_dir("path");
        // Made in an order the listing does not keep: the sort is by name.
        for name in ["Projects", "Pro", "Programs", "Pictures", ".hidden"] {
            fs::create_dir(home.join(name)).unwrap();
        }
        fs::write(home.join("Profile.txt"), "x").unwrap();
        // Premise: a file and a hidden dir exist and are distinct from the matches.
        assert!(home.join("Profile.txt").is_file());
        assert!(home.join(".hidden").is_dir());

        let items = directory_items("~/Pro", &home);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].title, "~/Pro");
        assert_eq!(items[1].title, "~/Programs");
        assert_eq!(items[2].title, "~/Projects");
        assert_eq!(items[2].directory, home.join("Projects").to_string_lossy());

        // Shown in / mode as the only folders (a dir: recent is excluded).
        let mut all = items.clone();
        all.push(item(Kind::Folder, "~/Projects/RWB", "dir:/x", false));
        let rows = query(&all, "/ ~/Pro", &[], PER_SECTION);
        assert_eq!(render(&all, &rows), "[Folders] ~/Pro ~/Programs ~/Projects");

        assert_eq!(complete_path("~/Pro", &home).as_deref(), Some("~/Pro"));
        assert_eq!(complete_path("~/Proj", &home).as_deref(), Some("~/Projects/"));
        assert_eq!(complete_path("~/Pi", &home).as_deref(), Some("~/Pictures/"));

        // Hidden entries appear only when the base itself starts with '.'.
        let hidden = directory_items("~/.", &home);
        assert!(hidden.iter().any(|i| i.title == "~/.hidden"));
        let visible = directory_items("~/P", &home);
        assert!(visible.iter().all(|i| !i.title.starts_with("~/.")));

        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn complete_text_fills_title_but_never_an_action() {
        let home = temp_dir("complete");
        let host = item(Kind::SshHost, "prod", "ssh:prod", false);
        assert_eq!(complete_text("@pro", &home, Some(&host)).as_deref(), Some("@prod"));
        let action = item(Kind::Action, "New Tab", "action:new-tab", false);
        assert_eq!(complete_text(">new", &home, Some(&action)), None);
        assert_eq!(complete_text("pro", &home, None), None);
        fs::remove_dir_all(&home).unwrap();
    }

    // Mirrors STD_TEST(RecentsAreKeptNewestFirst).
    #[test]
    fn recents_are_kept_newest_first() {
        let dir = temp_dir("recents");
        let path = dir.join("palette_recent");
        let mut recents = Vec::new();
        for n in 0..10 {
            remember(Some(&path), &format!("ssh:h{n}"), &mut recents);
        }
        remember(Some(&path), "ssh:h5", &mut recents);
        remember(Some(&path), "action:new-tab", &mut recents);
        let read = load_recents(&path);
        assert_eq!(read.len(), 8);
        assert_eq!(read[0], "ssh:h5");
        assert_eq!(read[1], "ssh:h9");
        assert_eq!(read[7], "ssh:h2");
        assert!(!read.iter().any(|k| k.starts_with("action:")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recents_path_sits_beside_the_bookmarks() {
        assert_eq!(
            recents_path(Path::new("/h/u/bookmarks.toml")),
            Some(PathBuf::from("/h/u/palette_recent"))
        );
        assert_eq!(recents_path(Path::new("bookmarks.toml")), None);
    }

    // Mirrors STD_TEST(AnEmptyListSaysWhereItsRowsComeFrom).
    #[test]
    fn an_empty_list_says_where_its_rows_come_from() {
        let apps = empty_hint(Mode::Apps, "", "/h/u/.config/t/t.toml", "/h/u").unwrap();
        let envs = empty_hint(Mode::Env, "", "/h/u/.config/t/t.toml", "/h/u").unwrap();
        // Premise: the two hints are told apart.
        assert_ne!(apps.lines[0], envs.lines[0]);
        assert_eq!(apps.lines[0], "Add [[app]] tables to");
        assert_eq!(apps.example[0], "[[app]]");
        assert_eq!(envs.lines[0], "Add [[env]] tables to");
        assert_eq!(envs.example[0], "[[env]]");
        assert_eq!(apps.lines[1], "~/.config/t/t.toml");
        // A path outside home is shown whole; a home that only prefixes a name is not home.
        let outside = empty_hint(Mode::Apps, "", "/h/user2/t.toml", "/h/user").unwrap();
        assert_eq!(outside.lines[1], "/h/user2/t.toml");
        let none = empty_hint(Mode::Apps, "lazy", "", "").unwrap();
        assert_eq!(none.title, "Nothing matches \u{201c}lazy\u{201d}");
        assert!(none.lines[0].is_empty() && none.example[0].is_empty());
        assert!(empty_hint(Mode::All, "", "", "").is_none());
    }

    #[test]
    fn collect_builds_items_with_badges_stars_and_details() {
        let dir = temp_dir("collect");
        let mut shelf = BookmarkShelf::load(dir.join("bookmarks.toml"));
        let id = shelf
            .pin(&Bookmark {
                id: 0,
                title: "prod box".into(),
                command: "ssh prod".into(),
                directory: "/h/p".into(),
                folder: "work".into(),
            })
            .expect("pin writes the shelf");
        let ssh = vec![SshHost {
            alias: "prod".into(),
            host_name: "10.0.0.1".into(),
            user: "root".into(),
            port: "2222".into(),
        }];
        let teleport = vec![TeleportHost {
            hostname: "db-1".into(),
            address: "10.0.0.5:3022".into(),
            labels: "env=prod".into(),
        }];
        let apps = vec![AppEntry { name: "lazygit".into(), command: "lazygit".into(), dir: None }];
        let envs = vec![EnvEntry {
            name: "prod".into(),
            vars: [("AWS_PROFILE".to_string(), "prod".to_string())].into_iter().collect(),
        }];
        let recents = vec![format!("dir:{}/Projects", dir.to_string_lossy())];
        let sources = Sources {
            home: &dir,
            shelf: Some(&shelf),
            ssh_hosts: &ssh,
            teleport: &teleport,
            apps: &apps,
            envs: &envs,
            current_env: "prod",
            teleport_login: "root",
            recents: &recents,
        };
        let items = collect(&sources);
        // Premise: the fixture kinds are all present and distinct.
        let kinds: Vec<Kind> = items.iter().map(|i| i.kind).collect();
        assert!(kinds.contains(&Kind::Bookmark) && kinds.contains(&Kind::SshHost));

        let bm = items.iter().find(|i| i.kind == Kind::Bookmark).unwrap();
        assert!(bm.star);
        assert_eq!(bm.bookmark, id);
        assert_eq!(bm.subtitle, "ssh prod");
        assert_eq!(bm.details[0], ("Runs".into(), "ssh prod".into()));
        assert_eq!(bm.details[2], ("Folder".into(), "work".into()));

        let host = items.iter().find(|i| i.kind == Kind::SshHost).unwrap();
        assert_eq!(host.badge, "ssh config");
        assert_eq!(host.subtitle, "root@10.0.0.1:2222");
        assert_eq!(host.details[2], ("Port".into(), "2222".into()));

        let node = items.iter().find(|i| i.kind == Kind::TeleportHost).unwrap();
        assert_eq!(node.badge, "Teleport");
        assert_eq!(node.details[2], ("Login".into(), "root".into()));

        let env = items.iter().find(|i| i.kind == Kind::Env).unwrap();
        assert_eq!(env.badge, "current");
        assert_eq!(env.subtitle, "AWS_PROFILE=prod");

        let app = items.iter().find(|i| i.kind == Kind::App).unwrap();
        assert_eq!(app.details[1], ("In".into(), "where the tab is".into()));

        let folder = items.iter().find(|i| i.kind == Kind::Folder).unwrap();
        assert_eq!(folder.subtitle, "recent");
        assert!(folder.title.starts_with("~/"));

        // Actions come last.
        assert_eq!(items.last().unwrap().action, Action::Clone);
        fs::remove_dir_all(&dir).unwrap();
    }
}
