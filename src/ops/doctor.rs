//! `kit doctor`: honest, read-only-ish diagnostics for a repository.

use crate::ctx::{operation_in_progress, remote_callbacks, Ctx};
use crate::interact::{hooks_dir, is_executable_file};
use crate::ops::maintenance::fsck_repo_summary;
use crate::term::Ui;
use git2::Direction;
use kit_core::config::KitConfig;
use kit_core::error::Result;
use kit_core::timeutil;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DoctorCheck {
    /// stable identifier: repo, head, identity, objects, index, config, locks, hooks, remotes, worktrees
    pub id: String,
    /// ok | warn | fail | skipped
    pub status: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RemoteCheck {
    pub name: String,
    pub url: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub version: String,
    pub ok: bool,
    pub checked_at: i64,
    pub checked_at_text: String,
    pub repository: RepositorySummary,
    pub checks: Vec<DoctorCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remotes_network: Option<Vec<RemoteCheck>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepositorySummary {
    pub root: String,
    pub git_dir: String,
    pub bare: bool,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub unborn: bool,
    pub state: Option<String>,
    pub local_config: String,
    pub global_config: Option<String>,
}

fn check(
    id: &str,
    ok: bool,
    warn_only: bool,
    detail: impl Into<String>,
    hint: Option<&str>,
) -> DoctorCheck {
    DoctorCheck {
        id: id.into(),
        status: if ok {
            "ok".into()
        } else if warn_only {
            "warn".into()
        } else {
            "fail".into()
        },
        detail: detail.into(),
        hint: hint.map(|s| s.to_string()),
    }
}

pub fn run(ctx: &Ctx, network: bool, ui: &Ui) -> Result<DoctorReport> {
    let repo = &ctx.repo;
    let mut checks: Vec<DoctorCheck> = Vec::new();

    // 1. Repository basics.
    checks.push(check(
        "repo",
        true,
        false,
        format!(
            "{} repository at {}",
            if ctx.bare { "bare" } else { "normal" },
            ctx.root.display()
        ),
        None,
    ));

    // 2. HEAD state.
    let head = ctx.head_oid();
    let branch = ctx.current_branch();
    let detached = repo.head_detached().unwrap_or(false);
    let unborn = head.is_none();
    if unborn {
        checks.push(check(
            "head",
            false,
            true,
            format!(
                "No commits yet on '{}'.",
                branch.clone().unwrap_or_else(|| "HEAD".into())
            ),
            Some("Stage files with `kit add .` and create the first commit with `kit commit -m \"Initial commit\"`."),
        ));
    } else if detached {
        checks.push(check(
            "head",
            false,
            true,
            format!("HEAD is detached at {}.", &head.unwrap().to_string()[..7]),
            Some("Create a branch to keep work: `kit switch -c <branch>`."),
        ));
    } else {
        checks.push(check(
            "head",
            true,
            false,
            format!(
                "On branch '{}' at {}.",
                branch.clone().unwrap_or_default(),
                &head.unwrap().to_string()[..7]
            ),
            None,
        ));
    }
    let state = operation_in_progress(repo).map(|s| s.to_string());
    match &state {
        Some(op) => checks.push(check(
            "state",
            false,
            true,
            format!("A {op} is in progress."),
            Some("Finish with `kit <operation> --continue` or cancel with `kit <operation> --abort`."),
        )),
        None => checks.push(check("state", true, false, "No merge, rebase, revert or cherry-pick in progress.", None)),
    }

    // 3. Identity.
    match repo.signature() {
        Ok(sig) => checks.push(check(
            "identity",
            true,
            false,
            format!("Commit identity: {} <{}>.", sig.name().unwrap_or(""), sig.email().unwrap_or("")),
            None,
        )),
        Err(_) => checks.push(check(
            "identity",
            false,
            true,
            "Author identity (user.name / user.email) is not configured.",
            Some("Run: kit config set user.name \"Your Name\" && kit config set user.email \"you@example.com\""),
        )),
    }

    // 4. Object database / refs (local-only checks, no network, no changes).
    let fsck = fsck_repo_summary(repo);
    if fsck.broken_refs.is_empty() && fsck.readable_oid == Some(true) {
        checks.push(check(
            "objects",
            true,
            false,
            format!(
                "{} references readable; {} loose objects{}.",
                fsck.ref_count,
                fsck.loose_objects,
                if fsck.packed_objects > 0 {
                    format!(", {} packed objects", fsck.packed_objects)
                } else {
                    String::new()
                }
            ),
            None,
        ));
    } else {
        let mut detail = String::new();
        if !fsck.broken_refs.is_empty() {
            detail.push_str(&format!(
                "Unreadable references: {}. ",
                fsck.broken_refs.join(", ")
            ));
        }
        if fsck.readable_oid != Some(true) {
            detail.push_str("HEAD commit/tree could not be read. ");
        }
        checks.push(check(
            "objects",
            false,
            false,
            detail.trim().to_string(),
            Some("This is a lightweight check. For a full verification run `git fsck` in this repository; back up the folder first."),
        ));
    }
    if let Some(note) = fsck.note {
        ui.debug(&note);
    }

    // 5. Index / conflicts.
    match repo.index() {
        Ok(index) => {
            if index.has_conflicts() {
                checks.push(check(
                    "index",
                    false,
                    true,
                    "The index contains unresolved merge conflicts.",
                    Some("Edit conflicted files, run `kit add <file>`, then finish the operation (`kit merge --continue` etc.)."),
                ));
            } else {
                checks.push(check(
                    "index",
                    true,
                    false,
                    format!("Index is readable with {} tracked entries.", index.len()),
                    None,
                ));
            }
        }
        Err(e) => checks.push(check(
            "index",
            false,
            false,
            format!("The index could not be read: {}", e.message()),
            Some("Run `kit status`; if it persists, copy the repository and run `git read-tree HEAD` to rebuild the index."),
        )),
    }

    // 6. Configuration files.
    let local_kit = KitConfig::local_path(&ctx.root);
    let global_kit = std::env::var_os("KIT_CONFIG_FILE")
        .map(std::path::PathBuf::from)
        .or_else(KitConfig::global_path);
    checks.push(check(
        "config",
        true,
        false,
        format!(
            "Settings load cleanly (pull strategy: {}, default branch: {}, theme: {}). Local config: {}{}.",
            ctx.cfg.workflow.default_pull_strategy,
            ctx.cfg.core.default_branch,
            ctx.cfg.ui.theme,
            local_kit.display(),
            if local_kit.is_file() { "" } else { " (not created yet)" }
        ),
        None,
    ));
    match repo.config() {
        Ok(_) => checks.push(check(
            "git_config",
            true,
            false,
            "Git configuration is readable.",
            None,
        )),
        Err(e) => checks.push(check(
            "git_config",
            false,
            false,
            format!("Git configuration could not be read: {}", e.message()),
            Some("Check ~/.gitconfig syntax and .git/config."),
        )),
    }

    // 7. Locks.
    let mut locks: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(repo.path()) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".lock") {
                locks.push(name);
            }
        }
    }
    if locks.is_empty() {
        checks.push(check("locks", true, false, "No lock files present.", None));
    } else {
        checks.push(check(
            "locks",
            false,
            true,
            format!("Lock files present: {}.", locks.join(", ")),
            Some("Make sure no other kit/git process is running; remove a stale .lock file only if you are sure."),
        ));
    }

    // 8. Hooks.
    let hdir = hooks_dir(ctx);
    let names = [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "pre-merge-commit",
        "post-merge",
        "pre-push",
    ];
    let active: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| {
            let p = hdir.join(n);
            p.exists() && is_executable_file(&p)
        })
        .collect();
    if active.is_empty() {
        checks.push(check(
            "hooks",
            true,
            false,
            format!("No active hooks in {}.", hdir.display()),
            None,
        ));
    } else {
        checks.push(check(
            "hooks",
            true,
            false,
            format!("Active hooks in {}: {}.", hdir.display(), active.join(", ")),
            None,
        ));
    }

    // 9. Worktrees.
    let worktrees = repo
        .worktrees()
        .map(|a| a.iter().flatten().count())
        .unwrap_or(0);
    checks.push(check(
        "worktrees",
        true,
        false,
        if worktrees == 0 {
            "No linked worktrees.".to_string()
        } else {
            format!("{worktrees} linked worktree(s).")
        },
        None,
    ));

    // 10. Remotes (configuration always; network only when requested).
    let remotes = ctx.remote_names();
    let mut remote_checks = None;
    if remotes.is_empty() {
        checks.push(check(
            "remotes",
            true,
            false,
            "No remotes configured (local-only repository).",
            None,
        ));
    } else {
        let mut urls = Vec::new();
        for name in &remotes {
            let url = repo
                .find_remote(name)
                .ok()
                .and_then(|r| r.url().map(|s| s.to_string()))
                .unwrap_or_default();
            urls.push(format!("{name} → {url}"));
        }
        checks.push(check(
            "remotes",
            true,
            false,
            format!("Configured remotes: {}.", urls.join("; ")),
            None,
        ));
        if network {
            let mut results = Vec::new();
            for name in &remotes {
                let url = repo
                    .find_remote(name)
                    .ok()
                    .and_then(|r| r.url().map(|s| s.to_string()))
                    .unwrap_or_default();
                let res = test_remote(ctx, name);
                match &res {
                    Ok(()) => checks.push(check(
                        "remote_network",
                        true,
                        false,
                        format!("Remote '{name}' ({url}) is reachable for fetch."),
                        None,
                    )),
                    Err(e) => checks.push(check(
                        "remote_network",
                        false,
                        true,
                        format!("Remote '{name}' ({url}) could not be reached: {e}"),
                        Some("Check your network, URL and credentials (`gh auth login`, SSH agent, or credential helper)."),
                    )),
                }
                results.push(RemoteCheck {
                    name: name.clone(),
                    url,
                    ok: res.is_ok(),
                    error: res.err(),
                });
            }
            remote_checks = Some(results);
        }
    }
    checks.push(check(
        "hooks_scope",
        true,
        false,
        "kit runs pre-commit, prepare-commit-msg, commit-msg, post-commit, pre-merge-commit, post-merge and pre-push hooks. Other Git hook types are left to Git.",
        None,
    ));

    let ok = checks.iter().all(|c| c.status != "fail");
    let now = kit_core::timeutil::now_with_tz();
    let report = DoctorReport {
        version: crate::version().to_string(),
        ok,
        checked_at: now.0,
        checked_at_text: timeutil::format_rfc3339(
            now.0,
            &timeutil::format_offset(timeutil::parse_offset(&now.1).unwrap_or(0)),
        ),
        repository: RepositorySummary {
            root: ctx.root.display().to_string(),
            git_dir: ctx.git_dir.display().to_string(),
            bare: ctx.bare,
            branch,
            head: head.map(|h| h.to_string()),
            detached,
            unborn,
            state,
            local_config: local_kit.display().to_string(),
            global_config: global_kit.map(|p| p.display().to_string()),
        },
        checks,
        remotes_network: remote_checks,
    };
    Ok(report)
}

fn test_remote(ctx: &Ctx, name: &str) -> std::result::Result<(), String> {
    let mut remote = ctx
        .repo
        .find_remote(name)
        .map_err(|e| e.message().to_string())?;
    let res = {
        let cbs = remote_callbacks(ctx.repo.config().ok());
        match remote.connect_auth(Direction::Fetch, Some(cbs), None) {
            Ok(conn) => {
                drop(conn);
                Ok(())
            }
            Err(e) => Err(e.message().to_string()),
        }
    };
    let _ = remote.disconnect();
    res
}

pub fn print_report(ui: &Ui, report: &DoctorReport) -> Result<()> {
    if ui.json {
        return ui.print_json(report);
    }
    ui.say(&format!(
        "{} doctor — kit {} — {}",
        ui.sky("kit"),
        report.version,
        report.checked_at_text
    ));
    ui.say(&format!(
        "Repository: {} ({} branch {})",
        report.repository.root,
        if report.repository.bare {
            "bare"
        } else {
            "worktree"
        },
        report
            .repository
            .branch
            .clone()
            .unwrap_or_else(|| "detached/unborn".into())
    ));
    ui.say("");
    for c in &report.checks {
        let badge = match c.status.as_str() {
            "ok" => ui.green("ok  "),
            "warn" => ui.yellow("warn"),
            "fail" => ui.red("FAIL"),
            _ => ui.dim("skip"),
        };
        ui.say(&format!("  [{badge}] {:<12} {}", c.id, c.detail));
        if let Some(h) = &c.hint {
            if c.status != "ok" {
                ui.say(&format!("              → {h}"));
            }
        }
    }
    ui.say("");
    let fails = report.checks.iter().filter(|c| c.status == "fail").count();
    let warns = report.checks.iter().filter(|c| c.status == "warn").count();
    if report.ok {
        ui.say(&format!(
            "Summary: no failures, {} warning{}.",
            warns,
            if warns == 1 { "" } else { "s" }
        ));
    } else {
        ui.say(&format!(
            "Summary: {} failure{}, {} warning{}.",
            fails,
            if fails == 1 { "" } else { "s" },
            warns,
            if warns == 1 { "" } else { "s" }
        ));
    }
    Ok(())
}
