//! Error types shared by every kit crate.
//!
//! Errors are written for humans first: they say what happened, whether
//! anything was changed, and what to do next. The stable [`ErrorKind`]
//! determines the process exit code.

use std::fmt;

/// Stable category of an error. The numeric values are part of kit's CLI
/// contract and are documented in `docs/commands/exit-codes.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Unexpected I/O or internal failure.
    Generic,
    /// The command line or arguments were invalid.
    Usage,
    /// A reference, path, revision or object does not exist.
    NotFound,
    /// No Git repository was found.
    NotRepository,
    /// The operation stopped because of unresolved conflicts.
    Conflict,
    /// Authentication failed or credentials are missing.
    Auth,
    /// A remote or network operation failed.
    Network,
    /// Repository data failed an integrity check.
    Integrity,
    /// The operation was refused to protect user data.
    Safety,
    /// The request is understood but not supported by this build.
    Unsupported,
    /// The user cancelled the operation.
    Cancelled,
}

impl ErrorKind {
    pub fn exit_code(self) -> i32 {
        match self {
            ErrorKind::Generic => 1,
            ErrorKind::Usage => 2,
            ErrorKind::NotRepository => 3,
            ErrorKind::Conflict => 4,
            ErrorKind::Auth => 5,
            ErrorKind::Network => 6,
            ErrorKind::Integrity => 7,
            ErrorKind::Safety => 8,
            ErrorKind::NotFound => 9,
            ErrorKind::Unsupported => 10,
            ErrorKind::Cancelled => 130,
        }
    }

    pub fn code_name(self) -> &'static str {
        match self {
            ErrorKind::Generic => "generic",
            ErrorKind::Usage => "usage",
            ErrorKind::NotFound => "not_found",
            ErrorKind::NotRepository => "not_repository",
            ErrorKind::Conflict => "conflict",
            ErrorKind::Auth => "auth",
            ErrorKind::Network => "network",
            ErrorKind::Integrity => "integrity",
            ErrorKind::Safety => "safety",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Cancelled => "cancelled",
        }
    }
}

/// The error type used across kit.
#[derive(Debug, Clone)]
pub struct KitError {
    pub kind: ErrorKind,
    /// One-line explanation of what happened.
    pub message: String,
    /// Optional technical detail (shown with `--verbose` or `--debug`).
    pub detail: Option<String>,
    /// What happened to the repository / working tree.
    pub changed: Option<String>,
    /// Actionable next steps.
    pub hints: Vec<String>,
}

impl KitError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        KitError {
            kind,
            message: message.into(),
            detail: None,
            changed: None,
            hints: Vec::new(),
        }
    }

    pub fn generic(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Generic, message)
    }
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Usage, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }
    pub fn not_repository(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotRepository, message)
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Conflict, message)
    }
    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Auth, message)
    }
    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network, message)
    }
    pub fn integrity(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Integrity, message)
    }
    pub fn safety(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Safety, message)
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "Cancelled. Nothing was changed.")
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    pub fn with_changed(mut self, changed: impl Into<String>) -> Self {
        self.changed = Some(changed.into());
        self
    }
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }
    pub fn with_hints<I: IntoIterator<Item = S>, S: Into<String>>(mut self, hints: I) -> Self {
        self.hints.extend(hints.into_iter().map(Into::into));
        self
    }
    pub fn exit_code(&self) -> i32 {
        self.kind.exit_code()
    }

    /// Human-friendly multi-line rendering used by the CLI.
    pub fn render(&self, verbose: bool) -> String {
        let mut s = String::new();
        s.push_str(&format!("error: {}\n", self.message));
        if let Some(changed) = &self.changed {
            s.push_str(&format!("\n{changed}\n"));
        }
        if let Some(detail) = &self.detail {
            if verbose {
                s.push_str(&format!("\nTechnical detail:\n  {detail}\n"));
            }
        }
        if !self.hints.is_empty() {
            s.push_str("\nWhat you can do next:\n");
            for (i, h) in self.hints.iter().enumerate() {
                s.push_str(&format!("  {}. {}\n", i + 1, h));
            }
        }
        s
    }
}

impl fmt::Display for KitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for KitError {}

impl From<std::io::Error> for KitError {
    fn from(e: std::io::Error) -> Self {
        KitError::new(ErrorKind::Generic, format!("I/O error: {e}")).with_detail(format!("{e:?}"))
    }
}

pub type Result<T> = std::result::Result<T, KitError>;

/// Convenience macro for building a [`KitError`] with hints.
#[macro_export]
macro_rules! kit_err {
    ($kind:ident, $msg:expr) => {
        $crate::error::KitError::$kind($msg)
    };
}
