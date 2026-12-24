//! Core helpers shared by kit: error model, kit TOML configuration, time
//! formatting and small filesystem utilities.

pub mod config;
pub mod error;
pub mod fsutil;
pub mod timeutil;

pub use error::{ErrorKind, KitError, Result};

/// kit release version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
