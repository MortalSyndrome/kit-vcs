//! Working tree status, staging and unstaging.

use crate::ctx::{operation_in_progress, Ctx, UpstreamInfo};
use crate::error::GitResultExt;
use crate::term::Ui;
use git2::{IndexAddOption, Repository, Status, StatusOptions, StatusShow};
use kit_core::error::{KitError, Result};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Change {
    /// Repository-relative path (forward slashes).
    pub path: String,
    /// Previous path when the change is a rename.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// Index status letter (A/M/D/R/T/U) if staged, else None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged: Option<String>,
    /// Working tree status letter (M/D/R/T/U) if unstaged, else None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unstaged: Option<String>,
    /// One of: added, modified, deleted, renamed, typechange, untracked, conflicted.
    pub kind: String,
    /// Porcelain-style two-character status code.
    pub code: String,
    /// True when the change is in the index (staged).
    pub staged_change: bool,
    /// True when the change is only in the working tree (unstaged).
    pub unstaged_change: bool,
    pub conflicted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusReport {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub unborn: bool,
    pub state: Option<String>,
    pub upstream: UpstreamInfo,
    pub bare: bool,
    pub files: Vec<Change>,
    pub staged_count: usize,
    pub unstaged_count: usize,
    pub untracked_count: usize,
    pub conflicted_count: usize,
    pub clean: bool,
}

impl StatusReport {
    pub fn has_staged(&self) -> bool {
        self.files.iter().any(|f| f.staged_change && !f.conflicted)
    }
    /// Tracked changes: staged or unstaged modifications/deletions (untracked
    /// files do not count).
    pub fn has_tracked_changes(&self) -> bool {
        self.files
            .iter()
            .any(|f| f.conflicted || f.staged_change || (f.unstaged_change && f.unstaged.is_some()))
    }
    pub fn has_conflicts(&self) -> bool {
        self.conflicted_count > 0
    }
    pub fn staged(&self) -> impl Iterator<Item = &Change> {
        self.files.iter().filter(|f| f.staged_change)
    }
    pub fn unstaged(&self) -> impl Iterator<Item = &Change> {
        self.files
            .iter()
            .filter(|f| f.unstaged_change && !f.staged_change)
    }
    pub fn conflicted_files(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|f| f.conflicted)
            .map(|f| f.path.clone())
            .collect()
    }
}

fn index_letter(s: Status) -> Option<char> {
    if s.is_conflicted() {
        return Some('U');
    }
    if s.is_index_new() {
        Some('A')
    } else if s.is_index_renamed() {
        Some('R')
    } else if s.is_index_deleted() {
        Some('D')
    } else if s.is_index_typechange() {
        Some('T')
    } else if s.is_index_modified() {
        Some('M')
    } else {
        None
    }
}

fn worktree_letter(s: Status) -> Option<char> {
    if s.is_conflicted() {
        return Some('U');
    }
    if s.is_wt_renamed() {
        Some('R')
    } else if s.is_wt_deleted() {
        Some('D')
    } else if s.is_wt_typechange() {
        Some('T')
    } else if s.is_wt_modified() {
        Some('M')
    } else if s.is_wt_new() {
        Some('?')
    } else {
        None
    }
}

fn kind_name(code: &str, staged: bool) -> String {
    if code == "??" {
        return "untracked".into();
    }
    if code == "UU" {
        return "conflicted".into();
    }
    let c = if staged {
        code.chars().next().unwrap_or(' ')
    } else {
        code.chars().nth(1).unwrap_or(' ')
    };
    match c {
        'A' => "added",
        'M' => "modified",
        'D' => "deleted",
        'R' => "renamed",
        'T' => "typechange",
        _ => "changed",
    }
    .to_string()
}

pub fn collect_status(repo: &Repository) -> Result<StatusReport> {
    let mut opts = StatusOptions::new();
    opts.show(StatusShow::IndexAndWorkdir)
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false)
        .exclude_submodules(false)
        .renames_head_to_index(true)
        .renames_index_to_workdir(true)
        .include_unmodified(false);
    let statuses = repo
        .statuses(Some(&mut opts))
        .kit("read repository status")?;

    let mut files = Vec::new();
    let (mut staged_count, mut unstaged_count, mut untracked_count, mut conflicted_count) =
        (0usize, 0usize, 0usize, 0usize);
    for entry in statuses.iter() {
        let s = entry.status();
        if s == Status::CURRENT || s.is_ignored() {
            continue;
        }
        let Some(path) = entry.path().map(|p| p.to_string()) else {
            continue;
        };
        let conflicted = s.is_conflicted();
        let staged_letter = index_letter(s);
        let wt_letter = worktree_letter(s);
        let untracked = s.is_wt_new() && !s.is_index_new() && !conflicted;
        let a = if conflicted {
            'U'
        } else {
            staged_letter.unwrap_or(' ')
        };
        let b = if conflicted {
            'U'
        } else {
            wt_letter.unwrap_or(' ')
        };
        let code: String = [a, b].iter().collect();
        let staged_change = staged_letter.is_some();
        let unstaged_change = wt_letter.is_some();
        let staged = staged_letter.map(|c| c.to_string());
        let unstaged = if untracked {
            None
        } else {
            wt_letter.map(|c| c.to_string())
        };

        // Pick a useful previous path for renames.
        let mut old_path = None;
        if s.is_index_renamed() {
            if let Some(d) = entry.head_to_index() {
                old_path = d
                    .old_file()
                    .path()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
            }
        } else if s.is_wt_renamed() {
            if let Some(d) = entry.index_to_workdir() {
                old_path = d
                    .old_file()
                    .path()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
            }
        }
        let (kind, staged_flag, unstaged_flag) = if conflicted {
            ("conflicted".to_string(), true, true)
        } else if untracked {
            ("untracked".to_string(), false, true)
        } else {
            (kind_name(&code, true), staged_change, unstaged_change)
        };
        if conflicted {
            conflicted_count += 1;
        } else if untracked {
            untracked_count += 1;
        } else {
            if staged_change {
                staged_count += 1;
            }
            if unstaged_change {
                unstaged_count += 1;
            }
        }
        files.push(Change {
            path,
            old_path,
            staged,
            unstaged,
            kind,
            code,
            staged_change: staged_flag,
            unstaged_change: unstaged_flag,
            conflicted,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    // Renames come back with the new path; keep deterministic order.

    let detached = repo.head_detached().unwrap_or(false);
    let head = repo.head().ok().and_then(|h| h.target());
    let unborn = head.is_none() && !detached;
    let branch = if detached {
        None
    } else {
        repo.find_reference("HEAD").ok().and_then(|r| {
            r.symbolic_target()
                .map(|s| s.strip_prefix("refs/heads/").unwrap_or(s).to_string())
        })
    };
    let upstream = match repo.workdir().map(|_| ()) {
        Some(_) if head.is_some() && !detached => {
            let mut info = UpstreamInfo::default();
            if let Ok(h) = repo.head() {
                let head_target = h.target();
                if h.is_branch() {
                    let br = git2::Branch::wrap(h);
                    if let Ok(up) = br.upstream() {
                        let up_ref = up.get();
                        info.upstream = up_ref
                            .shorthand()
                            .map(|s| s.to_string())
                            .or_else(|| up_ref.name().map(|s| s.to_string()));
                        if let Some(full) = up_ref.name() {
                            if let Some(rest) = full.strip_prefix("refs/remotes/") {
                                if let Some((r, b)) = rest.split_once('/') {
                                    info.remote = Some(r.to_string());
                                    info.remote_branch = Some(b.to_string());
                                }
                            }
                        }
                        if let (Some(l), Some(r)) = (head_target, up_ref.target()) {
                            if let Ok((ahead, behind)) = repo.graph_ahead_behind(l, r) {
                                info.ahead = ahead;
                                info.behind = behind;
                            }
                        }
                    }
                }
            }
            info
        }
        _ => UpstreamInfo::default(),
    };

    let clean = files.is_empty();
    Ok(StatusReport {
        branch,
        head: head.map(|o| o.to_string()),
        detached,
        unborn,
        state: operation_in_progress(repo).map(|s| s.to_string()),
        upstream,
        bare: repo.is_bare(),
        files,
        staged_count,
        unstaged_count,
        untracked_count,
        conflicted_count,
        clean,
    })
}

pub fn describe_upstream(info: &UpstreamInfo) -> String {
    let Some(up) = &info.upstream else {
        return "No upstream branch is set.".to_string();
    };
    match (info.ahead, info.behind) {
        (0, 0) => format!("Your branch is up to date with '{up}'."),
        (a, 0) => format!(
            "Your branch is ahead of '{up}' by {a} commit{}.",
            if a == 1 { "" } else { "s" }
        ),
        (0, b) => format!(
            "Your branch is behind '{up}' by {b} commit{}.",
            if b == 1 { "" } else { "s" }
        ),
        (a, b) => {
            format!("Your branch and '{up}' have diverged: {a} local and {b} remote commit(s).")
        }
    }
}

fn describe_change(c: &Change) -> String {
    if c.conflicted {
        return "both modified:".to_string();
    }
    if c.kind == "untracked" {
        return "untracked:".to_string();
    }
    let is_staged_section = c.staged_change;
    let letter = if is_staged_section {
        c.staged
            .as_deref()
            .unwrap_or(" ")
            .chars()
            .next()
            .unwrap_or(' ')
    } else {
        c.unstaged
            .as_deref()
            .unwrap_or(" ")
            .chars()
            .next()
            .unwrap_or(' ')
    };
    match letter {
        'A' => "new file:".into(),
        'M' => "modified:".into(),
        'D' => "deleted:".into(),
        'R' => "renamed:".into(),
        'T' => "typechange:".into(),
        '?' => "untracked:".into(),
        _ => "changed:".into(),
    }
}

pub fn print_status(ui: &Ui, report: &StatusReport) -> Result<()> {
    if ui.json {
        return ui.print_json(report);
    }
    if report.bare {
        ui.say("This is a bare repository (no working tree).");
        if let Some(b) = &report.branch {
            ui.say(&format!("On branch {b}"));
        }
        return Ok(());
    }
    match &report.branch {
        Some(b) => ui.say(&format!("On branch {}", ui.sky(b))),
        None => {
            let head = report
                .head
                .as_deref()
                .map(short_oid_str)
                .unwrap_or_else(|| "unknown".into());
            ui.say(&format!("HEAD detached at {}", ui.sky(&head)));
        }
    }
    if report.unborn {
        ui.say("No commits yet. Stage files with `kit add <file>` and create the first commit with `kit commit -m \"Initial commit\"`.");
    } else {
        ui.say(&describe_upstream(&report.upstream));
    }
    if let Some(state) = &report.state {
        ui.say(&ui.yellow(&format!("A {state} is in progress. Resolve conflicts and run `kit {state} --continue`, or `kit {state} --abort`.")));
    }
    if report.clean && !report.has_conflicts() {
        ui.say("Nothing to commit: the working tree is clean.");
        return Ok(());
    }
    if report.conflicted_count > 0 {
        ui.say(&ui.red("Unmerged paths (resolve the conflicts, then stage the files):"));
        for c in report.files.iter().filter(|c| c.conflicted) {
            ui.say(&format!("  {} {}", ui.red("both modified:"), c.path));
        }
    }
    if report.staged_count > 0 {
        ui.say("Changes to be committed:");
        for c in report
            .files
            .iter()
            .filter(|c| c.staged_change && !c.conflicted)
        {
            let mut line = format!("  {:<12} {}", describe_change(c), c.path);
            if c.kind == "renamed" {
                if let Some(old) = &c.old_path {
                    line = format!("  {:<12} {} -> {}", describe_change(c), old, c.path);
                }
            }
            ui.say(&ui.green(&line));
        }
    }
    let unstaged: Vec<&Change> = report
        .files
        .iter()
        .filter(|c| c.unstaged_change && !c.conflicted && c.kind != "untracked")
        .collect();
    if !unstaged.is_empty() {
        ui.say("Changes not staged for commit:");
        for c in &unstaged {
            let mut line = format!("  {:<12} {}", describe_change(c), c.path);
            if c.kind == "renamed" {
                if let Some(old) = &c.old_path {
                    line = format!("  {:<12} {} -> {}", describe_change(c), old, c.path);
                }
            }
            ui.say(&ui.red(&line));
        }
        ui.say("  (use `kit add <file>` to stage, `kit restore <file>` to discard working tree changes)");
    }
    let untracked: Vec<&Change> = report
        .files
        .iter()
        .filter(|c| c.kind == "untracked")
        .collect();
    if !untracked.is_empty() {
        ui.say("Untracked files:");
        for c in untracked {
            ui.say(&format!("  {:<12} {}", "untracked:", c.path));
        }
        ui.say("  (use `kit add <file>` to include what will be committed)");
    }
    if report.staged_count > 0 && unstaged.is_empty() {
        ui.say("  (use `kit commit -m \"message\"` to commit staged changes)");
    }
    Ok(())
}

fn short_oid_str(s: &str) -> String {
    s[..s.len().min(7)].to_string()
}

/// Character-wise glob matcher supporting `*`, `?`, `**` and `[...]`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    fn inner(p: &[u8], t: &[u8]) -> bool {
        if p.is_empty() {
            return t.is_empty();
        }
        if p.len() >= 2 && p[0] == b'*' && p[1] == b'*' {
            let mut rest = &p[2..];
            if rest.first() == Some(&b'/') {
                rest = &rest[1..];
                // `**/` can also match zero directories.
                if inner(rest, t) {
                    return true;
                }
            }
            for i in 0..=t.len() {
                if inner(rest, &t[i..]) {
                    return true;
                }
            }
            return false;
        }
        match p[0] {
            b'*' => {
                for i in 0..=t.len() {
                    if inner(&p[1..], &t[i..]) {
                        return true;
                    }
                }
                false
            }
            b'?' => !t.is_empty() && t[0] != b'/' && inner(&p[1..], &t[1..]),
            b'[' => {
                if t.is_empty() {
                    return false;
                }
                let mut i = 1;
                let neg = p.get(1) == Some(&b'!') || p.get(1) == Some(&b'^');
                if neg {
                    i += 1;
                }
                let mut matched = false;
                let mut first = true;
                while i < p.len() && (p[i] != b']' || first) {
                    first = false;
                    if i + 2 < p.len() && p[i + 1] == b'-' && p[i + 2] != b']' {
                        if p[i] <= t[0] && t[0] <= p[i + 2] {
                            matched = true;
                        }
                        i += 3;
                    } else {
                        if p[i] == t[0] {
                            matched = true;
                        }
                        i += 1;
                    }
                }
                if i >= p.len() {
                    return t[0] == b'[' && inner(&p[1..], &t[1..]);
                }
                if matched != neg {
                    inner(&p[i + 1..], &t[1..])
                } else {
                    false
                }
            }
            c => !t.is_empty() && t[0] == c && inner(&p[1..], &t[1..]),
        }
    }
    inner(pattern.as_bytes(), text.as_bytes())
}

/// Match a repository-relative path against a user pathspec.
pub fn pathspec_matches(spec: &str, path: &str) -> bool {
    if spec == "*" || spec.is_empty() {
        return true;
    }
    let spec = spec.trim_end_matches('/');
    if path == spec {
        return true;
    }
    if path.starts_with(&format!("{spec}/")) {
        return true;
    }
    if spec.contains(['*', '?', '[']) {
        if glob_match(spec, path) {
            return true;
        }
        // A pattern like `src/*.rs` should match files directly under src only;
        // a pattern like `*.rs` matches at any depth for convenience.
        if !spec.contains('/') && glob_match(&format!("**/{spec}"), path) {
            return true;
        }
    }
    false
}

/// Convert user-supplied paths (relative to the current directory) into
/// repository-relative pathspecs.
pub fn normalize_pathspecs(ctx: &Ctx, inputs: &[String]) -> Result<Vec<String>> {
    if inputs.is_empty() {
        return Err(KitError::usage("No paths were given.").with_hints([
            "Pass one or more files or directories, or `.` for everything in the current directory.",
        ]));
    }
    let cwd = std::env::current_dir()
        .map_err(|e| KitError::generic(format!("Current directory unavailable: {e}")))?;
    let cwd = cwd.canonicalize().unwrap_or(cwd);
    let root = ctx.root.canonicalize().unwrap_or_else(|_| ctx.root.clone());
    let cwd_rel = cwd
        .strip_prefix(&root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let mut out = Vec::new();
    for raw in inputs {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if raw == "." || raw == "./" {
            if cwd_rel.is_empty() {
                out.push("*".to_string());
            } else {
                out.push(cwd_rel.clone());
            }
            continue;
        }
        // Absolute path inside the worktree: make it relative to the root.
        let candidate = Path::new(raw);
        let joined: PathBuf = if candidate.is_absolute() {
            let canon = candidate
                .canonicalize()
                .unwrap_or_else(|_| candidate.to_path_buf());
            match canon.strip_prefix(&root) {
                Ok(rel) => rel.to_path_buf(),
                Err(_) => {
                    // A deleted file cannot be canonicalized; try lexical strip.
                    match candidate.strip_prefix(&root) {
                        Ok(rel) => rel.to_path_buf(),
                        Err(_) => {
                            return Err(KitError::usage(format!(
                                "Path '{raw}' is outside the repository ({}).",
                                root.display()
                            )))
                        }
                    }
                }
            }
        } else if cwd_rel.is_empty() {
            candidate.to_path_buf()
        } else {
            Path::new(&cwd_rel).join(candidate)
        };
        let mut parts: Vec<String> = Vec::new();
        for comp in joined.components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(c) => parts.push(c.to_string_lossy().to_string()),
                Component::ParentDir => {
                    if parts.pop().is_none() {
                        return Err(KitError::usage(format!(
                            "Path '{raw}' is outside the repository. kit only works on files inside the project."
                        )));
                    }
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(KitError::usage(format!(
                        "Path '{raw}' is outside the repository."
                    )))
                }
            }
        }
        if parts.is_empty() {
            out.push("*".to_string());
        } else {
            out.push(parts.join("/"));
        }
    }
    if out.is_empty() {
        return Err(KitError::usage("No usable paths were given."));
    }
    Ok(out)
}

fn has_glob(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

fn tracked_or_existing(repo: &Repository, spec: &str) -> Result<bool> {
    if has_glob(spec) {
        return Ok(true);
    }
    let index = repo.index().kit("read the index")?;
    for e in index.iter() {
        let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
        if pathspec_matches(spec, &p) {
            return Ok(true);
        }
    }
    let workdir = repo.workdir().unwrap_or(Path::new("."));
    let full = workdir.join(spec);
    Ok(full.exists() || std::fs::symlink_metadata(&full).is_ok())
}

/// Stage the given paths (already normalized specs). Returns the count of
/// index entries matching the specs after staging.
pub fn stage_specs(ctx: &Ctx, specs: &[String]) -> Result<Vec<String>> {
    ctx.require_worktree("stage files")?;
    for spec in specs {
        if !tracked_or_existing(&ctx.repo, spec)? {
            return Err(KitError::not_found(format!(
                "Path '{spec}' does not match any file in the repository."
            ))
            .with_changed("Nothing was staged.")
            .with_hints([
                "Check the spelling, or run `kit status` to see untracked and changed files.",
                "Use `kit add .` to stage everything in the current directory.",
            ]));
        }
    }
    let mut index = ctx.repo.index().kit("read the index")?;
    index
        .add_all(specs.iter(), IndexAddOption::DEFAULT, None)
        .kit("stage files")?;
    index
        .update_all(specs.iter(), None)
        .kit("stage file removals")?;
    index.write().kit("write the index")?;
    let mut matched: Vec<String> = Vec::new();
    for e in index.iter() {
        let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
        if specs.iter().any(|s| pathspec_matches(s, &p)) && !matched.contains(&p) {
            matched.push(p);
        }
    }
    matched.sort();
    Ok(matched)
}

/// Remove staged changes for the given paths (reset index entries to HEAD).
pub fn unstage_specs(ctx: &Ctx, specs: &[String]) -> Result<()> {
    ctx.require_worktree("unstage files")?;
    let head = ctx
        .repo
        .head()
        .ok()
        .and_then(|h| h.peel(git2::ObjectType::Commit).ok());
    match head {
        Some(obj) => {
            ctx.repo.reset_default(Some(&obj), specs.iter()).kit_with(
                "unstage files",
                "The index was not changed.",
                &["Check that the paths are inside the repository."],
            )?;
        }
        None => {
            // Unborn branch: everything in the index is new; remove entries.
            let mut index = ctx.repo.index().kit("read the index")?;
            let to_remove: Vec<PathBuf> = index
                .iter()
                .filter_map(|e| {
                    let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
                    if specs.iter().any(|s| pathspec_matches(s, &p)) {
                        Some(PathBuf::from(String::from_utf8_lossy(&e.path).to_string()))
                    } else {
                        None
                    }
                })
                .collect();
            if to_remove.is_empty() {
                return Err(KitError::not_found(
                    "No staged files match the given paths.",
                ));
            }
            for p in to_remove {
                index.remove_path(&p).kit("unstage file")?;
            }
            index.write().kit("write the index")?;
        }
    }
    Ok(())
}

/// Convenience used by switch/merge/rebase to detect a dirty working tree.
pub fn ensure_no_conflicts(repo: &Repository, action: &str) -> Result<()> {
    let report = collect_status(repo)?;
    if report.has_conflicts() {
        return Err(KitError::conflict(format!(
            "Cannot {action}: there are unresolved conflicts in the working tree."
        ))
        .with_changed("Nothing was changed. Your conflict markers are still in place.")
        .with_hints([
            "Run `kit status` to see the conflicted files.",
            "Resolve them and run `kit add <file>`, then continue the operation; or abort it.",
        ]));
    }
    Ok(())
}
