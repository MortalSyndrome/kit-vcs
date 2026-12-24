//! kit — a small, fast, human-friendly version control system compatible with Git.
//!
//! All repository operations go through libgit2 (the `git2` crate). kit never
//! shells out to `git` in production code; the real `git` binary is only used
//! by the integration test-suite as an interoperability oracle.

pub mod cli;
pub mod commands;
pub mod ctx;
pub mod error;
pub mod help;
pub mod interact;
pub mod ops;
pub mod term;
pub mod tui;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
