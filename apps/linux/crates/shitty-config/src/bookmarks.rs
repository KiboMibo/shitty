//! Bookmarks and folder styles, ported from `lib/shitty/bookmarks.cpp`.
//! Parse is string-only (a non-string value discards the whole entry);
//! write format and the line-by-line splice match `bookmarkBlock` /
//! `spliceTable` byte for byte on well-formed files.
//!
//! Deviation from C++: a syntax-error file yields an empty result here,
//! where C++ keeps the prefix before the error. Well-formed files are
//! identical. Accepted in the plan.

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Value};

use crate::atomic::atomic_write;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bookmark {
    pub id: u64,
    pub title: String,
    pub command: String,
    pub directory: String,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FolderStyle {
    pub name: String,
    pub icon: String,
}

/// Two bookmarks are the same one when title, command and directory match
/// (`sameBookmark`); the folder is not part of identity.
fn same_bookmark(a: &Bookmark, b: &Bookmark) -> bool {
    a.title == b.title && a.command == b.command && a.directory == b.directory
}

fn read_whole(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Parse into bookmarks and folder styles. Ids run 1.. across bookmarks in
/// header order. Only `[[bookmark]]` / `[[folder]]` arrays are recognized.
pub fn parse(text: &str) -> (Vec<Bookmark>, Vec<FolderStyle>) {
    let (b, f) = parse_blocks(text);
    (
        b.into_iter().map(|(x, _)| x).collect(),
        f.into_iter().map(|(x, _)| x).collect(),
    )
}

/// As `parse`, but each entry carries its block ordinal (its index among
/// the `[[bookmark]]` / `[[folder]]` headers, broken entries included) so
/// the splice can find it in the raw text.
fn parse_blocks(text: &str) -> (Vec<(Bookmark, u32)>, Vec<(FolderStyle, u32)>) {
    let doc: DocumentMut = match text.parse() {
        Ok(d) => d,
        Err(_) => return (vec![], vec![]),
    };
    let mut bookmarks = vec![];
    let mut folders = vec![];
    let mut next_id = 1u64;
    for (key, item) in doc.iter() {
        match (key, item) {
            ("bookmark", Item::ArrayOfTables(aot)) => {
                for (block, table) in aot.iter().enumerate() {
                    if let Some(b) = read_bookmark(table, &mut next_id) {
                        bookmarks.push((b, block as u32));
                    }
                }
            }
            ("folder", Item::ArrayOfTables(aot)) => {
                for (block, table) in aot.iter().enumerate() {
                    if let Some(f) = read_folder(table) {
                        folders.push((f, block as u32));
                    }
                }
            }
            _ => {}
        }
    }
    (bookmarks, folders)
}

fn read_bookmark(table: &toml_edit::Table, next_id: &mut u64) -> Option<Bookmark> {
    let mut b = Bookmark::default();
    let mut broken = false;
    for (key, item) in table.iter() {
        let slot = match key {
            "title" => &mut b.title,
            "command" => &mut b.command,
            "dir" => &mut b.directory,
            "folder" => &mut b.folder,
            _ => continue,
        };
        match item.as_str() {
            Some(s) => *slot = s.to_string(),
            None => broken = true,
        }
    }
    if broken || (b.command.is_empty() && b.directory.is_empty()) {
        return None;
    }
    if b.title.is_empty() {
        b.title = if b.command.is_empty() {
            b.directory.clone()
        } else {
            b.command.clone()
        };
    }
    b.id = *next_id;
    *next_id += 1;
    Some(b)
}

fn read_folder(table: &toml_edit::Table) -> Option<FolderStyle> {
    let mut f = FolderStyle::default();
    let mut broken = false;
    for (key, item) in table.iter() {
        let slot = match key {
            "name" => &mut f.name,
            "icon" => &mut f.icon,
            _ => continue,
        };
        match item.as_str() {
            Some(s) => *slot = s.to_string(),
            None => broken = true,
        }
    }
    if broken || f.name.is_empty() {
        return None;
    }
    Some(f)
}

fn key_line(key: &str, value: &str, out: &mut String) {
    if value.is_empty() {
        return;
    }
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&Value::from(value).to_string());
    out.push('\n');
}

/// The exact `bookmarkBlock` format: header, then non-empty keys in order
/// title, command, dir, folder as TOML basic strings.
pub fn bookmark_block(b: &Bookmark) -> String {
    let mut out = String::from("[[bookmark]]\n");
    key_line("title", &b.title, &mut out);
    key_line("command", &b.command, &mut out);
    key_line("dir", &b.directory, &mut out);
    key_line("folder", &b.folder, &mut out);
    out
}

fn folder_block(name: &str, icon: &str) -> String {
    let mut out = String::from("[[folder]]\n");
    key_line("name", name, &mut out);
    key_line("icon", icon, &mut out);
    out
}

/// Append a block to existing text, parting it with a blank line
/// (`appendBookmark`).
fn append_block(text: &str, block: &str) -> String {
    let mut out = String::from(text);
    if !text.is_empty() {
        if !text.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(block);
    out
}

pub fn append_bookmark(text: &str, b: &Bookmark) -> String {
    append_block(text, &bookmark_block(b))
}

// --- spliceTable line port (bookmarks.cpp:512-573) ---

fn trimmed(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    line.trim_matches(' ')
}

fn is_header(line: &str) -> bool {
    trimmed(line).starts_with('[')
}

fn is_quiet(line: &str) -> bool {
    let t = trimmed(line);
    t.is_empty() || t.starts_with('#')
}

fn is_array_header(line: &str, table: &str) -> bool {
    let t = trimmed(line);
    let Some(rest) = t.strip_prefix("[[") else {
        return false;
    };
    let Some(close) = rest.find("]]") else {
        return false;
    };
    rest[..close].trim_matches(' ') == table
}

/// Cut the `ordinal`-th `[[table]]` block out of `text`, putting
/// `replacement` in its place when there is one. Blank lines between
/// blocks go with a removed block; a comment introducing the next block
/// stays. The last block's removal also eats the blank run before it.
pub fn splice_table(
    text: &str,
    table: &str,
    ordinal: u32,
    replacement: Option<&str>,
) -> Option<String> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut start = len;
    let mut end = len;
    let mut seen = 0u32;
    let mut inside = false;
    let mut quiet_from = len;
    let mut comment_from = len;
    let mut at = 0;
    while at < len {
        let mut next = at;
        while next < len && bytes[next] != b'\n' {
            next += 1;
        }
        if next < len {
            next += 1;
        }
        let line = &text[at..next];
        if inside {
            if is_header(line) {
                end = if replacement.is_some() {
                    quiet_from.min(at)
                } else {
                    comment_from.min(at)
                };
                break;
            }
            if is_quiet(line) {
                if quiet_from == len {
                    quiet_from = at;
                }
                if comment_from == len && !trimmed(line).is_empty() {
                    comment_from = at;
                }
            } else {
                quiet_from = len;
                comment_from = len;
            }
        } else if is_array_header(line, table) {
            if seen == ordinal {
                start = at;
                inside = true;
            }
            seen += 1;
        }
        at = next;
    }
    if !inside {
        return None;
    }
    if replacement.is_none() && end == len {
        while start > 0 && bytes[start - 1] == b'\n' && (start == 1 || bytes[start - 2] == b'\n') {
            start -= 1;
        }
    }
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    if let Some(r) = replacement {
        out.push_str(r);
    }
    out.push_str(&text[end..]);
    Some(out)
}

fn splice_bookmark(text: &str, target: &Bookmark, replacement: Option<&Bookmark>) -> Option<String> {
    let (entries, _) = parse_blocks(text);
    let (_, block) = entries.iter().find(|(b, _)| same_bookmark(b, target))?;
    let block_text = replacement.map(bookmark_block);
    splice_table(text, "bookmark", *block, block_text.as_deref())
}

// --- shell quoting (bookmarks.cpp:575-606) ---

/// Join arguments into a shell command line: a plain charset goes unquoted,
/// anything else is single-quoted with `'\''` for embedded quotes.
pub fn shell_command_line(arguments: &[&str]) -> String {
    let mut out = String::new();
    for (i, argument) in arguments.iter().enumerate() {
        if i != 0 {
            out.push(' ');
        }
        let plain = !argument.is_empty()
            && argument.bytes().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, b'_' | b'-' | b'.' | b'/' | b':' | b'@' | b'%' | b'+' | b'=' | b',')
            });
        if plain {
            out.push_str(argument);
        } else {
            out.push('\'');
            for c in argument.chars() {
                if c == '\'' {
                    out.push_str("'\\''");
                } else {
                    out.push(c);
                }
            }
            out.push('\'');
        }
    }
    out
}

// --- the shelf ---

pub struct BookmarkShelf {
    pub path: PathBuf,
    pub items: Vec<Bookmark>,
    pub folders: Vec<FolderStyle>,
    next_id: u64,
}

/// `bookmarks.toml` beside the config file (`defaultBookmarksPath`).
pub fn default_bookmarks_path(config_path: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let s = config_path.as_os_str().as_bytes();
    if s.is_empty() {
        return None;
    }
    let after_slash = s.iter().rposition(|&c| c == b'/').map(|p| p + 1).unwrap_or(0);
    let mut out = std::ffi::OsString::from_vec(s[..after_slash].to_vec());
    out.push("bookmarks.toml");
    Some(PathBuf::from(out))
}

impl BookmarkShelf {
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let mut shelf = Self {
            path: path.into(),
            items: vec![],
            folders: vec![],
            next_id: 1,
        };
        shelf.reload();
        shelf
    }

    pub fn find(&self, id: u64) -> Option<&Bookmark> {
        self.items.iter().find(|b| b.id == id)
    }

    pub fn style(&self, folder: &str) -> Option<&FolderStyle> {
        self.folders.iter().find(|f| f.name == folder)
    }

    /// Reread the file, keeping ids stable by (title, command, directory)
    /// match (`reloadBookmarks`).
    pub fn reload(&mut self) {
        let text = read_whole(&self.path);
        let (fresh, folders) = parse_blocks(&text);
        self.folders = folders.into_iter().map(|(f, _)| f).collect();
        let mut taken = vec![false; self.items.len()];
        let mut items = Vec::new();
        for (mut b, _) in fresh {
            b.id = 0;
            for (old, t) in taken.iter_mut().enumerate() {
                if !*t && same_bookmark(&self.items[old], &b) {
                    *t = true;
                    b.id = self.items[old].id;
                    break;
                }
            }
            if b.id == 0 {
                b.id = self.next_id;
                self.next_id += 1;
            }
            items.push(b);
        }
        self.items = items;
    }

    fn write(&self, text: &str) -> bool {
        atomic_write(&self.path, text.as_bytes()).is_ok()
    }

    /// Append a bookmark and return its new id (`pinBookmark`).
    pub fn pin(&mut self, b: &Bookmark) -> Option<u64> {
        if self.path.as_os_str().is_empty() {
            return None;
        }
        let text = read_whole(&self.path);
        let next = append_bookmark(&text, b);
        if !self.write(&next) {
            return None;
        }
        let before: Vec<u64> = self.items.iter().map(|x| x.id).collect();
        self.reload();
        let mut id = 0;
        for entry in &self.items {
            if !before.contains(&entry.id) && same_bookmark(entry, b) {
                id = entry.id;
            }
        }
        if id != 0 { Some(id) } else { None }
    }

    pub fn unpin(&mut self, id: u64) -> bool {
        let Some(b) = self.find(id).cloned() else {
            return false;
        };
        if self.path.as_os_str().is_empty() {
            return false;
        }
        let text = read_whole(&self.path);
        let Some(next) = splice_bookmark(&text, &b, None) else {
            return false;
        };
        if !self.write(&next) {
            return false;
        }
        self.reload();
        true
    }

    pub fn set_folder(&mut self, id: u64, folder: &str) -> bool {
        let Some(b) = self.find(id).cloned() else {
            return false;
        };
        if self.path.as_os_str().is_empty() {
            return false;
        }
        let mut moved = b.clone();
        moved.folder = folder.to_string();
        let text = read_whole(&self.path);
        let Some(next) = splice_bookmark(&text, &b, Some(&moved)) else {
            return false;
        };
        if !self.write(&next) {
            return false;
        }
        self.reload();
        true
    }

    /// Rename in place without a reload: the title is part of identity, so
    /// a reload would match nothing and hand out a new id.
    pub fn set_title(&mut self, id: u64, title: &str) -> bool {
        let Some(at) = self.items.iter().position(|b| b.id == id) else {
            return false;
        };
        if self.path.as_os_str().is_empty() || title.is_empty() {
            return false;
        }
        let old = self.items[at].clone();
        let mut renamed = old.clone();
        renamed.title = title.to_string();
        let text = read_whole(&self.path);
        let Some(next) = splice_bookmark(&text, &old, Some(&renamed)) else {
            return false;
        };
        if !self.write(&next) {
            return false;
        }
        self.items[at].title = title.to_string();
        true
    }

    fn edit_folder_table(&mut self, folder: &str, icon: &str, remove: bool, add: bool) -> bool {
        if self.path.as_os_str().is_empty() || folder.is_empty() {
            return false;
        }
        let text = read_whole(&self.path);
        let (_, styles) = parse_blocks(&text);
        let found = styles.iter().find(|(s, _)| s.name == folder);
        let next = if let Some((_, block)) = found {
            let block_text = folder_block(folder, icon);
            match splice_table(&text, "folder", *block, if remove { None } else { Some(&block_text) }) {
                Some(n) => n,
                None => return false,
            }
        } else if !add {
            return true;
        } else {
            append_block(&text, &folder_block(folder, icon))
        };
        if !self.write(&next) {
            return false;
        }
        self.reload();
        true
    }

    pub fn set_folder_icon(&mut self, folder: &str, icon: &str) -> bool {
        self.edit_folder_table(folder, icon, false, true)
    }

    pub fn save_folder(&mut self, folder: &str) -> bool {
        if self.style(folder).is_some() {
            return true;
        }
        self.edit_folder_table(folder, "", false, true)
    }

    pub fn forget_folder(&mut self, folder: &str) -> bool {
        self.edit_folder_table(folder, "", true, false)
    }

    pub fn rename_folder(&mut self, from: &str, to: &str) -> bool {
        if self.path.as_os_str().is_empty() || from.is_empty() || to.is_empty() {
            return false;
        }
        let moving: Vec<u64> = self
            .items
            .iter()
            .filter(|b| b.folder == from)
            .map(|b| b.id)
            .collect();
        for id in moving {
            if !self.set_folder(id, to) {
                return false;
            }
        }
        let Some(style) = self.style(from).cloned() else {
            return true;
        };
        let text = read_whole(&self.path);
        let (_, styles) = parse_blocks(&text);
        for (entry, block) in styles {
            if entry.name == from {
                let block_text = folder_block(to, &style.icon);
                let Some(next) = splice_table(&text, "folder", block, Some(&block_text)) else {
                    return false;
                };
                if !self.write(&next) {
                    return false;
                }
                break;
            }
        }
        self.reload();
        true
    }

    pub fn delete_folder(&mut self, folder: &str, drop_bookmarks: bool) -> bool {
        if self.path.as_os_str().is_empty() || folder.is_empty() {
            return false;
        }
        let members: Vec<u64> = self
            .items
            .iter()
            .filter(|b| b.folder == folder)
            .map(|b| b.id)
            .collect();
        for id in members {
            let done = if drop_bookmarks {
                self.unpin(id)
            } else {
                self.set_folder(id, "")
            };
            if !done {
                return false;
            }
        }
        self.forget_folder(folder)
    }
}

// --- folder icons ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderIcon {
    Folder,
    FolderFill,
    Terminal,
    Server,
    Cloud,
    Code,
    Globe,
    Star,
    Home,
    Briefcase,
    Database,
    Lock,
    Custom(String),
}

impl FolderIcon {
    pub fn from_sf_symbol(name: &str) -> Self {
        match name {
            "folder" => Self::Folder,
            "folder.fill" => Self::FolderFill,
            "terminal" | "terminal.fill" => Self::Terminal,
            "server.rack" => Self::Server,
            "cloud" => Self::Cloud,
            "chevron.left.forwardslash.chevron.right" => Self::Code,
            "globe" => Self::Globe,
            "star" => Self::Star,
            "house" => Self::Home,
            "briefcase" => Self::Briefcase,
            "cylinder.split.1x2" => Self::Database,
            "lock" => Self::Lock,
            _ => Self::Custom(name.to_string()),
        }
    }

    pub fn sf_symbol(&self) -> &str {
        match self {
            Self::Folder => "folder",
            Self::FolderFill => "folder.fill",
            Self::Terminal => "terminal",
            Self::Server => "server.rack",
            Self::Cloud => "cloud",
            Self::Code => "chevron.left.forwardslash.chevron.right",
            Self::Globe => "globe",
            Self::Star => "star",
            Self::Home => "house",
            Self::Briefcase => "briefcase",
            Self::Database => "cylinder.split.1x2",
            Self::Lock => "lock",
            Self::Custom(s) => s,
        }
    }

    /// Lowercase variant name for Linux icon themes.
    pub fn semantic_name(&self) -> String {
        match self {
            Self::Custom(s) => s.clone(),
            other => format!("{other:?}").to_lowercase(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf_in(dir: &Path, text: &str) -> BookmarkShelf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("bookmarks.toml");
        std::fs::write(&path, text).unwrap();
        BookmarkShelf::load(path)
    }

    #[test]
    fn parse_string_only_and_defaults() {
        let text = r#"
[[bookmark]]
command = "ssh prod"

[[bookmark]]
title = "T"
dir = "/srv"

[[bookmark]]
title = "bad"
command = 42

[[bookmark]]
title = "empty"

[[folder]]
name = "work"
icon = "star"

[[folder]]
icon = "no name"
"#;
        let (b, f) = parse(text);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].title, "ssh prod"); // title falls back to command
        assert_eq!(b[0].id, 1);
        assert_eq!(b[1].title, "T");
        assert_eq!(b[1].id, 2);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "work");
        assert_eq!(f[0].icon, "star");
    }

    #[test]
    fn syntax_error_yields_empty() {
        let (b, f) = parse("[[bookmark]\ncommand = ");
        assert!(b.is_empty() && f.is_empty());
    }

    #[test]
    fn block_format_and_append() {
        let b = Bookmark {
            id: 0,
            title: "a\"b".into(),
            command: "ls".into(),
            directory: String::new(),
            folder: "f".into(),
        };
        let block = bookmark_block(&b);
        assert!(block.starts_with("[[bookmark]]\n"));
        assert!(block.contains("command = \"ls\"\n"));
        assert!(block.contains("folder = \"f\"\n"));
        assert!(!block.contains("dir ="));
        assert_eq!(append_bookmark("", &b), block);
        assert_eq!(append_bookmark("x", &b), format!("x\n\n{block}"));
        assert_eq!(append_bookmark("x\n", &b), format!("x\n\n{block}"));
    }

    #[test]
    fn splice_removes_middle_and_last() {
        let text = "[[bookmark]]\ncommand = \"a\"\n\n[[bookmark]]\ncommand = \"b\"\n\n[[bookmark]]\ncommand = \"c\"\n";
        let mid = splice_table(text, "bookmark", 1, None).unwrap();
        assert_eq!(mid, "[[bookmark]]\ncommand = \"a\"\n\n[[bookmark]]\ncommand = \"c\"\n");
        let last = splice_table(text, "bookmark", 2, None).unwrap();
        assert_eq!(last, "[[bookmark]]\ncommand = \"a\"\n\n[[bookmark]]\ncommand = \"b\"\n");
        assert!(splice_table(text, "bookmark", 9, None).is_none());
    }

    #[test]
    fn splice_keeps_introducing_comment() {
        let text = "[[bookmark]]\ncommand = \"a\"\n\n# about b\n[[bookmark]]\ncommand = \"b\"\n";
        let out = splice_table(text, "bookmark", 0, None).unwrap();
        assert_eq!(out, "# about b\n[[bookmark]]\ncommand = \"b\"\n");
    }

    #[test]
    fn shelf_pin_unpin_and_ids() {
        let dir = std::env::temp_dir().join(format!("shitty-shelf-{}", std::process::id()));
        let mut shelf = shelf_in(&dir, "[[bookmark]]\ncommand = \"a\"\n");
        assert_eq!(shelf.items.len(), 1);
        let id = shelf
            .pin(&Bookmark { title: "b".into(), command: "b".into(), ..Default::default() })
            .unwrap();
        assert_eq!(id, 2);
        assert_eq!(shelf.items.len(), 2);
        assert!(shelf.unpin(1));
        assert_eq!(shelf.items.len(), 1);
        assert_eq!(shelf.items[0].command, "b");
        // id stability across reload
        let kept = shelf.items[0].id;
        shelf.reload();
        assert_eq!(shelf.items[0].id, kept);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_ops() {
        let dir = std::env::temp_dir().join(format!("shitty-folder-{}", std::process::id()));
        let mut shelf = shelf_in(&dir, "[[bookmark]]\ncommand = \"a\"\nfolder = \"work\"\n");
        let id = shelf.items[0].id;
        assert!(shelf.set_folder_icon("work", "star"));
        assert_eq!(shelf.style("work").unwrap().icon, "star");
        assert!(shelf.rename_folder("work", "home"));
        assert_eq!(shelf.items[0].folder, "home");
        assert_eq!(shelf.style("home").unwrap().icon, "star");
        assert!(shelf.delete_folder("home", false));
        assert_eq!(shelf.items[0].folder, "");
        assert!(shelf.style("home").is_none());
        let _ = id;
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn icon_mapping_round_trip() {
        for name in ["folder", "folder.fill", "terminal", "server.rack", "globe", "lock"] {
            let icon = FolderIcon::from_sf_symbol(name);
            assert_eq!(FolderIcon::from_sf_symbol(icon.sf_symbol()), icon);
        }
        assert_eq!(FolderIcon::from_sf_symbol("terminal.fill"), FolderIcon::Terminal);
        assert_eq!(FolderIcon::from_sf_symbol("weird"), FolderIcon::Custom("weird".into()));
        assert_eq!(FolderIcon::Terminal.semantic_name(), "terminal");
    }

    #[test]
    fn shell_quoting() {
        assert_eq!(shell_command_line(&["ls", "-la", "/tmp"]), "ls -la /tmp");
        assert_eq!(shell_command_line(&["a b"]), "'a b'");
        assert_eq!(shell_command_line(&["it's"]), "'it'\\''s'");
        assert_eq!(shell_command_line(&[""]), "''");
    }

    #[test]
    fn default_path_is_sibling() {
        assert_eq!(
            default_bookmarks_path(Path::new("/a/b/shitty.toml")).unwrap(),
            PathBuf::from("/a/b/bookmarks.toml")
        );
        assert_eq!(
            default_bookmarks_path(Path::new("shitty.toml")).unwrap(),
            PathBuf::from("bookmarks.toml")
        );
        assert!(default_bookmarks_path(Path::new("")).is_none());
    }
}
