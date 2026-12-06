//! Filesystem helpers that keep the email private while it is being rendered.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use tempfile::TempDir;

use crate::error::{Error, Result};

/// A temp dir only the current user can enter (0700 on Unix).
pub fn private_tempdir(prefix: &str) -> Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    Ok(builder.tempdir()?)
}

/// Write a file readable only by the current user (0600 on Unix).
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)?.write_all(data)?;
    Ok(())
}

/// Create or empty a file that only the current user can read, and return it
/// open for writing. On Unix the mode is 0600 before anything is written, also
/// when the file was already there with a wider mode, and a symlink at `path`
/// is not followed.
pub fn create_private_file(path: &Path) -> Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // `mode` only applies to a new file. One left by an earlier run keeps
        // its old mode until this, and one owned by somebody else fails here.
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// Refuse to write through a symlink, so a planted link cannot redirect output.
pub fn reject_symlink(path: &Path) -> Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(Error::Io(std::io::Error::other(format!(
            "refusing to write through symlink: {}",
            path.display()
        ))));
    }
    Ok(())
}

/// On Unix, mode 0600 so other users on a shared machine cannot read the file.
pub fn set_owner_only(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// True when `dest` is a direct child of `dir` after resolving symlinks.
///
/// `verify --extract` and `--extract-attachments` both use this so a joined
/// path cannot leave the directory the caller named.
pub fn path_stays_in_dir(dir: &Path, dest: &Path) -> bool {
    let Ok(dir) = dir.canonicalize() else {
        return false;
    };
    let Some(parent) = dest.parent() else {
        return false;
    };
    parent.canonicalize().is_ok_and(|parent| parent == dir)
}

/// Write an output file, refusing symlinks at the destination.
///
/// On Unix the file is mode 0600, including when an existing file is replaced.
/// Extracted attachments use [`write_exclusive`] and are not replaced.
pub fn write_output(path: &Path, data: &[u8]) -> Result<()> {
    reject_symlink(path)?;
    write_private(path, data)?;
    set_owner_only(path)?;
    Ok(())
}

/// Create a new file as mode 0600. An existing file or a symlink is left as it is.
pub fn write_exclusive(path: &Path, data: &[u8]) -> Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(Error::Io(std::io::Error::other(format!(
                "refusing to write through symlink: {}",
                path.display()
            ))));
        }
        return Err(Error::Io(std::io::Error::other(format!(
            "refusing to overwrite {}",
            path.display()
        ))));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
        // The metadata check above is racy; O_NOFOLLOW covers the gap.
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = match opts.open(path) {
        Ok(file) => file,
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err(Error::Io(std::io::Error::other(format!(
                "refusing to write through symlink: {}",
                path.display()
            ))));
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(Error::Io(std::io::Error::other(format!(
                "refusing to overwrite {}",
                path.display()
            ))));
        }
        Err(e) => return Err(e.into()),
    };
    file.write_all(data)?;
    // mode() on open is masked by umask. Force 0600, same as write_output.
    set_owner_only(path)?;
    Ok(())
}

fn io_other(msg: String) -> Error {
    Error::Io(std::io::Error::other(msg))
}

/// Create every missing directory in `path`.
///
/// `..` is refused. A symlink that is the directory itself, or the parent of a
/// directory this call would create, is refused, so a planted link cannot redirect
/// the new directory. A symlink already above that (macOS `/var` → `/private/var`,
/// or `/tmp`) is left alone: temp files live under it, and the final component is
/// still a real directory.
pub fn create_dir_all_nofollow(path: &Path) -> Result<()> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(io_other(format!(
            "refusing to create a directory via ..: {}",
            path.display()
        )));
    }
    let parts: Vec<Component<'_>> = path.components().collect();
    let mut cur = PathBuf::new();
    for (i, component) in parts.iter().copied().enumerate() {
        match component {
            Component::Prefix(prefix) => {
                cur.push(prefix.as_os_str());
                continue;
            }
            Component::RootDir => {
                cur.push(component);
                continue;
            }
            Component::CurDir => continue,
            Component::ParentDir => unreachable!("rejected above"),
            Component::Normal(part) => cur.push(part),
        }
        if cur.as_os_str().is_empty() {
            continue;
        }
        let last = !parts[i + 1..]
            .iter()
            .any(|c| matches!(c, Component::Normal(_)));
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() && last => {
                return Err(io_other(format!(
                    "refusing to follow symlink: {}",
                    cur.display()
                )));
            }
            Ok(meta) if meta.file_type().is_symlink() => {}
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(io_other(format!("not a directory: {}", cur.display())));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(parent) = cur.parent()
                    && let Ok(parent_meta) = std::fs::symlink_metadata(parent)
                    && parent_meta.file_type().is_symlink()
                {
                    return Err(io_other(format!(
                        "refusing to follow symlink: {}",
                        parent.display()
                    )));
                }
                std::fs::create_dir(&cur)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Create `path` as a directory, mode 0700 when this call creates it.
///
/// An existing real directory is used as-is (its mode is left alone). A symlink
/// is refused even when it points at a directory.
pub fn create_private_dir(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(io_other(format!(
                "refusing to follow symlink: {}",
                path.display()
            )));
        }
        Ok(meta) if meta.is_dir() => return Ok(()),
        Ok(_) => {
            return Err(io_other(format!("not a directory: {}", path.display())));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        create_dir_all_nofollow(parent)?;
    }
    std::fs::create_dir(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn tempdir_and_file_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_tempdir("doteml-test-").unwrap();
        assert_eq!(
            std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let file = dir.path().join("f");
        write_private(&file, b"x").unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn private_file_is_owner_only_before_anything_is_written() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

        let fresh = dir.path().join("fresh.tmp");
        let file = create_private_file(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o600);
        drop(file);

        // Left behind by an earlier run with a wider mode: narrowed and emptied.
        let stale = dir.path().join("stale.tmp");
        std::fs::write(&stale, b"old contents").unwrap();
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o644)).unwrap();
        let file = create_private_file(&stale).unwrap();
        assert_eq!(mode(&stale), 0o600);
        assert_eq!(std::fs::metadata(&stale).unwrap().len(), 0);
        drop(file);

        let target = dir.path().join("target");
        std::fs::write(&target, b"keep").unwrap();
        let link = dir.path().join("link.tmp");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(create_private_file(&link).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn output_refuses_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, b"keep").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(write_output(&link, b"clobber").is_err());
        assert!(write_exclusive(&link, b"clobber").is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn output_is_owner_only_even_when_replacing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out.html");
        write_output(&file, b"secret").unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_output(&file, b"secret2").unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"secret2");
    }

    #[test]
    fn exclusive_write_does_not_replace_a_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        write_exclusive(&path, b"first").unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(write_exclusive(&path, b"second").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
    }

    #[test]
    fn create_dir_refuses_dotdot_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let err = create_dir_all_nofollow(&dir.path().join("a").join("..").join("b")).unwrap_err();
        assert!(err.to_string().contains(".."), "{err}");
        assert!(!dir.path().join("a").exists());

        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = create_dir_all_nofollow(&link.join("child")).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(!real.join("child").exists());

        let created = dir.path().join("fresh").join("leaf");
        create_private_dir(&created).unwrap();
        assert_eq!(
            std::fs::metadata(&created).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}
