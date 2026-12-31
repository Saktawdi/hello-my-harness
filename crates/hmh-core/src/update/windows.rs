use super::guard_target;
use crate::{Code, Error, Result, registry};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Never remove the fallback during a swap, or when recovery is still needed.
pub fn cleanup_old_binary(exe: &Path) {
    let old = sibling(exe, ".old");
    if guard_target(exe).is_ok()
        && matches!(registry::present(&sibling(exe, ".new")), Ok(false))
        && guard_target(&old).is_ok()
    {
        let _ = fs::remove_file(old);
    }
}

pub(super) fn replace(file: NamedTempFile, exe: &Path) -> Result<()> {
    let new = sibling(exe, ".new");
    let old = sibling(exe, ".old");
    for path in [&new, &old] {
        registry::guard(path)?;
        if registry::present(path)? {
            return Err(Code::ErrConflict.into());
        }
    }
    // Reserve .new without clobbering another invocation's download.
    file.persist_noclobber(&new)
        .map_err(|e| match e.error.kind() {
            ErrorKind::AlreadyExists => Error::from(Code::ErrConflict),
            _ => e.error.into(),
        })?;
    let result = swap(exe, &old, &new);
    if result.is_err() && guard_target(&new).is_ok() {
        let _ = fs::remove_file(new);
    }
    result
}

fn swap(exe: &Path, old: &Path, new: &Path) -> Result<()> {
    guard_target(exe)?;
    guard_target(new)?;
    if registry::present(old)? {
        return Err(Code::ErrConflict.into());
    }
    fs::rename(exe, old)?;
    if let Err(e) = fs::rename(new, exe) {
        // Preserve .old for manual recovery if the original path was taken.
        if matches!(registry::present(exe), Ok(false)) && guard_target(old).is_ok() {
            let _ = fs::rename(old, exe);
        }
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn locked_new_file_causes_rollback_after_moving_the_live_file() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("hmh.exe");
        let old = sibling(&exe, ".old");
        let new = sibling(&exe, ".new");
        fs::write(&exe, "original").unwrap();
        fs::write(&new, "verified").unwrap();
        let lock = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&new)
            .unwrap();
        assert_eq!(swap(&exe, &old, &new).unwrap_err().code, Code::ErrIo);
        assert_eq!(fs::read(&exe).unwrap(), b"original");
        assert!(!old.exists());
        // A failed swap restores a usable original and permits a clean retry.
        drop(lock);
        swap(&exe, &old, &new).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"verified");
        assert_eq!(fs::read(&old).unwrap(), b"original");
        cleanup_old_binary(&exe);
        assert!(!old.exists());
    }

    #[test]
    fn recovery_copy_is_never_cleaned_up_without_a_live_binary() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("hmh.exe");
        let old = sibling(&exe, ".old");
        fs::write(&old, b"original").unwrap();
        cleanup_old_binary(&exe);
        assert_eq!(fs::read(old).unwrap(), b"original");
    }

    #[test]
    fn conflict_and_first_rename_failure_preserve_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("hmh.exe");
        let new = sibling(&exe, ".new");
        let old = sibling(&exe, ".old");
        let attempt = || {
            replace(NamedTempFile::new_in(dir.path()).unwrap(), &exe)
                .unwrap_err()
                .code
        };
        fs::write(&exe, "original").unwrap();
        fs::write(&new, "other").unwrap();
        assert_eq!(attempt(), Code::ErrConflict);
        assert_eq!(fs::read(&new).unwrap(), b"other");
        fs::remove_file(&new).unwrap();
        fs::write(&old, "busy").unwrap();
        let lock = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&old)
            .unwrap();
        cleanup_old_binary(&exe);
        assert_eq!(attempt(), Code::ErrConflict);
        drop(lock);
        cleanup_old_binary(&exe);
        assert!(!old.exists());
        let _lock = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&exe)
            .unwrap();
        assert_eq!(attempt(), Code::ErrIo);
        assert!(!new.exists());
        assert_eq!(fs::read(exe).unwrap(), b"original");
    }
}
