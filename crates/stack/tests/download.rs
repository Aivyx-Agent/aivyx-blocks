//! Downloads against a local HTTP server: fresh, resumed, hash mismatch,
//! not enough space. Nothing leaves the machine.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use aivyx_stack::download::{check_space, download_file};
use sha2::{Digest, Sha256};

/// Serves `body` on 127.0.0.1, honouring `Range: bytes=N-`. Records each
/// request's Range header.
fn serve(body: Vec<u8>) -> (String, Arc<Mutex<Vec<Option<String>>>>) {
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
            let start: usize = range.as_deref().map(|r| r.parse().unwrap()).unwrap_or(0);
            let part = &body[start..];
            let status = if start > 0 {
                "206 Partial Content"
            } else {
                "200 OK"
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                part.len()
            )
            .unwrap();
            stream.write_all(part).unwrap();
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
