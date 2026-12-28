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

fn parse_doc(text: &str) -> io::Result<(DocumentMut, ShittyConfig)> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("TOML syntax: {e}")))?;
    let config: ShittyConfig = toml_edit::de::from_str(text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("config: {e}")))?;
    Ok((doc, config))
}

impl ConfigStore {
    /// Load a config file. A missing file yields defaults and an empty
    /// document; a malformed one is an `InvalidData` error.
    pub fn load(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let (doc, config, hash) = match std::fs::read(&path) {
            Ok(bytes) => {
                let (doc, config) = parse_doc(&String::from_utf8_lossy(&bytes))?;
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
        let text = doc.to_string();
        match toml_edit::de::from_str::<ShittyConfig>(&text) {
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
    match parse_doc(&text) {
        Ok((doc, config)) => {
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
