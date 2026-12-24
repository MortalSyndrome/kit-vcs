//! Repository creation: `init`, `new` and `clone`.

use crate::ctx::{remote_callbacks, short_oid, Ctx};
use crate::error::git_error;
use crate::ops::branch::list_branches;
use crate::ops::remote::list_remotes;
use crate::term::Ui;
use git2::build::CheckoutBuilder;
use git2::{BranchType, FetchOptions, FetchPrune, Oid, Repository, RepositoryInitOptions};
use kit_core::config::KitConfig;
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct InitOutcome {
    pub path: String,
    pub git_dir: String,
    pub bare: bool,
    pub branch: String,
    pub reinitialized: bool,
}

fn canonical_or_self(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Initialize a repository at `path` (created if missing).
pub fn init(path: Option<&Path>, bare: bool, branch: Option<&str>) -> Result<InitOutcome> {
    let target = match path {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir().map_err(|e| {
            KitError::generic(format!("Could not determine current directory: {e}"))
        })?,
    };
    if target.exists() && !target.is_dir() {
        return Err(KitError::usage(format!(
            "Cannot initialize a repository at {}: it is a file, not a directory.",
            target.display()
        )));
    }
    let cfg = KitConfig::load(None)?;
    let branch = branch
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cfg.core.default_branch.clone());
    // Validate with Git's rules through libgit2 (via Branch::name_is_valid).
    if !git2::Branch::name_is_valid(&branch).unwrap_or(false) {
        return Err(KitError::usage(format!(
            "'{branch}' is not a valid branch name. Use a name like 'main' or 'master'."
        )));
    }
    let existed = target.join(if bare { "HEAD" } else { ".git" }).exists();
    let mut opts = RepositoryInitOptions::new();
    opts.bare(bare)
        .mkdir(true)
        .mkpath(true)
        .initial_head(&branch)
        .external_template(true);
    let repo = Repository::init_opts(&target, &opts).map_err(|e| {
        let mut err = git_error(e, &format!("initialize repository at {}", target.display()));
        err.changed = Some("No repository was created.".into());
        err.hints = vec![
            "Check that the directory path is correct and writable.".into(),
            "Use a path inside your home directory or a writable workspace.".into(),
        ];
        err
    })?;
    let root = canonical_or_self(&target);
    let outcome = InitOutcome {
        git_dir: repo.path().display().to_string(),
        path: root.display().to_string(),
        bare,
        branch,
        reinitialized: existed && !bare && target.join(".git").is_dir() && existed,
    };
    Ok(outcome)
}

pub fn print_init(ui: &Ui, out: &InitOutcome) -> Result<()> {
    if ui.json {
        return ui.print_json(out);
    }
    if out.reinitialized {
        ui.say(&format!(
            "Reinitialized existing Git repository in {}",
            ui.sky(&out.path)
        ));
    } else if out.bare {
        ui.say(&format!(
            "Initialized empty bare Git repository in {}",
            ui.sky(&out.path)
        ));
    } else {
        ui.say(&format!(
            "Initialized empty Git repository in {}",
            ui.sky(&out.path)
        ));
        ui.say(&format!(
            "Default branch: '{}'. Nothing is committed yet.",
            ui.sky(&out.branch)
        ));
        ui.say("Next steps:");
        ui.say("  1. Create or copy your files into this folder.");
        ui.say("  2. Stage them:      kit add .");
        ui.say("  3. Save a snapshot: kit commit -m \"Initial commit\"");
    }
    Ok(())
}

/// `kit new <name>`: create a directory and initialize a repository inside it.
pub fn new_project(name: &str, branch: Option<&str>, ui: &Ui) -> Result<InitOutcome> {
    if name.trim().is_empty() {
        return Err(KitError::usage("Specify a directory name: kit new <name>"));
    }
    let target = PathBuf::from(name);
    if target.exists() {
        let non_empty = std::fs::read_dir(&target)
            .map(|mut it| it.next().is_some())
            .unwrap_or(true);
        if non_empty {
            return Err(KitError::safety(format!(
                "'{}' already exists and is not empty.",
                target.display()
            ))
            .with_changed("Nothing was changed.")
            .with_hints([
                "Choose a new name: kit new <another-name>".to_string(),
                format!(
                    "Or initialize the existing folder: cd {} && kit init",
                    target.display()
                ),
            ]));
        }
    }
    let out = init(Some(&target), false, branch)?;
    if ui.json {
        ui.print_json(&out)?;
    } else {
        ui.say(&format!("Created new project folder {}", ui.sky(&out.path)));
        ui.say(&format!(
            "Initialized an empty Git repository on branch '{}'.",
            out.branch
        ));
        ui.say("Next steps:");
        ui.say(&format!("  cd {name}"));
        ui.say("  (add your files)");
        ui.say("  kit add .");
        ui.say("  kit commit -m \"Initial commit\"");
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct CloneOutcome {
    pub path: String,
    pub url: String,
    pub bare: bool,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub short_id: Option<String>,
    pub remotes: Vec<String>,
}

fn clone_error(e: git2::Error, url: &str) -> KitError {
    let mut err = git_error(e, &format!("clone '{url}'"));
    match err.kind {
        ErrorKind::Auth => {
            err.changed = Some("No files were cloned.".into());
            err.hints = vec![
                "For HTTPS, sign in with `gh auth login` (GitHub), configure a Git credential helper, or set KIT_TOKEN.".into(),
                "For SSH, make sure your key is loaded: ssh-add ~/.ssh/id_ed25519 (or set KIT_SSH_KEY).".to_string(),
                "Check the URL: kit clone git@github.com:you/project.git or https://github.com/you/project.git".into(),
            ];
        }
        ErrorKind::Network | ErrorKind::Generic => {
            err.changed = Some("No files were cloned.".into());
            err.hints = vec![
                "Check the URL and your network connection, then try again.".into(),
                "Private repositories need authentication (see `kit help clone`).".into(),
            ];
        }
        ErrorKind::NotFound => {
            err.changed = Some("No files were cloned.".into());
        }
        _ => {}
    }
    err
}

/// Clone `url` into `dest` (or a directory derived from the URL).
pub fn clone(
    url: &str,
    dest: Option<&Path>,
    branch: Option<&str>,
    bare: bool,
    ui: &Ui,
) -> Result<CloneOutcome> {
    let url = url.trim();
    if url.is_empty() {
        return Err(KitError::usage(
            "Specify a repository URL: kit clone <url> [folder]",
        ));
    }
    let dest = match dest {
        Some(d) => d.to_path_buf(),
        None => derive_dest(url)?,
    };
    if dest.exists() {
        let non_empty = dest
            .read_dir()
            .map(|mut it| it.next().is_some())
            .unwrap_or(true);
        if non_empty {
            return Err(KitError::safety(format!(
                "Destination '{}' already exists and is not empty.",
                dest.display()
            ))
            .with_changed("Nothing was changed.")
            .with_hints(["Choose another folder name: kit clone <url> <folder>"]));
        }
    }
    let mut cbs = remote_callbacks(None);
    // Progress lines only for verbose human runs.
    if ui.verbose > 0 && !ui.json {
        cbs.transfer_progress(move |stats| {
            if stats.received_objects() == stats.total_objects() {
                eprintln!("Received {} objects.", stats.total_objects());
            }
            true
        });
    }
    let mut fo = FetchOptions::new();
    fo.remote_callbacks(cbs);
    fo.prune(FetchPrune::On);
    let mut builder = git2::build::RepoBuilder::new();
    builder.fetch_options(fo);
    if bare {
        builder.bare(true);
    }
    if let Some(b) = branch {
        builder.branch(b);
    }
    let repo = builder.clone(url, &dest).map_err(|e| clone_error(e, url))?;
    // Cloning an empty repository leaves HEAD at libgit2's fallback name
    // instead of the remote's advertised HEAD. libgit2 cannot report the
    // symref of an empty remote, so for local-path remotes read its HEAD file
    // directly, otherwise use kit's configured default branch.
    if !bare && branch.is_none() && repo.head().is_err() {
        let wanted = local_remote_head_branch(url).or_else(|| {
            KitConfig::load(None)
                .ok()
                .map(|c| c.core.default_branch)
                .filter(|b| !b.trim().is_empty())
        });
        if let Some(new_branch) = wanted {
            let new_ref = format!("refs/heads/{new_branch}");
            let old_ref = repo
                .find_reference("HEAD")
                .ok()
                .and_then(|r| r.symbolic_target().map(|s| s.to_string()));
            if old_ref.as_deref() != Some(new_ref.as_str()) && repo.set_head(&new_ref).is_ok() {
                // Remove tracking config libgit2 wrote for its guessed name.
                if let Some(old_branch) = old_ref
                    .as_deref()
                    .and_then(|r| r.strip_prefix("refs/heads/"))
                {
                    if let Ok(mut cfg) = repo.config() {
                        let _ = cfg.remove(&format!("branch.{old_branch}.remote"));
                        let _ = cfg.remove(&format!("branch.{old_branch}.merge"));
                    }
                }
            }
        }
    }
    // A remote's HEAD can point to a branch that does not exist (for example a
    // bare repository initialised with `master` whose work lives on `main`).
    // libgit2 leaves the clone unborn in that case; pick the branch the remote
    // actually has so the user gets a usable working tree.
    let mut fallback: Option<String> = None;
    if !bare && repo.head().is_err() && branch.is_none() {
        if let Some((local, remote_ref, oid)) = pick_remote_fallback_branch(&repo) {
            if let Ok(commit) = repo.find_commit(oid) {
                let obj = commit.into_object();
                let mut co = CheckoutBuilder::new();
                co.safe();
                if repo.checkout_tree(&obj, Some(&mut co)).is_ok()
                    && repo
                        .reference(
                            &format!("refs/heads/{local}"),
                            oid,
                            false,
                            "clone: check out the available default branch",
                        )
                        .is_ok()
                    && repo.set_head(&format!("refs/heads/{local}")).is_ok()
                {
                    if let Ok(mut b) = repo.find_branch(&local, BranchType::Local) {
                        let _ = b.set_upstream(Some(&remote_ref));
                    }
                    fallback = Some(local);
                }
            }
        }
    }
    let ctx = Ctx::from_repo(repo)?;
    let branch_name = ctx
        .current_branch()
        .or_else(|| ctx.upstream_info().remote_branch);
    let head = ctx.head_oid();
    let remotes = ctx.remote_names();
    let branch = branch_name.or_else(|| list_branches(&ctx, false).ok().and_then(|l| l.current));
    let outcome = CloneOutcome {
        path: canonical_or_self(&dest).display().to_string(),
        url: url.to_string(),
        bare,
        short_id: head.as_ref().map(short_oid),
        head: head.map(|o| o.to_string()),
        branch,
        remotes,
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else {
        ui.say(&format!("Cloned into {}", ui.sky(&outcome.path)));
        if let Some(fb) = &fallback {
            ui.say(&format!(
                "The remote's default branch was not available, so '{}' was checked out instead.",
                ui.sky(fb)
            ));
        }
        match (&outcome.branch, &outcome.short_id) {
            (Some(b), Some(id)) => {
                ui.say(&format!("On branch '{}' at {}.", ui.sky(b), ui.yellow(id)))
            }
            (None, Some(id)) => ui.say(&format!("HEAD is at {}.", ui.yellow(id))),
            _ => ui.say("The repository is empty (no commits yet)."),
        }
        if let Ok(rl) = list_remotes(&ctx) {
            if let Some(r) = rl.remotes.first() {
                ui.say(&format!("Remote '{}' → {}", r.name, r.url));
            }
        }
        if let Some(h) = &outcome.head {
            ui.debug(&format!("full HEAD: {h}"));
        }
        if !bare {
            ui.say(&format!("Enter the folder: cd {}", outcome.path));
        }
    }
    Ok(outcome)
}

/// For a clone from a local path (or `file://` URL), read the remote's HEAD
/// symref directly. Returns the branch name when HEAD points at a branch.
fn local_remote_head_branch(url: &str) -> Option<String> {
    let raw_path = if let Some(rest) = url.strip_prefix("file://") {
        rest.to_string()
    } else if url.contains("://") || url.contains('@') {
        return None;
    } else {
        url.to_string()
    };
    let path = PathBuf::from(raw_path);
    for candidate in [path.join(".git").join("HEAD"), path.join("HEAD")] {
        let Ok(text) = std::fs::read_to_string(&candidate) else {
            continue;
        };
        let Some(target) = text.trim().strip_prefix("ref:") else {
            continue;
        };
        if let Some(branch) = target.trim().strip_prefix("refs/heads/") {
            return Some(branch.to_string());
        }
    }
    None
}

/// Find a sensible local branch to check out when a fresh clone is unborn
/// because the remote HEAD names a branch that does not exist.
fn pick_remote_fallback_branch(repo: &Repository) -> Option<(String, String, Oid)> {
    let mut candidates: Vec<(String, String, Oid)> = Vec::new();
    let remotes = repo.remotes().ok()?;
    for remote in remotes.iter().flatten() {
        let prefix = format!("{remote}/");
        if let Ok(iter) = repo.branches(Some(BranchType::Remote)) {
            for pair in iter.flatten() {
                let (branch, _) = pair;
                let Some(full) = branch.name().ok().flatten() else {
                    continue;
                };
                let Some(short) = full.strip_prefix(&prefix) else {
                    continue;
                };
                if let Some(oid) = branch.get().target() {
                    candidates.push((short.to_string(), full.to_string(), oid));
                }
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    if let Some(c) = candidates.iter().find(|c| c.0 == "main") {
        return Some(c.clone());
    }
    if let Some(c) = candidates.iter().find(|c| c.0 == "master") {
        return Some(c.clone());
    }
    if candidates.len() == 1 {
        return candidates.into_iter().next();
    }
    None
}

fn derive_dest(url: &str) -> Result<PathBuf> {
    let trimmed = url.trim_end_matches('/');
    let last = trimmed
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches(".git");
    if last.is_empty() || last == "." || last == ".." {
        return Err(KitError::usage(format!(
            "Could not derive a folder name from '{url}'. Pass one explicitly: kit clone <url> <folder>"
        )));
    }
    Ok(PathBuf::from(last))
}
