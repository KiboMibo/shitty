//! Quick-terminal IPC: newline commands over a unix socket.
//!
//! Protocol: one command per line — `register`, `toggle`, `show`, `hide`,
//! `fullscreen`, `ping`; replies `ok\n`, `pong\n` (ping) or
//! `err <msg>\n` (unparsable line). The main app binds [`Server`];
//! `--toggle-quick` is [`toggle_client`]. Stale-socket rule: a connect
//! probe first — a live peer makes `bind` fail, a dead socket file is
//! unlinked and replaced.

use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::Subscription;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Register,
    Toggle,
    Show,
    Hide,
    Fullscreen,
    Ping,
}

/// Exact command word, tolerant of the line ending only. Case-sensitive;
/// anything else (including extra tokens) is not a command.
pub fn parse_command(line: &str) -> Option<Command> {
    match line.trim_end_matches(['\r', '\n']) {
        "register" => Some(Command::Register),
        "toggle" => Some(Command::Toggle),
        "show" => Some(Command::Show),
        "hide" => Some(Command::Hide),
        "fullscreen" => Some(Command::Fullscreen),
        "ping" => Some(Command::Ping),
        _ => None,
    }
}

/// The protocol's default reply for a command; `Ping` answers `pong\n`,
/// everything else `ok\n`.
pub fn reply(cmd: Command) -> &'static str {
    match cmd {
        Command::Ping => "pong\n",
        _ => "ok\n",
    }
}

/// `$XDG_RUNTIME_DIR/shitty-quick.sock`, falling back to
/// `/tmp/shitty-quick-<uid>.sock` when the runtime dir is unset or empty.
pub fn socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return Path::new(&dir).join("shitty-quick.sock");
        }
    }
    // SAFETY: getuid is a pure syscall with no memory effects; libc marks
    // the extern declaration unsafe but it cannot violate Rust invariants.
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/shitty-quick-{uid}.sock"))
}

/// `--toggle-quick`: connect, send `toggle`, return the reply line without
/// its trailing newline. Err when no peer is listening.
pub async fn toggle_client() -> io::Result<String> {
    let mut stream = UnixStream::connect(socket_path()).await?;
    stream.write_all(b"toggle\n").await?;
    let mut line = String::new();
    if BufReader::new(&mut stream).read_line(&mut line).await? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "quick peer closed without a reply"));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

pub struct Server {
    listener: UnixListener,
    path: PathBuf,
}

impl Server {
    /// Bind at [`socket_path`] under the stale-socket rule.
    pub fn bind() -> io::Result<Self> {
        Self::bind_at(socket_path())
    }

    fn bind_at(path: PathBuf) -> io::Result<Self> {
        // Probe first: a successful connect means a live peer owns the
        // socket — never unlink it out from under them. Any failure (no
        // file, dead socket file, …) leaves the path free to replace;
        // remove_file on a missing path is a harmless no-op, and a real
        // bind error below propagates.
        if std::os::unix::net::UnixStream::connect(&path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "a quick peer is already listening"));
        }
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        Ok(Self { listener, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Run until the returned future is dropped. Connections are served
    /// concurrently (the companion holds one open while CLI clients come
    /// and go); `handler` maps each parsed command to a reply string
    /// written verbatim — use [`reply`] for the defaults. An unparsable
    /// line gets `err unknown command\n` without reaching the handler.
    /// Dropping the future stops accepting; in-flight connections finish.
    pub async fn serve(&self, handler: impl Fn(Command) -> String + Send + Sync + 'static) {
        let handler = Arc::new(handler);
        loop {
            let Ok((stream, _)) = self.listener.accept().await else {
                break;
            };
            let handler = Arc::clone(&handler);
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let reply = match parse_command(&line) {
                        Some(cmd) => handler(cmd),
                        None => "err unknown command\n".to_string(),
                    };
                    if write.write_all(reply.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
        }
    }
}

#[derive(Clone)]
struct ServerToken(Arc<Server>);

impl Hash for ServerToken {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

/// Iced subscription streaming commands received over the quick-terminal socket.
pub fn subscription(server: Arc<Server>) -> Subscription<Command> {
    Subscription::run_with(ServerToken(server), |token| {
        let server = token.0.clone();
        iced::stream::channel(16, async move |out| {
            let out = Arc::new(std::sync::Mutex::new(out));
            server
                .serve(move |cmd| {
                    if let Ok(mut tx) = out.lock() {
                        let _ = tx.try_send(cmd);
                    }
                    reply(cmd).to_string()
                })
                .await;
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::AsyncWriteExt;

    /// Env mutation is process-global; every test that touches
    /// XDG_RUNTIME_DIR (directly or via socket_path) takes this lock.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Restores XDG_RUNTIME_DIR even when the test body panics.
    struct EnvGuard {
        old: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(value: &Path) -> Self {
            let old = std::env::var_os("XDG_RUNTIME_DIR");
            // SAFETY: serialized by ENV_LOCK; no other test in this
            // binary reads or writes XDG_RUNTIME_DIR without the lock.
            unsafe { std::env::set_var("XDG_RUNTIME_DIR", value) };
            Self { old }
        }

        fn unset() -> Self {
            let old = std::env::var_os("XDG_RUNTIME_DIR");
            // SAFETY: as above.
            unsafe { std::env::remove_var("XDG_RUNTIME_DIR") };
            Self { old }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: as above; runs while the test still holds ENV_LOCK.
            unsafe {
                match &self.old {
                    Some(v) => std::env::set_var("XDG_RUNTIME_DIR", v),
                    None => std::env::remove_var("XDG_RUNTIME_DIR"),
                }
            }
        }
    }

    fn temp_socket(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("shitty-ipc-{}-{tag}.sock", std::process::id()))
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    #[test]
    fn parse_and_reply_all_six_commands() {
        // Premise: ping's reply differs from the others, so a reply()
        // that answers everything "ok" cannot pass.
        assert_ne!(reply(Command::Ping), reply(Command::Toggle));
        for (line, cmd) in [
            ("register", Command::Register),
            ("toggle", Command::Toggle),
            ("show", Command::Show),
            ("hide", Command::Hide),
            ("fullscreen", Command::Fullscreen),
            ("ping", Command::Ping),
        ] {
            assert_eq!(parse_command(line), Some(cmd));
        }
        assert_eq!(reply(Command::Register), "ok\n");
        assert_eq!(reply(Command::Toggle), "ok\n");
        assert_eq!(reply(Command::Show), "ok\n");
        assert_eq!(reply(Command::Hide), "ok\n");
        assert_eq!(reply(Command::Fullscreen), "ok\n");
        assert_eq!(reply(Command::Ping), "pong\n");
    }

    #[test]
    fn parse_tolerates_line_endings_only() {
        assert_eq!(parse_command("ping\n"), Some(Command::Ping));
        assert_eq!(parse_command("toggle\r\n"), Some(Command::Toggle));
    }

    #[test]
    fn parse_rejects_garbage() {
        for line in ["", "bogus", "toggle extra", "PING", " register", "ping pong"] {
            assert_eq!(parse_command(line), None, "accepted {line:?}");
        }
    }

    #[test]
    fn socket_path_prefers_xdg_runtime_dir() {
        let _lock = ENV_LOCK.lock().unwrap();
        let _env = EnvGuard::set(Path::new("/run/user/1234"));
        assert_eq!(socket_path(), PathBuf::from("/run/user/1234/shitty-quick.sock"));
    }

    #[test]
    fn socket_path_falls_back_to_tmp_with_uid() {
        let _lock = ENV_LOCK.lock().unwrap();
        let _env = EnvGuard::unset();
        // SAFETY: pure syscall, as in socket_path.
        let uid = unsafe { libc::getuid() };
        assert_eq!(socket_path(), PathBuf::from(format!("/tmp/shitty-quick-{uid}.sock")));
    }

    #[test]
    fn socket_round_trip_ping_pong_and_err() {
        let path = temp_socket("roundtrip");
        let rt = runtime();
        let seen = Arc::new(Mutex::new(Vec::new()));
        rt.block_on(async {
            // tokio's UnixListener::bind registers with the reactor, so
            // the server must be created inside the runtime context.
            let server = Arc::new(Server::bind_at(path.clone()).unwrap());
            assert_eq!(server.path(), path);
            let recorder = Arc::clone(&seen);
            let srv = Arc::clone(&server);
            tokio::spawn(async move {
                srv.serve(move |cmd| {
                    recorder.lock().unwrap().push(cmd);
                    reply(cmd).to_string()
                })
                .await
            });
            let (read, mut write) = UnixStream::connect(&path).await.unwrap().into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"ping\n").await.unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("pong"));
            // Same connection, second command: the server keeps serving.
            write.write_all(b"toggle\n").await.unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("ok"));
            write.write_all(b"bogus\n").await.unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("err unknown command"));
        });
        // The garbage line never reached the handler.
        assert_eq!(*seen.lock().unwrap(), vec![Command::Ping, Command::Toggle]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dead_socket_file_is_replaced() {
        let path = temp_socket("dead");
        {
            let _dead = std::os::unix::net::UnixListener::bind(&path).unwrap();
        }
        // Premise: the file exists AND nobody answers — a genuinely dead
        // socket, not a missing path (which would not exercise the rule).
        assert!(path.exists());
        assert!(std::os::unix::net::UnixStream::connect(&path).is_err());
        let rt = runtime();
        rt.block_on(async {
            let server = Arc::new(Server::bind_at(path.clone()).unwrap());
            let srv = Arc::clone(&server);
            tokio::spawn(async move { srv.serve(|cmd| reply(cmd).to_string()).await });
            let mut client = UnixStream::connect(&path).await.unwrap();
            client.write_all(b"ping\n").await.unwrap();
            let mut line = String::new();
            BufReader::new(&mut client).read_line(&mut line).await.unwrap();
            assert_eq!(line, "pong\n");
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn live_peer_makes_bind_fail() {
        let path = temp_socket("live");
        let rt = runtime();
        rt.block_on(async {
            let first = Server::bind_at(path.clone()).unwrap();
            let err = match Server::bind_at(path.clone()) {
                Err(err) => err,
                Ok(_) => panic!("bind succeeded despite a live peer"),
            };
            assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
            // The live peer's socket file was not unlinked.
            assert!(path.exists());
            drop(first);
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn toggle_client_round_trip_through_bind() {
        let _lock = ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("shitty-ipc-xdg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _env = EnvGuard::set(&dir);
        let path = socket_path();
        assert_eq!(path, dir.join("shitty-quick.sock"));
        let rt = runtime();
        let answered = rt.block_on(async {
            let server = Arc::new(Server::bind().unwrap());
            let srv = Arc::clone(&server);
            tokio::spawn(async move { srv.serve(|cmd| reply(cmd).to_string()).await });
            toggle_client().await.unwrap()
        });
        assert_eq!(answered, "ok");
        drop(rt);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
