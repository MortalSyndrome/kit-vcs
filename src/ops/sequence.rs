//! Cherry-pick and revert (single commits or ranges), with pause on conflicts,
//! `--continue` and `--abort`.

use crate::ctx::{operation_in_progress, resolve_commit, short_oid, Ctx};
use crate::error::GitResultExt;
use crate::interact::confirm;
use crate::ops::status::{collect_status, ensure_no_conflicts};
use crate::term::Ui;
use git2::build::CheckoutBuilder;
use git2::{CherrypickOptions, MergeOptions, Oid, Repository, ResetType, RevertOptions, Sort};
use kit_core::error::{ErrorKind, KitError, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SeqKind {
    CherryPick,
    Revert,
}

impl SeqKind {
    fn label(self) -> &'static str {
        match self {
            SeqKind::CherryPick => "cherry-pick",
            SeqKind::Revert => "revert",
        }
    }
    fn head_file(self) -> &'static str {
        match self {
            SeqKind::CherryPick => "CHERRY_PICK_HEAD",
            SeqKind::Revert => "REVERT_HEAD",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SequenceState {
    pub kind: SeqKind,
    pub original_head: String,
    pub current: String,
    pub remaining: Vec<String>,
    pub no_commit: bool,
    #[serde(default)]
    pub mainline: u32,
    /// True while applying a multi-commit --no-commit range through temporary
    /// commits that are soft-reset back to `original_head` at the end.
    #[serde(default)]
    pub provisional: bool,
}

fn sequence_path(repo: &Repository) -> PathBuf {
    repo.path().join("KIT_SEQUENCE")
}

pub fn load_sequence(repo: &Repository) -> Option<SequenceState> {
    let text = fs::read_to_string(sequence_path(repo)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_sequence(repo: &Repository, state: &SequenceState) -> Result<()> {
    let text = serde_json::to_string_pretty(state)
        .map_err(|e| KitError::generic(format!("Could not save operation state: {e}")))?;
    written_atomic(&sequence_path(repo), &text)
}

fn written_atomic(path: &std::path::Path, text: &str) -> Result<()> {
    kit_core::fsutil::atomic_write(path, text.as_bytes())
}

pub fn clear_sequence(repo: &Repository) {
    let _ = fs::remove_file(sequence_path(repo));
    let _ = fs::remove_file(repo.path().join("MERGE_MSG"));
    let _ = repo.cleanup_state();
}

fn seq_in_progress(repo: &Repository) -> bool {
    load_sequence(repo).is_some()
        || repo.path().join("CHERRY_PICK_HEAD").exists()
        || repo.path().join("REVERT_HEAD").exists()
}

fn conflicts(repo: &Repository) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(index) = repo.index() {
        if let Ok(list) = index.conflicts() {
            for c in list.flatten() {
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

fn conflict_err(kind: SeqKind, files: &[String], pending: &str) -> KitError {
    let verb = kind.label();
    let mut err = KitError::conflict(format!(
        "{} stopped because {} file(s) have conflicts: {}",
        if kind == SeqKind::CherryPick {
            "Cherry-pick"
        } else {
            "Revert"
        },
        files.len(),
        files.join(", ")
    ));
    err.changed = Some(format!(
        "Your work is preserved. {} is paused at {}; nothing further was applied.",
        verb,
        &pending[..pending.len().min(7)]
    ));
    err.hints = vec![
        "Open each conflicted file, keep the right lines and remove the <<<<<<< ======= >>>>>>> markers.".into(),
        "Stage the resolved files with `kit add <file>`.".into(),
        format!("Continue with `kit {verb} --continue`, or cancel with `kit {verb} --abort`."),
    ];
    err
}

/// Expand revision arguments into an ordered list of commit ids.
fn expand_revs(ctx: &Ctx, revs: &[String], reverse_ranges: bool) -> Result<Vec<Oid>> {
    let repo = &ctx.repo;
    let mut out: Vec<Oid> = Vec::new();
    for rev in revs {
        if let Some((left, right)) = rev.split_once("..") {
            let right = right.trim_start_matches('.');
            if left.is_empty() || right.is_empty() {
                return Err(KitError::usage(format!(
                    "Range '{rev}' needs both endpoints, for example main..feature."
                )));
            }
            let a = resolve_commit(repo, left)?.id();
            let b = resolve_commit(repo, right)?.id();
            let mut walk = repo.revwalk().kit("walk revision range")?;
            walk.push(b).kit("walk revision range")?;
            walk.hide(a).kit("walk revision range")?;
            walk.set_sorting(Sort::TOPOLOGICAL | Sort::REVERSE)
                .kit("sort revision range")?;
            let mut ids: Vec<Oid> = Vec::new();
            for oid in walk {
                ids.push(oid.kit("walk revision range")?);
            }
            if reverse_ranges {
                ids.reverse();
            }
            out.extend(ids);
        } else {
            let c = resolve_commit(repo, rev)?;
            out.push(c.id());
        }
    }
    Ok(out)
}

fn default_message(repo: &Repository, kind: SeqKind, pending_oid: &str) -> String {
    match repo.find_commit(Oid::from_str(pending_oid).unwrap_or_else(|_| Oid::zero())) {
        Ok(c) => {
            let summary = c.summary().unwrap_or("").to_string();
            if kind == SeqKind::CherryPick {
                c.message().unwrap_or("").to_string()
            } else {
                format!("Revert \"{summary}\"\n\nThis reverts commit {pending_oid}.\n")
            }
        }
        Err(_) => format!("{} commit {pending_oid}", kind.label()),
    }
}

fn commit_pending(ctx: &Ctx, kind: SeqKind, pending_oid: &str, ui: &Ui) -> Result<Oid> {
    let repo = &ctx.repo;
    let mut index = repo.index().kit("read the index")?;
    if index.has_conflicts() {
        return Err(conflict_err(kind, &conflicts(repo), pending_oid));
    }
    let tree_id = index.write_tree().kit("write merged tree")?;
    drop(index);
    // Prefer the message libgit2 prepared in MERGE_MSG, falling back to the
    // original commit message if it's missing.
    let raw_msg = fs::read_to_string(repo.path().join("MERGE_MSG")).ok();
    let mut message = raw_msg
        .map(|m| crate::interact::clean_message(ctx, &m))
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| default_message(repo, kind, pending_oid));
    if message.trim().is_empty() {
        message = default_message(repo, kind, pending_oid);
    }
    if !message.ends_with('\n') {
        message.push('\n');
    }
    let committer = ctx.signature()?;
    let pending = Oid::from_str(pending_oid)
        .map_err(|_| KitError::integrity(format!("Invalid pending commit id '{pending_oid}'.")))?;
    let pending_commit = repo.find_commit(pending).kit("read pending commit")?;
    let author = if kind == SeqKind::CherryPick {
        let a = pending_commit.author();
        git2::Signature::new(a.name().unwrap_or(""), a.email().unwrap_or(""), &a.when())
            .kit("build author signature")?
    } else {
        committer.clone()
    };
    let tree = repo.find_tree(tree_id).kit("read merged tree")?;
    let head = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let parents: Vec<&git2::Commit<'_>> = head.iter().collect();
    let oid = repo
        .commit(Some("HEAD"), &author, &committer, &message, &tree, &parents)
        .kit_with(
            "commit cherry-pick/revert result",
            "The result was not committed; resolved changes remain in the index.",
            &["Run `kit commit` to create the commit manually, or abort the operation."],
        )?;
    let _ = ui;
    Ok(oid)
}

fn print_committed(ui: &Ui, kind: SeqKind, oid: Oid, repo: &Repository) {
    if ui.json || ui.quiet {
        return;
    }
    let summary = repo
        .find_commit(oid)
        .ok()
        .and_then(|c| c.summary().map(|s| s.to_string()))
        .unwrap_or_default();
    ui.say(&format!(
        "[{}] {} {} ({})",
        "HEAD",
        ui.yellow(&short_oid(&oid)),
        summary,
        kind.label()
    ));
}

/// Apply one commit. Returns `Ok(Some(oid))` when a commit was created,
/// `Ok(None)` when `no_commit` left the result staged, or a Conflict error
/// after saving the paused state.
#[allow(clippy::too_many_arguments)]
fn apply_one(
    ctx: &Ctx,
    kind: SeqKind,
    commit_oid: Oid,
    mainline: u32,
    no_commit: bool,
    provisional: bool,
    original_head: Oid,
    remaining: Vec<String>,
    ui: &Ui,
) -> Result<Option<Oid>> {
    let repo = &ctx.repo;
    let commit = repo.find_commit(commit_oid).kit("read commit")?;
    let has_head = ctx.head_oid().is_some();
    // First step always has a HEAD; later steps do too because earlier steps committed.
    if !has_head {
        return Err(
            KitError::safety("Cannot apply commits to a branch with no commits yet.")
                .with_changed("Nothing was changed.")
                .with_hints(["Create a first commit with `kit commit -m \"Initial commit\"`."]),
        );
    }
    if commit.parent_count() > 1 && mainline == 0 {
        return Err(KitError::usage(format!(
            "{} is a merge commit; choose its mainline parent with --mainline <1-based parent number>.",
            short_oid(&commit_oid)
        )));
    }
    if commit.parent_count() <= 1 && mainline != 0 {
        return Err(KitError::usage(format!(
            "{} is not a merge commit, so --mainline does not apply.",
            short_oid(&commit_oid)
        )));
    }

    // Persist the paused state before touching worktree so --abort/--continue
    // always know where we came from.
    let state = SequenceState {
        kind,
        original_head: original_head.to_string(),
        current: commit_oid.to_string(),
        remaining: remaining.clone(),
        no_commit,
        mainline,
        provisional,
    };
    save_sequence(repo, &state)?;
    let orig = repo.path().join("ORIG_HEAD");
    if !orig.exists() {
        let _ = fs::write(&orig, format!("{original_head}\n"));
    }

    let mut merge_opts = MergeOptions::new();
    merge_opts.find_renames(true);
    let mut co = CheckoutBuilder::new();
    co.safe().allow_conflicts(true).conflict_style_merge(true);

    let result = match kind {
        SeqKind::CherryPick => {
            let mut opts = CherrypickOptions::new();
            if mainline != 0 {
                opts.mainline(mainline);
            }
            opts.merge_opts(merge_opts);
            opts.checkout_builder(co);
            repo.cherrypick(&commit, Some(&mut opts))
        }
        SeqKind::Revert => {
            let mut opts = RevertOptions::new();
            if mainline != 0 {
                opts.mainline(mainline);
            }
            opts.merge_opts(merge_opts);
            opts.checkout_builder(co);
            repo.revert(&commit, Some(&mut opts))
        }
    };

    let index_conflicts = repo.index().map(|i| i.has_conflicts()).unwrap_or(false);
    let head_file_exists = repo.path().join(kind.head_file()).exists();
    if let Err(e) = result {
        if index_conflicts || head_file_exists {
            return Err(conflict_err(
                kind,
                &conflicts(repo),
                &commit_oid.to_string(),
            ));
        }
        // libgit2 aborts and cleans state when the worktree is not safe.
        let mut err = crate::ops::branch::checkout_error(e, kind.label());
        if err.kind == ErrorKind::Generic {
            err.kind = ErrorKind::Safety;
        }
        if err.changed.is_none() {
            err.changed = Some("Nothing was committed or changed.".into());
        }
        err.hints
            .push("Commit or stash your own changes first, then retry the command.".into());
        clear_sequence(repo);
        return Err(err);
    }
    if index_conflicts {
        return Err(conflict_err(
            kind,
            &conflicts(repo),
            &commit_oid.to_string(),
        ));
    }

    // libgit2 always writes CHERRY_PICK_HEAD / REVERT_HEAD; with --no-commit we
    // still stop and report the staged result.
    if no_commit {
        let _ = fs::remove_file(repo.path().join(kind.head_file()));
        let _ = repo.cleanup_state();
        clear_sequence(repo);
        if ui.json {
            ui.print_json(&serde_json::json!({
                "staged": true,
                "commit": commit_oid.to_string(),
                "kind": kind.label(),
            }))?;
        } else {
            ui.say(&format!(
                "Applied {} without committing. Changes are staged; review with `kit diff --staged` and commit with `kit commit`.",
                short_oid(&commit_oid)
            ));
        }
        return Ok(None);
    }

    let pending = commit_oid.to_string();
    let oid = commit_pending(ctx, kind, &pending, ui)?;
    let _ = repo.cleanup_state();
    // Restore/refresh ORIG_HEAD for abort semantics of the whole sequence.
    let _ = fs::write(orig, format!("{original_head}\n"));
    if !provisional {
        print_committed(ui, kind, oid, repo);
    }
    if remaining.is_empty() {
        clear_sequence(repo);
    }
    Ok(Some(oid))
}

/// Soft-reset the current branch back to `original_head` after provisional
/// commits, leaving the combined result staged and in the working tree.
fn finalize_no_commit(
    ctx: &Ctx,
    original_head: Oid,
    applied: &[String],
    kind: SeqKind,
    ui: &Ui,
) -> Result<()> {
    let repo = &ctx.repo;
    let obj = repo
        .find_object(original_head, Some(git2::ObjectType::Commit))
        .kit("find pre-sequence commit")?;
    repo.reset(&obj, ResetType::Soft, None).kit_with(
        "un-commit cherry-pick/revert range",
        "The changes are staged, but HEAD could not be restored; check `kit status` and `kit log`.",
        &["Your work is in the index and working tree; `kit recover` can restore earlier states."],
    )?;
    let _ = repo.cleanup_state();
    clear_sequence(repo);
    if ui.json {
        return Ok(());
    }
    if !ui.quiet {
        ui.say(&format!(
            "Applied {} {} commit{} without committing ({}). Changes are staged; review with `kit diff --staged` and commit with `kit commit`.",
            applied.len(),
            kind.label(),
            if applied.len() == 1 { "" } else { "s" },
            applied
                .iter()
                .map(|s| &s[..s.len().min(7)])
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(())
}

fn require_startable(ctx: &Ctx, verb: &str) -> Result<()> {
    ctx.require_worktree(verb)?;
    let repo = &ctx.repo;
    if seq_in_progress(repo) {
        let kind = load_sequence(repo).map(|s| s.kind);
        let name = kind.map(|k| k.label()).unwrap_or_else(|| {
            if repo.path().join("REVERT_HEAD").exists() {
                "revert"
            } else {
                "cherry-pick"
            }
        });
        return Err(
            KitError::conflict(format!("A {name} is already in progress."))
                .with_changed("Nothing was changed.")
                .with_hints([
                    format!("Resolve conflicts (if any) and run `kit {name} --continue`."),
                    format!("Or cancel it with `kit {name} --abort`."),
                ]),
        );
    }
    if let Some(op) = operation_in_progress(repo) {
        return Err(
            KitError::safety(format!("Cannot {verb} while a {op} is in progress."))
                .with_changed("Nothing was changed.")
                .with_hints([format!("Finish or abort the {op} first.")]),
        );
    }
    ensure_no_conflicts(repo, verb)?;
    Ok(())
}

fn require_clean(ctx: &Ctx, verb: &str) -> Result<()> {
    let report = collect_status(&ctx.repo)?;
    if report.has_tracked_changes() || report.has_staged() {
        return Err(
            KitError::safety(format!("Cannot {verb}: you have uncommitted changes."))
                .with_changed("Nothing was changed. Your uncommitted work is safe.")
                .with_hints([
                    "Commit your changes first: `kit commit -a -m \"...\"` (or stage and commit).",
                    "Or set them aside with `kit stash`, then retry.",
                ]),
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct SequenceOutcome {
    pub kind: String,
    pub commits: Vec<String>,
    pub short_ids: Vec<String>,
    pub head: Option<String>,
    pub no_commit: bool,
}

fn run_sequence(
    ctx: &Ctx,
    kind: SeqKind,
    revs: &[String],
    mainline: u32,
    no_commit: bool,
    ui: &Ui,
) -> Result<SequenceOutcome> {
    let verb = if kind == SeqKind::CherryPick {
        "cherry-pick"
    } else {
        "revert"
    };
    require_startable(ctx, verb)?;
    if revs.is_empty() {
        return Err(KitError::usage(format!(
            "Specify at least one commit to {verb}: kit {verb} <commit>"
        )));
    }
    require_clean(ctx, verb)?;
    let original_head = ctx.head_oid().ok_or_else(|| {
        KitError::safety("The current branch has no commits yet.")
            .with_changed("Nothing was changed.")
            .with_hints(["Create a first commit first."])
    })?;
    let commits = expand_revs(ctx, revs, kind == SeqKind::Revert)?;
    if commits.is_empty() {
        return Err(KitError::not_found(format!(
            "No commits were found to {verb}."
        )));
    }

    let mut done: Vec<String> = Vec::new();
    let multi_no_commit = no_commit && commits.len() > 1;
    if multi_no_commit {
        // Apply through temporary commits (giving full three-way merge
        // semantics), then soft-reset so nothing is committed and every change
        // from the whole range stays staged. A conflict pauses with the
        // provisional state saved for --continue/--abort.
        for (i, &oid) in commits.iter().enumerate() {
            let remaining: Vec<String> = commits[i + 1..].iter().map(|o| o.to_string()).collect();
            apply_one(
                ctx,
                kind,
                oid,
                mainline,
                false,
                true,
                original_head,
                remaining,
                ui,
            )?;
            done.push(oid.to_string());
        }
        finalize_no_commit(ctx, original_head, &done, kind, ui)?;
    } else {
        for (i, &oid) in commits.iter().enumerate() {
            let remaining: Vec<String> = commits[i + 1..].iter().map(|o| o.to_string()).collect();
            match apply_one(
                ctx,
                kind,
                oid,
                mainline,
                no_commit,
                false,
                original_head,
                remaining,
                ui,
            )? {
                Some(new_oid) => done.push(new_oid.to_string()),
                None => {
                    done.push(oid.to_string());
                }
            }
        }
    }
    let outcome = SequenceOutcome {
        kind: verb.to_string(),
        short_ids: done
            .iter()
            .map(|s| s[..s.len().min(7)].to_string())
            .collect(),
        commits: done,
        head: ctx.head_oid().map(|o| o.to_string()),
        no_commit,
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else if !outcome.commits.is_empty() {
        if kind == SeqKind::CherryPick {
            ui.say(&format!(
                "Cherry-picked {} commit{} ({}) onto '{}'.",
                outcome.commits.len(),
                if outcome.commits.len() == 1 { "" } else { "s" },
                outcome.short_ids.join(", "),
                ctx.head_label()
            ));
        } else {
            ui.say(&format!(
                "Reverted {} commit{} ({}). New commit at {}.",
                outcome.commits.len(),
                if outcome.commits.len() == 1 { "" } else { "s" },
                outcome.short_ids.join(", "),
                outcome
                    .head
                    .as_deref()
                    .map(|s| &s[..s.len().min(7)])
                    .unwrap_or("")
            ));
        }
    }
    Ok(outcome)
}

pub fn cherry_pick(
    ctx: &Ctx,
    revs: &[String],
    mainline: u32,
    no_commit: bool,
    ui: &Ui,
) -> Result<SequenceOutcome> {
    run_sequence(ctx, SeqKind::CherryPick, revs, mainline, no_commit, ui)
}

pub fn revert(
    ctx: &Ctx,
    revs: &[String],
    mainline: u32,
    no_commit: bool,
    ui: &Ui,
) -> Result<SequenceOutcome> {
    run_sequence(ctx, SeqKind::Revert, revs, mainline, no_commit, ui)
}

fn detect_kind(repo: &Repository) -> Option<SeqKind> {
    load_sequence(repo).map(|s| s.kind).or_else(|| {
        if repo.path().join("REVERT_HEAD").exists() {
            Some(SeqKind::Revert)
        } else if repo.path().join("CHERRY_PICK_HEAD").exists() {
            Some(SeqKind::CherryPick)
        } else {
            None
        }
    })
}

fn pending_oid(repo: &Repository, kind: SeqKind) -> Result<Oid> {
    let state = load_sequence(repo);
    if let Some(s) = &state {
        if let Ok(o) = Oid::from_str(&s.current) {
            if o != Oid::zero() {
                return Ok(o);
            }
        }
    }
    let path = repo.path().join(kind.head_file());
    let text = fs::read_to_string(&path).map_err(|_| {
        KitError::usage(format!("No {} is in progress.", kind.label()))
            .with_changed("Nothing was changed.")
    })?;
    Oid::from_str(text.trim()).map_err(|_| {
        KitError::integrity(format!(
            "{} does not contain a valid commit id.",
            kind.head_file()
        ))
    })
}

fn continue_kind(ctx: &Ctx, kind: SeqKind, ui: &Ui) -> Result<SequenceOutcome> {
    let repo = &ctx.repo;
    let state = load_sequence(repo).filter(|s| s.kind == kind);
    let pending = pending_oid(repo, kind)?;
    if repo.index().map(|i| i.has_conflicts()).unwrap_or(false) {
        return Err(conflict_err(kind, &conflicts(repo), &pending.to_string()));
    }
    require_clean_after_resolution(ctx, &pending.to_string())?;
    let mut commits = Vec::new();
    let original_head = state
        .as_ref()
        .map(|s| s.original_head.clone())
        .unwrap_or_else(|| ctx.head_oid().map(|o| o.to_string()).unwrap_or_default());
    let remaining: Vec<String> = state
        .as_ref()
        .map(|s| s.remaining.clone())
        .unwrap_or_default();
    let no_commit = state.as_ref().map(|s| s.no_commit).unwrap_or(false);
    let provisional = state.as_ref().map(|s| s.provisional).unwrap_or(false);
    let mainline = state.as_ref().map(|s| s.mainline).unwrap_or(0);
    // Nothing staged after resolving (e.g. took theirs entirely) is still a
    // valid result, so commit the index as-is.
    let new_oid = commit_pending(ctx, kind, &pending.to_string(), ui)?;
    let _ = repo.cleanup_state();
    if !no_commit && !provisional {
        print_committed(ui, kind, new_oid, repo);
    }
    commits.push(new_oid.to_string());
    clear_sequence(repo);
    let orig_oid = Oid::from_str(&original_head).unwrap_or(new_oid);
    if provisional {
        // Finish the rest of the range provisionally, then un-commit all of it.
        for (i, id) in remaining.iter().enumerate() {
            let oid = Oid::from_str(id)
                .map_err(|_| KitError::integrity(format!("Invalid stored commit id '{id}'.")))?;
            let rest = remaining[i + 1..].to_vec();
            apply_one(ctx, kind, oid, mainline, false, true, orig_oid, rest, ui)?;
            commits.push(oid.to_string());
        }
        finalize_no_commit(ctx, orig_oid, &remaining, kind, ui)?;
    } else if no_commit {
        // A single --no-commit pick that paused on a conflict: keep the
        // resolved result staged rather than creating a commit.
        finalize_no_commit(ctx, orig_oid, &[pending.to_string()], kind, ui)?;
    } else if !remaining.is_empty() {
        for (i, id) in remaining.iter().enumerate() {
            let oid = Oid::from_str(id)
                .map_err(|_| KitError::integrity(format!("Invalid stored commit id '{id}'.")))?;
            let rest = remaining[i + 1..].to_vec();
            // After the first continue the original ORIG_HEAD is already saved.
            let orig_file = repo.path().join("ORIG_HEAD");
            let saved = fs::read_to_string(&orig_file).ok();
            match apply_one(ctx, kind, oid, mainline, false, false, orig_oid, rest, ui)? {
                Some(o) => {
                    commits.push(o.to_string());
                    if let Some(s) = saved {
                        let _ = fs::write(&orig_file, s);
                    }
                }
                None => break,
            }
        }
    }
    let outcome = SequenceOutcome {
        kind: kind.label().to_string(),
        short_ids: commits
            .iter()
            .map(|s| s[..s.len().min(7)].to_string())
            .collect(),
        commits,
        head: ctx.head_oid().map(|o| o.to_string()),
        no_commit: no_commit || provisional,
    };
    if ui.json {
        ui.print_json(&outcome)?;
    }
    Ok(outcome)
}

fn require_clean_after_resolution(ctx: &Ctx, _pending: &str) -> Result<()> {
    let _ = ctx;
    Ok(())
}

fn abort_kind(ctx: &Ctx, kind: SeqKind, ui: &Ui) -> Result<()> {
    let repo = &ctx.repo;
    let state = load_sequence(repo).filter(|s| s.kind == kind);
    let target = state
        .as_ref()
        .map(|s| s.original_head.clone())
        .or_else(|| fs::read_to_string(repo.path().join("ORIG_HEAD")).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| ctx.head_oid().map(|o| o.to_string()));
    let Some(target_str) = target else {
        return Err(KitError::integrity("Cannot determine where to abort to."));
    };
    let oid = Oid::from_str(&target_str)
        .map_err(|_| KitError::integrity("Saved abort target is not a valid commit id."))?;
    let obj = repo
        .find_object(oid, Some(git2::ObjectType::Commit))
        .kit("find abort target")?;
    repo.reset(&obj, git2::ResetType::Hard, None).kit_with(
        "abort cherry-pick/revert",
        "The abort did not finish cleanly; your previous commits remain in `kit recover`.",
        &["Run `kit status` and `kit recover` to inspect the state."],
    )?;
    clear_sequence(repo);
    let _ = fs::remove_file(repo.path().join(kind.head_file()));
    if ui.json {
        ui.print_json(&serde_json::json!({
            "aborted": true,
            "kind": kind.label(),
            "head": oid.to_string(),
        }))?;
    } else {
        ui.say(&format!(
            "{} aborted. '{}' is back at {}.",
            if kind == SeqKind::CherryPick {
                "Cherry-pick"
            } else {
                "Revert"
            },
            ctx.head_label(),
            short_oid(&oid)
        ));
    }
    Ok(())
}

pub fn continue_operation(ctx: &Ctx, ui: &Ui) -> Result<SequenceOutcome> {
    ctx.require_worktree("continue")?;
    let kind = detect_kind(&ctx.repo).ok_or_else(|| {
        KitError::usage("No cherry-pick or revert is in progress.")
            .with_changed("Nothing was changed.")
            .with_hints(["Only a paused cherry-pick or revert can be continued."])
    })?;
    continue_kind(ctx, kind, ui)
}

pub fn abort_operation(ctx: &Ctx, yes: bool, ui: &Ui) -> Result<()> {
    ctx.require_worktree("abort")?;
    let kind = detect_kind(&ctx.repo).ok_or_else(|| {
        KitError::usage("No cherry-pick or revert is in progress.")
            .with_changed("Nothing was changed.")
    })?;
    if ctx.cfg.workflow.confirm_destructive_actions {
        let prompt = format!(
            "Abort the paused {} and discard conflicted/partial changes? Your commits are kept.",
            kind.label()
        );
        confirm(ui, yes, &prompt).map_err(|mut e| {
            if e.kind == ErrorKind::Cancelled {
                e.changed = Some("Nothing was changed.".into());
            }
            e
        })?;
    }
    abort_kind(ctx, kind, ui)
}
