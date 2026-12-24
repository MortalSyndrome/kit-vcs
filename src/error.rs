//! Translate libgit2 errors into kit's human-first error model.

use kit_core::error::{ErrorKind, KitError, Result};

/// Extra context that helps turn a raw libgit2 error into an actionable one.
#[derive(Debug, Clone, Default)]
pub struct GitContext {
    /// What was being attempted, e.g. "commit" or "push to origin".
    pub action: String,
    /// What the repository looks like after the failure, if known.
    pub changed: Option<String>,
    pub hints: Vec<String>,
}

pub trait GitResultExt<T> {
    fn kit(self, action: &str) -> Result<T>;
    fn kit_with(self, action: &str, changed: &str, hints: &[&str]) -> Result<T>;
}

impl<T> GitResultExt<T> for std::result::Result<T, git2::Error> {
    fn kit(self, action: &str) -> Result<T> {
        self.map_err(|e| git_error(e, action))
    }

    fn kit_with(self, action: &str, changed: &str, hints: &[&str]) -> Result<T> {
        self.map_err(|e| {
            let mut err = git_error(e, action);
            err.changed = Some(changed.to_string());
            if !hints.is_empty() && err.hints.is_empty() {
                err.hints = hints.iter().map(|h| h.to_string()).collect();
            }
            err
        })
    }
}

pub fn git_error(e: git2::Error, action: &str) -> KitError {
    use git2::{ErrorClass, ErrorCode};
    let msg = e.message().to_string();
    let lower = msg.to_ascii_lowercase();
    let (kind, changed, hints): (ErrorKind, Option<&str>, Vec<String>) = match e.code() {
        ErrorCode::Auth => (
            ErrorKind::Auth,
            None,
            vec![
                "Check that your SSH key or HTTPS token has access to this repository.".into(),
                "For HTTPS, configure a credential helper (for example `gh auth login` or `git credential approve`), or set KIT_TOKEN.".into(),
                "For SSH, make sure your key is loaded (`ssh-add -l`) and the host is in ~/.ssh/known_hosts.".into(),
            ],
        ),
        ErrorCode::Certificate => (
            ErrorKind::Auth,
            None,
            vec!["The server's certificate or SSH host key could not be verified. Nothing was changed by kit.".into()],
        ),
        ErrorCode::NotFound => (
            ErrorKind::NotFound,
            None,
            vec![format!("Check the name or revision you used. ({action})")],
        ),
        ErrorCode::InvalidSpec => (
            ErrorKind::NotFound,
            None,
            vec!["That revision or reference name is not valid in this repository.".into()],
        ),
        ErrorCode::UnbornBranch => (
            ErrorKind::NotFound,
            None,
            vec!["The current branch has no commits yet. Create the first commit with `kit commit -m \"Initial commit\"`.".into()],
        ),
        ErrorCode::Unmerged => (
            ErrorKind::Conflict,
            Some("Your work is still there. Resolve the conflicted files, then continue."),
            vec!["Run `kit status` to see conflicted files.".into()],
        ),
        ErrorCode::Conflict | ErrorCode::MergeConflict => (
            ErrorKind::Conflict,
            Some("The operation stopped at a conflict. Your files were not silently overwritten."),
            vec!["Inspect the conflicted files with `kit status`, edit them, then continue the operation.".into()],
        ),
        ErrorCode::NotFastForward => (
            ErrorKind::Safety,
            Some("The remote was not changed."),
            vec![
                "The remote has commits you do not have yet. Run `kit sync` (fetch + integrate) and try again.".into(),
                "kit never force-pushes automatically.".into(),
            ],
        ),
        ErrorCode::Uncommitted | ErrorCode::Modified | ErrorCode::IndexDirty => (
            ErrorKind::Safety,
            Some("Your uncommitted changes were left untouched."),
            vec![
                "Commit your changes with `kit commit -m \"...\"`, or stash them with `kit stash`.".into(),
            ],
        ),
        ErrorCode::Exists => (
            ErrorKind::Safety,
            Some("Nothing was overwritten."),
            vec!["Choose a different name or remove the existing one first.".into()],
        ),
        ErrorCode::Locked => (
            ErrorKind::Safety,
            Some("Nothing was changed."),
            vec!["Another process may be using this repository. Wait for it to finish and retry; remove stale `.lock` files only if you are sure no process is running.".into()],
        ),
        ErrorCode::BareRepo => (
            ErrorKind::Safety,
            Some("Nothing was changed."),
            vec!["This operation needs a working tree, but this is a bare repository.".into()],
        ),
        ErrorCode::Ambiguous => (
            ErrorKind::Usage,
            None,
            vec!["The revision matched more than one object. Use a longer commit id or a full ref name.".into()],
        ),
        ErrorCode::HashsumMismatch => (
            ErrorKind::Integrity,
            Some("The repository may be damaged."),
            vec!["Run `kit doctor` to check repository integrity. Do not delete objects manually.".into()],
        ),
        ErrorCode::Directory => (
            ErrorKind::Usage,
            None,
            vec!["A directory was given where a file was expected.".into()],
        ),
        ErrorCode::ApplyFail => (
            ErrorKind::Conflict,
            Some("The working tree was left as it was."),
            vec!["The change could not be applied cleanly. Fetch/update first, then retry.".into()],
        ),
        _ => {
            let class_net = matches!(
                e.class(),
                ErrorClass::Net | ErrorClass::Http | ErrorClass::Ssl | ErrorClass::Ssh
            );
            if class_net || lower.contains("failed to connect") || lower.contains("could not resolve") || lower.contains("timed out") || lower.contains("connection") {
                (
                    ErrorKind::Network,
                    Some("No remote changes were made by kit."),
                    vec![
                        "Check your network connection and the remote URL (`kit remote`).".into(),
                        "Retry the command when the remote is reachable.".into(),
                    ],
                )
            } else if lower.contains("authentication") || lower.contains("credential") || lower.contains("username") || lower.contains("permission denied") || lower.contains("publickey") {
                (
                    ErrorKind::Auth,
                    None,
                    vec![
                        "Authentication failed. Check your SSH key or HTTPS credential helper.".into(),
                        "Nothing was pushed or fetched if authentication failed.".into(),
                    ],
                )
            } else if lower.contains("unsupported") || lower.contains("not supported") {
                (ErrorKind::Unsupported, None, Vec::new())
            } else {
                (ErrorKind::Generic, None, Vec::new())
            }
        }
    };
    let mut out = KitError::new(kind, format!("Could not {action}: {msg}"));
    out.detail = Some(format!(
        "libgit2: {msg} (class {:?}, code {:?})",
        e.class(),
        e.code()
    ));
    if out.changed.is_none() {
        out.changed = changed.map(|s| s.to_string());
    }
    out.hints = hints;
    out
}

/// Wrap an error with "what happened / what next" context while keeping its kind.
pub fn with_context(err: KitError, action: &str) -> KitError {
    if err.message.starts_with("Could not ") {
        return err;
    }
    let mut out = err;
    out.message = format!("Could not {action}: {}", out.message);
    out
}

/// A short, friendly one-line summary for errors embedded in reports.
pub fn short(e: &git2::Error) -> String {
    e.message().to_string()
}
