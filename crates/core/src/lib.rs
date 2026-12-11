//! Shared, dependency-light building blocks: secret handling, input validation
//! and pagination. Nothing in here performs I/O.

pub mod pagination;
pub mod secret;
pub mod validate;

pub use pagination::{Cursor, Page, PageRequest};
pub use secret::Secret;
