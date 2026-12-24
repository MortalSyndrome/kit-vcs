//! Git-compatible stash: push, list, show, apply, pop, drop.

use crate::ctx::{short_oid, Ctx};
use crate::error::{git_error, GitResultExt};
use crate::ops::diff;
use crate::term::Ui;
use git2::{Oid, Repository, StashApplyOptions, StashFlags};
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct StashEntry {
    pub index: usize,
    pub message: String,
    pub oid: String,
    pub short_id: String,
}

fn fresh_repo(ctx: &Ctx) -> Result<Repository> {
    Repository::open(ctx.repo.path()).kit("open repository")
}

fn list_entries(repo: &mut Repository) -> Result<Vec<StashEntry>> {
    let mut out = Vec::new();
    repo.stash_foreach(|index, message, oid| {
        out.push(StashEntry {
            index,
            message: message.to_string(),
            oid: oid.to_string(),
            short_id: short_oid(oid),
        });
        true
    })
    .kit("read the stash list")?;
    Ok(out)
}

pub fn list(ctx: &Ctx, ui: &Ui) -> Result<Vec<StashEntry>> {
    let mut repo = fresh_repo(ctx)?;
    let entries = list_entries(&mut repo)?;
    if ui.json {
        ui.print_json(&serde_json::json!({ "stashes": entries }))?;
    } else if entries.is_empty() {
        ui.say("No stashes saved.");
    } else {
        for e in &entries {
            ui.say(&format!("stash@{{{}}}: {}", e.index, e.message));
        }
    }
    Ok(entries)
}

fn stash_apply_error(e: git2::Error, index: usize) -> KitError {
    let mut err = git_error(e, &format!("apply stash@{{{index}}}"));
    let lower = err.message.to_ascii_lowercase();
    if err.kind == ErrorKind::Conflict || lower.contains("conflict") || lower.contains("merge") {
        err.kind = ErrorKind::Conflict;
        err.message =
            format!("Could not apply stash@{{{index}}} cleanly: conflicts were detected.");
        err.changed = Some("The stash entry was kept. Conflicted files may contain conflict markers; your previous work is not lost.".into());
        err.hints = vec![
            "Run `kit status` to see conflicted files.".into(),
            "Resolve them and stage with `kit add <file>`; the stash entry is still available with `kit stash list`.".into(),
            "To get a clean working tree before retrying, use `kit stash` to save the conflict state or `kit restore` after committing useful edits.".into(),
        ];
    } else if lower.contains("local changes")
        || lower.contains("overwritten")
        || lower.contains("uncommitted")
    {
        err.kind = ErrorKind::Safety;
        err.changed = Some(format!(
            "The stash entry stash@{{{index}}} was kept; your working tree was not changed."
        ));
        err.hints =
            vec!["Commit or stash your current changes first, then apply the stash again.".into()];
    }
    err
}

fn valid_index(entries: &[StashEntry], index: usize) -> Result<()> {
    if index >= entries.len() {
        return Err(KitError::not_found(if entries.is_empty() {
            "There are no stashes.".to_string()
        } else {
            format!(
                "stash@{{{index}}} does not exist (there {} {} stash{}).",
                if entries.len() == 1 { "is" } else { "are" },
                entries.len(),
                if entries.len() == 1 { "" } else { "es" }
            )
        })
        .with_hints(["See saved stashes with `kit stash list`."]));
    }
    Ok(())
}

pub fn apply(ctx: &Ctx, index: usize, pop: bool, ui: &Ui) -> Result<()> {
    ctx.require_worktree(if pop { "pop a stash" } else { "apply a stash" })?;
    let mut repo = fresh_repo(ctx)?;
    let entries = list_entries(&mut repo)?;
    valid_index(&entries, index)?;
    let mut opts = StashApplyOptions::new();
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout
        .safe()
        .allow_conflicts(true)
        .conflict_style_merge(true);
    opts.checkout_options(checkout);
    let result = if pop {
        repo.stash_pop(index, Some(&mut opts))
    } else {
        repo.stash_apply(index, Some(&mut opts))
    };
    if let Err(e) = result {
        return Err(stash_apply_error(e, index));
    }
    // Even when apply reports success, conflict entries can be left in the index.
    let conflicts = repo.index().map(|i| i.has_conflicts()).unwrap_or(false);
    if conflicts {
        return Err(stash_apply_error(
            git2::Error::new(
                git2::ErrorCode::Conflict,
                git2::ErrorClass::Stash,
                "conflicts",
            ),
            index,
        ));
    }
    if ui.json {
        ui.print_json(&serde_json::json!({
            "applied": index,
            "dropped": pop,
            "message": entries[index].message,
        }))?;
    } else if pop {
        ui.say(&format!(
            "Applied and dropped stash@{{{}}}: {}",
            index, entries[index].message
        ));
    } else {
        ui.say(&format!(
            "Applied stash@{{{}}}: {}",
            index, entries[index].message
        ));
    }
    Ok(())
}

pub fn drop_entry(ctx: &Ctx, index: usize, ui: &Ui) -> Result<()> {
    let mut repo = fresh_repo(ctx)?;
    let entries = list_entries(&mut repo)?;
    valid_index(&entries, index)?;
    repo.stash_drop(index).kit_with(
        "drop stash",
        "The stash was not dropped.",
        &["Check the stash index with `kit stash list`."],
    )?;
    if ui.json {
        ui.print_json(&serde_json::json!({ "dropped": index, "message": entries[index].message }))?;
    } else {
        ui.say(&format!(
            "Dropped stash@{{{}}}: {}",
            index, entries[index].message
        ));
    }
    Ok(())
}

/// Save current local changes to a new stash.
pub fn push(
    ctx: &Ctx,
    message: Option<&str>,
    include_untracked: bool,
    ui: &Ui,
) -> Result<StashEntry> {
    ctx.require_worktree("stash changes")?;
    // libgit2 prefixes the message itself: `WIP on <branch>: ...` when no
    // message is given, or `On <branch>: <message>` for a user message.
    let msg = match message {
        Some(m) if !m.trim().is_empty() => m.trim().to_string(),
        _ => return stash_push_inner(ctx, None, include_untracked, ui),
    };
    stash_push_inner(ctx, Some(&msg), include_untracked, ui)
}

fn stash_push_inner(
    ctx: &Ctx,
    message: Option<&str>,
    include_untracked: bool,
    ui: &Ui,
) -> Result<StashEntry> {
    let sig = ctx.signature()?;
    let flags = if include_untracked {
        Some(StashFlags::INCLUDE_UNTRACKED)
    } else {
        None
    };
    let mut repo = fresh_repo(ctx)?;
    let oid = repo.stash_save2(&sig, message, flags).map_err(|e| {
        let lower = e.message().to_ascii_lowercase();
        if lower.contains("nothing to stash")
            || lower.contains("no changes")
            || lower.contains("no local changes")
            || e.code() == git2::ErrorCode::NotFound
        {
            KitError::safety("No local changes to stash.")
                .with_changed("Nothing was changed.")
                .with_hints([
                    "Modify or stage a tracked file first.",
                    "Untracked files are only stashed with `kit stash -u`.",
                ])
        } else {
            git_error(e, "save changes to the stash")
        }
    })?;
    let entries = list_entries(&mut repo)?;
    let entry = entries
        .iter()
        .find(|e| e.oid == oid.to_string())
        .cloned()
        .unwrap_or(StashEntry {
            index: 0,
            message: message.unwrap_or("").to_string(),
            oid: oid.to_string(),
            short_id: short_oid(&oid),
        });
    if ui.json {
        let mut v = serde_json::to_value(&entry).unwrap_or(serde_json::Value::Null);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("saved".into(), serde_json::Value::Bool(true));
        }
        ui.print_json(&v)?;
    } else {
        ui.say(&format!(
            "Saved working tree state as stash@{{{}}}: {}",
            entry.index, entry.message
        ));
        ui.say("Restore it later with `kit stash pop`, or inspect it with `kit stash list`.");
    }
    Ok(entry)
}

pub fn show(ctx: &Ctx, index: usize, stat_only: bool, ui: &Ui) -> Result<()> {
    let mut repo = fresh_repo(ctx)?;
    let entries = list_entries(&mut repo)?;
    valid_index(&entries, index)?;
    let entry = &entries[index];
    let oid = Oid::from_str(&entry.oid)
        .map_err(|e| KitError::integrity(format!("Invalid stash id: {e}")))?;
    let stash_commit = repo.find_commit(oid).kit("read stash commit")?;
    let parent = stash_commit.parent(0).ok();
    let out = diff::diff_commits(&repo, parent.as_ref(), &stash_commit, &[], !stat_only, ui)?;
    if ui.json {
        let value = serde_json::json!({
            "stash": entry,
            "diff": out,
        });
        ui.print_json(&value)?;
    } else {
        ui.say(&format!("stash@{{{}}}: {}", entry.index, entry.message));
        ui.say("");
        diff::print_diff(ui, &out, stat_only, None)?;
    }
    Ok(())
}
