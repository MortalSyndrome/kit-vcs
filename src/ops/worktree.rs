//! Linked worktrees: list, add, remove, lock and unlock.

use crate::ctx::{resolve_commit, short_oid, Ctx};
use crate::error::{git_error, GitResultExt};
use crate::interact::confirm;
use crate::ops::branch::validate_new_branch_name;
use crate::ops::status::collect_status;
use crate::term::Ui;
use git2::{BranchType, Repository, WorktreeAddOptions, WorktreeLockStatus, WorktreePruneOptions};
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct WorktreeInfo {
    pub name: String,
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub short_id: Option<String>,
    pub locked: bool,
    pub lock_reason: Option<String>,
    pub valid: bool,
    pub is_main: bool,
    pub current: bool,
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn worktree_branch(repo: &Repository, path: &Path) -> (Option<String>, Option<git2::Oid>) {
    // Open the linked worktree to inspect its HEAD (best effort).
    let p = canonical(path);
    if let Ok(wt_repo) = Repository::open(&p) {
        let branch = if wt_repo.head_detached().unwrap_or(false) {
            None
        } else {
            wt_repo
                .head()
                .ok()
                .and_then(|h| h.shorthand().map(|s| s.to_string()))
        };
        let head = wt_repo.head().ok().and_then(|h| h.target());
        return (branch, head);
    }
    let _ = repo;
    (None, None)
}

pub fn list_worktrees(ctx: &Ctx) -> Result<Vec<WorktreeInfo>> {
    let repo = &ctx.repo;
    let current_root = canonical(&ctx.root);
    let mut out = Vec::new();
    // The main worktree.
    if !ctx.bare {
        let path = repo
            .workdir()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| ctx.root.clone());
        let (branch, head) = worktree_branch(repo, &path);
        out.push(WorktreeInfo {
            name: "(main)".into(),
            path: canonical(&path).display().to_string(),
            branch,
            short_id: head.as_ref().map(short_oid),
            head: head.map(|h| h.to_string()),
            locked: false,
            lock_reason: None,
            valid: true,
            is_main: true,
            current: canonical(&path) == current_root,
        });
    }
    if let Ok(names) = repo.worktrees() {
        for name in names.iter().flatten() {
            let Ok(wt) = repo.find_worktree(name) else {
                continue;
            };
            let locked = match wt.is_locked() {
                Ok(WorktreeLockStatus::Locked(reason)) => (true, reason),
                _ => (false, None),
            };
            let path = wt.path().to_path_buf();
            let (branch, head) = worktree_branch(repo, &path);
            out.push(WorktreeInfo {
                name: name.to_string(),
                path: path.display().to_string(),
                branch,
                short_id: head.as_ref().map(short_oid),
                head: head.map(|h| h.to_string()),
                locked: locked.0,
                lock_reason: locked.1,
                valid: wt.validate().is_ok(),
                is_main: false,
                current: canonical(&path) == current_root,
            });
        }
    }
    Ok(out)
}

pub fn print_worktrees(ui: &Ui, list: &[WorktreeInfo]) -> Result<()> {
    if ui.json {
        return ui.print_json(&serde_json::json!({ "worktrees": list }));
    }
    let width = list.iter().map(|w| w.path.len()).max().unwrap_or(0);
    for w in list {
        let marker = if w.current { "*" } else { " " };
        let branch = match &w.branch {
            Some(b) => format!("[{}]", ui.sky(b)),
            None => format!("[detached {}]", w.short_id.as_deref().unwrap_or("")),
        };
        let mut flags = Vec::new();
        if w.locked {
            flags.push("locked".to_string());
        }
        if !w.valid {
            flags.push("prunable".to_string());
        }
        ui.say(&format!(
            "{marker} {:<width$}  {} {}{}",
            w.path,
            branch,
            w.name,
            if flags.is_empty() {
                String::new()
            } else {
                format!(" ({})", flags.join(", "))
            },
            width = width
        ));
    }
    Ok(())
}

fn derive_name(path: &Path) -> Result<String> {
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            KitError::usage(format!(
                "Could not derive a worktree name from {}",
                path.display()
            ))
        })?;
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('.').to_string();
    if cleaned.is_empty() || cleaned.starts_with('-') {
        return Err(KitError::usage(format!(
            "'{base}' cannot be used as a worktree name. Rename the folder."
        )));
    }
    Ok(cleaned)
}

fn find_worktree(repo: &Repository, target: &str) -> Result<git2::Worktree> {
    if let Ok(wt) = repo.find_worktree(target) {
        return Ok(wt);
    }
    // Try matching by path.
    let want = canonical(Path::new(target));
    if let Ok(names) = repo.worktrees() {
        for name in names.iter().flatten() {
            if let Ok(wt) = repo.find_worktree(name) {
                if canonical(wt.path()) == want {
                    return Ok(wt);
                }
            }
        }
        // Finally allow the branch checked out in a linked worktree.
        for name in names.iter().flatten() {
            if let Ok(wt) = repo.find_worktree(name) {
                let (branch, _) = worktree_branch(repo, wt.path());
                if branch.as_deref() == Some(target) {
                    return Ok(wt);
                }
            }
        }
    }
    Err(KitError::not_found(format!(
        "No linked worktree named or located at '{target}'."
    ))
    .with_changed("Nothing was changed.")
    .with_hints(["List worktrees with `kit worktree list`."]))
}

pub fn add_worktree(
    ctx: &Ctx,
    path: &str,
    branch: Option<&str>,
    create_new: bool,
    start: Option<&str>,
    ui: &Ui,
) -> Result<WorktreeInfo> {
    ctx.require_worktree("add a worktree")?;
    let repo = &ctx.repo;
    let target = PathBuf::from(path);
    let target_abs = if target.is_absolute() {
        target.clone()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| ctx.root.clone())
            .join(&target)
    };
    if target_abs.exists() {
        let non_empty = target_abs
            .read_dir()
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
        if !target_abs.is_dir() || non_empty {
            return Err(KitError::safety(format!(
                "Worktree path '{}' already exists and is not an empty folder.",
                target_abs.display()
            ))
            .with_changed("Nothing was changed."));
        }
    }
    let name = derive_name(&target_abs)?;
    if repo.find_worktree(&name).is_ok() {
        return Err(
            KitError::safety(format!("A worktree named '{name}' already exists."))
                .with_changed("Nothing was changed."),
        );
    }
    if let Some(parent) = target_abs.parent() {
        if !parent.exists() {
            std::fs::create_dir_all(parent).map_err(|e| {
                KitError::generic(format!("Could not create {}: {e}", parent.display()))
            })?;
        }
    }

    // Decide which branch the new worktree checks out.
    let branch_name: String;
    let mut created_branch = false;
    let start_rev = start.unwrap_or("HEAD");
    match branch {
        Some(b) => {
            validate_new_branch_name(b)?;
            branch_name = b.to_string();
            if repo.find_branch(b, BranchType::Local).is_ok() {
                if create_new {
                    return Err(KitError::safety(format!(
                        "Branch '{b}' already exists, so it cannot be created again with -b."
                    ))
                    .with_changed("Nothing was changed.")
                    .with_hints([
                        format!(
                            "Check the existing branch out instead: kit worktree add {path} {b}"
                        ),
                        format!(
                            "Or choose a new branch name: kit worktree add {path} -b <new-name>"
                        ),
                    ]));
                }
            } else if create_new {
                // Create the branch from the requested start point (default HEAD).
                let start_commit = resolve_commit(repo, start_rev).map_err(|mut e| {
                    e.message =
                        format!("Cannot create branch '{b}': '{start_rev}' is not a known commit.");
                    e
                })?;
                repo.branch(b, &start_commit, false).kit_with(
                    "create worktree branch",
                    "The worktree was not created.",
                    &[],
                )?;
                created_branch = true;
            } else if let Ok(start_commit) = resolve_commit(repo, b) {
                // A commit-ish (for example origin/feature or a tag): create a
                // local branch with that name at the commit.
                repo.branch(b, &start_commit, false).kit_with(
                    "create worktree branch",
                    "The worktree was not created.",
                    &[],
                )?;
                created_branch = true;
            } else {
                return Err(KitError::not_found(format!(
                    "Branch '{b}' does not exist locally, and it is not a known commit."
                ))
                .with_changed("Nothing was changed.")
                .with_hints([
                    format!("Create it as a new branch: kit worktree add {path} -b {b}"),
                    format!("Or check out the current commit on a new branch named after the folder: kit worktree add {path}"),
                ]));
            }
        }
        None => {
            if create_new {
                return Err(KitError::usage(
                    "Name the new branch with -b: kit worktree add -b <new-branch> <path>",
                ));
            }
            branch_name = name.clone();
            if repo.find_branch(&branch_name, BranchType::Local).is_ok() {
                return Err(KitError::safety(format!(
                    "Branch '{branch_name}' already exists. Choose another folder name or pass the branch to check out: kit worktree add {path} {branch_name}"
                ))
                .with_changed("Nothing was changed."));
            }
            created_branch = true;
        }
    }

    // -b style: `branch` given but doesn't exist and doesn't resolve → branch
    // from HEAD when valid_new_branch. (Handled by the caller with branches.)
    let reference_name = format!("refs/heads/{branch_name}");
    if repo.find_reference(&reference_name).is_err() {
        let head = resolve_commit(repo, "HEAD").map_err(|_| {
            KitError::safety("Cannot create a worktree branch before the first commit.")
                .with_changed("Nothing was changed.")
                .with_hints(["Create a commit first with `kit commit -m \"Initial commit\"`."])
        })?;
        repo.branch(&branch_name, &head, false).kit_with(
            "create worktree branch",
            "The worktree was not created.",
            &[],
        )?;
        created_branch = true;
    }
    let reference = repo
        .find_reference(&reference_name)
        .kit("read worktree branch reference")?;
    let mut opts = WorktreeAddOptions::new();
    opts.reference(Some(&reference));
    let wt =
        repo.worktree(&name, &target_abs, Some(&opts))
            .map_err(|e| {
                let mut err = git_error(e, "add worktree");
                err.changed = Some("The worktree was not created.".into());
                let msg = err.message.to_ascii_lowercase();
                if msg.contains("already checked out") || msg.contains("already exists") {
                    err.hints = vec![
                format!("Branch '{branch_name}' may already be checked out in another worktree."),
                "Choose another branch or list worktrees with `kit worktree list`.".into(),
            ];
                }
                err
            })?;
    let wt_path = wt.path().to_path_buf();
    let info = WorktreeInfo {
        name: name.clone(),
        path: canonical(&wt_path).display().to_string(),
        branch: Some(branch_name.clone()),
        short_id: ctx.head_oid().map(|o| short_oid(&o)),
        head: ctx.head_oid().map(|o| o.to_string()),
        locked: false,
        lock_reason: None,
        valid: true,
        is_main: false,
        current: false,
    };
    if ui.json {
        ui.print_json(&info)?;
    } else {
        ui.say(&format!(
            "Created worktree '{}' at {} on branch '{}'{}.",
            ui.sky(&name),
            info.path,
            ui.sky(&branch_name),
            if created_branch { " (new branch)" } else { "" }
        ));
        ui.say(&format!(
            "Open a terminal there and work as usual: cd {}",
            info.path
        ));
    }
    Ok(info)
}

pub fn remove_worktree(ctx: &Ctx, target: &str, force: bool, yes: bool, ui: &Ui) -> Result<()> {
    ctx.require_worktree("remove a worktree")?;
    let repo = &ctx.repo;
    let wt = find_worktree(repo, target)?;
    let name = wt.name().unwrap_or(target).to_string();
    let path = wt.path().to_path_buf();
    if canonical(&path) == canonical(&ctx.root) {
        return Err(
            KitError::safety("Refusing to remove the worktree you are currently in.")
                .with_changed("Nothing was changed.")
                .with_hints(["Run the command from the main repository or another worktree."]),
        );
    }
    if let Ok(WorktreeLockStatus::Locked(reason)) = wt.is_locked() {
        if !force {
            return Err(KitError::safety(format!(
                "Worktree '{name}' is locked{}.",
                reason.map(|r| format!(" ({r})")).unwrap_or_default()
            ))
            .with_changed("Nothing was changed.")
            .with_hints([
                format!("Unlock it first: kit worktree unlock {name}"),
                "Or pass --force to remove it anyway.".into(),
            ]));
        }
    }

    // Refuse to discard uncommitted work unless --force was given.
    let mut dirty = 0usize;
    let mut checked = false;
    if let Ok(wt_repo) = Repository::open(&path) {
        checked = true;
        if let Ok(report) = collect_status(&wt_repo) {
            dirty = report
                .files
                .iter()
                .filter(|f| f.staged_change || f.unstaged_change || f.conflicted)
                .count();
            if report.files.iter().any(|f| f.code == "??") {
                dirty += report.files.iter().filter(|f| f.code == "??").count();
            }
        }
    }
    if checked && dirty > 0 && !force {
        return Err(KitError::safety(format!(
            "Worktree '{name}' has {dirty} uncommitted change(s)."
        ))
        .with_changed("The worktree was not removed.")
        .with_hints([
            format!("Commit or stash changes in {} first.", path.display()),
            "Or discard them explicitly with: kit worktree remove <worktree> --force".into(),
        ]));
    }
    if ctx.cfg.workflow.confirm_destructive_actions {
        let mut prompt = format!("Remove worktree '{name}' at {}?", path.display());
        if dirty > 0 {
            prompt.push_str(&format!(
                "\nWarning: {dirty} uncommitted change(s) in that worktree will be discarded."
            ));
        }
        confirm(ui, yes, &prompt).map_err(|mut e| {
            if e.kind == ErrorKind::Cancelled {
                e.changed = Some("Nothing was changed.".into());
            }
            e
        })?;
    }
    let mut popts = WorktreePruneOptions::new();
    popts.valid(true).working_tree(true).locked(force);
    wt.prune(Some(&mut popts)).map_err(|e| {
        let mut err = git_error(e, "remove worktree");
        err.changed = Some("The worktree may not have been fully removed.".into());
        err.hints = vec![
            "Close any programs using files in the worktree and try again.".into(),
            "If it is locked, run `kit worktree unlock <name>` first.".into(),
        ];
        err
    })?;
    if ui.json {
        ui.print_json(&serde_json::json!({ "removed": name, "path": path.display().to_string() }))?;
    } else {
        ui.say(&format!(
            "Removed worktree '{}' at {}.",
            ui.sky(&name),
            path.display()
        ));
        ui.say("Its branch (if any) still exists; delete it with `kit branch delete <name>` when you no longer need it.");
    }
    Ok(())
}

pub fn lock_worktree(
    ctx: &Ctx,
    target: &str,
    unlock: bool,
    reason: Option<&str>,
    ui: &Ui,
) -> Result<()> {
    let wt = find_worktree(&ctx.repo, target)?;
    let name = wt.name().unwrap_or(target).to_string();
    if unlock {
        wt.unlock()
            .kit_with("unlock worktree", "The worktree was not unlocked.", &[])?;
    } else {
        wt.lock(reason)
            .kit_with("lock worktree", "The worktree was not locked.", &[])?;
    }
    if ui.json {
        ui.print_json(&serde_json::json!({ "worktree": name, "locked": !unlock }))?;
    } else if unlock {
        ui.say(&format!("Unlocked worktree '{}'.", ui.sky(&name)));
    } else {
        ui.say(&format!("Locked worktree '{}'.", ui.sky(&name)));
    }
    Ok(())
}
