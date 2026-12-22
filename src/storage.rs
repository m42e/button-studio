use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

/// Replace a file only once its new contents are completely written, so an interrupted save or a
/// full disk cannot destroy the previous version.
///
/// Falls back to writing in place where a sibling temporary file is not allowed, for example when
/// a sandbox grants access to the chosen file but not to its folder.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    // Write through symbolic links instead of replacing them.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let permissions = fs::metadata(&target).ok().map(|data| data.permissions());
    if permissions.as_ref().is_some_and(|value| value.readonly()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    let Some(name) = target.file_name() else {
        return fs::write(&target, bytes);
    };
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let temporary = target.with_file_name(temporary_name);
    let Ok(mut file) = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
    else {
        return fs::write(&target, bytes);
    };

    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| permissions.map_or(Ok(()), |value| file.set_permissions(value)));
    drop(file);
    let result = result.and_then(|()| fs::rename(&temporary, &target));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_contents_without_leaving_temporary_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("design.buttonstudio");
        write_file(&path, b"first version").unwrap();
        write_file(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        assert!(write_file(&directory.path().join("missing/design"), b"x").is_err());
    }

    #[test]
    fn refuses_to_replace_a_read_only_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("design.buttonstudio");
        fs::write(&path, b"keep").unwrap();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        assert!(write_file(&path, b"replace").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        fs::set_permissions(&path, original).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn keeps_symbolic_links_and_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target");
        let link = directory.path().join("link");
        fs::write(&target, b"old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&target, &link).unwrap();
        write_file(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}
