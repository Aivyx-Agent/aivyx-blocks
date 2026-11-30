//! Secret handles for agent tool calls. The model writes `{{secret:NAME}}`;
//! the product substitutes the real value at dispatch, only into tools the
//! secret is bound to, and scrubs it back out of whatever the tool returns.
//! This crate holds the logic; each product supplies storage and calls it
//! from its single dispatch point.

pub mod binding;
pub mod handle;
pub mod scrub;
pub mod store;
pub mod substitute;

// pub use binding::{Binding, BindingError, SecretTarget};
pub use handle::{
    HandleError, MIN_VALUE_LEN, contains_handle, find_handles, handle, is_valid_name,
};
// pub use scrub::Scrubber;
// pub use store::{MemoryStore, SecretInfo, SecretStore, SecretValue, StoreError, prompt_block};
// pub use substitute::{Refusal, Resolved, resolve};
