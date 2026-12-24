//! Branch management and safe switching.

use crate::ctx::{
    find_local_branch, operation_in_progress, resolve_commit, short_oid, update_head_ref, Ctx,
};
use crate::error::GitResultExt;
use crate::ops::status::ensure_no_conflicts;
use crate::term::Ui;
use git2::build::CheckoutBuilder;
use git2::{Branch, BranchType, Oid, Repository};
use kit_core::error::{KitError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct BranchInfo {
    pub name: String,
    pub remote: bool,
    pub current: bool,
    pub commit: String,
    pub short_id: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BranchList {
    pub current: Option<String>,
    pub detached_at: Option<String>,
    pub branches: Vec<BranchInfo>,
}

fn branch_info(
    repo: &Repository,
    branch: &Branch<'_>,
    current: Option<&str>,
) -> Option<BranchInfo> {
    let reference = branch.get();
    let name = branch.name().ok().flatten()?.to_string();
    let is_remote = branch.get().is_remote();
    let oid = reference.target()?;
    let commit = repo.find_commit(oid).ok()?;
    let summary = commit.summary().unwrap_or("").to_string();
    let mut upstream = None;
    let (mut ahead, mut behind) = (0usize, 0usize);
    if !is_remote {
        if let Ok(up) = branch.upstream() {
            let up_ref = up.get();
            upstream = up_ref
                .shorthand()
                .map(|s| s.to_string())
                .or_else(|| up_ref.name().map(|s| s.to_string()));
            if let Some(up_oid) = up_ref.target() {
                if let Ok((a, b)) = repo.graph_ahead_behind(oid, up_oid) {
                    ahead = a;
                    behind = b;
                }
            }
        }
    }
    Some(BranchInfo {
        current: !is_remote && current == Some(name.as_str()),
        name,
        remote: is_remote,
        commit: oid.to_string(),
        short_id: short_oid(&oid),
        summary,
        upstream,
        ahead,
        behind,
    })
}

pub fn list_branches(ctx: &Ctx, include_remote: bool) -> Result<BranchList> {
    let repo = &ctx.repo;
    let current = ctx.current_branch();
    let detached_at = if repo.head_detached().unwrap_or(false) {
        ctx.head_oid().map(|o| o.to_string())
    } else {
        None
    };
    let mut branches = Vec::new();
    if let Ok(iter) = repo.branches(Some(BranchType::Local)) {
        for b in iter.flatten() {
            if let Some(info) = branch_info(repo, &b.0, current.as_deref()) {
                branches.push(info);
            }
        }
    }
    if include_remote {
        if let Ok(iter) = repo.branches(Some(BranchType::Remote)) {
            for b in iter.flatten() {
                if let Some(info) = branch_info(repo, &b.0, current.as_deref()) {
                    branches.push(info);
                }
            }
        }
    }
    branches.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(BranchList {
        current,
        detached_at,
        branches,
    })
}

pub fn print_branches(ui: &Ui, list: &BranchList) -> Result<()> {
    if ui.json {
        return ui.print_json(list);
    }
    if list.branches.is_empty() {
        ui.say("No branches yet. Create the first commit to start a branch.");
        return Ok(());
    }
    let width = list
        .branches
        .iter()
        .map(|b| b.name.len())
        .max()
        .unwrap_or(0)
        .max(4);
    for b in &list.branches {
        let marker = if b.current { "*" } else { " " };
        let name = if b.current {
            ui.green(&format!("{:<width$}", b.name))
        } else {
            format!("{:<width$}", b.name)
        };
        let mut line = format!("{marker} {name} {} {}", ui.yellow(&b.short_id), b.summary);
        if let Some(up) = &b.upstream {
            let track = if b.ahead == 0 && b.behind == 0 {
                format!("[={up}]")
            } else {
                format!("[{} ahead, {} behind {up}]", b.ahead, b.behind)
            };
            line.push_str(&format!(" {}", ui.dim(&track)));
        }
        ui.say(line.trim_end());
    }
    if let Some(oid) = &list.detached_at {
        ui.say(&format!("(HEAD detached at {})", &oid[..oid.len().min(7)]));
    }
    Ok(())
}

pub fn validate_new_branch_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(KitError::usage("A branch name cannot be empty."));
    }
    match Branch::name_is_valid(name) {
        Ok(true) => Ok(()),
        _ => Err(KitError::usage(format!(
            "'{name}' is not a valid branch name."
        ))
        .with_hints([
            "Use letters, digits, '-', '_', '.' or '/'; avoid spaces, '..', '~', '^', ':' and a trailing '.' or '.lock'.",
        ])),
    }
}

pub fn create_branch(ctx: &Ctx, name: &str, start: Option<&str>) -> Result<BranchInfo> {
    validate_new_branch_name(name)?;
    let repo = &ctx.repo;
    if repo.find_branch(name, BranchType::Local).is_ok() {
        return Err(KitError::safety(format!("Branch '{name}' already exists."))
            .with_changed("Nothing was changed.")
            .with_hints([format!(
                "Switch to it with `kit switch {name}`, or choose another name."
            )]));
    }
    let start_rev = start.unwrap_or("HEAD");
    let commit = resolve_commit(repo, start_rev).map_err(|mut e| {
        if e.kind == kit_core::error::ErrorKind::NotFound && start_rev.eq_ignore_ascii_case("HEAD")
        {
            e.message = "Cannot create a branch before the first commit.".into();
            e.hints =
                vec!["Create the first commit with `kit commit -m \"Initial commit\"`.".into()];
        }
        e
    })?;
    let branch = repo.branch(name, &commit, false).kit_with(
        "create branch",
        "The branch was not created.",
        &["Check the branch name and that it does not already exist."],
    )?;
    branch_info(repo, &branch, None)
        .ok_or_else(|| KitError::generic("Could not read the new branch."))
}

pub fn delete_branch(ctx: &Ctx, name: &str, force: bool) -> Result<()> {
    let repo = &ctx.repo;
    let mut branch = find_local_branch(repo, name)?;
    if branch.is_head() {
        return Err(KitError::safety(format!(
            "Cannot delete '{name}' because it is the branch you are on."
        ))
        .with_changed("Nothing was changed.")
        .with_hints(["Switch to another branch first: `kit switch <other>`."]));
    }
    let target = branch
        .get()
        .target()
        .ok_or_else(|| KitError::generic(format!("Branch '{name}' does not point to a commit.")))?;
    if !force {
        let merged = match ctx.head_oid() {
            Some(head) => head == target || repo.graph_descendant_of(head, target).unwrap_or(false),
            None => false,
        };
        if !merged {
            return Err(KitError::safety(format!(
                "Branch '{name}' has commits that are not merged into '{}'.",
                ctx.head_label()
            ))
            .with_changed("The branch was not deleted.")
            .with_hints([
                format!(
                    "Merge it first: `kit switch {}` then `kit merge {name}`.",
                    ctx.head_label()
                ),
                "Or force deletion if you are sure: kit branch delete <name> --force".to_string(),
            ]));
        }
    }
    branch.delete().kit_with(
        "delete branch",
        "The branch was not deleted.",
        &["Check the branch name and that it is not checked out in another worktree."],
    )?;
    Ok(())
}

pub fn rename_branch(ctx: &Ctx, old: &str, new: &str) -> Result<BranchInfo> {
    validate_new_branch_name(new)?;
    if old == new {
        return Err(KitError::usage(
            "The old and new branch names are the same.",
        ));
    }
    let mut branch = find_local_branch(&ctx.repo, old)?;
    let renamed = branch.rename(new, false).kit_with(
        "rename branch",
        "The branch was not renamed.",
        &["Check that the new name is valid and no branch or reference already uses it."],
    )?;
    branch_info(&ctx.repo, &renamed, None)
        .ok_or_else(|| KitError::generic("Could not read the renamed branch."))
}

/// Move HEAD to `target_oid` after checking out its tree safely.
///
/// Used for fast-forwards and branch switches. Uncommitted changes that would
/// be overwritten cause a Safety error before HEAD moves.
pub fn checkout_and_move_head(ctx: &Ctx, target_oid: Oid, reflog_msg: &str) -> Result<()> {
    let repo = &ctx.repo;
    ctx.require_worktree("switch commits")?;
    ensure_no_conflicts(repo, "switch")?;
    let target = repo.find_commit(target_oid).kit("read target commit")?;
    let mut opts = CheckoutBuilder::new();
    opts.safe().allow_conflicts(false);
    if let Err(e) = repo.checkout_tree(target.as_object(), Some(&mut opts)) {
        return Err(checkout_error(e, "switch"));
    }
    update_head_ref(repo, target_oid, reflog_msg)?;
    Ok(())
}

pub fn checkout_error(e: git2::Error, action: &str) -> KitError {
    let mut err = crate::error::git_error(e, action);
    match err.kind {
        kit_core::error::ErrorKind::Safety
        | kit_core::error::ErrorKind::Conflict
        | kit_core::error::ErrorKind::Generic => {
            let lower = err.message.to_ascii_lowercase();
            if lower.contains("local changes")
                || lower.contains("would be overwritten")
                || lower.contains("uncommitted")
                || lower.contains("modified")
                || lower.contains("checkout")
            {
                err.kind = kit_core::error::ErrorKind::Safety;
                err.changed =
                    Some("Your current branch and uncommitted changes were left untouched.".into());
                err.hints = vec![
                    "Commit your changes (kit commit -a -m \"...\" or kit add + kit commit), or stash them with `kit stash`.".into(),
                    "Then run the command again.".into(),
                ];
            }
        }
        _ => {}
    }
    err
}

/// Switch to a branch (local, or a remote-tracking branch via DWIM), create a
/// new branch, or detach at a commit.
pub fn switch(ctx: &Ctx, target: &str, create: bool, detach: bool, ui: &Ui) -> Result<()> {
    let repo = &ctx.repo;
    ctx.require_worktree("switch")?;
    if operation_in_progress(repo).is_some() {
        let op = operation_in_progress(repo).unwrap_or("operation");
        return Err(
            KitError::safety(format!("Cannot switch while a {op} is in progress."))
                .with_changed("Nothing was changed.")
                .with_hints([format!(
                    "Finish or abort it first: `kit {op} --continue` or `kit {op} --abort`."
                )]),
        );
    }
    ensure_no_conflicts(repo, "switch")?;

    if create {
        validate_new_branch_name(target)?;
        let commit = resolve_commit(repo, "HEAD").map_err(|mut e| {
            if e.kind == kit_core::error::ErrorKind::NotFound {
                e.message = "Cannot create a branch before the first commit.".into();
                e.hints = vec![
                    "Create the first commit first: `kit commit -m \"Initial commit\"`.".into(),
                ];
            }
            e
        })?;
        if repo.find_branch(target, BranchType::Local).is_ok() {
            return Err(
                KitError::safety(format!("Branch '{target}' already exists."))
                    .with_changed("Nothing was changed. You are still on the same branch.")
                    .with_hints([format!(
                        "Switch to the existing branch with `kit switch {target}`."
                    )]),
            );
        }
        let mut new_branch = repo.branch(target, &commit, false).kit("create branch")?;
        let oid = commit.id();
        drop(commit);
        let obj = repo.find_commit(oid).kit("read commit")?.into_object();
        if let Err(e) = repo.checkout_tree(&obj, Some(CheckoutBuilder::new().safe())) {
            let _ = new_branch.delete();
            return Err(checkout_error(e, "switch"));
        }
        repo.set_head(&format!("refs/heads/{target}"))
            .kit("update HEAD")?;
        ui.say(&format!("Switched to a new branch '{}'", ui.sky(target)));
        return Ok(());
    }

    if detach {
        let commit = resolve_commit(repo, target)?;
        let oid = commit.id();
        let obj = commit.into_object();
        let mut opts = CheckoutBuilder::new();
        opts.safe().allow_conflicts(false);
        if let Err(e) = repo.checkout_tree(&obj, Some(&mut opts)) {
            return Err(checkout_error(e, "switch"));
        }
        repo.set_head_detached(oid).kit("detach HEAD")?;
        ui.say(&format!(
            "HEAD is now detached at {} ({target})",
            ui.sky(&short_oid(&oid))
        ));
        return Ok(());
    }

    // Local branch?
    let local = repo.find_branch(target, BranchType::Local).ok();
    if let Some(branch) = local {
        let oid = branch
            .get()
            .target()
            .ok_or_else(|| KitError::generic(format!("Branch '{target}' has no commit.")))?;
        if ctx.current_branch().as_deref() == Some(target) {
            ui.say(&format!("Already on '{}'", target));
            return Ok(());
        }
        let obj = repo
            .find_commit(oid)
            .kit("read branch commit")?
            .into_object();
        let mut opts = CheckoutBuilder::new();
        opts.safe().allow_conflicts(false);
        if let Err(e) = repo.checkout_tree(&obj, Some(&mut opts)) {
            return Err(checkout_error(e, "switch"));
        }
        repo.set_head(&format!("refs/heads/{target}"))
            .kit("update HEAD")?;
        ui.say(&format!("Switched to branch '{}'", ui.sky(target)));
        return Ok(());
    }

    // DWIM: a unique remote-tracking branch with this short name.
    let mut candidates: Vec<(String, String, Oid)> = Vec::new(); // (remote, remote_branch, oid)
    if let Ok(remotes) = repo.remotes() {
        for remote in remotes.iter().flatten() {
            let remote_ref = format!("{remote}/{target}");
            if let Ok(rb) = repo.find_branch(&remote_ref, BranchType::Remote) {
                if let Some(oid) = rb.get().target() {
                    candidates.push((remote.to_string(), remote_ref, oid));
                }
            }
        }
    }
    // Prefer origin if several remotes have the branch, otherwise require uniqueness.
    let chosen = if candidates.len() == 1 {
        candidates.pop()
    } else if candidates.len() > 1 {
        candidates.into_iter().find(|(r, _, _)| r == "origin")
    } else {
        None
    };
    let Some((_remote, remote_ref, oid)) = chosen else {
        let names: Vec<String> = list_branches(ctx, false)?
            .branches
            .into_iter()
            .map(|b| b.name)
            .collect();
        let hint = if names.is_empty() {
            "No local branches exist yet.".to_string()
        } else {
            format!("Local branches: {}", names.join(", "))
        };
        return Err(KitError::not_found(format!(
            "No branch named '{target}' exists locally or on a remote."
        ))
        .with_changed("Nothing was changed.")
        .with_hints([
            hint,
            "Create it with `kit switch -c <new-branch>` or see remotes with `kit branch --all`."
                .into(),
        ]));
    };
    let commit = repo.find_commit(oid).kit("read remote branch commit")?;
    let mut new_branch = repo
        .branch(target, &commit, false)
        .kit("create tracking branch")?;
    drop(commit);
    let obj = repo.find_commit(oid).kit("read commit")?.into_object();
    if let Err(e) = repo.checkout_tree(&obj, Some(CheckoutBuilder::new().safe())) {
        let _ = new_branch.delete();
        return Err(checkout_error(e, "switch"));
    }
    repo.set_head(&format!("refs/heads/{target}"))
        .kit("update HEAD")?;
    // Configure upstream to the remote-tracking branch (e.g. "origin/main").
    let _ = new_branch.set_upstream(Some(remote_ref.as_str()));
    ui.say(&format!(
        "Switched to a new branch '{}' tracking '{remote_ref}'",
        ui.sky(target)
    ));
    Ok(())
}
