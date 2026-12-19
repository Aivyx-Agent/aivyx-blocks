//! `aivyx-stack`: writes a machine's compose stack (model server,
//! aivyx-pa, aivyx-coder) from the model registry and a `stack.toml`, and
//! checks and downloads the model files. Spec:
//! `aivyx-ecosystem/docs/superpowers/specs/2026-12-19-aivyx-stack-design.md`.

pub mod compose;
pub mod config;
pub mod download;
pub mod files;
pub mod generate;
pub mod resolve;
pub mod secrets;
pub mod verify;
pub mod yaml;

use std::path::PathBuf;

/// Everything that can stop a command. Each names the file and field.
#[derive(Debug, thiserror::Error)]
pub enum StackError {
    #[error("cannot read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error("{}: `{field}`: {message}", path.display())]
    Invalid {
        path: PathBuf,
        field: String,
        message: String,
    },
    #[error("model registry: {0}")]
    Registry(#[from] aivyx_models::LoadError),
    #[error("model files missing or the wrong size:\n{}\nrun `aivyx-stack models --download`", list.join("\n"))]
    MissingFiles { list: Vec<String> },
    /// A verification outcome with its own wording (no download hint).
    #[error("{summary}")]
    Verify { summary: String },
    #[error("{} was not written by aivyx-stack; move it aside or pass --force", path.display())]
    HandKept { path: PathBuf },
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("download {url}: {message}")]
    Download { url: String, message: String },
    #[error("{}: sha256 is {actual}, the registry says {expected}", path.display())]
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    #[error("{}: needs {needed} bytes free, {available} available", path.display())]
    NoSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },
}
