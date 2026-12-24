//! Diffs: working tree vs index, index vs HEAD, commits, and revisions.

use crate::ctx::Ctx;
use crate::error::GitResultExt;
use crate::term::Ui;
use git2::{Commit, Diff, DiffFindOptions, DiffFormat, DiffOptions, Repository};
use kit_core::error::{KitError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileDiff {
    /// Primary path (new path for renames/additions, old path for deletions).
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// added | deleted | modified | renamed | copied | typechange | untracked | conflicted | other
    pub status: String,
    pub additions: usize,
    pub deletions: usize,
    pub binary: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffOutput {
    pub files: Vec<FileDiff>,
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

pub fn delta_status_name(d: &git2::DiffDelta<'_>) -> String {
    let s = if d.status() == git2::Delta::Conflicted {
        "conflicted"
    } else if d.flags().is_binary() && d.status() == git2::Delta::Unmodified {
        "modified"
    } else {
        match d.status() {
            git2::Delta::Added => "added",
            git2::Delta::Deleted => "deleted",
            git2::Delta::Modified => "modified",
            git2::Delta::Renamed => "renamed",
            git2::Delta::Copied => "copied",
            git2::Delta::Typechange => "typechange",
            git2::Delta::Untracked => "untracked",
            git2::Delta::Ignored => "ignored",
            git2::Delta::Unreadable => "unreadable",
            git2::Delta::Conflicted => "conflicted",
            git2::Delta::Unmodified => "unmodified",
        }
    };
    s.to_string()
}

pub fn delta_paths(d: &git2::DiffDelta<'_>) -> (String, Option<String>) {
    let newp = d
        .new_file()
        .path()
        .map(|p| p.to_string_lossy().replace('\\', "/"));
    let oldp = d
        .old_file()
        .path()
        .map(|p| p.to_string_lossy().replace('\\', "/"));
    match d.status() {
        git2::Delta::Deleted => (
            oldp.clone().unwrap_or_default(),
            Some(oldp.unwrap_or_default()),
        ),
        git2::Delta::Renamed | git2::Delta::Copied => {
            let new = newp.clone().unwrap_or_default();
            if oldp.as_deref() != Some(new.as_str()) {
                (new, oldp)
            } else {
                (new, None)
            }
        }
        _ => (newp.or(oldp).unwrap_or_default(), None),
    }
}

/// Collect per-file and aggregate statistics for a prepared diff.
pub fn summarize(diff: &Diff<'_>, with_patch: bool, ui: &Ui) -> Result<DiffOutput> {
    let mut files: Vec<FileDiff> = Vec::new();
    for (idx, delta) in diff.deltas().enumerate() {
        let (path, old_path) = delta_paths(&delta);
        let binary = delta.flags().is_binary();
        files.push(FileDiff {
            path,
            old_path,
            status: delta_status_name(&delta),
            additions: 0,
            deletions: 0,
            binary,
        });
        let _ = idx;
    }
    let n_files = files.len();
    let current = std::cell::Cell::new(usize::MAX);
    let next_idx = std::cell::Cell::new(0usize);
    {
        let mut file_cb = |_delta: git2::DiffDelta<'_>, _progress: f32| -> bool {
            let fi = next_idx.get();
            current.set(if fi < n_files { fi } else { usize::MAX });
            next_idx.set(fi + 1);
            true
        };
        let mut line_cb = |_delta: git2::DiffDelta<'_>,
                           _hunk: Option<git2::DiffHunk<'_>>,
                           line: git2::DiffLine<'_>|
         -> bool {
            let i = current.get();
            if i != usize::MAX {
                match line.origin() {
                    '+' => files[i].additions += 1,
                    '-' => files[i].deletions += 1,
                    _ => {}
                }
            }
            true
        };
        // Binary callback isn't needed; flags already mark binary deltas.
        let _ = diff.foreach(&mut file_cb, None, None, Some(&mut line_cb));
    }
    let stats = diff.stats().kit("compute diff statistics")?;
    let patch = if with_patch {
        let text = render_patch(diff)?;
        Some(text)
    } else {
        None
    };
    let _ = ui;
    Ok(DiffOutput {
        files_changed: stats.files_changed(),
        insertions: stats.insertions(),
        deletions: stats.deletions(),
        files,
        patch,
    })
}

pub fn render_patch(diff: &Diff<'_>) -> Result<String> {
    let mut buf: Vec<u8> = Vec::new();
    diff.print(DiffFormat::Patch, |_delta, _hunk, line| {
        // `line.content()` does not include the leading origin character, so
        // unified-diff content lines get it back here (`+`, `-`, or space).
        match line.origin() {
            '+' | '-' | ' ' => buf.push(line.origin() as u8),
            _ => {}
        }
        buf.extend_from_slice(line.content());
        true
    })
    .kit("render diff")?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

/// Apply terminal colors to a unified diff.
pub fn colorize_patch(ui: &Ui, patch: &str) -> String {
    if !ui.color {
        return patch.to_string();
    }
    let mut out = String::with_capacity(patch.len() + 64);
    for line in patch.split_inclusive('\n') {
        let colored = if line.starts_with("@@") {
            ui.cyan(line.trim_end_matches('\n')) + if line.ends_with('\n') { "\n" } else { "" }
        } else if line.starts_with("+++") || line.starts_with("---") {
            ui.bold(line.trim_end_matches('\n')) + if line.ends_with('\n') { "\n" } else { "" }
        } else if line.starts_with('+') {
            ui.green(line.trim_end_matches('\n')) + if line.ends_with('\n') { "\n" } else { "" }
        } else if line.starts_with('-') {
            ui.red(line.trim_end_matches('\n')) + if line.ends_with('\n') { "\n" } else { "" }
        } else if line.starts_with("diff --git") || line.starts_with("index ") {
            ui.bold(line.trim_end_matches('\n')) + if line.ends_with('\n') { "\n" } else { "" }
        } else {
            line.to_string()
        };
        // Avoid a trailing colored reset swallowing the newline awkwardly.
        out.push_str(&colored);
    }
    out
}

fn prepare(diff: &mut Diff<'_>) -> Result<()> {
    let mut find = DiffFindOptions::new();
    find.renames(true).renames_from_rewrites(true);
    diff.find_similar(Some(&mut find)).kit("detect renames")?;
    Ok(())
}

fn opts_with_paths(paths: &[String]) -> DiffOptions {
    let mut opts = DiffOptions::new();
    opts.include_typechange(true)
        .include_untracked(false)
        .recurse_untracked_dirs(true)
        .ignore_submodules(false);
    for p in paths {
        opts.pathspec(p);
    }
    opts
}

fn head_tree<'a>(repo: &'a Repository) -> Option<git2::Tree<'a>> {
    repo.head().ok()?.peel_to_tree().ok()
}

/// `kit diff`: unstaged changes (index vs working tree).
pub fn diff_worktree(ctx: &Ctx, paths: &[String], with_patch: bool, ui: &Ui) -> Result<DiffOutput> {
    ctx.require_worktree("show working tree changes")?;
    let mut opts = opts_with_paths(paths);
    opts.include_untracked(false);
    let mut diff = ctx
        .repo
        .diff_index_to_workdir(None, Some(&mut opts))
        .kit("compute working tree diff")?;
    prepare(&mut diff)?;
    summarize(&diff, with_patch, ui)
}

/// `kit diff --staged`: staged changes (HEAD vs index).
pub fn diff_staged(ctx: &Ctx, paths: &[String], with_patch: bool, ui: &Ui) -> Result<DiffOutput> {
    let index = ctx.repo.index().kit("read the index")?;
    let tree = head_tree(&ctx.repo);
    let mut opts = opts_with_paths(paths);
    let mut diff = ctx
        .repo
        .diff_tree_to_index(tree.as_ref(), Some(&index), Some(&mut opts))
        .kit("compute staged diff")?;
    prepare(&mut diff)?;
    summarize(&diff, with_patch, ui)
}

/// Diff two commits (old may be None for a root commit).
pub fn diff_commits(
    repo: &Repository,
    old: Option<&Commit<'_>>,
    new: &Commit<'_>,
    paths: &[String],
    with_patch: bool,
    ui: &Ui,
) -> Result<DiffOutput> {
    let old_tree = match old {
        Some(c) => Some(c.tree().kit("read commit tree")?),
        None => None,
    };
    let new_tree = new.tree().kit("read commit tree")?;
    let mut opts = opts_with_paths(paths);
    let mut diff = repo
        .diff_tree_to_tree(old_tree.as_ref(), Some(&new_tree), Some(&mut opts))
        .kit("compute commit diff")?;
    prepare(&mut diff)?;
    summarize(&diff, with_patch, ui)
}

/// Diff a revision's tree against another revision's tree.
pub fn diff_revs(
    ctx: &Ctx,
    old_rev: &str,
    new_rev: &str,
    with_patch: bool,
    ui: &Ui,
) -> Result<DiffOutput> {
    let old_tree = crate::ctx::resolve_tree(&ctx.repo, old_rev)?;
    let new_tree = crate::ctx::resolve_tree(&ctx.repo, new_rev)?;
    let mut opts = opts_with_paths(&[]);
    let mut diff = ctx
        .repo
        .diff_tree_to_tree(Some(&old_tree), Some(&new_tree), Some(&mut opts))
        .kit("compare revisions")?;
    prepare(&mut diff)?;
    summarize(&diff, with_patch, ui)
}

/// Diff a revision's tree against the working tree (including index changes).
pub fn diff_rev_to_worktree(ctx: &Ctx, rev: &str, with_patch: bool, ui: &Ui) -> Result<DiffOutput> {
    ctx.require_worktree("compare with the working tree")?;
    let tree = crate::ctx::resolve_tree(&ctx.repo, rev)?;
    let mut opts = opts_with_paths(&[]);
    opts.include_untracked(true).recurse_untracked_dirs(true);
    let mut diff = ctx
        .repo
        .diff_tree_to_workdir_with_index(Some(&tree), Some(&mut opts))
        .kit("compare revision with working tree")?;
    prepare(&mut diff)?;
    summarize(&diff, with_patch, ui)
}

/// Print a diff in human or JSON form. When `patch` is present and output is
/// human, the patch text is printed (statically formatted with --stat).
pub fn print_diff(ui: &Ui, out: &DiffOutput, stat_only: bool, header: Option<&str>) -> Result<()> {
    if ui.json {
        return ui.print_json(out);
    }
    if let Some(h) = header {
        ui.say(h);
    }
    if out.files.is_empty() {
        ui.say("No differences.");
        return Ok(());
    }
    if let Some(patch) = &out.patch {
        if !stat_only {
            ui.patch(&colorize_patch(ui, patch));
            if !patch.ends_with('\n') {
                ui.patch("\n");
            }
            return Ok(());
        }
    }
    print_stat(ui, out, stat_only);
    Ok(())
}

pub fn print_stat(ui: &Ui, out: &DiffOutput, stat_only: bool) {
    let _ = stat_only;
    let mut rows: Vec<(String, usize, usize, String)> = Vec::new();
    let mut max = 1usize;
    for f in &out.files {
        let mut name = f.path.clone();
        if let Some(old) = &f.old_path {
            if f.status == "renamed" || f.status == "copied" {
                name = format!("{old} => {}", f.path);
            }
        }
        max = max.max(unicode_width::UnicodeWidthStr::width(name.as_str()));
        rows.push((name, f.additions, f.deletions, f.status.clone()));
    }
    for (name, add, del, status) in rows {
        let total = add + del;
        let bar_len = if total == 0 {
            0
        } else {
            ((total as f64 / (out.insertions + out.deletions).max(1) as f64) * 24.0).ceil() as usize
        };
        let plus = if total == 0 {
            0
        } else {
            ((add as f64 / total as f64) * bar_len as f64).round() as usize
        };
        let minus = if total == 0 {
            0
        } else {
            bar_len.saturating_sub(plus)
        };
        let bar = format!("{}{}", "+".repeat(plus), "-".repeat(minus));
        let counts = if add == 0 && del == 0 {
            status.to_string()
        } else {
            format!("+{add} -{del}")
        };
        ui.say(&format!(
            " {:<width$} | {:<10} {}",
            name,
            counts,
            bar,
            width = max
        ));
    }
    ui.say(&format!(
        " {} file{} changed, {} insertion{}(+), {} deletion{}(-)",
        out.files_changed,
        if out.files_changed == 1 { "" } else { "s" },
        out.insertions,
        if out.insertions == 1 { "" } else { "s" },
        out.deletions,
        if out.deletions == 1 { "" } else { "s" },
    ));
}

/// Parse compare arguments into (base, target, worktree) semantics.
///
/// - no args: working tree vs HEAD (staged + unstaged relative to HEAD)
/// - one arg `base`: working tree vs `base`
/// - two args `base target`: `base` vs `target`
pub fn compare(ctx: &Ctx, args: &[String], with_patch: bool, ui: &Ui) -> Result<DiffOutput> {
    match args.len() {
        0 => {
            let tree = crate::ctx::resolve_tree(&ctx.repo, "HEAD")?;
            let mut opts = opts_with_paths(&[]);
            opts.include_untracked(true).recurse_untracked_dirs(true);
            let mut diff = ctx
                .repo
                .diff_tree_to_workdir_with_index(Some(&tree), Some(&mut opts))
                .kit("compare working tree with HEAD")?;
            prepare(&mut diff)?;
            summarize(&diff, with_patch, ui)
        }
        1 => diff_rev_to_worktree(ctx, &args[0], with_patch, ui),
        2 => diff_revs(ctx, &args[0], &args[1], with_patch, ui),
        _ => Err(KitError::usage(
            "compare accepts at most two revisions: kit compare [base] [target]",
        )),
    }
}
