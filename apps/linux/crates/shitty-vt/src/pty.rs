//! PTY spawn and the session that pumps it: a reader thread feeds the VT
//! core, forwards replies to the child, and publishes snapshots; all
//! embedder input goes through `with_core`, which drains replies the same
//! way. Port of lib/shitty/pty.cpp's spawn/destroy paths.

use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::core::{VtCore, VtEvent};
use crate::snapshot::{SnapshotBuilder, TerminalSnapshot};

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn _NSGetEnviron() -> *mut *mut *mut c_char;
}
#[cfg(not(target_os = "macos"))]
unsafe extern "C" {
    static mut environ: *mut *mut c_char;
}

pub struct PtySpawn {
    /// Program and arguments as given; `None` launches `$SHELL` (or
    /// `/bin/sh`), with a `-` prefixed argv0 when `login`.
    pub program: Option<Vec<String>>,
    pub login: bool,
    pub columns: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
    pub directory: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub version: String,
    pub save_lines: u16,
}

#[derive(Clone, Debug)]
pub enum SessionEvent {
    Damaged,
    Title(String),
    Bell,
    OpenUri(String),
    ClipboardSet { clipboard: i32, bytes: Vec<u8> },
    ResizeRequest { columns: u16, rows: u16 },
    /// Raw waitpid status of the child.
    Exited { status: i32 },
}

pub struct Session {
    core: Arc<Mutex<VtCore>>,
    master: Arc<OwnedFd>,
    child_pid: i32,
    latest: Arc<Mutex<TerminalSnapshot>>,
    builder: Arc<Mutex<SnapshotBuilder>>,
    subscribers: Arc<Mutex<Vec<Sender<SessionEvent>>>>,
    stop: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl Session {
    pub fn spawn(spawn: PtySpawn) -> io::Result<Session> {
        // Everything the child touches is built before the fork: between
        // fork and exec only async-signal-safe calls may run.
        let (program, words) = match &spawn.program {
            Some(words) if !words.is_empty() => (words[0].clone(), words.clone()),
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "empty program",
                ));
            }
            None => {
                let shell = std::env::var("SHELL")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "/bin/sh".to_string());
                let base = shell.rsplit('/').next().unwrap_or(&shell);
                let argv0 = if spawn.login {
                    format!("-{base}")
                } else {
                    base.to_string()
                };
                (shell, vec![argv0])
            }
        };
        let program_c = CString::new(program.as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "program contains NUL"))?;
        let argv_c: Vec<CString> = words
            .iter()
            .map(|w| CString::new(w.as_bytes()))
            .collect::<Result<_, _>>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "argument contains NUL"))?;
        let mut argv_ptrs: Vec<*const c_char> = argv_c.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(std::ptr::null());

        let mut env: BTreeMap<Vec<u8>, Vec<u8>> = std::env::vars_os()
            .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
            .collect();
        env.insert(b"TERM".to_vec(), b"xterm-256color".to_vec());
        env.insert(b"COLORTERM".to_vec(), b"truecolor".to_vec());
        env.insert(b"SHITTY_VERSION".to_vec(), spawn.version.as_bytes().to_vec());
        for (k, v) in &spawn.env {
            env.insert(k.as_bytes().to_vec(), v.as_bytes().to_vec());
        }
        let env_c: Vec<CString> = env
            .iter()
            .map(|(k, v)| {
                let mut pair = k.clone();
                pair.push(b'=');
                pair.extend_from_slice(v);
                CString::new(pair)
            })
            .collect::<Result<_, _>>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "environment contains NUL"))?;
        let mut envp: Vec<*mut c_char> = env_c.iter().map(|s| s.as_ptr() as *mut c_char).collect();
        envp.push(std::ptr::null_mut());

        let directory_c = spawn
            .directory
            .as_ref()
            .map(|d| CString::new(d.as_os_str().as_bytes()))
            .transpose()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "directory contains NUL"))?;
        // The child only writes this prebuilt message; strerror/snprintf
        // are not async-signal-safe.
        let chdir_diag = spawn.directory.as_ref().map(|d| {
            format!("shitty: cannot change directory to {}\n", d.display()).into_bytes()
        });

        let (master, slave_name) = unsafe {
            let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let master = OwnedFd::from_raw_fd(fd);
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
                || libc::grantpt(fd) < 0
                || libc::unlockpt(fd) < 0
            {
                return Err(io::Error::last_os_error());
            }
            let name = libc::ptsname(fd);
            if name.is_null() {
                return Err(io::Error::last_os_error());
            }
            (master, CStr::from_ptr(name).to_owned())
        };
        let slave = unsafe {
            let fd = libc::open(slave_name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(fd)
        };
        // Before the fork, so the child's very first TIOCGWINSZ already
        // answers with the pane it was born into.
        let ws = libc::winsize {
            ws_row: spawn.rows,
            ws_col: spawn.columns,
            ws_xpixel: spawn.pixel_width,
            ws_ypixel: spawn.pixel_height,
        };
        unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCSWINSZ, &ws) };

        let master_raw = master.as_raw_fd();
        let slave_raw = slave.as_raw_fd();
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            return Err(io::Error::last_os_error());
        }
        if pid == 0 {
            // Child: async-signal-safe calls only, every path ends in
            // exec or _exit — no Rust destructor may run here.
            unsafe {
                if libc::setsid() < 0 {
                    child_fail(b"shitty: setsid failed\n");
                }
                if libc::ioctl(slave_raw, libc::TIOCSCTTY as libc::c_ulong, 0) < 0 {
                    child_fail(b"shitty: TIOCSCTTY failed\n");
                }
                libc::close(master_raw);
                for fd in 0..3 {
                    if libc::dup2(slave_raw, fd) != fd {
                        child_fail(b"shitty: dup2 failed\n");
                    }
                }
                if slave_raw > 2 {
                    libc::close(slave_raw);
                }
                let mut term: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(0, &mut term) < 0 {
                    child_fail(b"shitty: tcgetattr failed\n");
                }
                term.c_iflag |= libc::IUTF8;
                if libc::tcsetattr(0, libc::TCSANOW, &term) < 0 {
                    child_fail(b"shitty: tcsetattr failed\n");
                }
                // Non-fatal by design: the shell still starts, and the
                // complaint lands in the terminal the user is looking at.
                if let (Some(dir), Some(diag)) = (&directory_c, &chdir_diag) {
                    if libc::chdir(dir.as_ptr()) < 0 {
                        libc::write(2, diag.as_ptr() as *const c_void, diag.len());
                    }
                }
                // execvp reads environ at call time; swapping the pointer
                // is a plain store, safe between fork and exec. On macOS
                // environ is a macro over _NSGetEnviron(), not a symbol.
                #[cfg(target_os = "macos")]
                {
                    *_NSGetEnviron() = envp.as_ptr() as *mut *mut c_char;
                }
                #[cfg(not(target_os = "macos"))]
                {
                    environ = envp.as_ptr() as *mut *mut c_char;
                }
                libc::execvp(program_c.as_ptr(), argv_ptrs.as_ptr());
                child_fail(b"shitty: execvp failed\n");
            }
        }
        drop(slave);
        // The master stays nonblocking, as in pty.cpp: the reader drains
        // until EAGAIN and writes poll for POLLOUT when the buffer fills.

        let core = VtCore::new(spawn.columns, spawn.rows, spawn.save_lines);
        core.set_cell_pixel_size(spawn.pixel_width, spawn.pixel_height);
        let core = Arc::new(Mutex::new(core));
        let master = Arc::new(master);
        let builder = Arc::new(Mutex::new(SnapshotBuilder::new()));
        let initial = builder.lock().unwrap().build(&core.lock().unwrap());
        let latest = Arc::new(Mutex::new(initial));
        let subscribers: Arc<Mutex<Vec<Sender<SessionEvent>>>> = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));

        let reader = {
            let core = core.clone();
            let master = master.clone();
            let builder = builder.clone();
            let latest = latest.clone();
            let subscribers = subscribers.clone();
            let stop = stop.clone();
            let exited = exited.clone();
            std::thread::Builder::new()
                .name("shitty-vt-reader".into())
                .spawn(move || {
                    reader_loop(pid, &core, &master, &builder, &latest, &subscribers, &stop, &exited)
                })?
        };

        Ok(Session {
            core,
            master,
            child_pid: pid,
            latest,
            builder,
            subscribers,
            stop,
            exited,
            reader: Some(reader),
        })
    }

    /// Run `f` against the core, then drain replies into the pty and
    /// republish the snapshot when the grid moved. All input goes here.
    pub fn with_core<R>(&self, f: impl FnOnce(&mut VtCore) -> R) -> R {
        let (result, moved) = {
            let mut core = self.core.lock().unwrap();
            let before = core.grid_generation();
            let result = f(&mut core);
            (result, core.grid_generation() != before)
        };
        drain_and_publish(
            &self.core,
            &self.master,
            &self.builder,
            &self.latest,
            &self.subscribers,
        );
        if moved {
            broadcast(&self.subscribers, SessionEvent::Damaged);
        }
        result
    }

    pub fn write_input(&self, bytes: &[u8]) {
        write_all(self.master.as_raw_fd(), bytes);
    }

    pub fn resize(&self, columns: u16, rows: u16, pixel_width: u16, pixel_height: u16) {
        let ws = libc::winsize {
            ws_row: rows,
            ws_col: columns,
            ws_xpixel: pixel_width,
            ws_ypixel: pixel_height,
        };
        unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &ws) };
        self.with_core(|vt| vt.resize(columns, rows));
    }

    pub fn snapshot(&self) -> TerminalSnapshot {
        self.latest.lock().unwrap().clone()
    }

    pub fn subscribe(&self) -> Receiver<SessionEvent> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.subscribers.lock().unwrap().push(tx);
        rx
    }

    pub fn child_pid(&self) -> i32 {
        self.child_pid
    }

    pub fn foreground_pid(&self) -> Option<i32> {
        crate::process_info::foreground_pid(self.master.as_raw_fd())
    }

    /// Signal both the session group and the child, as pty.cpp's destroy
    /// does: the child called setsid(), so its pid is also the group.
    pub fn kill(&self, signal: i32) {
        unsafe {
            libc::kill(-self.child_pid, signal);
            libc::kill(self.child_pid, signal);
        }
    }

    pub fn is_alive(&self) -> bool {
        // Non-reaping: the reader thread is the sole reaper. A waitpid here
        // would consume the exit status and race the reader's own waitpid,
        // leaving Exited unbroadcast and the loop spinning on POLLHUP.
        !self.exited.load(Ordering::Relaxed)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // SIGHUP both, then reap; the reader may have reaped already.
        unsafe {
            libc::kill(-self.child_pid, libc::SIGHUP);
            libc::kill(self.child_pid, libc::SIGHUP);
            let mut status = 0;
            libc::waitpid(self.child_pid, &mut status, 0);
        }
    }
}

unsafe fn child_fail(message: &[u8]) -> ! {
    unsafe {
        libc::write(2, message.as_ptr() as *const c_void, message.len());
        libc::_exit(127);
    }
}

fn errno() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn write_all(fd: RawFd, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let n = unsafe { libc::write(fd, bytes.as_ptr() as *const c_void, bytes.len()) };
        if n > 0 {
            bytes = &bytes[n as usize..];
            continue;
        }
        let e = errno();
        if e == libc::EINTR {
            continue;
        }
        if e == libc::EAGAIN || e == libc::EWOULDBLOCK {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            if unsafe { libc::poll(&mut pfd, 1, 1000) } <= 0 {
                break;
            }
            continue;
        }
        break; // EIO/EPIPE: the child is gone
    }
}

/// Read whatever the pty holds into the core. Returns whether bytes were
/// fed. The master is nonblocking, so EAGAIN ends the drain.
fn drain_read(fd: RawFd, buf: &mut [u8], core: &Mutex<VtCore>) -> bool {
    let mut fed = false;
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
        if n > 0 {
            core.lock().unwrap().feed(&buf[..n as usize]);
            fed = true;
            if (n as usize) < buf.len() {
                break;
            }
        } else if n == 0 {
            break; // EOF
        } else {
            let e = errno();
            if e == libc::EINTR {
                continue;
            }
            break; // EAGAIN, or EIO once the child is gone
        }
    }
    fed
}

/// Drain replies into the pty, forward events, rebuild and store the
/// snapshot. Returns whether the published grid generation moved.
fn drain_and_publish(
    core: &Mutex<VtCore>,
    master: &OwnedFd,
    builder: &Mutex<SnapshotBuilder>,
    latest: &Mutex<TerminalSnapshot>,
    subscribers: &Mutex<Vec<Sender<SessionEvent>>>,
) -> bool {
    let core = core.lock().unwrap();
    let replies = core.take_replies();
    if !replies.is_empty() {
        write_all(master.as_raw_fd(), &replies);
    }
    let events = core.take_events();
    let snapshot = builder.lock().unwrap().build(&core);
    let moved = {
        let mut latest = latest.lock().unwrap();
        let moved = snapshot.grid_generation != latest.grid_generation;
        *latest = snapshot;
        moved
    };
    drop(core);
    for event in events {
        let event = match event {
            VtEvent::TitleChanged(t) => SessionEvent::Title(t),
            VtEvent::Bell => SessionEvent::Bell,
            VtEvent::OpenUri(u) => SessionEvent::OpenUri(u),
            VtEvent::ClipboardSet { clipboard, bytes } => {
                SessionEvent::ClipboardSet { clipboard, bytes }
            }
            VtEvent::ResizeRequest { columns, rows } => {
                SessionEvent::ResizeRequest { columns, rows }
            }
            VtEvent::Damaged => continue, // the caller broadcasts Damaged
        };
        broadcast(subscribers, event);
    }
    moved
}

fn broadcast(subscribers: &Mutex<Vec<Sender<SessionEvent>>>, event: SessionEvent) {
    subscribers
        .lock()
        .unwrap()
        .retain(|tx| tx.send(event.clone()).is_ok());
}

fn reader_loop(
    pid: i32,
    core: &Mutex<VtCore>,
    master: &OwnedFd,
    builder: &Mutex<SnapshotBuilder>,
    latest: &Mutex<TerminalSnapshot>,
    subscribers: &Mutex<Vec<Sender<SessionEvent>>>,
    stop: &AtomicBool,
    exited_flag: &AtomicBool,
) {
    let fd = master.as_raw_fd();
    let mut buf = vec![0u8; 65536];
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        pfd.revents = 0;
        let ready = unsafe { libc::poll(&mut pfd, 1, 100) };
        if ready < 0 {
            if errno() == libc::EINTR {
                continue;
            }
            break;
        }
        let mut activity = false;
        if ready > 0 && pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            activity = drain_read(fd, &mut buf, core);
        }
        let mut status = 0;
        let exited = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) == pid };
        if exited {
            // Whatever the child left in the pty still belongs to the grid.
            drain_read(fd, &mut buf, core);
        }
        if activity || exited {
            drain_and_publish(core, master, builder, latest, subscribers);
            broadcast(subscribers, SessionEvent::Damaged);
        }
        if exited {
            exited_flag.store(true, Ordering::Relaxed);
            broadcast(subscribers, SessionEvent::Exited { status });
            break;
        }
    }
}
