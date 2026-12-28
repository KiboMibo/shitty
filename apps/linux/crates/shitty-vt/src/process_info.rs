//! Process inspection: cwd, name, foreground group, and the git branch
//! of a directory. Git semantics ported from lib/shitty/sidebar_rows.cpp
//! (63-105, 140-195); cwd truncation rejection from process_directory.cpp
//! (44-56).

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::RawFd;
use std::path::{Path, PathBuf};

pub fn process_cwd(pid: i32) -> Option<PathBuf> {
    if pid <= 0 {
        return None;
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use std::ffi::c_void;
        let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
        // Poisoned so a partial answer can never read as a whole one:
        // proc_pidinfo reports failure by returning 0, not a negative.
        std::ptr::write_bytes(
            &mut info as *mut _ as *mut u8,
            0xFF,
            std::mem::size_of::<libc::proc_vnodepathinfo>(),
        );
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
        if libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut info as *mut _ as *mut c_void,
            size,
        ) != size
        {
            return None;
        }
        // libc models vip_path as [[c_char; 32]; 32]; flatten to bytes.
        let path = info.pvi_cdir.vip_path.as_flattened();
        let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        if len == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(path.as_ptr() as *const u8, len);
        Some(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        let link = CString::new(format!("/proc/{pid}/cwd")).ok()?;
        let mut path = [0u8; libc::PATH_MAX as usize];
        // readlink does not terminate; a full buffer is refused rather
        // than passed on truncated.
        let n = unsafe {
            libc::readlink(
                link.as_ptr(),
                path.as_mut_ptr() as *mut libc::c_char,
                path.len() - 1,
            )
        };
        if n <= 0 || n as usize >= path.len() - 1 {
            return None;
        }
        Some(PathBuf::from(OsStr::from_bytes(&path[..n as usize])))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

pub fn process_name(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let mut buf = [0u8; 256];
        let n = libc::proc_name(pid, buf.as_mut_ptr() as *mut std::ffi::c_void, buf.len() as u32);
        if n <= 0 {
            return None;
        }
        let len = (n as usize).min(buf.len());
        let end = buf[..len].iter().position(|&b| b == 0).unwrap_or(len);
        if end == 0 {
            return None;
        }
        Some(String::from_utf8_lossy(&buf[..end]).into_owned())
    }
    #[cfg(target_os = "linux")]
    {
        // comm sits between the first '(' and the LAST ')': the name
        // itself may contain parentheses and spaces.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let open = stat.find('(')?;
        let close = stat.rfind(')')?;
        if close <= open + 1 {
            return None;
        }
        Some(stat[open + 1..close].to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

pub fn foreground_pid(master: RawFd) -> Option<i32> {
    let pgrp = unsafe { libc::tcgetpgrp(master) };
    if pgrp > 0 { Some(pgrp) } else { None }
}

/// ".git" is a directory in an ordinary clone and a *file* in a linked
/// worktree, holding "gitdir: <path>\n". Returns that path, or None when
/// the contents are not a link (or the link is empty).
pub fn git_dir_link(contents: &str) -> Option<&str> {
    let path = contents.strip_prefix("gitdir: ")?;
    let path = path.trim_end_matches(['\n', '\r', ' ']);
    if path.is_empty() { None } else { Some(path) }
}

/// HEAD is "ref: refs/heads/<branch>\n" on a branch and the bare object
/// id when detached. A symbolic ref outside refs/heads/ is shown as
/// written; a detached id is abbreviated to git's own seven characters.
pub fn head_branch(head: &str) -> Option<String> {
    let head = head.trim_end_matches(['\n', '\r', ' ']);
    if let Some(name) = head.strip_prefix("ref: ") {
        let name = name.strip_prefix("refs/heads/").unwrap_or(name);
        if name.is_empty() {
            return None;
        }
        return Some(name.to_string());
    }
    if head.len() >= 7 && head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(head[..7].to_string());
    }
    None
}

/// Walk up from `directory` to the first .git, resolve a worktree link if
/// that is what it turns out to be, and read the branch. None means "no
/// repository above this directory". Absolute paths only: a relative one
/// would answer with a branch belonging to somebody else entirely.
pub fn git_branch(directory: &Path) -> Option<String> {
    if !directory.is_absolute() {
        return None;
    }
    let mut here = directory.to_path_buf();
    loop {
        let dot_git = here.join(".git");
        match std::fs::metadata(&dot_git) {
            Ok(meta) if meta.is_dir() => return read_head(&dot_git),
            Ok(meta) if meta.is_file() => {
                let contents = std::fs::read_to_string(&dot_git).ok()?;
                let link = git_dir_link(&contents)?;
                // Submodules write the link relative to the directory
                // holding it; worktrees write it absolute.
                let git_dir = if link.starts_with('/') {
                    PathBuf::from(link)
                } else {
                    here.join(link)
                };
                return read_head(&git_dir);
            }
            Ok(_) => return None,
            Err(_) => {}
        }
        match here.parent() {
            Some(parent) => here = parent.to_path_buf(),
            None => return None,
        }
    }
}

fn read_head(git_dir: &Path) -> Option<String> {
    let head = git_dir.join("HEAD");
    if !std::fs::metadata(&head).ok()?.is_file() {
        return None;
    }
    let contents = std::fs::read_to_string(&head).ok()?;
    head_branch(&contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("shitty-vt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn git_dir_link_forms() {
        assert_eq!(git_dir_link("gitdir: /x/y\n"), Some("/x/y"));
        assert_eq!(git_dir_link("gitdir: /x/y \r\n"), Some("/x/y"));
        assert_eq!(git_dir_link("gitdir: ../.git/modules/sub\n"), Some("../.git/modules/sub"));
        assert_eq!(git_dir_link("not a link\n"), None);
        assert_eq!(git_dir_link("gitdir: \n"), None);
    }

    #[test]
    fn head_branch_forms() {
        assert_eq!(head_branch("ref: refs/heads/main\n").as_deref(), Some("main"));
        assert_eq!(
            head_branch("ref: refs/heads/feature/x\r\n").as_deref(),
            Some("feature/x")
        );
        // A symbolic ref outside refs/heads/ is shown as written.
        assert_eq!(head_branch("ref: refs/tags/v1\n").as_deref(), Some("refs/tags/v1"));
        let detached = "0123456789abcdef0123456789abcdef01234567\n";
        assert_eq!(head_branch(detached).as_deref(), Some("0123456"));
        assert_eq!(head_branch("012345\n"), None); // too short
        assert_eq!(head_branch("garbage\n"), None);
        assert_eq!(head_branch("ref: \n"), None);
    }

    #[test]
    fn git_branch_walks_up_and_resolves_links() {
        let root = temp_root("git");
        // Premise: no repository above the temp root, or the "no git"
        // assertion below would measure somebody else's .git.
        for ancestor in root.ancestors() {
            assert!(
                !ancestor.join(".git").exists(),
                "temp root sits inside a repository"
            );
        }

        // Ordinary clone: .git directory, found from a nested directory.
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let nested = repo.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(git_branch(&nested).as_deref(), Some("main"));
        assert_eq!(git_branch(&repo).as_deref(), Some("main"));

        // Linked worktree: .git file with an absolute gitdir link.
        let worktree = root.join("worktree");
        std::fs::create_dir_all(&worktree).unwrap();
        let git_dir = root.join("store/worktrees/wt");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_dir.display()),
        )
        .unwrap();
        assert_eq!(git_branch(&worktree).as_deref(), Some("topic"));

        // Submodule: relative link resolved against the holding directory.
        let sub = root.join("repo/sub");
        std::fs::create_dir_all(&sub).unwrap();
        let module_dir = repo.join(".git/modules/sub");
        std::fs::create_dir_all(&module_dir).unwrap();
        std::fs::write(module_dir.join("HEAD"), "ref: refs/heads/submain\n").unwrap();
        std::fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert_eq!(git_branch(&sub).as_deref(), Some("submain"));

        // Detached HEAD abbreviates.
        std::fs::write(
            repo.join(".git/HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        assert_eq!(git_branch(&repo).as_deref(), Some("0123456"));

        // No repository above, and relative paths are refused outright.
        let plain = root.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(git_branch(&plain), None);
        assert_eq!(git_branch(Path::new("relative/dir")), None);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn self_inspection() {
        let pid = std::process::id() as i32;
        assert_eq!(process_cwd(pid), Some(std::env::current_dir().unwrap()));
        assert!(process_name(pid).is_some_and(|name| !name.is_empty()));
        assert_eq!(process_cwd(-1), None);
        assert_eq!(process_name(-1), None);
    }
}
