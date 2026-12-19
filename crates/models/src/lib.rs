//! `aivyx-models`: the model registry shared by Aivyx PA and aivyx-coder.
//!
//! One entry per local model: what it is served as, its maximum context,
//! its capabilities, which reasoning-effort values its chat template
//! accepts and how the ecosystem's five-level scale maps onto them, and
//! (for the deployment tooling) its recommended samplers and files.
//! Synchronous, no network. Spec:
//! `aivyx-ecosystem/docs/superpowers/specs/2026-12-19-model-registry-design.md`.

mod entry;
mod registry;

pub use entry::{
    Capability, EffortError, FileRole, LlamaCppServe, ModelEntry, ModelFile, Reasoning, SCALE,
    Samplers, Serve, StrataServe,
};
pub use registry::{
    LoadError, Registry, Resolution, ResolveError, operator_file, operator_file_from,
};
