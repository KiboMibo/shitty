//! Bookmark reachability probing, ported from
//! `lib/shitty/bookmark_probe.cpp`: `sshTarget` (84-167), `sshConfigTarget`
//! (169-247), a 3 s TCP connect, and a worker rounding every 30 s over at
//! most 64 targets.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::bookmarks::Bookmark;

const PROBE_TARGETS: usize = 64;
const INTERVAL: Duration = Duration::from_secs(30);

fn takes_value(option: u8) -> bool {
    b"bBcDEeFIiJLlmOoPpQRSWw".contains(&option)
}

/// The next shell word: blanks skipped, single/double quotes and backslash
/// escapes undone (`nextWord`).
fn next_word(rest: &mut &str) -> Option<String> {
    let b = rest.as_bytes();
    let mut at = 0;
    while at < b.len() && matches!(b[at], b' ' | b'\t') {
        at += 1;
    }
    if at == b.len() {
        *rest = "";
        return None;
    }
    let mut out = Vec::new();
    let mut quote = 0u8;
    while at < b.len() {
        let c = b[at];
        if quote != 0 {
            if c == quote {
                quote = 0;
            } else if quote == b'"' && c == b'\\' && at + 1 < b.len() {
                at += 1;
                out.push(b[at]);
            } else {
                out.push(c);
            }
        } else if c == b'\'' || c == b'"' {
            quote = c;
        } else if c == b'\\' && at + 1 < b.len() {
            at += 1;
            out.push(b[at]);
        } else if matches!(c, b' ' | b'\t') {
            break;
        } else {
            out.push(c);
        }
        at += 1;
    }
    *rest = &rest[at..];
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Extract (host, port) from an ssh command line (`sshTarget`).
pub fn ssh_target(command: &str) -> Option<(String, Option<String>)> {
    let mut rest = command;
    let program_word = next_word(&mut rest)?;
    let program = program_word.rsplit('/').next().unwrap_or(&program_word);
    if program != "ssh" {
        return None;
    }
    let mut port: Option<String> = None;
    let mut destination = String::new();
    let mut got = false;
    while let Some(text) = next_word(&mut rest) {
        if text == "--" {
            destination = next_word(&mut rest)?;
            got = true;
            break;
        }
        if text.len() >= 2 && text.as_bytes()[0] == b'-' {
            let tb = text.as_bytes();
            let mut at = 1;
            while at < tb.len() {
                let option = tb[at];
                if !takes_value(option) {
                    at += 1;
                    continue;
                }
                let mut value = text[at + 1..].to_string();
                if value.is_empty() {
                    value = next_word(&mut rest)?;
                }
                if option == b'p' {
                    port = Some(value);
                }
                break;
            }
            continue;
        }
        destination = text;
        got = true;
        break;
    }
    if !got || destination.is_empty() || destination.as_bytes()[0] == b'-' {
        return None;
    }
    let url = destination.starts_with("ssh://");
    if url {
        destination = destination[6..].to_string();
    }
    if let Some(pos) = destination.rfind('@') {
        destination = destination[pos + 1..].to_string();
    }
    if url {
        if let Some(pos) = destination.find('/') {
            destination = destination[..pos].to_string();
        }
        if let Some(pos) = destination.find(':') {
            port = Some(destination[pos + 1..].to_string());
            destination = destination[..pos].to_string();
        }
    }
    if destination.is_empty() {
        return None;
    }
    Some((destination, port))
}

fn strip_cr(s: &str) -> &str {
    s.strip_suffix('\r').unwrap_or(s)
}

/// Resolve an alias through an ssh config (`sshConfigTarget`). Returns
/// (direct, hostname, port); a proxy makes the target not direct.
pub fn ssh_config_target(config: &str, alias: &str) -> (bool, Option<String>, Option<String>) {
    let mut inside = false;
    let mut every_host = false;
    let mut direct = true;
    let mut host: Option<String> = None;
    let mut port: Option<String> = None;
    for line in config.split('\n') {
        let line = strip_cr(line).trim_matches(' ');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cut = line
            .find(|c| c == ' ' || c == '\t' || c == '=')
            .unwrap_or(line.len());
        let keyword = line[..cut].to_ascii_lowercase();
        let mut value = line[cut..].trim_matches(' ');
        if let Some(stripped) = value.strip_prefix('=') {
            value = stripped.trim_matches(' ');
        }
        if keyword == "host" || keyword == "match" {
            inside = false;
            every_host = false;
            if keyword == "host" {
                let mut names = value;
                while let Some(w) = next_word(&mut names) {
                    if w == alias {
                        inside = true;
                    } else if w == "*" {
                        every_host = true;
                    }
                }
            }
            continue;
        }
        if (inside || every_host)
            && (keyword == "proxyjump" || keyword == "proxycommand")
            && value != "none"
        {
            direct = false;
        }
        if !inside {
            continue;
        }
        if keyword == "hostname" && host.is_none() {
            let mut words = value;
            if let Some(w) = next_word(&mut words) {
                host = Some(w);
            }
        } else if keyword == "port" && port.is_none() {
            let mut words = value;
            if let Some(w) = next_word(&mut words) {
                port = Some(w);
            }
        }
    }
    (direct, host, port)
}

/// Whether a TCP connect to (host, port) succeeds within 3 s.
pub async fn host_answers(host: &str, port: u16) -> bool {
    tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect((host, port)))
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
}

#[derive(Clone)]
struct Target {
    id: u64,
    host: String,
    port: Option<String>,
}

fn build_targets(bookmarks: &[Bookmark]) -> Vec<Target> {
    let mut out = vec![];
    for b in bookmarks {
        if out.len() == PROBE_TARGETS {
            break;
        }
        if let Some((host, port)) = ssh_target(&b.command) {
            out.push(Target { id: b.id, host, port });
        }
    }
    out
}

/// A background worker that rounds over ssh bookmarks every 30 s and records
/// which hosts are unreachable. `unreachable(id)` is false until a round has
/// asked and failed.
pub struct BookmarkProbe {
    tx: Option<mpsc::Sender<Vec<Bookmark>>>,
    state: Arc<Mutex<HashMap<u64, bool>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl BookmarkProbe {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Vec<Bookmark>>();
        let state = Arc::new(Mutex::new(HashMap::<u64, bool>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_state = state.clone();
        let worker_stop = stop.clone();
        // Captured on the calling thread; the worker never reads the env.
        let home = std::env::var("HOME").ok();
        let handle = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("probe runtime");
            let mut targets: Vec<Target> = vec![];
            loop {
                if worker_stop.load(Ordering::Relaxed) {
                    break;
                }
                match rx.recv_timeout(INTERVAL) {
                    Ok(list) => targets = build_targets(&list),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if worker_stop.load(Ordering::Relaxed) || targets.is_empty() {
                    continue;
                }
                let round = targets.clone();
                rt.block_on(async {
                    for t in &round {
                        if worker_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let config = home
                            .as_deref()
                            .map(|h| {
                                std::fs::read_to_string(Path::new(h).join(".ssh/config"))
                                    .unwrap_or_default()
                            })
                            .unwrap_or_default();
                        let (direct, cfg_host, cfg_port) = ssh_config_target(&config, &t.host);
                        if !direct {
                            continue;
                        }
                        let host = cfg_host.unwrap_or_else(|| t.host.clone());
                        let port = cfg_port.or_else(|| t.port.clone()).unwrap_or_else(|| "22".into());
                        let answers = match port.parse::<u16>() {
                            Ok(p) => host_answers(&host, p).await,
                            Err(_) => false,
                        };
                        worker_state.lock().unwrap().insert(t.id, !answers);
                    }
                });
            }
        });
        Self { tx: Some(tx), state, stop, handle: Some(handle) }
    }

    /// Hand the worker a fresh bookmark list; the next round uses it.
    pub fn watch(&self, bookmarks: Vec<Bookmark>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(bookmarks);
        }
    }

    pub fn unreachable(&self, id: u64) -> bool {
        *self.state.lock().unwrap().get(&id).unwrap_or(&false)
    }
}

impl Drop for BookmarkProbe {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Dropping the sender wakes a recv_timeout immediately.
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_target_forms() {
        assert_eq!(ssh_target("ssh prod"), Some(("prod".into(), None)));
        assert_eq!(ssh_target("ssh -p 2222 prod"), Some(("prod".into(), Some("2222".into()))));
        assert_eq!(ssh_target("ssh -p2222 prod"), Some(("prod".into(), Some("2222".into()))));
        assert_eq!(ssh_target("ssh -At user@host"), Some(("host".into(), None)));
        assert_eq!(ssh_target("/usr/bin/ssh host"), Some(("host".into(), None)));
        assert_eq!(ssh_target("ssh ssh://user@host:2222/path"), Some(("host".into(), Some("2222".into()))));
        // C++ still rejects a leading '-' after `--` (the destination check
        // is unconditional after the loop).
        assert!(ssh_target("ssh -- -odd").is_none());
        assert_eq!(ssh_target("ssh -- host"), Some(("host".into(), None)));
        assert_eq!(ssh_target("ssh 'quoted host'"), Some(("quoted host".into(), None)));
        assert!(ssh_target("scp host").is_none());
        assert!(ssh_target("ssh").is_none());
        assert!(ssh_target("ssh -p").is_none());
        assert!(ssh_target("ssh -o ProxyCommand=x host").is_some());
    }

    #[test]
    fn ssh_config_target_resolution() {
        let config = "Host prod\n  HostName real.example\n  Port 2222\nHost other\n  HostName o.example\n";
        let (direct, host, port) = ssh_config_target(config, "prod");
        assert!(direct);
        assert_eq!(host.as_deref(), Some("real.example"));
        assert_eq!(port.as_deref(), Some("2222"));
        let (direct, host, _) = ssh_config_target(config, "missing");
        assert!(direct);
        assert!(host.is_none());
    }

    #[test]
    fn proxy_makes_not_direct() {
        let config = "Host *\n  ProxyJump bastion\nHost prod\n  HostName real.example\n";
        let (direct, host, _) = ssh_config_target(config, "prod");
        assert!(!direct);
        assert_eq!(host.as_deref(), Some("real.example"));
        let none = "Host prod\n  ProxyCommand none\n";
        assert!(ssh_config_target(none, "prod").0);
    }

    #[test]
    fn host_answers_local() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            assert!(host_answers("127.0.0.1", port).await);
            // A port with nothing listening refuses quickly.
            let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let closed_port = closed.local_addr().unwrap().port();
            drop(closed);
            assert!(!host_answers("127.0.0.1", closed_port).await);
        });
    }

    #[test]
    fn probe_marks_unreachable() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let closed_port = rt.block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let p = l.local_addr().unwrap().port();
            drop(l);
            p
        });
        // Point HOME at an empty dir so the worker reads no ssh config and
        // the result cannot depend on the developer's real ~/.ssh/config.
        let fake_home = std::env::temp_dir().join(format!("shitty-probe-home-{}", std::process::id()));
        std::fs::create_dir_all(&fake_home).unwrap();
        let old_home = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", &fake_home) };
        let probe = BookmarkProbe::new(); // captures HOME now
        match old_home {
            Some(h) => unsafe { std::env::set_var("HOME", h) },
            None => unsafe { std::env::remove_var("HOME") },
        }
        assert!(!probe.unreachable(1)); // not asked yet
        probe.watch(vec![Bookmark {
            id: 1,
            command: format!("ssh -p {closed_port} 127.0.0.1"),
            ..Default::default()
        }]);
        // Wait for the first round to record an answer.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !probe.unreachable(1) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(probe.unreachable(1));
        drop(probe);
        std::fs::remove_dir_all(&fake_home).unwrap();
    }
}
