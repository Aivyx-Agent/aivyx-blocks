use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::StackError;
use crate::files::{FileReport, FileState};
use crate::verify::{VerifyCache, hex};

#[cfg(unix)]
pub fn available_space(dir: &Path) -> Option<u64> {
    let mut d = dir;
    while !d.exists() {
        d = d.parent()?;
    }
    let st = rustix::fs::statvfs(d).ok()?;
    Some(st.f_bavail.saturating_mul(st.f_frsize))
}

#[cfg(not(unix))]
pub fn available_space(_dir: &Path) -> Option<u64> {
    None
}

pub fn check_space(path: &Path, needed: u64, available: Option<u64>) -> Result<(), StackError> {
    match available {
        Some(a) if a < needed => Err(StackError::NoSpace {
            path: path.to_path_buf(),
            needed,
            available: a,
        }),
        _ => Ok(()),
    }
}

pub fn download_file(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    size: Option<u64>,
    sha256: &str,
    space: &dyn Fn(&Path) -> Option<u64>,
) -> Result<(), StackError> {
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |source| StackError::Io {
            path: p.clone(),
            source,
        }
    };
    let dl = |message: String| StackError::Download {
        url: url.to_string(),
        message,
    };
    let dir = dest.parent().unwrap_or(Path::new("."));
    let part = dest.with_file_name(format!(
        "{}.part",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download")
    ));
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if let Some(total) = size {
        if have > total {
            std::fs::remove_file(&part).map_err(io(&part))?;
            have = 0;
        }
        check_space(dest, total - have, space(dir))?;
    }
    std::fs::create_dir_all(dir).map_err(io(dir))?;

    let mut req = client.get(url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let mut resp = req.send().map_err(|e| dl(e.to_string()))?;
    let status = resp.status();
    let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
    if !status.is_success() {
        return Err(dl(format!("server answered {status}")));
    }

    let mut hasher = Sha256::new();
    let mut file = if resumed {
        // Hash what is already on disk, then append.
        let mut existing = std::fs::File::open(&part).map_err(io(&part))?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = existing.read(&mut buf).map_err(io(&part))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        std::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .map_err(io(&part))?
    } else {
        // The server ignored the range (or there was none): start over.
        std::fs::File::create(&part).map_err(io(&part))?
    };
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = resp.read(&mut buf).map_err(|e| dl(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(io(&part))?;
    }
    file.sync_all().map_err(io(&part))?;
    drop(file);

    let actual = hex(&hasher.finalize());
    if actual != sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(StackError::HashMismatch {
            path: dest.to_path_buf(),
            expected: sha256.into(),
            actual,
        });
    }
    std::fs::rename(&part, dest).map_err(io(dest))
}

pub fn download_missing(
    reports: &[FileReport],
    cache: &mut VerifyCache,
) -> Vec<(PathBuf, Result<(), StackError>)> {
    let client = reqwest::blocking::Client::builder()
        .timeout(None)
        .build()
        .expect("an HTTP client builds");
    reports
        .iter()
        .filter(|r| r.state == FileState::Missing)
        .map(|r| {
            let result = match &r.file.source {
                None => Err(StackError::Download {
                    url: String::new(),
                    message: format!(
                        "`{}` has no source in the registry; download it by hand to {}",
                        r.file.name,
                        r.path.display()
                    ),
                }),
                Some(url) => download_file(
                    &client,
                    url,
                    &r.path,
                    r.file.size,
                    &r.file.sha256,
                    &available_space,
                )
                .and_then(|()| {
                    let meta = std::fs::metadata(&r.path).map_err(|source| StackError::Io {
                        path: r.path.clone(),
                        source,
                    })?;
                    cache.record(&r.path, &meta, &r.file.sha256);
                    Ok(())
                }),
            };
            (r.path.clone(), result)
        })
        .collect()
}
