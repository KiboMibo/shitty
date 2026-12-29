//! Zsh shell integration (port of `lib/shitty/shell_integration.cpp`): embed
//! the OSC 133 / OSC 7701 scripts into a private per-user directory and return
//! the environment that points zsh at them. The prompt editor
//! (`VtCore::select_command_line` / `command_line_undo`) depends on this.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use shitty_config::atomic::atomic_write;

const ZSHENV: &str = include_str!("../../../../../lib/shitty/shell/zsh/.zshenv");
const INTEGRATION: &str = include_str!("../../../../../lib/shitty/shell/zsh/integration.zsh");

/// The installed script directory and the additions for `PtySpawn.env`.
pub struct Integration {
    pub dir: PathBuf,
    pub env: Vec<(String, String)>,
}

/// One directory level, made for this user alone or found to be one: a real
/// directory (`lstat`, so a planted symlink is not one), owned by `uid`, that
/// nobody else can write into. Port of `ownDirectory`.
fn own_directory(path: &Path, uid: u32) -> bool {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe {
        if libc::mkdir(c.as_ptr(), 0o700) != 0
            && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST)
        {
            return false;
        }
        let mut info: libc::stat = std::mem::zeroed();
        if libc::lstat(c.as_ptr(), &mut info) != 0
            || (info.st_mode & libc::S_IFMT) != libc::S_IFDIR
            || info.st_uid != uid
        {
            return false;
        }
        if (info.st_mode & 0o077) != 0 && libc::chmod(c.as_ptr(), 0o700) != 0 {
            return false;
        }
    }
    true
}

/// Install the zsh integration under `root` (the resolved `$TMPDIR|/tmp` base,
/// passed by the caller so tests can inject one). `None` when disabled, the
/// shell is not zsh, or any level fails the ownership/symlink guard: the
/// ordinary shell runs and no environment is added.
pub fn install(
    root: &Path,
    enabled: bool,
    shell: &str,
    uid: u32,
    user_zdotdir: Option<&str>,
) -> Option<Integration> {
    if !enabled || root.as_os_str().is_empty() {
        return None;
    }
    // A login shell arrives as `-zsh`; compare the basename after one `-`.
    let base = shell.rsplit('/').next().unwrap_or("");
    if base.strip_prefix('-').unwrap_or(base) != "zsh" {
        return None;
    }
    let parent = root.join(format!("shitty-shell-{uid}"));
    let dir = parent.join("zsh");
    let dir_str = dir.to_str()?.to_owned();
    // Every level from the one past the root down (shell_integration.cpp):
    // the root itself is shared (`/tmp`) and not ours to claim.
    if !own_directory(&parent, uid) || !own_directory(&dir, uid) {
        return None;
    }
    // atomic_write: mkstemp beside the target (O_EXCL, so a symlink at the
    // final component fails), fchmod 0600, fsync, rename — a shell starting
    // at the same moment reads either the old script or the new one.
    atomic_write(&dir.join(".zshenv"), ZSHENV.as_bytes()).ok()?;
    atomic_write(&dir.join("integration.zsh"), INTEGRATION.as_bytes()).ok()?;
    let mut env = vec![("ZDOTDIR".to_owned(), dir_str)];
    if let Some(user) = user_zdotdir {
        env.push(("TERMINAL_ZDOTDIR".to_owned(), user.to_owned()));
    }
    Some(Integration { dir, env })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// Unique temp root per test, removed on drop. The guard never checks the
    /// root itself, so its ownership is irrelevant to the fixture.
    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("shitty-si-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Root(p)
        }

        fn level(&self, uid: u32) -> PathBuf {
            self.0.join(format!("shitty-shell-{uid}"))
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn uid() -> u32 {
        unsafe { libc::getuid() }
    }

    fn mode(p: &Path) -> u32 {
        std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn writes_both_scripts_0600_and_zdotdir_only() {
        // Premises: the embedded scripts are real and distinct, and the
        // fixture starts empty — a vacuous write fails here, not silently.
        assert!(ZSHENV.contains("TERMINAL_ZDOTDIR"));
        assert!(INTEGRATION.contains("7701"));
        assert_ne!(ZSHENV, INTEGRATION);
        let root = Root::new();
        let u = uid();
        assert!(!root.level(u).exists());

        let got = install(&root.0, true, "/bin/zsh", u, None).unwrap();
        assert_eq!(got.dir, root.level(u).join("zsh"));
        assert_eq!(std::fs::read(got.dir.join(".zshenv")).unwrap(), ZSHENV.as_bytes());
        assert_eq!(
            std::fs::read(got.dir.join("integration.zsh")).unwrap(),
            INTEGRATION.as_bytes()
        );
        assert_eq!(mode(&got.dir.join(".zshenv")), 0o600);
        assert_eq!(mode(&got.dir.join("integration.zsh")), 0o600);
        assert_eq!(mode(&got.dir), 0o700);
        assert_eq!(mode(&root.level(u)), 0o700);
        assert_eq!(
            got.env,
            vec![("ZDOTDIR".to_owned(), got.dir.to_str().unwrap().to_owned())]
        );
    }

    #[test]
    fn terminal_zdotdir_only_when_the_user_had_one() {
        let root = Root::new();
        let u = uid();
        let with = install(&root.0, true, "zsh", u, Some("/home/u/.zsh")).unwrap();
        assert_eq!(
            with.env,
            vec![
                ("ZDOTDIR".to_owned(), with.dir.to_str().unwrap().to_owned()),
                ("TERMINAL_ZDOTDIR".to_owned(), "/home/u/.zsh".to_owned()),
            ]
        );
        // An empty-but-present ZDOTDIR is still "had one" (C++ getenv != null).
        let empty = install(&root.0, true, "zsh", u, Some("")).unwrap();
        assert_eq!(empty.env[1], ("TERMINAL_ZDOTDIR".to_owned(), String::new()));
        let without = install(&root.0, true, "zsh", u, None).unwrap();
        assert_eq!(without.env.len(), 1);
        assert_eq!(without.env[0].0, "ZDOTDIR");
    }

    #[test]
    fn disabled_or_non_zsh_writes_nothing() {
        let root = Root::new();
        let u = uid();
        assert!(install(&root.0, true, "/bin/bash", u, None).is_none());
        assert!(install(&root.0, false, "/bin/zsh", u, None).is_none());
        assert!(install(&root.0, true, "", u, None).is_none());
        assert!(!root.level(u).exists());
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 0);
    }

    #[test]
    fn leading_dash_login_shell_is_zsh() {
        let root = Root::new();
        let u = uid();
        for shell in ["-zsh", "/usr/bin/-zsh", "zsh"] {
            let got = install(&root.0, true, shell, u, None).unwrap();
            assert!(got.dir.join(".zshenv").is_file());
        }
        // One leading dash only, and the basename must be exactly zsh.
        assert!(install(&root.0, true, "--zsh", u, None).is_none());
        assert!(install(&root.0, true, "/bin/zshx", u, None).is_none());
    }

    #[test]
    fn symlinked_level_is_refused() {
        let root = Root::new();
        let u = uid();
        let elsewhere = root.0.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let link = root.level(u);
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        // Premise: the level really is a symlink to a real directory, so a
        // stat-following guard would wrongly accept it.
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(elsewhere.is_dir());

        assert!(install(&root.0, true, "zsh", u, None).is_none());
        assert!(!elsewhere.join("zsh").exists());
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    }

    #[test]
    fn level_owned_by_another_uid_is_refused() {
        let root = Root::new();
        let real = uid();
        let foreign = real + 1;
        assert_ne!(real, foreign);
        assert!(install(&root.0, true, "zsh", foreign, None).is_none());
        // Premise: the refusal is ownership, not a failed mkdir — the level
        // was created and is ours, which is exactly why `foreign` is rejected.
        let level = root.level(foreign);
        let md = std::fs::symlink_metadata(&level).unwrap();
        assert!(md.is_dir());
        assert_eq!(md.uid(), real);
        assert_ne!(md.uid(), foreign);
        assert!(!level.join("zsh").exists());
    }

    #[test]
    fn second_install_is_idempotent() {
        let root = Root::new();
        let u = uid();
        let first = install(&root.0, true, "zsh", u, Some("/u/zsh")).unwrap();
        let second = install(&root.0, true, "zsh", u, Some("/u/zsh")).unwrap();
        assert_eq!(second.dir, first.dir);
        assert_eq!(second.env, first.env);
        assert_eq!(std::fs::read(second.dir.join(".zshenv")).unwrap(), ZSHENV.as_bytes());
        assert_eq!(
            std::fs::read(second.dir.join("integration.zsh")).unwrap(),
            INTEGRATION.as_bytes()
        );
        assert_eq!(mode(&second.dir.join(".zshenv")), 0o600);
        assert_eq!(mode(&second.dir.join("integration.zsh")), 0o600);
        // No temp litter: exactly the two scripts remain.
        assert_eq!(std::fs::read_dir(&second.dir).unwrap().count(), 2);
    }

    #[test]
    fn loose_existing_level_is_tightened_to_0700() {
        let root = Root::new();
        let u = uid();
        let level = root.level(u);
        std::fs::create_dir(&level).unwrap();
        std::fs::set_permissions(&level, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(mode(&level), 0o755); // premise: group/other bits present
        let got = install(&root.0, true, "zsh", u, None).unwrap();
        assert_eq!(mode(&level), 0o700);
        assert_eq!(mode(&got.dir), 0o700);
    }
}
