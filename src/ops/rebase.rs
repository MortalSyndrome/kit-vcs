//! Rebasing: replay local commits on top of an upstream, with conflict
//! continuation and abort across process boundaries.

use crate::ctx::{resolve_commit, short_oid, Ctx};
use crate::error::GitResultExt;
use crate::ops::branch::checkout_error;
use crate::term::Ui;
use git2::{Oid, RebaseOptions, Repository, RepositoryState};
use kit_core::error::{KitError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct RebaseOutcome {
    pub head: String,
    pub short_id: String,
    pub replayed: usize,
    pub already_up_to_date: bool,
    pub fast_forward: bool,
}

fn rebase_in_progress(repo: &Repository) -> bool {
    matches!(
        repo.state(),
        RepositoryState::Rebase | RepositoryState::RebaseInteractive | RepositoryState::RebaseMerge
    )
}

fn conflicted_files(repo: &Repository) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(index) = repo.index() {
        if let Ok(conflicts) = index.conflicts() {
            for c in conflicts.flatten() {
                for e in [c.ancestor, c.our, c.their].into_iter().flatten() {
                    let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn conflict_error(repo: &Repository) -> KitError {
    let files = conflicted_files(repo);
    let mut err = KitError::conflict(format!(
        "Rebase stopped because {} file(s) have conflicts: {}",
        files.len(),
        files.join(", ")
    ));
    err.changed = Some(
        "Your work is preserved. The rebase is paused; resolve the conflicts to continue, or abort to return to where you started."
            .into(),
    );
    err.hints = vec![
        "Open each conflicted file, keep the right lines and remove the <<<<<<< ======= >>>>>>> markers.".into(),
        "Stage the resolved files with `kit add <file>`.".into(),
        "Run `kit rebase --continue` to keep going, or `kit rebase --abort` to cancel.".into(),
    ];
    err
}

fn finish_outcome(ctx: &Ctx, replayed: usize) -> RebaseOutcome {
    let head = ctx.head_oid().unwrap_or_else(Oid::zero);
    RebaseOutcome {
        head: head.to_string(),
        short_id: short_oid(&head),
        replayed,
        already_up_to_date: false,
        fast_forward: false,
    }
}

/// Run the remaining operations of an open rebase.
fn drive_rebase(
    ctx: &Ctx,
    mut rebase: git2::Rebase<'_>,
    mut replayed: usize,
    commit_pending: bool,
) -> Result<RebaseOutcome> {
    let repo = &ctx.repo;
    let sig = ctx.signature()?;
    if commit_pending {
        let index = repo.index().kit("read the index")?;
        if index.has_conflicts() {
            return Err(conflict_error(repo));
        }
        drop(index);
        rebase
            .commit(None, &sig, None)
            .kit("commit resolved rebase step")?;
        replayed += 1;
    }
    loop {
        match rebase.next() {
            None => break,
            Some(Err(e)) => {
                let index_has = repo.index().map(|i| i.has_conflicts()).unwrap_or(false);
                if index_has {
                    return Err(conflict_error(repo));
                }
                let mut err = crate::error::git_error(e, "apply commit during rebase");
                if err.kind != kit_core::error::ErrorKind::Conflict {
                    err.hints.push("If the rebase is paused, run `kit rebase --abort` to return to your starting point.".into());
                }
                return Err(err);
            }
            Some(Ok(_op)) => {
                let index = repo.index().kit("read the index")?;
                if index.has_conflicts() {
                    return Err(conflict_error(repo));
                }
                drop(index);
                if let Err(e) = rebase.commit(None, &sig, None) {
                    if repo.index().map(|i| i.has_conflicts()).unwrap_or(false) {
                        return Err(conflict_error(repo));
                    }
                    return Err(crate::error::git_error(e, "commit rebased change"));
                }
                replayed += 1;
            }
        }
    }
    rebase.finish(Some(&sig)).kit("finish rebase")?;
    Ok(finish_outcome(ctx, replayed))
}

/// Rebase the current branch onto `upstream_rev`.
pub fn rebase_onto(ctx: &Ctx, upstream_rev: &str, ui: &Ui) -> Result<RebaseOutcome> {
    ctx.require_worktree("rebase")?;
    let repo = &ctx.repo;
    if rebase_in_progress(repo) {
        return Err(KitError::conflict("A rebase is already in progress.")
            .with_changed("Nothing was changed.")
            .with_hints([
                "Resolve conflicts and run `kit rebase --continue`.".to_string(),
                "Or return to the starting point with `kit rebase --abort`.".to_string(),
            ]));
    }
    if crate::ctx::operation_in_progress(repo).is_some() {
        let op = crate::ctx::operation_in_progress(repo).unwrap_or("operation");
        return Err(
            KitError::safety(format!("Cannot rebase while a {op} is in progress."))
                .with_changed("Nothing was changed.")
                .with_hints([format!(
                    "Finish or abort it first: `kit {op} --continue` or `kit {op} --abort`."
                )]),
        );
    }
    let upstream = resolve_commit(repo, upstream_rev)?;
    let up_oid = upstream.id();
    let head_oid = ctx.head_oid().ok_or_else(|| {
        KitError::safety("The current branch has no commits to rebase.")
            .with_changed("Nothing was changed.")
            .with_hints(["Create a commit first."])
    })?;
    if head_oid == up_oid || repo.graph_descendant_of(head_oid, up_oid).unwrap_or(false) {
        return Ok(RebaseOutcome {
            head: head_oid.to_string(),
            short_id: short_oid(&head_oid),
            replayed: 0,
            already_up_to_date: true,
            fast_forward: false,
        });
    }
    if repo.graph_descendant_of(up_oid, head_oid).unwrap_or(false) {
        // Nothing local to replay: fast-forward to upstream, like Git.
        crate::ops::branch::checkout_and_move_head(
            ctx,
            up_oid,
            &format!("rebase: fast-forward to {upstream_rev}"),
        )?;
        let mut out = finish_outcome(ctx, 0);
        out.fast_forward = true;
        return Ok(out);
    }
    let annotated = repo.find_annotated_commit(up_oid).kit("prepare rebase")?;
    let mut opts = RebaseOptions::new();
    opts.inmemory(false);
    let rebase = repo
        .rebase(None, Some(&annotated), None, Some(&mut opts))
        .map_err(|e| {
            let err = checkout_error(e, "start rebase");
            let _ = ui;
            err
        })?;
    drive_rebase(ctx, rebase, 0, false)
}

/// `kit rebase --continue`.
pub fn rebase_continue(ctx: &Ctx, ui: &Ui) -> Result<RebaseOutcome> {
    ctx.require_worktree("continue a rebase")?;
    let repo = &ctx.repo;
    if !rebase_in_progress(repo) {
        return Err(KitError::usage("No rebase is in progress.")
            .with_changed("Nothing was changed.")
            .with_hints(["Start one with `kit rebase <upstream-branch>`."]));
    }
    let mut opts = RebaseOptions::new();
    opts.inmemory(false);
    let rebase = repo
        .open_rebase(Some(&mut opts))
        .kit("open paused rebase")?;
    drive_rebase(ctx, rebase, 0, true).inspect(|_out| {
        let _ = ui;
    })
}

/// `kit rebase --abort`.
pub fn rebase_abort(ctx: &Ctx, ui: &Ui) -> Result<()> {
    ctx.require_worktree("abort a rebase")?;
    let repo = &ctx.repo;
    if !rebase_in_progress(repo) {
        return Err(KitError::usage("No rebase is in progress.")
            .with_changed("Nothing was changed.")
            .with_hints(["Only a paused rebase can be aborted."]));
    }
    let mut opts = RebaseOptions::new();
    opts.inmemory(false);
    let mut rebase = repo
        .open_rebase(Some(&mut opts))
        .kit("open paused rebase")?;
    rebase.abort().kit("abort rebase")?;
    if ui.json {
        ui.print_json(
            &serde_json::json!({"aborted": true, "head": ctx.head_oid().map(|o| o.to_string())}),
        )?;
    } else {
        ui.say(&format!(
            "Rebase aborted. '{}' is back where it started ({}).",
            ctx.head_label(),
            ctx.head_oid().map(|o| short_oid(&o)).unwrap_or_default()
        ));
    }
    Ok(())
}

pub fn print_rebase(ui: &Ui, out: &RebaseOutcome, upstream: &str) -> Result<()> {
    if ui.json {
        return ui.print_json(out);
    }
    if out.already_up_to_date {
        ui.say(&format!(
            "Current branch is already up to date with '{upstream}'."
        ));
    } else if out.fast_forward {
        ui.say(&format!(
            "Fast-forwarded to '{}' ({}).",
            upstream, out.short_id
        ));
    } else {
        ui.say(&format!(
            "Rebased {} commit{} onto '{}'. Now at {}.",
            out.replayed,
            if out.replayed == 1 { "" } else { "s" },
            upstream,
            ui.yellow(&out.short_id)
        ));
    }
    Ok(())
}
