//! The interface model shared by the Aivyx products.
//!
//! Every job is a [`Strip`]. [`Line`] keeps the strips in order around now:
//! planned ones above, the ones waiting for the operator resting on it,
//! running and finished ones below. This part has no dependencies, does no
//! I/O and builds for wasm32. The `tui` feature adds ratatui widgets.

mod line;
pub mod palette;
mod strip;
#[cfg(feature = "tui")]
pub mod tui;

/// Runs the README's example as a test.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

pub use line::{Fold, Line, Row};
pub use strip::{Action, Id, Kind, Note, PageLine, State, Strip, visible};
