//! `kit ignore`: manage `.gitignore` patterns and test whether paths are ignored.

use crate::ctx::Ctx;
use crate::interact::confirm;
use crate::ops::status::normalize_pathspecs;
use crate::term::Ui;
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct IgnoreRule {
    pub file: String,
    pub line: usize,
    pub pattern: String,
    pub negated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct IgnoreListing {
    pub files: Vec<PathBuf>,
    pub rules: Vec<IgnoreRule>,
}

fn gitignore_path(ctx: &Ctx) -> PathBuf {
    ctx.root.join(".gitignore")
}

fn read_rules(path: &Path, label: &str) -> Vec<IgnoreRule> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .enumerate()
        .filter_map(|(i, raw)| {
            let line = raw.trim_end();
            let t = line.trim_start();
            if t.is_empty() || t.starts_with('#') {
                return None;
            }
            Some(IgnoreRule {
                file: label.to_string(),
                line: i + 1,
                pattern: line.to_string(),
                negated: t.starts_with('!'),
            })
        })
        .collect()
}

/// List ignore rules from `.gitignore` and `.git/info/exclude`.
pub fn list_rules(ctx: &Ctx) -> IgnoreListing {
    let mut files = Vec::new();
    let mut rules = Vec::new();
    let gi = gitignore_path(ctx);
    if gi.is_file() {
        files.push(PathBuf::from(".gitignore"));
        rules.extend(read_rules(&gi, ".gitignore"));
    }
    let exclude = ctx.git_dir.join("info").join("exclude");
    if exclude.is_file() {
        files.push(PathBuf::from(".git/info/exclude"));
        rules.extend(read_rules(&exclude, ".git/info/exclude"));
    }
    IgnoreListing { files, rules }
}

pub fn print_list(ui: &Ui, list: &IgnoreListing) -> Result<()> {
    if ui.json {
        return ui.print_json(list);
    }
    if list.rules.is_empty() {
        ui.say("No ignore rules yet.");
        ui.say("Ignore a file or folder pattern with: kit ignore <pattern>");
        ui.say("Examples: kit ignore target/   •   kit ignore '*.log'");
        return Ok(());
    }
    for r in &list.rules {
        let label = format!("{}:{}", r.file, r.line);
        ui.say(&format!("{}  {}", ui.dim(&label), r.pattern));
    }
    Ok(())
}

fn validate_pattern(p: &str) -> Result<String> {
    if p.trim().is_empty() {
        return Err(KitError::usage("An ignore pattern cannot be empty."));
    }
    if p.contains('\n') || p.contains('\r') || p.contains('\0') {
        return Err(KitError::usage(
            "An ignore pattern cannot contain newlines or control characters.",
        ));
    }
    if p.chars().all(|c| c.is_whitespace()) {
        return Err(KitError::usage("An ignore pattern cannot be blank."));
    }
    Ok(p.trim_end().to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct IgnoreChange {
    pub added: Vec<String>,
    pub already_present: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<String>,
    pub file: String,
}

/// Append one or more patterns to `.gitignore`.
pub fn add(ctx: &Ctx, patterns: &[String], ui: &Ui) -> Result<IgnoreChange> {
    ctx.require_worktree("add ignore rules")?;
    let path = gitignore_path(ctx);
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = existing.lines().map(|s| s.trim_end().to_string()).collect();
    let mut added = Vec::new();
    let mut present = Vec::new();
    for raw in patterns {
        let p = validate_pattern(raw)?;
        if lines.iter().any(|l| l == &p) || added.contains(&p) {
            present.push(p);
        } else {
            added.push(p);
        }
    }
    if !added.is_empty() {
        if !existing.is_empty() && !existing.ends_with('\n') {
            lines.push(String::new());
        }
        lines.extend(added.iter().cloned());
        let mut text = lines.join("\n");
        text.push('\n');
        kit_core::fsutil::atomic_write(&path, text.as_bytes())?;
    }
    let change = IgnoreChange {
        added,
        already_present: present,
        removed: None,
        file: ".gitignore".into(),
    };
    if ui.json {
        ui.print_json(&change)?;
    } else {
        for p in &change.added {
            ui.say(&format!("Ignoring '{}' (added to .gitignore).", ui.sky(p)));
        }
        for p in &change.already_present {
            ui.say(&format!("Already ignored: '{p}'."));
        }
        if change.added.is_empty() && change.already_present.is_empty() {
            ui.say("No patterns were given. Example: kit ignore '*.log'");
        } else if !change.added.is_empty() {
            ui.say("Note: files already tracked stay tracked; use `kit untrack --cached <path>` to stop tracking them.");
        }
    }
    Ok(change)
}

/// Remove an exact pattern line from `.gitignore`.
pub fn remove(ctx: &Ctx, pattern: &str, yes: bool, ui: &Ui) -> Result<IgnoreChange> {
    ctx.require_worktree("remove ignore rules")?;
    let path = gitignore_path(ctx);
    let p = validate_pattern(pattern)?;
    let existing = fs::read_to_string(&path).map_err(|_| {
        KitError::not_found("There is no .gitignore file in this repository.")
            .with_changed("Nothing was changed.")
    })?;
    let lines: Vec<&str> = existing.lines().collect();
    if !lines.iter().any(|l| l.trim_end() == p) {
        return Err(
            KitError::not_found(format!("Pattern '{p}' is not in .gitignore."))
                .with_changed("Nothing was changed.")
                .with_hints(["Run `kit ignore` to see the current rules."]),
        );
    }
    if ctx.cfg.workflow.confirm_destructive_actions {
        confirm(
            ui,
            yes,
            &format!("Remove '{p}' from .gitignore? Newly matching files may appear as untracked."),
        )
        .map_err(|mut e| {
            if e.kind == ErrorKind::Cancelled {
                e.changed = Some("Nothing was changed.".into());
            }
            e
        })?;
    }
    let kept: Vec<&str> = lines.into_iter().filter(|l| l.trim_end() != p).collect();
    let mut text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    kit_core::fsutil::atomic_write(&path, text.as_bytes())?;
    let change = IgnoreChange {
        added: Vec::new(),
        already_present: Vec::new(),
        removed: Some(p.clone()),
        file: ".gitignore".into(),
    };
    if ui.json {
        ui.print_json(&change)?;
    } else {
        ui.say(&format!("Removed '{p}' from .gitignore."));
    }
    Ok(change)
}

#[derive(Debug, Clone, Serialize)]
pub struct IgnoreCheck {
    pub path: String,
    pub ignored: bool,
    pub tracked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_by: Option<String>,
}

/// Test whether paths are ignored by Git's ignore rules.
pub fn check(ctx: &Ctx, paths: &[String], ui: &Ui) -> Result<Vec<IgnoreCheck>> {
    ctx.require_worktree("check ignore rules")?;
    if paths.is_empty() {
        return Err(KitError::usage(
            "Specify a path to check: kit ignore --check <path>",
        ));
    }
    let normalized = normalize_pathspecs(ctx, paths)?;
    let rules = list_rules(ctx);
    let index = ctx.repo.index().ok();
    let mut out = Vec::new();
    for rel in normalized {
        let plain = rel.trim_end_matches('/').to_string();
        let ignored = ctx.repo.is_path_ignored(Path::new(&plain)).unwrap_or(false);
        let tracked = index
            .as_ref()
            .map(|i| i.get_path(Path::new(&plain), 0).is_some())
            .unwrap_or(false);
        let matched_by = if ignored {
            rules
                .rules
                .iter()
                .find(|r| {
                    crate::ops::status::glob_match(r.pattern.trim_start_matches('!'), &plain)
                        || r.pattern.trim_end_matches('/').trim_start_matches('/') == plain
                        || plain.starts_with(&format!(
                            "{}/",
                            r.pattern.trim_end_matches('/').trim_start_matches('/')
                        ))
                })
                .map(|r| format!("{}:{}", r.file, r.line))
        } else {
            None
        };
        out.push(IgnoreCheck {
            path: plain,
            ignored,
            tracked,
            matched_by,
        });
    }
    if ui.json {
        ui.print_json(&serde_json::json!({ "checks": out }))?;
    } else {
        for c in &out {
            if c.ignored {
                let extra = if c.tracked {
                    " (but it is tracked, so Git still tracks it)"
                } else {
                    ""
                };
                ui.say(&format!(
                    "{} is ignored{}{}",
                    c.path,
                    c.matched_by
                        .as_ref()
                        .map(|m| format!(" (rule {m})"))
                        .unwrap_or_default(),
                    extra
                ));
            } else {
                ui.say(&format!("{} is not ignored.", c.path));
            }
        }
    }
    Ok(out)
}
