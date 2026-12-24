//! Repository context: discovery, configuration, identity, upstream state and
//! authenticated remote helpers.

use crate::error::{git_error, GitResultExt};
use crate::term::Ui;
use git2::{
    AutotagOption, Branch, BranchType, Config, Cred, CredentialType, FetchOptions, FetchPrune, Oid,
    PushOptions, RemoteCallbacks, Repository, Signature,
};
use kit_core::config::KitConfig;
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct Ctx {
    pub repo: Repository,
    pub cfg: KitConfig,
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub bare: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UpstreamInfo {
    pub upstream: Option<String>,
    pub remote: Option<String>,
    pub remote_branch: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

impl Ctx {
    pub fn discover() -> Result<Ctx> {
        let cwd = std::env::current_dir().map_err(|e| {
            KitError::generic(format!("Could not determine the current directory: {e}"))
        })?;
        let repo = Repository::discover(&cwd).map_err(|e| {
            if matches!(
                e.code(),
                git2::ErrorCode::NotFound | git2::ErrorCode::InvalidSpec
            ) {
                KitError::not_repository(format!(
                    "Not inside a Git repository (searched from {}).",
                    cwd.display()
                ))
                .with_hints([
                    "cd into a repository, or create one with `kit init` or `kit new <name>`.",
                    "To download a project, use `kit clone <url>`.",
                ])
            } else {
                git_error(e, "open the repository")
            }
        })?;
        Ctx::from_repo(repo)
    }

    pub fn from_repo(repo: Repository) -> Result<Ctx> {
        let bare = repo.is_bare();
        let root = match repo.workdir() {
            Some(w) => w.to_path_buf(),
            None => repo.path().to_path_buf(),
        };
        let git_dir = repo.path().to_path_buf();
        let cfg = KitConfig::load(Some(&root))?;
        Ok(Ctx {
            repo,
            cfg,
            root,
            git_dir,
            bare,
        })
    }

    /// Resolve the configured author/committer identity or explain how to set it.
    pub fn signature(&self) -> Result<Signature<'static>> {
        match self.repo.signature() {
            Ok(s) => Ok(s),
            Err(_) => Err(KitError::safety(
                "Your Git author identity is not configured (user.name and user.email are missing).",
            )
            .with_changed("Nothing was committed or changed.")
            .with_hints([
                "Run: kit config set user.name \"Your Name\"",
                "Run: kit config set user.email \"you@example.com\"",
                "Add --global to set them for every repository on this computer.",
            ])),
        }
    }

    pub fn require_worktree(&self, action: &str) -> Result<()> {
        if self.bare || self.repo.workdir().is_none() {
            return Err(KitError::safety(format!(
                "Cannot {action} in a bare repository because it has no working tree."
            ))
            .with_changed("Nothing was changed.")
            .with_hints(["Run this command from a normal (non-bare) clone instead."]));
        }
        Ok(())
    }

    /// Current branch short name (works for an unborn branch too); `None` when detached.
    pub fn current_branch(&self) -> Option<String> {
        if let Ok(head) = self.repo.head() {
            if self.repo.head_detached().unwrap_or(false) {
                return None;
            }
            return head.shorthand().map(|s| s.to_string());
        }
        // Unborn: HEAD is a symbolic ref to refs/heads/<name>.
        if let Ok(head_ref) = self.repo.find_reference("HEAD") {
            if let Some(target) = head_ref.symbolic_target() {
                return Some(
                    target
                        .strip_prefix("refs/heads/")
                        .unwrap_or(target)
                        .to_string(),
                );
            }
        }
        None
    }

    /// The full ref name HEAD points to, if it is symbolic.
    pub fn head_symbolic_target(&self) -> Option<String> {
        self.repo
            .find_reference("HEAD")
            .ok()
            .and_then(|r| r.symbolic_target().map(|s| s.to_string()))
    }

    /// A display name for HEAD: branch name, or a detached description.
    pub fn head_label(&self) -> String {
        if let Some(b) = self.current_branch() {
            return b;
        }
        match self.head_oid() {
            Some(oid) => format!("HEAD detached at {}", short_oid(&oid)),
            None => "HEAD".to_string(),
        }
    }

    pub fn head_oid(&self) -> Option<Oid> {
        self.repo.head().ok().and_then(|h| h.target())
    }

    pub fn upstream_info(&self) -> UpstreamInfo {
        let mut info = UpstreamInfo::default();
        let Ok(head) = self.repo.head() else {
            return info;
        };
        if !head.is_branch() {
            return info;
        }
        let head_target = head.target();
        let branch = Branch::wrap(head);
        let Ok(upstream) = branch.upstream() else {
            return info;
        };
        let up_ref = upstream.get();
        info.upstream = up_ref
            .shorthand()
            .map(|s| s.to_string())
            .or_else(|| up_ref.name().map(|s| s.to_string()));
        if let Some(full) = up_ref.name() {
            if let Some(rest) = full.strip_prefix("refs/remotes/") {
                if let Some((remote, branch)) = rest.split_once('/') {
                    info.remote = Some(remote.to_string());
                    info.remote_branch = Some(branch.to_string());
                }
            }
        }
        if let (Some(local), Some(remote)) = (head_target, up_ref.target()) {
            if let Ok((ahead, behind)) = self.repo.graph_ahead_behind(local, remote) {
                info.ahead = ahead;
                info.behind = behind;
            }
        }
        info
    }

    pub fn remote_names(&self) -> Vec<String> {
        self.repo
            .remotes()
            .map(|a| a.iter().flatten().map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

    pub fn default_remote(&self) -> Option<String> {
        let names = self.remote_names();
        if names.iter().any(|n| n == "origin") {
            return Some("origin".to_string());
        }
        names.into_iter().next()
    }
}

pub fn short_oid(oid: &Oid) -> String {
    let s = oid.to_string();
    s[..s.len().min(7)].to_string()
}

/// Resolve a revision string to a commit.
pub fn resolve_commit<'a>(repo: &'a Repository, rev: &str) -> Result<git2::Commit<'a>> {
    let obj = repo.revparse_single(rev).map_err(|e| {
        let mut err = git_error(e, &format!("find revision '{rev}'"));
        if err.kind == ErrorKind::NotFound {
            err.message = format!("Revision or path '{rev}' was not found in this repository.");
            err.hints = vec![
                "Check the spelling, or run `kit log --oneline` to see recent commits.".into(),
                "Use `kit status` to see branches and current state.".into(),
            ];
        }
        err
    })?;
    obj.peel_to_commit().map_err(|e| {
        let mut err = git_error(e, &format!("resolve '{rev}' to a commit"));
        err.message = format!("'{rev}' does not point to a commit.");
        err
    })
}

/// Resolve a revision to a tree (peeling tags and commits).
pub fn resolve_tree<'a>(repo: &'a Repository, rev: &str) -> Result<git2::Tree<'a>> {
    let obj = repo
        .revparse_single(rev)
        .map_err(|e| git_error(e, &format!("find revision '{rev}'")))?;
    obj.peel_to_tree()
        .map_err(|e| git_error(e, &format!("resolve '{rev}' to a tree")))
}

/// Whether the repository currently has an operation in progress.
pub fn operation_in_progress(repo: &Repository) -> Option<&'static str> {
    use git2::RepositoryState as S;
    match repo.state() {
        S::Clean => None,
        S::Merge => Some("merge"),
        S::Revert | S::RevertSequence => Some("revert"),
        S::CherryPick | S::CherryPickSequence => Some("cherry-pick"),
        S::Bisect => Some("bisect"),
        S::Rebase | S::RebaseInteractive | S::RebaseMerge => Some("rebase"),
        S::ApplyMailbox | S::ApplyMailboxOrRebase => Some("am"),
    }
}

/// Build remote callbacks that use credential helpers, env tokens, the SSH
/// agent and standard SSH keys — without ever logging secrets.
pub fn remote_callbacks(config: Option<Config>) -> RemoteCallbacks<'static> {
    let mut callbacks = RemoteCallbacks::new();
    let cfg = config.or_else(|| Config::open_default().ok());
    let state = Arc::new(Mutex::new(CredState::default()));
    callbacks.credentials(move |url, username_from_url, allowed| {
        produce_credential(cfg.as_ref(), url, username_from_url, allowed, &state)
    });
    callbacks
}

/// Which credential methods have already been offered for this connection.
///
/// libgit2 calls the credentials callback again whenever a method is refused
/// by the server. Returning the same failing method forever makes libgit2 loop
/// until the network times out, so each method is offered at most once and the
/// callback walks through the fallbacks (explicit key, agent, key files).
#[derive(Default)]
struct CredState {
    ssh_explicit_tried: bool,
    ssh_agent_tried: bool,
    ssh_key_index: usize,
    https_helper_tried: bool,
    https_token_tried: bool,
    https_default_tried: bool,
}

fn load_ssh_key(user: &str, key: &Path) -> std::result::Result<Cred, String> {
    let pubkey = key.with_extension(format!(
        "{}pub",
        key.extension()
            .and_then(|e| e.to_str())
            .map(|e| format!("{e}."))
            .unwrap_or_default()
    ));
    let pub_opt = if pubkey.is_file() {
        Some(pubkey.as_path())
    } else {
        None
    };
    let passphrase = std::env::var("KIT_SSH_KEY_PASSPHRASE").ok();
    Cred::ssh_key(user, pub_opt, key, passphrase.as_deref()).map_err(|e| e.message().to_string())
}

fn agent_available() -> bool {
    std::env::var_os("SSH_AUTH_SOCK")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

fn auth_error(message: String) -> git2::Error {
    git2::Error::new(git2::ErrorCode::Auth, git2::ErrorClass::Ssh, message)
}

fn produce_credential(
    cfg: Option<&Config>,
    url: &str,
    username_from_url: Option<&str>,
    allowed: CredentialType,
    state: &Mutex<CredState>,
) -> std::result::Result<Cred, git2::Error> {
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    let mut last_err: Option<String> = None;

    if allowed.is_ssh_key() {
        let user = username_from_url.unwrap_or("git");
        // 1. An explicitly configured key wins over the agent and defaults.
        if !st.ssh_explicit_tried {
            st.ssh_explicit_tried = true;
            if let Ok(p) = std::env::var("KIT_SSH_KEY") {
                if !p.is_empty() {
                    let key = PathBuf::from(&p);
                    match load_ssh_key(user, &key) {
                        Ok(c) => return Ok(c),
                        Err(e) => {
                            last_err = Some(format!("KIT_SSH_KEY {}: {e}", key.display()));
                        }
                    }
                }
            }
        }
        // 2. The user's SSH agent, once, and only when an agent socket is set.
        if !st.ssh_agent_tried {
            st.ssh_agent_tried = true;
            if agent_available() {
                match Cred::ssh_key_from_agent(user) {
                    Ok(c) => return Ok(c),
                    Err(e) => last_err = Some(e.message().to_string()),
                }
            }
        }
        // 3. Standard key files one per callback so a rejected key falls
        //    through to the next candidate instead of looping.
        if let Some(home) = dirs::home_dir() {
            let candidates = ["id_ed25519", "id_ecdsa", "id_rsa"];
            while st.ssh_key_index < candidates.len() {
                let key = home.join(".ssh").join(candidates[st.ssh_key_index]);
                st.ssh_key_index += 1;
                if !key.is_file() {
                    continue;
                }
                match load_ssh_key(user, &key) {
                    Ok(c) => return Ok(c),
                    Err(e) => last_err = Some(format!("{}: {e}", key.display())),
                }
            }
        }
        return Err(auth_error(format!(
            "No usable SSH key accepted for {url}. Start ssh-agent, add a key or set KIT_SSH_KEY.{}",
            last_err.map(|e| format!(" ({e})")).unwrap_or_default()
        )));
    }

    if allowed.is_user_pass_plaintext() || allowed.is_username() || allowed.is_default() {
        if allowed.is_user_pass_plaintext() {
            if !st.https_helper_tried {
                st.https_helper_tried = true;
                if let Some(cfg) = cfg {
                    if let Ok(cred) = Cred::credential_helper(cfg, url, username_from_url) {
                        return Ok(cred);
                    }
                }
            }
            if !st.https_token_tried {
                st.https_token_tried = true;
                let token = ["KIT_TOKEN", "GIT_TOKEN", "GITHUB_TOKEN"]
                    .iter()
                    .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
                if let Some(token) = token {
                    let user = username_from_url.unwrap_or("x-access-token");
                    return Cred::userpass_plaintext(user, &token);
                }
            }
        }
        if allowed.is_default() && !st.https_default_tried {
            st.https_default_tried = true;
            if let Ok(cred) = Cred::default() {
                return Ok(cred);
            }
        }
        return Err(auth_error(format!(
            "Authentication requires credentials for {url}, but no credential helper produced any. Run `gh auth login`, configure a Git credential helper, or set KIT_TOKEN."
        )));
    }

    if allowed.is_ssh_memory() || allowed.is_ssh_custom() {
        return Err(auth_error(
            "This SSH authentication method is not supported by libgit2; use an SSH agent or key file."
                .into(),
        ));
    }

    Err(auth_error(format!(
        "No supported authentication method for {url}. {}",
        last_err.unwrap_or_default()
    )))
}

#[derive(Debug, Clone, Serialize)]
pub struct RefUpdate {
    pub refname: String,
    pub old: String,
    pub new: String,
}

/// Fetch from a configured remote. Returns the reference updates reported by
/// libgit2's update-tips callback.
pub fn do_fetch(
    ctx: &Ctx,
    remote_name: &str,
    prune: bool,
    tags: bool,
    _ui: &Ui,
) -> Result<Vec<RefUpdate>> {
    let mut remote = ctx
        .repo
        .find_remote(remote_name)
        .map_err(|e| missing_remote(ctx, remote_name, e))?;
    let updates: Arc<Mutex<Vec<RefUpdate>>> = Arc::new(Mutex::new(Vec::new()));
    let mut cbs = remote_callbacks(ctx.repo.config().ok());
    let updates_cb = updates.clone();
    cbs.update_tips(move |refname, old, new| {
        if old != new {
            if let Ok(mut v) = updates_cb.lock() {
                v.push(RefUpdate {
                    refname: refname.to_string(),
                    old: old.to_string(),
                    new: new.to_string(),
                });
            }
        }
        true
    });
    let mut opts = FetchOptions::new();
    opts.remote_callbacks(cbs);
    if prune {
        opts.prune(FetchPrune::On);
    }
    if tags {
        opts.download_tags(AutotagOption::All);
    }
    remote
        .fetch(&[] as &[&str], Some(&mut opts), Some("fetch"))
        .map_err(|e| {
            let mut err = git_error(e, &format!("fetch from '{remote_name}'"));
            if err.kind == ErrorKind::Generic || err.kind == ErrorKind::Network {
                err.hints.push(format!(
                    "Check the URL with `kit remote` and your network connection, then retry `kit fetch {remote_name}`."
                ));
            }
            err
        })?;
    let out = updates.lock().map(|v| v.clone()).unwrap_or_default();
    Ok(out)
}

pub fn missing_remote(ctx: &Ctx, name: &str, e: git2::Error) -> KitError {
    let names = ctx.repo.remotes().ok();
    missing_remote_from_names(name, e, &names)
}

pub fn missing_remote_from_names(
    name: &str,
    e: git2::Error,
    names: &Option<git2::string_array::StringArray>,
) -> KitError {
    let names: Vec<String> = names
        .as_ref()
        .map(|a| a.iter().flatten().map(|s| s.to_string()).collect())
        .unwrap_or_default();
    let hint = if names.is_empty() {
        "No remotes are configured. Add one with `kit remote add origin <url>`.".to_string()
    } else {
        format!("Configured remotes: {}.", names.join(", "))
    };
    let mut err = git_error(e, &format!("find remote '{name}'"));
    if err.kind == ErrorKind::NotFound || err.kind == ErrorKind::Generic {
        err.kind = ErrorKind::NotFound;
        err.message = format!("Remote '{name}' is not configured.");
        err.hints = vec![hint, "See configured remotes with `kit remote`.".into()];
        err.changed = Some("Nothing was changed.".into());
    }
    err
}

#[derive(Debug, Clone, Serialize)]
pub struct PushReport {
    pub remote: String,
    pub refspecs: Vec<String>,
    pub updates: Vec<RefUpdate>,
}

/// Push the given refspecs, refusing force pushes and reporting server-side
/// rejections as errors.
pub fn do_push(ctx: &Ctx, remote_name: &str, refspecs: &[String]) -> Result<PushReport> {
    let mut remote = ctx
        .repo
        .find_remote(remote_name)
        .map_err(|e| missing_remote(ctx, remote_name, e))?;
    if refspecs.is_empty() {
        return Err(KitError::usage(
            "Nothing to push: no branch or refspec was selected.",
        ));
    }
    for spec in refspecs {
        if spec.starts_with('+') {
            return Err(KitError::safety(
                "kit does not perform force pushes. Remove the '+' from the refspec.",
            )
            .with_changed("The remote was not changed.")
            .with_hints([
                "If the remote rejected a push, run `kit sync` to integrate its commits first.",
            ]));
        }
    }
    type RejectedRefs = Arc<Mutex<Vec<(String, Option<String>)>>>;
    let rejected: RejectedRefs = Arc::new(Mutex::new(Vec::new()));
    let mut cbs = remote_callbacks(ctx.repo.config().ok());
    let rejected_cb = rejected.clone();
    cbs.push_update_reference(move |refname, msg| {
        if let Some(m) = msg {
            if let Ok(mut v) = rejected_cb.lock() {
                v.push((refname.to_string(), Some(m.to_string())));
            }
        }
        Ok(())
    });
    let mut opts = PushOptions::new();
    opts.remote_callbacks(cbs);
    opts.packbuilder_parallelism(if ctx.cfg.performance.parallel { 0 } else { 1 });
    let typed: Vec<&str> = refspecs.iter().map(|s| s.as_str()).collect();
    let result = remote.push(&typed, Some(&mut opts));
    if let Err(e) = result {
        return Err(push_error(e, remote_name));
    }
    let rejects = rejected.lock().map(|v| v.clone()).unwrap_or_default();
    if !rejects.is_empty() {
        let desc: Vec<String> = rejects
            .iter()
            .map(|(r, m)| format!("{r}: {}", m.clone().unwrap_or_else(|| "rejected".into())))
            .collect();
        let mut err = KitError::safety(format!(
            "The remote '{}' rejected the push: {}",
            remote_name,
            desc.join("; ")
        ));
        err.changed = Some("The rejected references were not updated on the remote.".into());
        err.hints = vec![
            "Fetch and integrate remote changes first: `kit sync`.".into(),
            "kit never force-pushes automatically.".into(),
        ];
        return Err(err);
    }
    let updates: Vec<RefUpdate> = refspecs
        .iter()
        .map(|spec| {
            let target = spec.split(':').nth(1).unwrap_or(spec.as_str());
            RefUpdate {
                refname: target.to_string(),
                old: String::new(),
                new: String::new(),
            }
        })
        .collect();
    Ok(PushReport {
        remote: remote_name.to_string(),
        refspecs: refspecs.to_vec(),
        updates,
    })
}

fn push_error(e: git2::Error, remote_name: &str) -> KitError {
    let mut err = git_error(e, &format!("push to '{remote_name}'"));
    match err.kind {
        ErrorKind::Safety | ErrorKind::Conflict => {
            err.changed = Some("The remote was not changed.".into());
            err.hints = vec![
                "The remote has work you do not have. Run `kit sync` (or `kit fetch` then integrate), then push again.".into(),
                "kit never force-pushes automatically.".into(),
            ];
        }
        ErrorKind::Network | ErrorKind::Auth => {
            err.changed = Some("The remote was not changed.".into());
        }
        _ => {}
    }
    err
}

/// Return the local branch name from a `refs/heads/...` ref, if any.
pub fn local_branch_name(full_ref: &str) -> Option<&str> {
    full_ref.strip_prefix("refs/heads/")
}

/// Find a local branch by short name.
pub fn find_local_branch<'a>(repo: &'a Repository, name: &str) -> Result<Branch<'a>> {
    repo.find_branch(name, BranchType::Local).map_err(|e| {
        let mut err = git_error(e, &format!("find branch '{name}'"));
        if err.kind == ErrorKind::NotFound {
            err.message = format!("Branch '{name}' does not exist.");
            err.hints = vec!["List branches with `kit branch`.".into()];
        }
        err
    })
}

/// Move HEAD (the current branch, or detached HEAD) to `oid` and append a
/// reflog entry. HEAD may be unborn: in that case the branch ref is created.
pub fn update_head_ref(repo: &Repository, oid: Oid, reflog_msg: &str) -> Result<()> {
    let head = repo
        .find_reference("HEAD")
        .map_err(|e| git_error(e, "read HEAD"))?;
    let target = head.symbolic_target().map(|s| s.to_string());
    drop(head);
    if let Some(target) = target {
        // Update or create the branch that HEAD points to.
        // `reference` updates an existing ref with force=true or creates it.
        repo.reference(&target, oid, true, reflog_msg)
            .kit(reflog_msg)?;
    } else {
        repo.set_head_detached(oid).kit(reflog_msg)?;
    }
    Ok(())
}

/// Create a signature with an explicit name/email and the current time.
pub fn now_signature(name: &str, email: &str) -> Result<Signature<'static>> {
    let (secs, tz) = kit_core::timeutil::now_with_tz();
    let offset_min = kit_core::timeutil::parse_offset(&tz).unwrap_or(0) / 60;
    Signature::new(name, email, &git2::Time::new(secs, offset_min)).kit("create commit signature")
}

/// Parse an author string of the form `Name <email>`.
pub fn parse_author(spec: &str) -> Result<(String, String)> {
    let spec = spec.trim();
    if let (Some(lt), Some(gt)) = (spec.rfind('<'), spec.rfind('>')) {
        if lt < gt {
            let name = spec[..lt].trim();
            let email = spec[lt + 1..gt].trim();
            if !name.is_empty() && !email.is_empty() {
                return Ok((name.to_string(), email.to_string()));
            }
        }
    }
    Err(KitError::usage(format!(
        "Author must be in the form 'Name <email>' (got {spec:?})."
    )))
}

/// Open a repository at an explicit path (used by tests and init flows).
pub fn open_at(path: &Path) -> Result<Ctx> {
    let repo = Repository::discover(path).map_err(|e| {
        if matches!(
            e.code(),
            git2::ErrorCode::NotFound | git2::ErrorCode::InvalidSpec
        ) {
            KitError::not_repository(format!("No Git repository found at {}", path.display()))
        } else {
            git_error(e, "open the repository")
        }
    })?;
    Ctx::from_repo(repo)
}
