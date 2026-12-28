//! Atomic file replacement, ported from `lib/shitty/bookmarks.cpp:414-457`
//! (`writeWhole`): mkdir every parent 0755, `mkstemp` beside the target,
//! `fchmod` 0600, write, `fsync`, close, `rename`; `unlink` the temp on
//! every failure path.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

fn make_parents(path: &Path) -> io::Result<()> {
    let bytes = path.as_os_str().as_bytes();
    for at in 1..bytes.len() {
        if bytes[at] != b'/' {
            continue;
        }
        let dir = CString::new(&bytes[..at]).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL in path"))?;
        if unsafe { libc::mkdir(dir.as_ptr(), 0o755) } < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EEXIST) {
                return Err(err);
            }
        }
    }
    Ok(())
}

/// Write `content` to `path` atomically. The file lands 0600 regardless of
/// umask; a symlink at the final component fails (mkstemp is O_EXCL).
pub fn atomic_write(path: &Path, content: &[u8]) -> io::Result<()> {
    make_parents(path)?;

    let mut template = path.as_os_str().as_bytes().to_vec();
    template.extend_from_slice(b".tmp.XXXXXX");
    let template = CString::new(template).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL in path"))?;
    let bytes = template.as_bytes_with_nul();
    let mut buf = bytes.to_vec();
    let fd = unsafe { libc::mkstemp(buf.as_mut_ptr() as *mut libc::c_char) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // The temp name mkstemp wrote back into the buffer.
    let tmp = CString::new(buf.split(|&c| c == 0).next().unwrap_or(&buf)).unwrap();

    let result = (|| -> io::Result<()> {
        if unsafe { libc::fchmod(fd, 0o600) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut off = 0;
        while off < content.len() {
            let n = unsafe {
                libc::write(fd, content[off..].as_ptr() as *const libc::c_void, content.len() - off)
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(err);
            }
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "short write"));
            }
            off += n as usize;
        }
        if unsafe { libc::fsync(fd) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();

    let closed = unsafe { libc::close(fd) };
    if result.is_err() || closed < 0 {
        unsafe { libc::unlink(tmp.as_ptr()) };
        return Err(result.err().unwrap_or_else(io::Error::last_os_error));
    }

    let target = CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL in path"))?;
    if unsafe { libc::rename(tmp.as_ptr(), target.as_ptr()) } < 0 {
        let err = io::Error::last_os_error();
        unsafe { libc::unlink(tmp.as_ptr()) };
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces_atomically() {
        let dir = std::env::temp_dir().join(format!("shitty-atomic-{}", std::process::id()));
        let nested = dir.join("a/b");
        let path = nested.join("file.toml");
        atomic_write(&path, b"first").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        atomic_write(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        // No stray temp files left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&nested)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        let meta = std::fs::metadata(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
