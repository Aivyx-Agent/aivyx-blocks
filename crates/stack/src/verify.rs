use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::StackError;
use crate::files::{FileReport, FileState};

pub fn sha256_file(path: &Path) -> Result<String, StackError> {
    let io = |source| StackError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut f = std::fs::File::open(path).map_err(io)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Verified {
    path: PathBuf,
    size: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
    sha256: String,
}

/// Files already hashed: skipped while their size and mtime still match.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct VerifyCache {
    #[serde(default)]
    file: Vec<Verified>,
}

fn mtime(meta: &std::fs::Metadata) -> (u64, u32) {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0))
}

impl VerifyCache {
    /// A missing or unreadable cache is an empty one (it is only a cache).
    pub fn load(path: &Path) -> VerifyCache {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.file.is_empty()
    }

    pub fn is_verified(&self, path: &Path, meta: &std::fs::Metadata, sha256: &str) -> bool {
        let (s, n) = mtime(meta);
        self.file.iter().any(|v| {
            v.path == path
                && v.size == meta.len()
                && v.mtime_secs == s
                && v.mtime_nanos == n
                && v.sha256 == sha256
        })
    }

    pub fn record(&mut self, path: &Path, meta: &std::fs::Metadata, sha256: &str) {
        self.file.retain(|v| v.path != path);
        let (mtime_secs, mtime_nanos) = mtime(meta);
        self.file.push(Verified {
            path: path.to_path_buf(),
            size: meta.len(),
            mtime_secs,
            mtime_nanos,
            sha256: sha256.to_string(),
        });
    }

    pub fn save(&self, path: &Path) -> Result<(), StackError> {
        let io = |source| StackError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let text = toml::to_string(self).expect("the cache serializes");
        std::fs::write(path, text).map_err(io)
    }
}

/// `$XDG_CACHE_HOME/aivyx/stack-verified.toml` (absolute only), else
/// `$HOME/.cache/aivyx/stack-verified.toml`.
pub fn cache_file_from(
    xdg_cache_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    let base = match xdg_cache_home.map(PathBuf::from) {
        Some(x) if x.is_absolute() => x,
        _ => PathBuf::from(home?).join(".cache"),
    };
    Some(base.join("aivyx").join("stack-verified.toml"))
}

/// Hash each present file (skipping cached ones unless `full`); a match is
/// recorded in the cache, a mismatch is an error. Missing and wrong-size
/// files are reported as such without hashing.
pub fn verify(
    reports: &[FileReport],
    cache: &mut VerifyCache,
    full: bool,
) -> Vec<(PathBuf, Result<(), StackError>)> {
    reports
        .iter()
        .map(|r| {
            let result = match r.state {
                FileState::Missing => Err(StackError::MissingFiles {
                    list: vec![format!("  {}: missing", r.file.name)],
                }),
                FileState::WrongSize { actual } => Err(StackError::MissingFiles {
                    list: vec![format!(
                        "  {}: {actual} bytes, expected {}",
                        r.path.display(),
                        r.file.size.unwrap_or(0)
                    )],
                }),
                FileState::Present => (|| {
                    let meta = std::fs::metadata(&r.path).map_err(|source| StackError::Io {
                        path: r.path.clone(),
                        source,
                    })?;
                    if !full && cache.is_verified(&r.path, &meta, &r.file.sha256) {
                        return Ok(());
                    }
                    let actual = sha256_file(&r.path)?;
                    if actual != r.file.sha256 {
                        return Err(StackError::HashMismatch {
                            path: r.path.clone(),
                            expected: r.file.sha256.clone(),
                            actual,
                        });
                    }
                    cache.record(&r.path, &meta, &r.file.sha256);
                    Ok(())
                })(),
            };
            (r.path.clone(), result)
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_a_known_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha256_file(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn the_cache_holds_until_size_or_mtime_changes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        let cache_path = d.path().join("cache.toml");
        let mut c = VerifyCache::load(&cache_path);
        let meta = std::fs::metadata(&p).unwrap();
        assert!(!c.is_verified(&p, &meta, "x"));
        c.record(&p, &meta, "x");
        c.save(&cache_path).unwrap();
        let c = VerifyCache::load(&cache_path);
        assert!(c.is_verified(&p, &meta, "x"));
        assert!(
            !c.is_verified(&p, &meta, "y"),
            "a different expected hash is not verified"
        );
        std::fs::write(&p, b"abcd").unwrap();
        let meta = std::fs::metadata(&p).unwrap();
        assert!(!c.is_verified(&p, &meta, "x"));
    }

    #[test]
    fn an_unreadable_cache_is_an_empty_cache() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cache.toml");
        std::fs::write(&p, b"not toml [[[").unwrap();
        let c = VerifyCache::load(&p);
        assert!(c.is_empty());
    }

    #[test]
    fn the_cache_file_follows_xdg_then_home() {
        use std::ffi::OsString;
        assert_eq!(
            cache_file_from(Some(OsString::from("/c")), None),
            Some(PathBuf::from("/c/aivyx/stack-verified.toml"))
        );
        assert_eq!(
            cache_file_from(Some(OsString::from("rel")), Some(OsString::from("/h"))),
            Some(PathBuf::from("/h/.cache/aivyx/stack-verified.toml"))
        );
        assert_eq!(cache_file_from(None, None), None);
    }

    #[test]
    fn verify_hashes_and_reports_a_mismatch() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.gguf");
        std::fs::write(&p, b"abc").unwrap();
        let file = aivyx_models::ModelFile {
            name: "a.gguf".into(),
            sha256: "0".repeat(64),
            size: Some(3),
            source: None,
            role: None,
        };
        let reports = [crate::files::FileReport {
            file,
            path: p.clone(),
            state: crate::files::FileState::Present,
        }];
        let mut cache = VerifyCache::default();
        let out = verify(&reports, &mut cache, false);
        let err = out[0].1.as_ref().unwrap_err().to_string();
        assert!(err.contains("ba7816bf"), "{err}");
        assert!(cache.is_empty(), "a mismatch is not recorded");
    }
}
