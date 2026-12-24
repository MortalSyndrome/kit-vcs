//! Merging branches: fast-forward, three-way merge, conflict state,
//! continuation and abort.

use crate::ctx::{resolve_commit, short_oid, Ctx};
use crate::error::GitResultExt;
use crate::interact::{clean_message, run_hook};
use crate::ops::branch::{checkout_and_move_head, checkout_error};
use crate::ops::commit::CommitOutcome;
use crate::ops::diff;
use crate::ops::status::{ensure_no_conflicts, pathspec_matches};
use crate::term::Ui;
use git2::build::CheckoutBuilder;
use git2::{MergeOptions, Oid, Repository, RepositoryState, ResetType};
use kit_core::error::{KitError, Result};
use serde::Serialize;
use std::fs;

#[derive(Debug, Clone, Default)]
pub struct MergeOptionsCmd {
    pub no_ff: bool,
    pub ff_only: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MergeOutcome {
    pub target: String,
    pub target_id: Option<String>,
    pub fast_forward: bool,
    pub already_up_to_date: bool,
    pub commit: Option<String>,
    pub short_id: Option<String>,
    pub summary: Option<String>,
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
}

fn merge_msg_path(repo: &Repository) -> std::path::PathBuf {
    repo.path().join("MERGE_MSG")
}

fn orig_head_path(repo: &Repository) -> std::path::PathBuf {
    repo.path().join("ORIG_HEAD")
}

fn merge_head_path(repo: &Repository) -> std::path::PathBuf {
    repo.path().join("MERGE_HEAD")
}

fn merge_in_progress(repo: &Repository) -> bool {
    repo.state() == RepositoryState::Merge || merge_head_path(repo).exists()
}

fn read_merge_head(repo: &Repository) -> Result<Oid> {
    let path = merge_head_path(repo);
    let text = fs::read_to_string(&path).map_err(|_| {
        KitError::usage("No merge is in progress.")
            .with_changed("Nothing was changed.")
            .with_hints(["Start one with `kit merge <branch>`."])
    })?;
    let first = text.split_whitespace().next().unwrap_or("");
    Oid::from_str(first).map_err(|_| {
        KitError::integrity(format!(
            "MERGE_HEAD is not a valid commit id ({first:?}). Run `kit merge --abort` to recover."
        ))
    })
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

fn conflict_error(repo: &Repository, op: &str) -> KitError {
    let files = conflicted_files(repo);
    let mut err = KitError::conflict(format!(
        "{op} stopped because {} file(s) have conflicts: {}",
        files.len(),
        files.join(", ")
    ));
    err.changed = Some("Your work is preserved. The merge is still in progress; nothing was committed or discarded.".to_string());
    err.hints = vec![
        "Open each conflicted file, keep the right lines and remove the <<<<<<< ======= >>>>>>> markers.".into(),
        "Stage the resolved files with `kit add <file>`.".into(),
        "Continue with `kit merge --continue`, or cancel safely with `kit merge --abort`.".to_string(),
    ];
    err
}

/// Merge `target` into the current branch.
pub fn merge(
    ctx: &Ctx,
    target: &str,
    opts: &MergeOptionsCmd,
    no_verify: bool,
    sign: Option<bool>,
    ui: &Ui,
) -> Result<MergeOutcome> {
    ctx.require_worktree("merge")?;
    let repo = &ctx.repo;
    if merge_in_progress(repo) {
        let files = conflicted_files(repo);
        let detail = if files.is_empty() {
            String::new()
        } else {
            format!(" Conflicted files: {}.", files.join(", "))
        };
        return Err(KitError::conflict(format!(
            "A merge is already in progress.{}",
            detail
        ))
        .with_changed("Nothing was changed.")
        .with_hints([
            "Resolve conflicts (if any), stage them with `kit add <file>`, then run `kit merge --continue`.".to_string(),
            "To cancel the merge and return to the previous state: `kit merge --abort`.".to_string(),
        ]));
    }
    ensure_no_conflicts(repo, "merge")?;

    let target_commit = resolve_commit(repo, target).map_err(|mut e| {
        if e.kind == kit_core::error::ErrorKind::NotFound {
            e.hints = vec![
                "See available branches with `kit branch --all`.".into(),
                "Check the branch or revision name for typos.".into(),
            ];
        }
        e
    })?;
    let target_oid = target_commit.id();
    let target_label = target.to_string();
    let current_label = ctx.head_label();
    let annotated = repo
        .find_annotated_commit(target_oid)
        .kit("prepare merge")?;
    let (analysis, _preference) = repo.merge_analysis(&[&annotated]).kit("analyze merge")?;

    if analysis.is_up_to_date() {
        let outcome = MergeOutcome {
            target: target_label,
            target_id: Some(target_oid.to_string()),
            fast_forward: false,
            already_up_to_date: true,
            commit: None,
            short_id: None,
            summary: None,
            files_changed: 0,
            insertions: 0,
            deletions: 0,
        };
        print_merge(ui, &outcome, &current_label)?;
        return Ok(outcome);
    }

    if (analysis.is_fast_forward() || analysis.is_unborn()) && !opts.no_ff {
        if let Some(head) = ctx.head_oid() {
            let _ = fs::write(orig_head_path(repo), format!("{head}\n"));
        }
        checkout_and_move_head(
            ctx,
            target_oid,
            &format!("merge {target_label}: Fast-forward"),
        )?;
        let outcome = MergeOutcome {
            target: target_label.clone(),
            target_id: Some(target_oid.to_string()),
            fast_forward: true,
            already_up_to_date: false,
            commit: Some(target_oid.to_string()),
            short_id: Some(short_oid(&target_oid)),
            summary: target_commit.summary().map(|s| s.to_string()),
            files_changed: 0,
            insertions: 0,
            deletions: 0,
        };
        print_merge(ui, &outcome, &current_label)?;
        return Ok(outcome);
    }

    if opts.ff_only {
        return Err(KitError::safety(format!(
            "Cannot fast-forward the current branch to '{target_label}', and --ff-only was requested."
        ))
        .with_changed("Nothing was changed.")
        .with_hints([
            "Run `kit merge` without --ff-only to create a merge commit.".to_string(),
            "Or rebase your work: `kit rebase <branch>`.".to_string(),
        ]));
    }

    let orig = ctx.head_oid();
    if let Some(h) = orig {
        let _ = fs::write(orig_head_path(repo), format!("{h}\n"));
    }

    let mut merge_opts = MergeOptions::new();
    merge_opts.find_renames(true);
    let mut co = CheckoutBuilder::new();
    co.safe().allow_conflicts(true).conflict_style_merge(true);
    if let Err(e) = repo.merge(&[&annotated], Some(&mut merge_opts), Some(&mut co)) {
        // Nothing should have been committed; clean state if libgit2 started one.
        let err = checkout_error(e, "merge");
        if err.kind == kit_core::error::ErrorKind::Safety {
            let _ = repo.cleanup_state();
            return Err(err);
        }
        return Err(err);
    }

    let default_msg = format!("Merge branch '{target_label}' into {current_label}\n");
    fs::write(merge_msg_path(repo), &default_msg)?;

    if repo.index().kit("read merged index")?.has_conflicts() {
        return Err(conflict_error(repo, "Merge"));
    }

    // Clean merge: create the merge commit.
    finish_merge_commit(ctx, None, no_verify, sign, ui)
        .map(|outcome| MergeOutcome {
            target: target_label.clone(),
            target_id: Some(target_oid.to_string()),
            fast_forward: false,
            already_up_to_date: false,
            commit: Some(outcome.commit.clone()),
            short_id: Some(outcome.short_id.clone()),
            summary: Some(outcome.summary.clone()),
            files_changed: outcome.files_changed,
            insertions: outcome.insertions,
            deletions: outcome.deletions,
        })
        .inspect(|outcome| {
            let _ = print_merge(ui, outcome, &current_label);
        })
}

pub fn print_merge(ui: &Ui, outcome: &MergeOutcome, current_label: &str) -> Result<()> {
    if ui.json {
        return ui.print_json(outcome);
    }
    if outcome.already_up_to_date {
        ui.say("Already up to date.");
        return Ok(());
    }
    if outcome.fast_forward {
        ui.say(&format!(
            "Fast-forward: '{}' is now at {} {}",
            current_label,
            outcome.short_id.as_deref().unwrap_or(""),
            outcome.summary.as_deref().unwrap_or("")
        ));
    } else {
        ui.say(&format!(
            "Merge made by the three-way strategy: commit {} {}",
            ui.yellow(outcome.short_id.as_deref().unwrap_or("")),
            outcome.summary.as_deref().unwrap_or("")
        ));
        ui.say(&format!(
            " {} file{} changed, {} insertion{}(+), {} deletion{}(-)",
            outcome.files_changed,
            if outcome.files_changed == 1 { "" } else { "s" },
            outcome.insertions,
            if outcome.insertions == 1 { "" } else { "s" },
            outcome.deletions,
            if outcome.deletions == 1 { "" } else { "s" },
        ));
    }
    Ok(())
}

/// Create the merge commit from the current (conflict-free) index and
/// MERGE_HEAD, then clean up merge state. Shared by `merge`, `merge --continue`
/// and `commit` during a merge.
fn finish_merge_commit(
    ctx: &Ctx,
    message_override: Option<String>,
    no_verify: bool,
    sign: Option<bool>,
    ui: &Ui,
) -> Result<CommitOutcome> {
    let repo = &ctx.repo;
    let merge_head = read_merge_head(repo)?;
    let mut index = repo.index().kit("read the index")?;
    if index.has_conflicts() {
        return Err(conflict_error(repo, "Merge"));
    }
    let signing = match sign {
        Some(v) => v,
        None => repo
            .config()
            .ok()
            .and_then(|c| c.get_bool("commit.gpgsign").ok())
            .unwrap_or(false),
    };
    if signing {
        return Err(KitError::unsupported(
            "Signing merge commits is not supported by this build.",
        )
        .with_changed("Nothing was committed; the merge is still in progress.")
        .with_hints([
            "Run `kit merge --continue` (or `kit config set commit.gpgsign false`) to create an unsigned merge commit.",
            "You can then `kit commit --amend --sign` to sign the merge commit.",
        ]));
    }
    if ctx.cfg.workflow.run_hooks && !no_verify {
        run_hook(
            ctx,
            "pre-merge-commit",
            &[],
            None,
            "Nothing was committed; the merge is still in progress.",
        )?;
    }
    let msg_path = merge_msg_path(repo);
    let raw_msg = match message_override {
        Some(m) => m,
        None => fs::read_to_string(&msg_path).unwrap_or_default(),
    };
    let mut message = clean_message(ctx, &raw_msg);
    if message.is_empty() {
        let cur = ctx.current_branch().unwrap_or_else(|| "HEAD".into());
        let short = &merge_head.to_string()[..7];
        message = format!("Merge commit '{short}' into {cur}");
    }
    let tree_id = index.write_tree().kit("write merge tree")?;
    fs::write(&msg_path, format!("{message}\n"))?;
    let sig = ctx.signature()?;
    let head_oid = ctx.head_oid();
    drop(index);
    let mut parents: Vec<Oid> = Vec::new();
    if let Some(h) = head_oid {
        parents.push(h);
    }
    parents.push(merge_head);
    let new_oid = crate::ops::commit::create_commit_with_parents(
        repo,
        &message,
        &sig,
        &sig,
        tree_id,
        &parents,
        true,
        &format!("merge: {}", message.lines().next().unwrap_or("merge")),
    )?;
    repo.cleanup_state().kit("finish merge state")?;
    if ctx.cfg.workflow.run_hooks {
        if let Err(e) = run_hook(
            ctx,
            "post-merge",
            &["0"],
            None,
            "The merge commit was already created.",
        ) {
            ui.note(&format!("warning: {e}"));
        }
    }
    let new_commit = repo.find_commit(new_oid).kit("read merge commit")?;
    let first_parent = if head_oid.is_some() {
        Some(repo.find_commit(parents[0]).kit("read parent commit")?)
    } else {
        None
    };
    let diff_out = diff::diff_commits(repo, first_parent.as_ref(), &new_commit, &[], false, ui)?;
    let summary = new_commit.summary().unwrap_or("").to_string();
    Ok(CommitOutcome {
        commit: new_oid.to_string(),
        short_id: short_oid(&new_oid),
        branch: ctx.current_branch(),
        summary,
        parents: parents.iter().map(|p| p.to_string()).collect(),
        amended: false,
        signed: false,
        files_changed: diff_out.files_changed,
        insertions: diff_out.insertions,
        deletions: diff_out.deletions,
        root: false,
    })
}

/// `kit merge --continue`.
pub fn continue_merge(ctx: &Ctx, no_verify: bool, sign: Option<bool>, ui: &Ui) -> Result<()> {
    ctx.require_worktree("continue a merge")?;
    if !merge_in_progress(&ctx.repo) {
        return Err(KitError::usage("No merge is in progress.")
            .with_changed("Nothing was changed.")
            .with_hints(["Start a merge with `kit merge <branch>`."]));
    }
    if let Some(err) = merge_conflict_block(&ctx.repo) {
        return Err(err);
    }
    let target = read_merge_head(&ctx.repo)?;
    let outcome = finish_merge_commit(ctx, None, no_verify, sign, ui)?;
    let merge_outcome = MergeOutcome {
        target: target.to_string(),
        target_id: Some(target.to_string()),
        fast_forward: false,
        already_up_to_date: false,
        commit: Some(outcome.commit.clone()),
        short_id: Some(outcome.short_id.clone()),
        summary: Some(outcome.summary.clone()),
        files_changed: outcome.files_changed,
        insertions: outcome.insertions,
        deletions: outcome.deletions,
    };
    print_merge(ui, &merge_outcome, &ctx.head_label())
}

/// Called by `kit commit` while a merge is in progress.
pub fn continue_merge_with_message(
    ctx: &Ctx,
    message: Option<String>,
    no_verify: bool,
    sign: Option<bool>,
    ui: &Ui,
) -> Result<CommitOutcome> {
    if let Some(err) = merge_conflict_block(&ctx.repo) {
        return Err(err);
    }
    let outcome = finish_merge_commit(ctx, message, no_verify, sign, ui)?;
    if !ui.json {
        ui.say(&format!(
            "[{}] {} {} (merge commit)",
            ctx.head_label(),
            ui.yellow(&outcome.short_id),
            outcome.summary
        ));
    } else {
        ui.print_json(&outcome)?;
    }
    Ok(outcome)
}

fn merge_conflict_block(repo: &Repository) -> Option<KitError> {
    if repo
        .index()
        .ok()
        .map(|i| i.has_conflicts())
        .unwrap_or(false)
    {
        return Some(conflict_error(repo, "Merge"));
    }
    None
}

/// `kit merge --abort`.
pub fn abort_merge(ctx: &Ctx, ui: &Ui) -> Result<()> {
    ctx.require_worktree("abort a merge")?;
    let repo = &ctx.repo;
    if !merge_in_progress(repo) {
        return Err(KitError::usage("No merge is in progress.")
            .with_changed("Nothing was changed.")
            .with_hints(["Only an unfinished merge can be aborted."]));
    }
    let target = match ctx.head_oid() {
        Some(h) => h,
        None => return Err(KitError::integrity("HEAD has no commit to return to.")),
    };
    let obj = repo
        .find_object(target, Some(git2::ObjectType::Commit))
        .kit("find pre-merge commit")?;
    repo.reset(&obj, ResetType::Hard, None).kit_with(
        "abort merge",
        "The merge could not be fully rolled back; inspect `kit status` and your files.",
        &["No commits were lost. Run `kit doctor` if files look wrong."],
    )?;
    repo.cleanup_state().kit("clean merge state")?;
    if ui.json {
        ui.print_json(&serde_json::json!({"aborted": true, "head": target.to_string()}))?;
    } else {
        ui.say(&format!(
            "Merge aborted. '{}' is back at {} with its previous contents.",
            ctx.head_label(),
            short_oid(&target)
        ));
    }
    Ok(())
}

/// Check whether a path matches a list of pathspecs (used by diagnostics).
pub fn _pathspec_any(specs: &[String], path: &str) -> bool {
    specs.iter().any(|s| pathspec_matches(s, path))
}
