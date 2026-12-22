//! Downloads against a local HTTP server: fresh, resumed, hash mismatch,
//! not enough space. Nothing leaves the machine.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use aivyx_stack::download::{check_space, download_file, download_missing, download_missing_with};
use aivyx_stack::files::{FileReport, FileState};
use aivyx_stack::verify::VerifyCache;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Honour `Range`, answer 416 for a start at or past the end.
    Honour,
    /// Ignore `Range`; always 200 with the whole body.
    IgnoreRange,
    /// Answer every Range request 416.
    Always416,
    /// Answer a Range request 206 but with a `Content-Range` starting at 0.
    BadContentRange,
    /// Answer a Range request 206 with no `Content-Range`.
    NoContentRange,
    /// Answer 401 to everything.
    Unauthorized,
    /// Promise the full Content-Length, send only the first N bytes, close.
    ShortBody(usize),
    /// Send the body followed by N extra bytes (Content-Length covers both).
    LongBody(usize),
    /// Promise the full Content-Length, send the first N bytes, then go
    /// quiet for a few seconds with the connection open.
    Stall(usize),
    /// Send the body one byte every 200 ms, so the whole transfer takes
    /// longer than a stall timeout while data keeps arriving.
    Drip,
}

fn serve(body: Vec<u8>) -> (String, Arc<Mutex<Vec<Option<String>>>>) {
    serve_with(body, Mode::Honour)
}

/// Serves `body` on 127.0.0.1 according to `mode`. Records each request's
/// Range header.
fn serve_with(body: Vec<u8>, mode: Mode) -> (String, Arc<Mutex<Vec<Option<String>>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/m.gguf", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut range = None;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    range = Some(v.trim().trim_end_matches('-').to_string());
                }
            }
            seen2.lock().unwrap().push(range.clone());
            let total = body.len();
            let start: usize = range.as_deref().map(|r| r.parse().unwrap()).unwrap_or(0);
            let extended: Vec<u8> = match mode {
                Mode::LongBody(n) => [&body[..], &vec![b'z'; n][..]].concat(),
                _ => Vec::new(),
            };
            let (head, payload): (String, &[u8]) = match mode {
                Mode::Unauthorized => ("401 Unauthorized".into(), &[]),
                Mode::IgnoreRange => ("200 OK".into(), &body[..]),
                Mode::LongBody(_) => ("200 OK".into(), &extended[..]),
                Mode::Always416 if range.is_some() => ("416 Range Not Satisfiable".into(), &[]),
                Mode::BadContentRange if range.is_some() => (
                    format!(
                        "206 Partial Content\r\nContent-Range: bytes 0-{}/{total}",
                        total - 1
                    ),
                    &body[..],
                ),
                Mode::NoContentRange if range.is_some() => {
                    ("206 Partial Content".into(), &body[start..])
                }
                _ if start >= total && range.is_some() => ("416 Range Not Satisfiable".into(), &[]),
                _ if range.is_some() => (
                    format!(
                        "206 Partial Content\r\nContent-Range: bytes {start}-{}/{total}",
                        total - 1
                    ),
                    &body[start..],
                ),
                _ => ("200 OK".into(), &body[..]),
            };
            let header = format!(
                "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            match mode {
                // These close the connection on the client's side or ours,
                // so a failed write is expected.
                Mode::ShortBody(n) => {
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(&payload[..n.min(payload.len())]);
                }
                Mode::LongBody(_) => {
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(payload);
                }
                Mode::Drip => {
                    let _ = stream.write_all(header.as_bytes());
                    for b in payload {
                        let _ = stream.write_all(&[*b]);
                        let _ = stream.flush();
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                }
                Mode::Stall(n) => {
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(&payload[..n.min(payload.len())]);
                    let _ = stream.flush();
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
                _ => {
                    stream.write_all(header.as_bytes()).unwrap();
                    stream.write_all(payload).unwrap();
                }
            }
        }
    });
    (url, seen)
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn plenty(_: &Path) -> Option<u64> {
    Some(u64::MAX)
}

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::new()
}

#[test]
fn a_fresh_download_is_verified_and_moved_into_place() {
    let body = b"0123456789".repeat(1000);
    let (url, _) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("fam/Q4/m.gguf");
    download_file(
        &client(),
        &url,
        &dest,
        Some(body.len() as u64),
        &sha(&body),
        &plenty,
    )
    .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert!(!d.path().join("fam/Q4/m.gguf.part").exists());
}

#[test]
fn a_partial_download_resumes_from_where_it_stopped() {
    let body = b"abcdefghij".repeat(1000);
    let (url, seen) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body[..4000]).unwrap();
    download_file(
        &client(),
        &url,
        &dest,
        Some(body.len() as u64),
        &sha(&body),
        &plenty,
    )
    .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(seen.lock().unwrap().as_slice(), [Some("4000".to_string())]);
}

#[test]
fn a_hash_mismatch_deletes_the_partial_file() {
    let body = b"x".repeat(100);
    let (url, _) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    let err = download_file(&client(), &url, &dest, Some(100), &"0".repeat(64), &plenty)
        .unwrap_err()
        .to_string();
    assert!(err.contains("sha256"), "{err}");
    assert!(!dest.exists());
    assert!(!d.path().join("m.gguf.part").exists());
}

#[test]
fn not_enough_space_stops_before_downloading() {
    let body = b"x".repeat(100);
    let (url, seen) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    let tight = |_: &Path| Some(50u64);
    let err = download_file(&client(), &url, &dest, Some(100), &sha(&body), &tight)
        .unwrap_err()
        .to_string();
    assert!(err.contains("needs 100 bytes free, 50 available"), "{err}");
    assert!(seen.lock().unwrap().is_empty(), "no request was made");
}

#[test]
fn check_space_passes_when_unknown() {
    check_space(Path::new("/x"), 10, None).unwrap();
}

fn dl(
    url: &str,
    dest: &Path,
    body: &[u8],
    size: Option<u64>,
) -> Result<(), aivyx_stack::StackError> {
    download_file(&client(), url, dest, size, &sha(body), &plenty)
}

#[test]
fn a_complete_part_with_the_right_hash_is_renamed_without_a_request() {
    let body = b"abcdefghij".repeat(100);
    let (url, seen) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body).unwrap();
    dl(&url, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert!(!d.path().join("m.gguf.part").exists());
    assert!(seen.lock().unwrap().is_empty(), "no request was made");
}

#[test]
fn a_complete_part_with_wrong_content_is_deleted_and_downloaded_again() {
    let body = b"abcdefghij".repeat(100);
    let (url, seen) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), b"z".repeat(body.len())).unwrap();
    dl(&url, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(seen.lock().unwrap().as_slice(), [None]);
}

#[test]
fn a_416_with_a_complete_part_of_unknown_size_renames_it() {
    let body = b"abcdefghij".repeat(100);
    let (url, seen) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body).unwrap();
    dl(&url, &dest, &body, None).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_416_with_a_wrong_part_restarts_from_zero() {
    let body = b"abcdefghij".repeat(100);
    let (url, seen) = serve_with(body.clone(), Mode::Always416);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), b"z".repeat(300)).unwrap();
    dl(&url, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [Some("300".to_string()), None]
    );
}

#[test]
fn a_server_that_ignores_range_still_yields_a_correct_file() {
    let body = b"abcdefghij".repeat(100);
    let (url, _) = serve_with(body.clone(), Mode::IgnoreRange);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body[..400]).unwrap();
    dl(&url, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
}

#[test]
fn a_200_to_a_range_request_rechecks_space_for_the_whole_file() {
    let body = b"abcdefghij".repeat(100);
    let (url, _) = serve_with(body.clone(), Mode::IgnoreRange);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body[..900]).unwrap();
    // Enough for the remaining 100 bytes, not for all 1000.
    let tight = |_: &Path| Some(150u64);
    let err = download_file(&client(), &url, &dest, Some(1000), &sha(&body), &tight)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("needs 1000 bytes free, 150 available"),
        "{err}"
    );
    assert!(!dest.exists());
}

#[test]
fn a_content_range_at_the_wrong_offset_restarts_from_zero() {
    let body = b"abcdefghij".repeat(100);
    let (url, seen) = serve_with(body.clone(), Mode::BadContentRange);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body[..400]).unwrap();
    dl(&url, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [Some("400".to_string()), None]
    );
}

#[test]
fn a_missing_content_range_restarts_from_zero() {
    let body = b"abcdefghij".repeat(100);
    let (url, seen) = serve_with(body.clone(), Mode::NoContentRange);
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    std::fs::write(d.path().join("m.gguf.part"), &body[..400]).unwrap();
    dl(&url, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [Some("400".to_string()), None]
    );
}

#[test]
fn a_401_names_the_url() {
    let (url, _) = serve_with(b"x".to_vec(), Mode::Unauthorized);
    let d = tempfile::tempdir().unwrap();
    let err = dl(&url, &d.path().join("m.gguf"), b"x", Some(1))
        .unwrap_err()
        .to_string();
    assert!(err.contains(&url) && err.contains("401"), "{err}");
}

fn report(dir: &Path, body: &[u8], source: Option<String>, state: FileState) -> FileReport {
    FileReport {
        file: aivyx_models::ModelFile {
            name: "m.gguf".into(),
            sha256: sha(body),
            size: Some(body.len() as u64),
            source,
            role: None,
        },
        path: dir.join("m.gguf"),
        state,
    }
}

#[test]
fn download_missing_without_a_source_names_the_file_and_path() {
    let d = tempfile::tempdir().unwrap();
    let r = report(d.path(), b"x", None, FileState::Missing);
    let mut cache = VerifyCache::default();
    let out = download_missing(&[r], &mut cache);
    let err = out[0].1.as_ref().unwrap_err().to_string();
    assert!(err.contains("m.gguf"), "{err}");
    assert!(
        err.contains(&d.path().join("m.gguf").display().to_string()),
        "{err}"
    );
}

#[test]
fn download_missing_skips_files_that_are_not_missing() {
    let body = b"abc".to_vec();
    let (url, seen) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let r = report(d.path(), &body, Some(url), FileState::Present);
    let mut cache = VerifyCache::default();
    assert!(download_missing(&[r], &mut cache).is_empty());
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn download_missing_records_the_file_in_the_cache() {
    let body = b"abcdefghij".repeat(10);
    let (url, _) = serve(body.clone());
    let d = tempfile::tempdir().unwrap();
    let r = report(d.path(), &body, Some(url), FileState::Missing);
    let mut cache = VerifyCache::default();
    let out = download_missing(std::slice::from_ref(&r), &mut cache);
    out[0].1.as_ref().unwrap();
    let meta = std::fs::metadata(&r.path).unwrap();
    assert!(cache.is_verified(&r.path, &meta, &r.file.sha256));
}

#[test]
fn a_body_the_server_ends_early_keeps_the_part_and_the_next_call_resumes() {
    let body = b"abcdefghij".repeat(1000);
    let (url, _) = serve_with(body.clone(), Mode::ShortBody(3000));
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    let part = d.path().join("m.gguf.part");
    let err = dl(&url, &dest, &body, Some(body.len() as u64))
        .unwrap_err()
        .to_string();
    assert!(err.contains("the partial file is kept"), "{err}");
    assert!(err.contains("models --download"), "{err}");
    assert!(!dest.exists());
    // The server flushed exactly 3000 bytes before closing, so exactly those
    // are kept.
    let kept = std::fs::read(&part).expect("the .part is kept");
    assert_eq!(kept, &body[..3000]);

    let (url2, seen) = serve(body.clone());
    dl(&url2, &dest, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert!(!part.exists());
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [Some(kept.len().to_string())]
    );
}

#[test]
fn a_clean_eof_short_of_the_size_says_incomplete_and_how_to_resume() {
    // The registry says 1000 bytes; the server serves 600 and ends the body
    // cleanly (a matching Content-Length), so reading ends in EOF.
    let full = b"abcdefghij".repeat(100);
    let short = full[..600].to_vec();
    let (url, _) = serve(short.clone());
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    let err = dl(&url, &dest, &full, Some(1000)).unwrap_err().to_string();
    assert!(err.contains("incomplete"), "{err}");
    assert!(err.contains("resume"), "{err}");
    assert!(err.contains("600 of 1000 bytes"), "{err}");
    assert_eq!(std::fs::read(d.path().join("m.gguf.part")).unwrap(), short);
    assert!(!dest.exists());
}

#[test]
fn a_server_that_sends_more_than_the_size_is_an_error_and_leaves_nothing() {
    let body = b"abcdefghij".repeat(100);
    let (url, _) = serve_with(body.clone(), Mode::LongBody(500));
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("m.gguf");
    let err = dl(&url, &dest, &body, Some(body.len() as u64))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("the server sent more than the expected 1000 bytes"),
        "{err}"
    );
    assert!(!dest.exists());
    assert!(!d.path().join("m.gguf.part").exists());
}

#[test]
fn a_stalled_download_fails_naming_the_url_keeps_the_part_and_resumes() {
    let body = b"abcdefghij".repeat(1000);
    let (url, _) = serve_with(body.clone(), Mode::Stall(2500));
    let d = tempfile::tempdir().unwrap();
    let r = report(d.path(), &body, Some(url.clone()), FileState::Missing);
    let mut cache = VerifyCache::default();
    let started = std::time::Instant::now();
    let out = download_missing_with(
        std::slice::from_ref(&r),
        &mut cache,
        std::time::Duration::from_millis(500),
    );
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1500),
        "the stall was not cut short"
    );
    let err = out[0].1.as_ref().unwrap_err().to_string();
    assert!(err.contains(&url), "{err}");
    assert!(err.contains("stalled"), "{err}");
    assert!(err.contains("the partial file is kept"), "{err}");
    let part = r.path.with_file_name("m.gguf.part");
    assert_eq!(std::fs::read(&part).unwrap(), &body[..2500]);

    let (url2, seen) = serve(body.clone());
    dl(&url2, &r.path, &body, Some(body.len() as u64)).unwrap();
    assert_eq!(std::fs::read(&r.path).unwrap(), body);
    assert_eq!(seen.lock().unwrap().as_slice(), [Some("2500".to_string())]);
}

#[test]
fn a_slow_download_that_keeps_making_progress_is_not_cut_off() {
    // 8 bytes at 200 ms each take ~1.6 s, over three times the 500 ms stall
    // timeout: the timeout is per read, not a total deadline.
    let body = b"abcdefgh".to_vec();
    let (url, _) = serve_with(body.clone(), Mode::Drip);
    let d = tempfile::tempdir().unwrap();
    let r = report(d.path(), &body, Some(url), FileState::Missing);
    let mut cache = VerifyCache::default();
    let started = std::time::Instant::now();
    let out = download_missing_with(
        std::slice::from_ref(&r),
        &mut cache,
        std::time::Duration::from_millis(500),
    );
    out[0].1.as_ref().unwrap();
    assert!(started.elapsed() > std::time::Duration::from_millis(1000));
    assert_eq!(std::fs::read(&r.path).unwrap(), body);
}
