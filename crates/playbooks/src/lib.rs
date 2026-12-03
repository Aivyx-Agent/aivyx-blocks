//! Playbooks: frozen, checked tool-call sequences that run without the model.
//!
//! A product supplies a [`StepExecutor`] that runs one step through its own
//! dispatch path (permission checks, audit, sandbox, secret substitution and
//! scrubbing); this crate owns the file format, validation, placeholders,
//! the approval text, the step loop and freezing.

pub mod freeze;
pub mod model;
pub mod plan;
pub mod run;
pub mod template;
pub mod validate;

pub use freeze::{RecordedCall, freeze};
pub use model::*;
pub use plan::{NoteFact, Plan, PlannedStep, Refusal};
pub use run::{Report, RunOutcome, StepExecutor, StepOutcome, StepReport, json_at, run};
pub use validate::{Problem, is_slug, param_regex};
