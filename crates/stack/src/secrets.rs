use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use base64::Engine as _;

use crate::StackError;

/// Create `path` with 32 random bytes, base64, mode 0600 (its folder 0700),
/// unless it exists. Returns whether it was created. Never prints the value.
pub fn ensure_secret(path: &Path) -> Result<bool, StackError> {
    let io = |source| StackError::Io {
        path: path.to_path_buf(),
        source,
    };
    if path.exists() {
        return Ok(false);
    }
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
        && !dir.exists()
    {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io)?;
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io(std::io::Error::other(e.to_string())))?;
    let value = base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(io)?;
    // A failed write must not leave an empty or truncated secret behind: it
    // would be kept forever and hand pa a bad passphrase.
    if let Err(e) = f.write_all(value.as_bytes()).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(path);
        return Err(io(e));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_new_secret_is_random_owner_only_and_not_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("secrets/k");
        assert!(ensure_secret(&p).unwrap());
        let first = std::fs::read_to_string(&p).unwrap();
        assert_eq!(first.len(), 44, "32 bytes, base64");
        assert!(!first.ends_with('\n'));
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = std::fs::metadata(d.path().join("secrets"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert!(!ensure_secret(&p).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), first);
        let q = d.path().join("secrets/other");
        ensure_secret(&q).unwrap();
        assert_ne!(std::fs::read_to_string(&q).unwrap(), first);
    }
}
