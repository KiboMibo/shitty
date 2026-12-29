//! The live config store: load, mutate, save with conflict detection, and
//! reload on file changes. Ported in spirit from the C++ config load path;
//! the on-disk format is the TOML document, kept verbatim via `toml_edit`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use toml_edit::{DocumentMut, Item, Value};

use crate::atomic::atomic_write;
use crate::schema::ShittyConfig;

#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ConfigError {}

#[derive(Debug)]
pub enum SaveError {
    /// The file changed on disk since it was loaded.
    Conflict,
    Io(io::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Conflict => f.write_str("config changed on disk"),
            SaveError::Io(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for SaveError {}
impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        SaveError::Io(e)
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

struct Inner {
    path: PathBuf,
    doc: DocumentMut,
    config: ShittyConfig,
    /// 0 means "never loaded from disk"; a present file hashes non-zero.
    hash: u64,
    subs: Vec<mpsc::Sender<()>>,
}

pub struct ConfigStore {
    inner: Arc<Mutex<Inner>>,
    _watcher: Option<notify::RecommendedWatcher>,
}

fn parse_doc(text: &str) -> io::Result<DocumentMut> {
    text.parse()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("TOML syntax: {e}")))
}

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// `~/` goes to the home directory, a relative path to the importing
/// file's directory (`options.cpp:1005` resolveImportPath).
fn resolve_import_path(value: &str, importer: &Path) -> PathBuf {
    if let Some(rest) = value.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty())
    {
        return Path::new(&home).join(rest);
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    importer
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(path)
}

/// Later values win; tables merge key by key so an import's `[[app]]`
/// siblings survive an override of one of their fields.
fn overlay(base: &mut serde_json::Value, over: serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                overlay(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, o) => *b = o,
    }
}

/// `${NAME}` from the process environment, empty when unset. Applied to
/// the merged value, so the saved document keeps the template literally.
fn expand_env(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        match after.find('}') {
            Some(end) => {
                out.push_str(&std::env::var(&after[..end]).unwrap_or_default());
                rest = &after[end + 1..];
            }
            None => {
                out.push_str("${");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn substitute_env(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) => *s = expand_env(s),
        serde_json::Value::Array(a) => a.iter_mut().for_each(substitute_env),
        serde_json::Value::Object(o) => o.values_mut().for_each(substitute_env),
        _ => {}
    }
}

/// Only the keys the document actually holds: an absent key must not
/// clobber an imported value with its own default.
fn own_json(doc: &DocumentMut) -> io::Result<serde_json::Value> {
    toml_edit::de::from_str::<serde_json::Value>(&doc.to_string())
        .map_err(|e| invalid(format!("config: {e}")))
}

/// Everything `doc` imports, in order, without its own keys.
fn imports_base(doc: &DocumentMut, path: &Path, depth: u32) -> io::Result<serde_json::Value> {
    let mut base = serde_json::Value::Object(serde_json::Map::new());
    let Some(list) = doc.get("import").and_then(Item::as_array) else {
        return Ok(base);
    };
    for entry in list.iter() {
        let text = entry
            .as_str()
            .ok_or_else(|| invalid("config import: expected a file name"))?;
        let resolved = resolve_import_path(&expand_env(text), path);
        overlay(&mut base, imported_json(&resolved, depth + 1)?);
    }
    Ok(base)
}

fn imported_json(path: &Path, depth: u32) -> io::Result<serde_json::Value> {
    if depth > 8 {
        return Err(invalid(format!(
            "config imports nest deeper than 8 files: {}",
            path.display()
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|_| invalid(format!("config import: cannot open {}", path.display())))?;
    let doc = parse_doc(&String::from_utf8_lossy(&bytes))?;
    let mut merged = imports_base(&doc, path, depth)?;
    overlay(&mut merged, own_json(&doc)?);
    Ok(merged)
}

/// Imports first, then the file's own keys, then `${NAME}` expansion.
fn resolve_doc(doc: &DocumentMut, path: &Path, depth: u32) -> io::Result<ShittyConfig> {
    let mut merged = imports_base(doc, path, depth)?;
    overlay(&mut merged, own_json(doc)?);
    substitute_env(&mut merged);
    serde_json::from_value(merged).map_err(|e| invalid(format!("config: {e}")))
}

impl ConfigStore {
    /// Load a config file. A missing file yields defaults and an empty
    /// document; a malformed one is an `InvalidData` error.
    pub fn load(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let (doc, config, hash) = match std::fs::read(&path) {
            Ok(bytes) => {
                let doc = parse_doc(&String::from_utf8_lossy(&bytes))?;
                let config = resolve_doc(&doc, &path, 0)?;
                (doc, config, hash_bytes(&bytes))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                (DocumentMut::new(), ShittyConfig::default(), 0)
            }
            Err(e) => return Err(e),
        };
        Ok(Self {
            inner: Arc::new(Mutex::new(Inner { path, doc, config, hash, subs: vec![] })),
            _watcher: None,
        })
    }

    pub fn config(&self) -> ShittyConfig {
        self.inner.lock().unwrap().config.clone()
    }

    pub fn with_config<R>(&self, f: impl FnOnce(&ShittyConfig) -> R) -> R {
        f(&self.inner.lock().unwrap().config)
    }

    /// Set a key in the document and re-validate. On a validation failure
    /// the document is left untouched.
    pub fn set(&self, key: &str, value: Value) -> Result<(), ConfigError> {
        let mut inner = self.inner.lock().unwrap();
        let mut doc = inner.doc.clone();
        doc[key] = Item::Value(value);
        match resolve_doc(&doc, &inner.path, 0) {
            Ok(config) => {
                inner.doc = doc;
                inner.config = config;
                Ok(())
            }
            Err(e) => Err(ConfigError(e.to_string())),
        }
    }

    /// Drop an override so the key falls back to its default (or to an
    /// imported value). Re-validates like `set`; a failure leaves the
    /// document untouched.
    pub fn remove(&self, key: &str) -> Result<(), ConfigError> {
        let mut inner = self.inner.lock().unwrap();
        let mut doc = inner.doc.clone();
        doc.as_table_mut().remove(key);
        match resolve_doc(&doc, &inner.path, 0) {
            Ok(config) => {
                inner.doc = doc;
                inner.config = config;
                Ok(())
            }
            Err(e) => Err(ConfigError(e.to_string())),
        }
    }

    /// Write the document atomically, refusing if the file changed on disk
    /// since it was loaded.
    pub fn save(&self) -> Result<(), SaveError> {
        let mut inner = self.inner.lock().unwrap();
        let current = match std::fs::read(&inner.path) {
            Ok(bytes) => hash_bytes(&bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(SaveError::Io(e)),
        };
        if current != inner.hash {
            return Err(SaveError::Conflict);
        }
        let text = inner.doc.to_string();
        atomic_write(&inner.path, text.as_bytes())?;
        inner.hash = hash_bytes(text.as_bytes());
        Ok(())
    }

    /// Reread the file; returns true when it changed and was reparsed. A
    /// parse error keeps the previous config and returns false.
    pub fn reload(&self) -> bool {
        reload_inner(&mut self.inner.lock().unwrap())
    }

    /// Subscribe to reload notifications. The first call starts a watcher
    /// on the parent directory and a 100 ms debounce thread.
    pub fn subscribe(&mut self) -> Result<mpsc::Receiver<()>, notify::Error> {
        let (tx, rx) = mpsc::channel();
        {
            let mut inner = self.inner.lock().unwrap();
            inner.subs.push(tx);
        }
        if self._watcher.is_none() {
            let (watch_tx, watch_rx) = mpsc::channel();
            let mut watcher = notify::recommended_watcher(watch_tx)?;
            let path = self.inner.lock().unwrap().path.clone();
            // macOS reports canonical paths (/private/var for /var); match
            // against the resolved path so a symlinked temp dir still fires.
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            let parent = canon
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            watcher.watch(parent, RecursiveMode::NonRecursive)?;
            self._watcher = Some(watcher);

            let inner = self.inner.clone();
            std::thread::spawn(move || {
                while let Ok(event) = watch_rx.recv() {
                    let Ok(event) = event else { continue };
                    let touches = event.paths.iter().any(|p| {
                        p == &path
                            || p == &canon
                            || p.canonicalize().map(|c| c == canon).unwrap_or(false)
                    });
                    if !touches {
                        continue;
                    }
                    // Debounce: drain events until 100 ms of quiet.
                    loop {
                        match watch_rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(_) => continue,
                            Err(_) => break,
                        }
                    }
                    let mut guard = inner.lock().unwrap();
                    if reload_inner(&mut guard) {
                        guard.subs.retain(|s| s.send(()).is_ok());
                    }
                }
            });
        }
        Ok(rx)
    }
}

/// The reload body, shared by the public method and the watcher thread.
fn reload_inner(inner: &mut Inner) -> bool {
    let bytes = match std::fs::read(&inner.path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        Err(_) => return false,
    };
    let hash = if bytes.is_empty() { 0 } else { hash_bytes(&bytes) };
    if hash == inner.hash {
        return false;
    }
    let text = String::from_utf8_lossy(&bytes);
    let Ok(doc) = parse_doc(&text) else { return false };
    match resolve_doc(&doc, &inner.path, 0) {
        Ok(config) => {
            inner.doc = doc;
            inner.config = config;
            inner.hash = hash;
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("shitty-store-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("shitty.toml")
    }

    #[test]
    fn missing_file_defaults_then_save() {
        let path = temp_path("missing");
        let store = ConfigStore::load(&path).unwrap();
        assert_eq!(store.config(), ShittyConfig::default());
        store.save().unwrap(); // never on disk → no conflict
        assert!(path.exists());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn set_validates_and_save_conflicts() {
        let path = temp_path("conflict");
        std::fs::write(&path, "fontsize = 15\n").unwrap();
        let store = ConfigStore::load(&path).unwrap();
        assert_eq!(store.config().fontsize, 15);
        store.set("fontsize", Value::from(20)).unwrap();
        assert_eq!(store.config().fontsize, 20);
        // An out-of-range value is refused and leaves the config intact.
        assert!(store.set("fontsize", Value::from(999)).is_err());
        assert_eq!(store.config().fontsize, 20);
        // Someone else changes the file → save conflicts.
        std::fs::write(&path, "fontsize = 12\n").unwrap();
        assert!(matches!(store.save(), Err(SaveError::Conflict)));
        // Reload picks up the external change.
        assert!(store.reload());
        assert_eq!(store.config().fontsize, 12);
        store.save().unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn unknown_key_set_rejected() {
        let path = temp_path("unknown");
        let store = ConfigStore::load(&path).unwrap();
        assert!(store.set("bogus", Value::from(1)).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn import_chain_override_order() {
        let dir = temp_path("imports").parent().unwrap().to_path_buf();
        std::fs::write(dir.join("base.toml"), "fontsize = 10\nborder = 3\n").unwrap();
        std::fs::write(dir.join("mid.toml"), "import = [\"base.toml\"]\nfontsize = 20\n").unwrap();
        let main = dir.join("shitty.toml");
        std::fs::write(&main, "import = [\"mid.toml\"]\nfontsize = 30\n").unwrap();
        let store = ConfigStore::load(&main).unwrap();
        // Own key beats the import; an absent own key keeps the imported one.
        assert_eq!(store.config().fontsize, 30);
        assert_eq!(store.config().border, 3);
        std::fs::write(&main, "import = [\"mid.toml\"]\n").unwrap();
        assert!(store.reload());
        assert_eq!(store.config().fontsize, 20);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_depth_cap_and_missing_file() {
        let dir = temp_path("depth").parent().unwrap().to_path_buf();
        for i in 0..10 {
            let body = if i == 9 {
                "fontsize = 14\n".to_string()
            } else {
                format!("import = [\"f{}.toml\"]\n", i + 1)
            };
            std::fs::write(dir.join(format!("f{i}.toml")), body).unwrap();
        }
        let err = ConfigStore::load(dir.join("f0.toml")).err().unwrap().to_string();
        assert!(err.contains("nest deeper than 8 files"), "{err}");
        let main = dir.join("shitty.toml");
        std::fs::write(&main, "import = [\"nope.toml\"]\n").unwrap();
        let err = ConfigStore::load(&main).err().unwrap().to_string();
        assert!(err.contains("config import: cannot open"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn env_substitution_and_literal_save() {
        let dir = temp_path("env").parent().unwrap().to_path_buf();
        // SAFETY: a name no other test reads; set before the store loads.
        unsafe { std::env::set_var("SHITTY_STORE_TEST_TITLE", "from-env") };
        let main = dir.join("shitty.toml");
        std::fs::write(&main, "title = \"${SHITTY_STORE_TEST_TITLE}\"\n").unwrap();
        let store = ConfigStore::load(&main).unwrap();
        assert_eq!(store.config().title.as_deref(), Some("from-env"));
        store.save().unwrap();
        // The template survives on disk; only the resolved value is expanded.
        assert_eq!(
            std::fs::read_to_string(&main).unwrap(),
            "title = \"${SHITTY_STORE_TEST_TITLE}\"\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_keeps_comments_and_import_writes_only_own_keys() {
        let dir = temp_path("ownkeys").parent().unwrap().to_path_buf();
        std::fs::write(dir.join("base.toml"), "fontsize = 10\n").unwrap();
        let main = dir.join("shitty.toml");
        std::fs::write(&main, "# keep me\nimport = [\"base.toml\"]\nborder = 2\n").unwrap();
        let store = ConfigStore::load(&main).unwrap();
        store.set("border", Value::from(5)).unwrap();
        store.save().unwrap();
        assert_eq!(
            std::fs::read_to_string(&main).unwrap(),
            "# keep me\nimport = [\"base.toml\"]\nborder = 5\n"
        );
        // The imported file is untouched, and its value still resolves.
        assert_eq!(std::fs::read_to_string(dir.join("base.toml")).unwrap(), "fontsize = 10\n");
        assert_eq!(store.config().fontsize, 10);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remove_falls_back_to_default_then_import() {
        let dir = temp_path("remove").parent().unwrap().to_path_buf();
        std::fs::write(dir.join("base.toml"), "fontsize = 10\n").unwrap();
        let main = dir.join("shitty.toml");
        std::fs::write(&main, "import = [\"base.toml\"]\nfontsize = 22\n").unwrap();
        let store = ConfigStore::load(&main).unwrap();
        assert_eq!(store.config().fontsize, 22);
        store.remove("fontsize").unwrap();
        // The import still supplies a value, so removal is not the default.
        assert_eq!(store.config().fontsize, 10);
        store.remove("import").unwrap();
        assert_eq!(store.config().fontsize, ShittyConfig::default().fontsize);
        store.save().unwrap();
        assert_eq!(std::fs::read_to_string(&main).unwrap(), "");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn watcher_notifies_on_change() {
        let path = temp_path("watch");
        std::fs::write(&path, "fontsize = 15\n").unwrap();
        let mut store = ConfigStore::load(&path).unwrap();
        let rx = store.subscribe().unwrap();
        std::fs::write(&path, "fontsize = 18\n").unwrap();
        let mut got = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(()) => {
                    got = true;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        }
        assert!(got, "watcher did not fire");
        assert_eq!(store.config().fontsize, 18);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
