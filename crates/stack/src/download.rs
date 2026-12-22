use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::StackError;
use crate::files::{FileReport, FileState};
use crate::verify::{VerifyCache, hex, sha256_file};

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

/// The start offset of a `Content-Range: bytes START-END/TOTAL` header.
fn content_range_start(resp: &reqwest::blocking::Response) -> Option<u64> {
    let v = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    v.strip_prefix("bytes ")?
        .split('-')
        .next()?
        .trim()
        .parse()
        .ok()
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
        if have == total && have > 0 {
            // Complete already (a crash between sync and rename): no request.
            if sha256_file(&part)? == sha256 {
                return std::fs::rename(&part, dest).map_err(io(dest));
            }
            std::fs::remove_file(&part).map_err(io(&part))?;
            have = 0;
        }
    }
    std::fs::create_dir_all(dir).map_err(io(dir))?;

    // Each pass either finishes or, having reset `have` to 0, makes a plain
    // request that none of the restart branches below can trigger again.
    let (mut resp, resumed) = loop {
        if let Some(total) = size {
            check_space(dest, total - have, space(dir))?;
        }
        let mut req = client.get(url);
        if have > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let resp = req.send().map_err(|e| dl(e.to_string()))?;
        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && have > 0 {
            // The part may already be the whole file.
            if sha256_file(&part)? == sha256 {
                return std::fs::rename(&part, dest).map_err(io(dest));
            }
            std::fs::remove_file(&part).map_err(io(&part))?;
            have = 0;
            continue;
        }
        if !status.is_success() {
            return Err(dl(format!("server answered {status}")));
        }
        if status == reqwest::StatusCode::PARTIAL_CONTENT && have > 0 {
            if content_range_start(&resp) != Some(have) {
                // Appending here would corrupt the file.
                std::fs::remove_file(&part).map_err(io(&part))?;
                have = 0;
                continue;
            }
            break (resp, true);
        }
        // 200: the server ignored the range, so the whole file is coming.
        if let Some(total) = size
            && have > 0
        {
            check_space(dest, total, space(dir))?;
        }
        break (resp, false);
    };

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
        std::fs::File::create(&part).map_err(io(&part))?
    };
    let mut buf = vec![0u8; 1 << 20];
    // With a known size, never write past it.
    let mut room = size.map(|total| total - if resumed { have } else { 0 });
    loop {
        let n = resp.read(&mut buf).map_err(|e| {
            let timed_out = e.kind() == std::io::ErrorKind::TimedOut
                || e.get_ref()
                    .and_then(|i| i.downcast_ref::<reqwest::Error>())
                    .is_some_and(|r| r.is_timeout());
            let e = if timed_out {
                "the download stalled: no data arrived before the timeout".to_string()
            } else {
                e.to_string()
            };
            if size.is_some() {
                dl(format!(
                    "{e}; the partial file is kept: run `aivyx-stack models --download` again to resume"
                ))
            } else {
                dl(e.to_string())
            }
        })?;
        if n == 0 {
            break;
        }
        if let Some(r) = room.as_mut() {
            if n as u64 > *r {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(dl(format!(
                    "the server sent more than the expected {} bytes",
                    size.unwrap_or(0)
                )));
            }
            *r -= n as u64;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(io(&part))?;
    }
    file.sync_all().map_err(io(&part))?;
    drop(file);

    if let Some(total) = size {
        // The server ended the body early. Keep the bytes so the next run
        // resumes instead of starting over.
        let got = std::fs::metadata(&part).map_err(io(&part))?.len();
        if got < total {
            return Err(dl(format!(
                "incomplete: {got} of {total} bytes; run `aivyx-stack models --download` again to resume"
            )));
        }
    }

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

/// How long a download may go without receiving a byte before it fails.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(90);

pub fn download_missing(
    reports: &[FileReport],
    cache: &mut VerifyCache,
) -> Vec<(PathBuf, Result<(), StackError>)> {
    download_missing_with(reports, cache, STALL_TIMEOUT)
}

/// [`download_missing`] with the stall timeout set. There is no total
/// timeout (model files are tens of GB); the blocking client applies
/// `stall` to waiting for the response head and to each body read, so only
/// a download that stops making progress fails, and its `.part` stays for
/// the next run to resume.
pub fn download_missing_with(
    reports: &[FileReport],
    cache: &mut VerifyCache,
    stall: Duration,
) -> Vec<(PathBuf, Result<(), StackError>)> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Some(stall))
        .connect_timeout(Duration::from_secs(30))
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
