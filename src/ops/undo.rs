//! `kit undo`: move the current branch back one step (soft), keeping all
//! changes staged so nothing is lost.
//!
//! `kit recover`: list HEAD's reflog and restore any recorded state.

use crate::ctx::{short_oid, Ctx};
use crate::error::{git_error, GitResultExt};
use crate::interact::confirm;
use crate::ops::status::collect_status;
use crate::term::Ui;
use git2::{Oid, Repository, ResetType};
use kit_core::error::{ErrorKind, KitError, Result};
use kit_core::timeutil;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct UndoOutcome {
    pub undone: bool,
    pub from: Option<String>,
    pub to: Option<String>,
    pub branch: Option<String>,
    pub changes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_commit_removed: Option<bool>,
}

fn orig_head_path(repo: &Repository) -> PathBuf {
    repo.path().join("ORIG_HEAD")
}

fn head_reflog(repo: &Repository) -> Result<git2::Reflog> {
    repo.reflog("HEAD").map_err(|e| {
        let err = git_error(e, "read HEAD reflog");
        if err.kind == ErrorKind::NotFound {
            KitError::not_found("No history is recorded yet: this repository has no commits.")
                .with_hints(["Create a commit first with `kit commit -m \"Initial commit\"`."])
        } else {
            err
        }
    })
}

fn stage_summary(ctx: &Ctx) -> Vec<String> {
    collect_status(&ctx.repo)
        .map(|r| {
            r.files
                .iter()
                .filter(|f| f.staged_change || f.unstaged_change || f.conflicted)
                .map(|f| format!("{} {}", f.code, f.path))
                .collect()
        })
        .unwrap_or_default()
}

/// Soft-undo the last HEAD movement. Every change remains staged.
pub fn undo(ctx: &Ctx, yes: bool, ui: &Ui) -> Result<UndoOutcome> {
    ctx.require_worktree("undo")?;
    let repo = &ctx.repo;
    let reflog = head_reflog(repo)?;
    if reflog.is_empty() {
        return Err(KitError::not_found(
            "Nothing to undo: the history is empty.",
        ));
    }
    let current = ctx.head_oid().ok_or_else(|| {
        KitError::not_found("There is no commit to undo yet: the current branch has no commits.")
    })?;

    // Pick the newest real state transition that ended at the current commit.
    // No-op entries (e.g. "rebase finished") and the bookkeeping entries written
    // by undo/recover themselves are skipped so repeated undo keeps walking
    // backwards through history.
    let mut chosen: Option<(Oid, Oid, String)> = None;
    for i in 0..reflog.len() {
        let Some(entry) = reflog.get(i) else { continue };
        let new_id = entry.id_new();
        let old_id = entry.id_old();
        let message = entry.message().unwrap_or("").to_string();
        if new_id == old_id {
            continue;
        }
        if message.starts_with("reset: moving to")
            || message.starts_with("undo:")
            || message.starts_with("checkout: moving from ")
        {
            continue;
        }
        if new_id == current {
            chosen = Some((old_id, new_id, message));
            break;
        }
    }
    let Some((old_id, new_id, message)) = chosen else {
        return Err(KitError::safety(format!(
            "Nothing to undo: no recorded history leads to the current commit ({}).",
            short_oid(&current)
        ))
        .with_changed("Nothing was changed.")
        .with_hints([
            "Run `kit recover` to inspect recent states and choose one explicitly.",
            "Run `kit status` to see where HEAD is.",
        ]));
    };

    let branch = ctx.current_branch();
    let is_root = old_id.is_zero();

    // Determine which files will be affected for the friendly summary.
    let affected: Vec<String> = if is_root {
        let mut v: Vec<String> = Vec::new();
        if let Ok(index) = repo.index() {
            for e in index.iter() {
                v.push(String::from_utf8_lossy(&e.path).replace('\\', "/"));
            }
        }
        v.sort();
        v
    } else {
        let mut v = Vec::new();
        if let (Ok(a), Ok(b)) = (repo.find_commit(new_id), repo.find_commit(old_id)) {
            if let (Ok(ta), Ok(tb)) = (a.tree(), b.tree()) {
                if let Ok(d) = repo.diff_tree_to_tree(Some(&ta), Some(&tb), None) {
                    {
                        for delta in d.deltas() {
                            let p = delta
                                .new_file()
                                .path()
                                .or_else(|| delta.old_file().path())
                                .map(|p| p.to_string_lossy().replace('\\', "/"))
                                .unwrap_or_default();
                            if !p.is_empty() && !v.contains(&p) {
                                v.push(p);
                            }
                        }
                    }
                }
            }
        }
        v.sort();
        v
    };

    let what = if is_root {
        format!(
            "Undo the first commit on '{}'? Its files will stay in your working tree and index, staged as a new change.",
            branch.clone().unwrap_or_else(|| "HEAD".into())
        )
    } else {
        format!(
            "Undo the last commit and keep its changes staged? ({} file{} affected)",
            affected.len(),
            if affected.len() == 1 { "" } else { "s" }
        )
    };
    if !yes && ctx.cfg.workflow.confirm_destructive_actions {
        confirm(ui, false, &format!("{what}\nContinue?"))?;
    }

    let _ = fs::write(orig_head_path(repo), format!("{current}\n"));

    if is_root {
        // Delete the branch HEAD points to so the branch becomes unborn; the
        // index and working tree stay exactly as they are.
        let head = repo.find_reference("HEAD").kit("read HEAD")?;
        let target = head
            .symbolic_target()
            .ok_or_else(|| {
                KitError::safety("The first commit is detached; create a branch before undoing it.")
                    .with_changed("Nothing was changed.")
            })?
            .to_string();
        drop(head);
        if let Ok(mut r) = repo.find_reference(&target) {
            r.delete().kit("remove the first commit reference")?;
        }
        // Append an undo entry to HEAD's reflog if possible (best effort).
        let sig = ctx.signature()?;
        if let Ok(mut log) = repo.reflog("HEAD") {
            let _ = log.append(new_id, &sig, Some("undo: remove the first commit"));
            let _ = log.write();
        }
    } else {
        let obj = repo
            .find_object(old_id, Some(git2::ObjectType::Commit))
            .kit("find undo target")?;
        repo.reset(&obj, ResetType::Soft, None).kit_with(
            "undo the last commit",
            "The commit was not undone.",
            &["Run `kit recover` to inspect the recorded state."],
        )?;
    }

    let changes = stage_summary(ctx);
    let outcome = UndoOutcome {
        undone: true,
        from: Some(current.to_string()),
        to: if is_root {
            None
        } else {
            Some(old_id.to_string())
        },
        branch: ctx.current_branch(),
        changes,
        previous_action: Some(message),
        root_commit_removed: Some(is_root),
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else {
        ui.say(&format!(
            "Undid the last commit{} ({}). Your changes are kept and staged.",
            outcome
                .previous_action
                .as_deref()
                .map(|m| format!(": {m}"))
                .unwrap_or_default(),
            if is_root {
                "the branch now has no commits yet".to_string()
            } else {
                format!("{} is now at {}", ctx.head_label(), short_oid(&old_id))
            }
        ));
        ui.say(
            "Use `kit status` to review the staged changes, then commit again or `kit recover`.",
        );
    }
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoverEntry {
    pub index: usize,
    pub old: String,
    pub new: String,
    pub short_id: String,
    pub message: String,
    pub committer: String,
    pub timestamp: i64,
    pub date: String,
    pub current: bool,
    /// true if this entry's `old` state still exists as a commit (so it can be restored).
    pub restorable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoverList {
    pub entries: Vec<RecoverEntry>,
}

/// List HEAD's reflog entries (newest first).
pub fn recover_list(ctx: &Ctx) -> Result<RecoverList> {
    let repo = &ctx.repo;
    let reflog = repo
        .reflog("HEAD")
        .map_err(|e| git_error(e, "read HEAD reflog"))?;
    let current = ctx.head_oid();
    let mut entries = Vec::new();
    for i in 0..reflog.len() {
        let Some(e) = reflog.get(i) else { continue };
        let sig = e.committer();
        let ts = sig.when().seconds();
        let old = e.id_old();
        entries.push(RecoverEntry {
            index: i,
            old: old.to_string(),
            new: e.id_new().to_string(),
            short_id: short_oid(&e.id_new()),
            message: e.message().unwrap_or("").to_string(),
            committer: format!(
                "{} <{}>",
                sig.name().unwrap_or(""),
                sig.email().unwrap_or("")
            ),
            timestamp: ts,
            date: timeutil::format_rfc3339(
                ts,
                &timeutil::format_offset(sig.when().offset_minutes() * 60),
            ),
            current: current == Some(e.id_new()),
            restorable: !old.is_zero() && repo.find_commit(old).is_ok(),
        });
    }
    Ok(RecoverList { entries })
}

pub fn print_recover(ui: &Ui, list: &RecoverList) -> Result<()> {
    if ui.json {
        return ui.print_json(list);
    }
    if list.entries.is_empty() {
        ui.say("No recovery points recorded yet.");
        return Ok(());
    }
    ui.say("Recent states (newest first). Restore one with: kit recover --to <index>");
    for e in &list.entries {
        let marker = if e.current { "*" } else { " " };
        let restorable = if e.restorable {
            ""
        } else {
            "  [not restorable]"
        };
        ui.say(&format!(
            "{marker} [{}] {}{} {}",
            e.index,
            ui.yellow(&e.short_id),
            ui.dim(&format!(" ({})", e.date)),
            if e.message.is_empty() {
                "(no message)".to_string()
            } else {
                e.message.clone()
            }
        ));
        if !e.message.is_empty() {
            ui.say(&format!(
                "             {} {}{}",
                ui.dim("from"),
                &e.old[..e.old.len().min(7)],
                restorable
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoverOutcome {
    pub restored: bool,
    pub to: String,
    pub short_id: String,
    pub previous_head: Option<String>,
    pub discarded_changes: usize,
    pub branch: Option<String>,
}

/// Restore the repository to a reflog entry (by index) or a commit id.
/// This is a hard reset; it asks for confirmation unless `--yes`.
pub fn recover_to(ctx: &Ctx, target: &str, yes: bool, ui: &Ui) -> Result<RecoverOutcome> {
    ctx.require_worktree("recover a previous state")?;
    let repo = &ctx.repo;
    let list = recover_list(ctx)?;
    let oid: Oid = if let Ok(idx) = target.parse::<usize>() {
        let entry = list
            .entries
            .iter()
            .find(|e| e.index == idx)
            .ok_or_else(|| {
                KitError::not_found(format!("Recovery point [{idx}] does not exist."))
                    .with_hints(["Run `kit recover` to see available recovery points."])
            })?;
        // Restoring entry [idx] means going to the state *before* that entry
        // with `--before`, or to the entry's result with a plain index.
        // By default restore the state produced by entry [idx].
        Oid::from_str(&entry.new)
            .map_err(|e| KitError::integrity(format!("Invalid reflog id: {e}")))?
    } else {
        // Commit id or revision.
        let obj = repo.revparse_single(target).map_err(|e| {
            let mut err = git_error(e, &format!("find '{target}'"));
            if err.kind == ErrorKind::NotFound {
                err.message = format!("No commit or recovery point matches '{target}'.");
                err.hints = vec!["Run `kit recover` to see recent states by index and id.".into()];
            }
            err
        })?;
        obj.peel_to_commit()
            .map_err(|e| git_error(e, "resolve recovery target"))?
            .id()
    };

    let current = ctx.head_oid();
    if current == Some(oid) {
        if ui.json {
            ui.print_json(&serde_json::json!({"restored": false, "already_at": oid.to_string()}))?;
        } else {
            ui.say("The repository is already at that state. Nothing to do.");
        }
        return Ok(RecoverOutcome {
            restored: false,
            to: oid.to_string(),
            short_id: short_oid(&oid),
            previous_head: current.map(|o| o.to_string()),
            discarded_changes: 0,
            branch: ctx.current_branch(),
        });
    }

    let report = collect_status(repo)?;
    let dirty = report.has_tracked_changes();
    let dirty_count = report
        .files
        .iter()
        .filter(|f| f.staged_change || f.unstaged_change || f.conflicted)
        .count();
    let summary = repo
        .find_commit(oid)
        .ok()
        .and_then(|c| c.summary().map(|s| s.to_string()))
        .unwrap_or_default();
    let mut prompt = format!(
        "Restore your branch and working tree to {} {}?",
        short_oid(&oid),
        summary
    );
    if dirty {
        prompt.push_str(&format!(
            "\nWarning: {dirty_count} uncommitted change(s) will be discarded."
        ));
    }
    prompt.push_str("\nThis resets tracked files to that commit. Untracked files are kept.");
    if ctx.cfg.workflow.confirm_destructive_actions {
        confirm(ui, yes, &prompt).map_err(|mut e| {
            if e.kind == ErrorKind::Cancelled {
                e.changed = Some("Nothing was changed.".into());
            }
            e
        })?;
    }

    let _ = fs::write(
        orig_head_path(repo),
        format!("{}\n", current.map(|o| o.to_string()).unwrap_or_default()),
    );
    let obj = repo
        .find_object(oid, Some(git2::ObjectType::Commit))
        .kit("find recovery target")?;
    repo.reset(&obj, ResetType::Hard, None).kit_with(
        "restore recovery point",
        "The restore did not finish cleanly. Run `kit doctor` and inspect `kit recover`.",
        &["No commits were deleted; the previous HEAD is saved at ORIG_HEAD and in the reflog."],
    )?;
    // Clear leftover operation state that may not apply to the restored commit.
    let _ = repo.cleanup_state();
    crate::ops::sequence::clear_sequence(repo);

    let outcome = RecoverOutcome {
        restored: true,
        to: oid.to_string(),
        short_id: short_oid(&oid),
        previous_head: current.map(|o| o.to_string()),
        discarded_changes: if dirty { dirty_count } else { 0 },
        branch: ctx.current_branch(),
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else {
        ui.say(&format!(
            "Restored '{}' to {} {}.",
            ctx.head_label(),
            ui.yellow(&outcome.short_id),
            summary
        ));
        if outcome.discarded_changes > 0 {
            ui.say(&format!(
                "{} uncommitted change(s) were discarded (the previous HEAD is saved as ORIG_HEAD).",
                outcome.discarded_changes
            ));
        }
    }
    Ok(outcome)
}
