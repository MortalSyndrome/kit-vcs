//! `kit restore`: discard working-tree changes, unstage, or restore paths from
//! a revision — always with a preview and confirmation for destructive steps.

use crate::ctx::{resolve_commit, Ctx};
use crate::error::GitResultExt;
use crate::interact::confirm;
use crate::ops::status::{collect_status, normalize_pathspecs, pathspec_matches};
use crate::term::Ui;
use git2::build::CheckoutBuilder;
use git2::Repository;
use kit_core::error::{KitError, Result};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct RestoreOptions {
    pub paths: Vec<String>,
    pub staged: bool,
    pub worktree: bool,
    pub source: Option<String>,
    pub yes: bool,
}

fn index_paths(repo: &Repository, specs: &[String]) -> Result<HashSet<String>> {
    let index = repo.index().kit("read the index")?;
    let mut out = HashSet::new();
    for e in index.iter() {
        let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
        if specs.iter().any(|s| pathspec_matches(s, &p)) {
            out.insert(p);
        }
    }
    Ok(out)
}

fn checkout_index_paths(repo: &Repository, specs: &[String]) -> Result<()> {
    let mut opts = CheckoutBuilder::new();
    opts.force().allow_conflicts(false);
    for spec in specs {
        opts.path(spec.as_str());
    }
    repo.checkout_index(None, Some(&mut opts)).kit_with(
        "restore files",
        "The files could not all be restored. Re-run `kit status` to see what remains.",
        &["Check file permissions and try again."],
    )?;
    Ok(())
}

fn remove_worktree_files(root: &Path, paths: &HashSet<String>) -> Result<()> {
    for rel in paths {
        if rel.split('/').any(|c| c == ".." || c == ".git") || rel.starts_with('/') {
            continue;
        }
        let full = root.join(rel);
        match std::fs::symlink_metadata(&full) {
            Ok(md) if !md.is_dir() => {
                std::fs::remove_file(&full)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn restore(ctx: &Ctx, opts: &RestoreOptions, ui: &Ui) -> Result<()> {
    ctx.require_worktree("restore files")?;
    let repo = &ctx.repo;
    if opts.paths.is_empty() {
        return Err(
            KitError::usage("No paths were given to restore.").with_hints([
                "Example: kit restore src/main.rs",
                "Unstage everything staged so far: kit restore --staged .",
            ]),
        );
    }
    let specs = normalize_pathspecs(ctx, &opts.paths)?;

    let mut do_staged = opts.staged;
    let mut do_worktree = opts.worktree;
    if !do_staged && !do_worktree {
        if opts.source.is_some() {
            do_staged = true;
        }
        do_worktree = true;
    }

    let report = collect_status(repo)?;
    if report.has_conflicts() {
        return Err(KitError::conflict(
            "Cannot restore paths while there are unresolved conflicts.",
        )
        .with_changed("Nothing was changed.")
        .with_hints([
            "Resolve the conflicted files (or use `kit merge --abort` / `kit rebase --abort` to cancel the operation).",
            "Then restore files if needed.",
        ]));
    }

    // Build a preview of affected files.
    let mut affected: Vec<String> = Vec::new();
    let mut currently_tracked = index_paths(repo, &specs)?;
    let target_obj = match &opts.source {
        Some(rev) => {
            let commit = resolve_commit(repo, rev)?;
            // `reset_default` expects a commit-ish object, not a bare tree.
            Some(commit.into_object())
        }
        None => None,
    };

    for f in &report.files {
        let matched = specs.iter().any(|s| pathspec_matches(s, &f.path));
        let old_matched = f
            .old_path
            .as_ref()
            .map(|o| specs.iter().any(|s| pathspec_matches(s, o)))
            .unwrap_or(false);
        if !matched && !old_matched {
            continue;
        }
        let worktree_change = do_worktree && f.unstaged_change && !f.kind.is_empty();
        if worktree_change || (do_staged && f.staged_change) {
            affected.push(f.path.clone());
        }
    }
    if do_staged {
        // Also account for staged files whose index entry will change.
        if let Some(commit) = match &opts.source {
            Some(rev) => Some(resolve_commit(repo, rev)?),
            None => repo.head().ok().and_then(|h| h.peel_to_commit().ok()),
        } {
            let tree = commit.tree().kit("read target tree")?;
            for p in &currently_tracked {
                let in_target = tree.get_path(Path::new(p)).ok().map(|e| e.id());
                let idx_oid = repo
                    .index()
                    .ok()
                    .and_then(|idx| idx.get_path(Path::new(p), 0).map(|e| e.id));
                if in_target != idx_oid && !affected.contains(p) {
                    affected.push(p.clone());
                }
            }
            // Paths in target tree not currently tracked also become staged changes.
            let mut stack: Vec<(String, git2::Tree<'_>)> = vec![(String::new(), tree)];
            while let Some((prefix, t)) = stack.pop() {
                for entry in t.iter() {
                    let name = entry.name().unwrap_or("");
                    let p = if prefix.is_empty() {
                        name.to_string()
                    } else {
                        format!("{prefix}/{name}")
                    };
                    if entry.kind() == Some(git2::ObjectType::Tree) {
                        if let Ok(sub) = entry.to_object(repo).and_then(|o| o.peel_to_tree()) {
                            stack.push((p, sub));
                        }
                    } else if specs.iter().any(|s| pathspec_matches(s, &p))
                        && !currently_tracked.contains(&p)
                        && !affected.contains(&p)
                    {
                        // Check if it exists in current index.
                        let in_idx = repo
                            .index()
                            .ok()
                            .map(|i| i.get_path(Path::new(&p), 0).is_some())
                            .unwrap_or(false);
                        if !in_idx {
                            affected.push(p);
                        }
                    }
                }
            }
        }
    }
    affected.sort();
    affected.dedup();

    if affected.is_empty() {
        if ui.json {
            ui.print_json(
                &serde_json::json!({"restored": [], "staged": do_staged, "worktree": do_worktree}),
            )?;
        } else {
            ui.say("Nothing to restore: the selected files already match.");
        }
        return Ok(());
    }

    // Destructive confirmation for working-tree changes.
    if do_worktree {
        let preview: Vec<String> = affected
            .iter()
            .take(6)
            .map(|p| format!("  - {p}"))
            .collect();
        let more = if affected.len() > 6 {
            format!("\n  ... and {} more", affected.len() - 6)
        } else {
            String::new()
        };
        let prompt = format!(
            "Discard working tree changes to {} file{}?\n{}\n{}\nThis cannot be undone by kit.",
            affected.len(),
            if affected.len() == 1 { "" } else { "s" },
            preview.join("\n"),
            more
        );
        confirm(ui, opts.yes, &prompt).map_err(|e| {
            if e.kind == kit_core::error::ErrorKind::Cancelled {
                KitError::cancelled().with_changed("Nothing was restored.")
            } else {
                e
            }
        })?;
    }

    if do_staged {
        match &target_obj {
            Some(obj) => {
                repo.reset_default(Some(obj), specs.iter()).kit_with(
                    "restore staged files from revision",
                    "The index was not changed.",
                    &[],
                )?;
            }
            None => {
                let head = repo
                    .head()
                    .ok()
                    .and_then(|h| h.peel(git2::ObjectType::Commit).ok());
                match head {
                    Some(obj) => {
                        repo.reset_default(Some(&obj), specs.iter()).kit_with(
                            "unstage files",
                            "The index was not changed.",
                            &[],
                        )?;
                    }
                    None => {
                        // Unborn: remove matching entries from the index.
                        let mut index = repo.index().kit("read the index")?;
                        for p in &currently_tracked {
                            index.remove_path(Path::new(p)).kit("unstage file")?;
                        }
                        index.write().kit("write the index")?;
                    }
                }
            }
        }
        // Worktree-only after staged reset should not happen here; both flags
        // were handled above when source is set.
        if do_worktree {
            let new_tracked = index_paths(repo, &specs)?;
            let removed: HashSet<String> = currently_tracked
                .difference(&new_tracked)
                .cloned()
                .collect();
            if !removed.is_empty() {
                remove_worktree_files(&ctx.root, &removed)?;
            }
        }
    }

    if do_worktree {
        checkout_index_paths(repo, &specs)?;
    }

    // Refresh tracked set for reporting; nothing else to do.
    currently_tracked.clear();

    if ui.json {
        ui.print_json(&serde_json::json!({
            "restored": affected,
            "staged": do_staged,
            "worktree": do_worktree,
            "source": opts.source,
        }))?;
    } else {
        let what = match (do_staged, do_worktree) {
            (true, true) => "Restored (index and working tree)",
            (true, false) => "Unstaged",
            _ => "Restored working tree",
        };
        ui.say(&format!(
            "{} {} file{}.",
            what,
            affected.len(),
            if affected.len() == 1 { "" } else { "s" }
        ));
        if do_staged && !do_worktree {
            ui.say("Your changes are still in the working tree; the index now matches the last commit.");
        }
    }
    Ok(())
}
