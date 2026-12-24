//! Commit history, inspection (`show`) and decorations.

use crate::ctx::{resolve_commit, short_oid, Ctx};
use crate::error::GitResultExt;
use crate::ops::diff::{self, DiffOutput};
use crate::term::Ui;
use git2::{BranchType, Commit, Oid, Repository, Sort};
use kit_core::error::{KitError, Result};
use kit_core::timeutil;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct CommitInfo {
    pub id: String,
    pub short_id: String,
    pub summary: String,
    pub body: String,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub authored_at: i64,
    pub date: String,
    pub committer_name: String,
    pub committer_email: String,
    pub committed_at: i64,
    pub parents: Vec<String>,
    pub refs: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LogOptions {
    pub rev: Option<String>,
    pub all: bool,
    pub limit: Option<usize>,
    pub file: Option<String>,
    pub graph: bool,
    pub oneline: bool,
    pub patch: bool,
    pub stat: bool,
    pub no_merges: bool,
    pub author: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    #[serde(flatten)]
    pub commit: CommitInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<DiffOutput>,
    #[serde(skip)]
    pub graph_prefix: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogOutput {
    pub commits: Vec<LogEntry>,
}

/// Map commit id → decoration labels such as `HEAD -> main`, `origin/main`,
/// `tag: v1.0.0`.
pub fn decorations(repo: &Repository) -> BTreeMap<Oid, Vec<String>> {
    let mut map: BTreeMap<Oid, Vec<String>> = BTreeMap::new();
    let head_oid = repo.head().ok().and_then(|h| h.target());
    let head_branch = if repo.head_detached().unwrap_or(false) {
        None
    } else {
        repo.head()
            .ok()
            .filter(|h| h.is_branch())
            .and_then(|h| h.shorthand().map(|s| s.to_string()))
    };
    let mut push = |oid: Oid, label: String| {
        let v = map.entry(oid).or_default();
        if !v.contains(&label) {
            v.push(label);
        }
    };
    if let Some(oid) = head_oid {
        match &head_branch {
            Some(b) => push(oid, format!("HEAD -> {b}")),
            None => push(oid, "HEAD".to_string()),
        }
    }
    if let Ok(branches) = repo.branches(Some(BranchType::Local)) {
        for b in branches.flatten() {
            let (branch, _) = b;
            if let (Some(name), Some(oid)) = (branch.name().ok().flatten(), branch.get().target()) {
                if Some(name.to_string()) == head_branch {
                    continue;
                }
                push(oid, name.to_string());
            }
        }
    }
    if let Ok(branches) = repo.branches(Some(BranchType::Remote)) {
        for b in branches.flatten() {
            let (branch, _) = b;
            if let (Some(name), Some(oid)) = (branch.name().ok().flatten(), branch.get().target()) {
                push(oid, name.to_string());
            }
        }
    }
    if let Ok(tags) = repo.tag_names(None) {
        for name in tags.iter().flatten() {
            if let Ok(obj) = repo.revparse_single(&format!("refs/tags/{name}")) {
                if let Ok(commit) = obj.peel_to_commit() {
                    push(commit.id(), format!("tag: {name}"));
                }
            }
        }
    }
    map
}

pub fn commit_info(
    _repo: &Repository,
    commit: &Commit<'_>,
    decos: &BTreeMap<Oid, Vec<String>>,
) -> CommitInfo {
    let author = commit.author();
    let committer = commit.committer();
    let message = commit.message().unwrap_or("").to_string();
    let summary = commit.summary().unwrap_or("").to_string();
    let body = commit.body().unwrap_or("").to_string();
    CommitInfo {
        id: commit.id().to_string(),
        short_id: short_oid(&commit.id()),
        summary,
        body,
        message,
        author_name: author.name().unwrap_or("").to_string(),
        author_email: author.email().unwrap_or("").to_string(),
        authored_at: author.when().seconds(),
        date: timeutil::format_rfc3339(
            author.when().seconds(),
            &timeutil::format_offset(author.when().offset_minutes() * 60),
        ),
        committer_name: committer.name().unwrap_or("").to_string(),
        committer_email: committer.email().unwrap_or("").to_string(),
        committed_at: commit.time().seconds(),
        parents: commit.parent_ids().map(|p| p.to_string()).collect(),
        refs: decos.get(&commit.id()).cloned().unwrap_or_default(),
    }
}

fn commit_touches_path(_repo: &Repository, commit: &Commit<'_>, path: &str) -> bool {
    let p = Path::new(path);
    let new_id = commit
        .tree()
        .ok()
        .and_then(|t| t.get_path(p).ok())
        .map(|e| e.id());
    let parent_id = commit
        .parent(0)
        .ok()
        .and_then(|pc| pc.tree().ok())
        .and_then(|t| t.get_path(p).ok())
        .map(|e| e.id());
    new_id != parent_id
}

fn collect_walk_heads(ctx: &Ctx, opts: &LogOptions) -> Result<Vec<Oid>> {
    let repo = &ctx.repo;
    let mut heads: Vec<Oid> = Vec::new();
    if opts.all {
        if let Ok(branches) = repo.branches(None) {
            for b in branches.flatten() {
                if let Some(oid) = b.0.get().target() {
                    heads.push(oid);
                }
            }
        }
        if let Ok(tags) = repo.tag_names(None) {
            for name in tags.iter().flatten() {
                if let Ok(obj) = repo.revparse_single(&format!("refs/tags/{name}")) {
                    if let Ok(c) = obj.peel_to_commit() {
                        heads.push(c.id());
                    }
                }
            }
        }
        if heads.is_empty() {
            if let Some(oid) = ctx.head_oid() {
                heads.push(oid);
            }
        }
    } else {
        let rev = opts.rev.clone().unwrap_or_else(|| "HEAD".to_string());
        let commit = resolve_commit(repo, &rev)?;
        heads.push(commit.id());
    }
    heads.sort();
    heads.dedup();
    Ok(heads)
}

/// Collect log entries (newest first) according to `opts`.
pub fn collect_log(ctx: &Ctx, opts: &LogOptions, ui: &Ui) -> Result<Vec<LogEntry>> {
    let repo = &ctx.repo;
    let heads = collect_walk_heads(ctx, opts)?;
    if heads.is_empty() {
        return Err(
            KitError::not_found("No commits yet: this repository has no history.")
                .with_hints(["Create the first commit with `kit commit -m \"Initial commit\"`."]),
        );
    }
    let mut walk = repo.revwalk().kit("start history walk")?;
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)
        .kit("configure history walk")?;
    for h in &heads {
        let _ = walk.push(*h);
    }
    let decos = decorations(repo);
    let mut out: Vec<LogEntry> = Vec::new();
    let mut graph = GraphState::default();
    for oid_res in walk {
        let oid = oid_res.kit("walk history")?;
        let commit = repo.find_commit(oid).kit("read commit")?;
        if opts.no_merges && commit.parent_count() > 1 {
            continue;
        }
        if let Some(author) = &opts.author {
            let a = commit.author();
            let hay = format!("{} {}", a.name().unwrap_or(""), a.email().unwrap_or(""))
                .to_ascii_lowercase();
            if !hay.contains(&author.to_ascii_lowercase()) {
                continue;
            }
        }
        if let Some(file) = &opts.file {
            if !commit_touches_path(repo, &commit, file) {
                continue;
            }
        }
        let info = commit_info(repo, &commit, &decos);
        let graph_prefix = if opts.graph {
            let parent_oids: Vec<Oid> = commit.parent_ids().collect();
            Some(graph.step(oid, &parent_oids))
        } else {
            None
        };
        let mut diff_out = None;
        if opts.patch || opts.stat {
            let parent = commit.parent(0).ok();
            diff_out = Some(diff::diff_commits(
                repo,
                parent.as_ref(),
                &commit,
                &[],
                opts.patch,
                ui,
            )?);
        }
        let entry = LogEntry {
            commit: info,
            diff: diff_out,
            graph_prefix,
        };
        out.push(entry);
        if let Some(limit) = opts.limit {
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

/// A lightweight lane-based commit graph renderer.
#[derive(Default)]
struct GraphState {
    lanes: Vec<Option<Oid>>,
}

impl GraphState {
    fn step(&mut self, oid: Oid, parents: &[Oid]) -> String {
        let my = match self.lanes.iter().position(|l| *l == Some(oid)) {
            Some(i) => i,
            None => {
                self.lanes.push(Some(oid));
                self.lanes.len() - 1
            }
        };
        let mut chars: Vec<char> = self
            .lanes
            .iter()
            .enumerate()
            .map(|(i, l)| {
                if i == my {
                    '*'
                } else if l.is_some() {
                    '|'
                } else {
                    ' '
                }
            })
            .collect();
        // Attach first parent to this lane, or join an existing lane.
        let first = parents.first().copied();
        match first {
            Some(p) => {
                if let Some(k) = self
                    .lanes
                    .iter()
                    .enumerate()
                    .position(|(i, l)| i != my && *l == Some(p))
                {
                    self.lanes[my] = None;
                    if chars[k] == '|' {
                        chars[k] = '/';
                    }
                } else {
                    self.lanes[my] = Some(p);
                }
            }
            None => self.lanes[my] = None,
        }
        // Extra parents (merge commits) open or join lanes to the right.
        for p in parents.iter().skip(1) {
            if let Some(k) = self.lanes.iter().position(|l| *l == Some(*p)) {
                if k != my && chars[k] == '|' {
                    chars[k] = '/';
                }
                continue;
            }
            let new_idx = (my + 1..self.lanes.len())
                .find(|i| self.lanes[*i].is_none())
                .unwrap_or_else(|| {
                    self.lanes.push(None);
                    self.lanes.len() - 1
                });
            self.lanes[new_idx] = Some(*p);
            if new_idx >= chars.len() {
                chars.resize(new_idx + 1, ' ');
            }
            chars[new_idx] = '\\';
        }
        while self.lanes.last() == Some(&None) {
            self.lanes.pop();
        }
        let s: String = chars.into_iter().collect();
        let trimmed = s.trim_end().to_string();
        if trimmed.is_empty() {
            "*".to_string()
        } else {
            trimmed
        }
    }
}

fn decoration_text(refs: &[String]) -> String {
    if refs.is_empty() {
        String::new()
    } else {
        format!(" ({})", refs.join(", "))
    }
}

pub fn print_log(ui: &Ui, out: &LogOutput, opts: &LogOptions) -> Result<()> {
    if ui.json {
        return ui.print_json(out);
    }
    if out.commits.is_empty() {
        ui.say("No commits matched.");
        return Ok(());
    }
    for (idx, entry) in out.commits.iter().enumerate() {
        let c = &entry.commit;
        let deco = decoration_text(&c.refs);
        if opts.graph || opts.oneline {
            let prefix = if opts.graph {
                let p = entry.graph_prefix.clone().unwrap_or_else(|| "*".into());
                format!("{p:<width$} ", width = if opts.graph { 4 } else { 0 })
            } else {
                String::new()
            };
            let line = format!(
                "{}{} {}{} {}",
                prefix,
                ui.yellow(&c.short_id),
                c.summary,
                if deco.is_empty() {
                    String::new()
                } else {
                    ui.cyan(&deco)
                },
                ui.dim(&format!(
                    "({}, {})",
                    c.author_name,
                    timeutil::relative_time(c.authored_at)
                ))
            );
            ui.say(line.trim_end());
        } else {
            let prefix = if opts.graph {
                format!("{} ", entry.graph_prefix.clone().unwrap_or_default())
            } else {
                String::new()
            };
            if idx > 0 {
                ui.say("");
            }
            ui.say(&format!("{}commit {}", prefix, ui.yellow(&c.id)));
            if c.parents.len() > 1 {
                let ids: Vec<String> = c
                    .parents
                    .iter()
                    .map(|p| &p[..p.len().min(7)])
                    .map(|s| s.to_string())
                    .collect();
                ui.say(&format!("{}Merge: {}", prefix, ids.join(" ")));
            }
            ui.say(&format!(
                "{}Author: {} <{}>",
                prefix, c.author_name, c.author_email
            ));
            ui.say(&format!("{}Date:   {}", prefix, c.date));
            if !deco.is_empty() {
                ui.say(&format!("{}Refs:  {}", prefix, ui.cyan(deco.trim())));
            }
            ui.say("");
            for line in c.message.trim_end().lines() {
                ui.say(&format!("{}    {}", prefix, line));
            }
        }
        if let Some(d) = &entry.diff {
            if opts.stat || !opts.patch {
                ui.say("");
                diff::print_stat(ui, d, true);
            }
            if opts.patch {
                if let Some(patch) = &d.patch {
                    ui.say("");
                    print!("{}", diff::colorize_patch(ui, patch));
                    if !patch.ends_with('\n') {
                        println!();
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn history(ctx: &Ctx, opts: &LogOptions, ui: &Ui) -> Result<()> {
    let entries = collect_log(ctx, opts, ui)?;
    print_log(ui, &LogOutput { commits: entries }, opts)
}

#[derive(Debug, Clone, Serialize)]
pub struct ShowOutput {
    #[serde(flatten)]
    pub commit: CommitInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<DiffOutput>,
}

/// `kit show [rev]`.
pub fn show(ctx: &Ctx, rev: &str, stat: bool, patch: bool, ui: &Ui) -> Result<()> {
    let commit = resolve_commit(&ctx.repo, rev)?;
    let decos = decorations(&ctx.repo);
    let info = commit_info(&ctx.repo, &commit, &decos);
    let parent = commit.parent(0).ok();
    let want_patch = patch || !stat;
    let diff_out = diff::diff_commits(&ctx.repo, parent.as_ref(), &commit, &[], want_patch, ui)?;
    if ui.json {
        let out = ShowOutput {
            commit: info,
            diff: Some(diff_out),
        };
        return ui.print_json(&out);
    }
    ui.say(&format!("commit {}", ui.yellow(&info.id)));
    if info.parents.len() > 1 {
        let ids: Vec<String> = info
            .parents
            .iter()
            .map(|p| p[..p.len().min(7)].to_string())
            .collect();
        ui.say(&format!("Merge: {}", ids.join(" ")));
    }
    ui.say(&format!(
        "Author: {} <{}>",
        info.author_name, info.author_email
    ));
    ui.say(&format!("Date:   {}", info.date));
    if !info.refs.is_empty() {
        ui.say(&format!("Refs:   {}", ui.cyan(&info.refs.join(", "))));
    }
    ui.say("");
    for line in info.message.trim_end().lines() {
        ui.say(&format!("    {line}"));
    }
    ui.say("");
    if stat {
        diff::print_stat(ui, &diff_out, true);
        if patch {
            if let Some(p) = &diff_out.patch {
                ui.say("");
                print!("{}", diff::colorize_patch(ui, p));
            }
        }
    } else if let Some(p) = &diff_out.patch {
        print!("{}", diff::colorize_patch(ui, p));
        if !p.ends_with('\n') {
            println!();
        }
    }
    Ok(())
}
