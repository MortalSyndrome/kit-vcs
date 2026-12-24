//! Remotes, fetch, push, pull, sync and publish.

use crate::ctx::{
    do_fetch, do_push, local_branch_name, missing_remote, resolve_commit, short_oid, Ctx,
    PushReport, RefUpdate,
};
use crate::error::GitResultExt;
use crate::interact::run_hook;
use crate::ops::branch::checkout_and_move_head;
use crate::ops::merge::{self, MergeOptionsCmd};
use crate::ops::rebase;
use crate::ops::status::collect_status;
use crate::term::Ui;
use git2::{BranchType, Repository};
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct RemoteInfo {
    pub name: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_url: Option<String>,
    pub fetch_refspecs: Vec<String>,
    pub push_refspecs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RemoteList {
    pub remotes: Vec<RemoteInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_remote: Option<String>,
}

pub fn remote_info(repo: &Repository, name: &str) -> Result<RemoteInfo> {
    let remote = repo
        .find_remote(name)
        .map_err(|e| crate::ctx::missing_remote_from_names(name, e, &repo.remotes().ok()))?;
    let url = remote.url().unwrap_or("").to_string();
    let push_url = remote
        .pushurl()
        .filter(|p| *p != url)
        .map(|p| p.to_string());
    let fetch = remote
        .fetch_refspecs()
        .map(|a| a.iter().flatten().map(|s| s.to_string()).collect())
        .unwrap_or_default();
    let push = remote
        .push_refspecs()
        .map(|a| a.iter().flatten().map(|s| s.to_string()).collect())
        .unwrap_or_default();
    Ok(RemoteInfo {
        name: name.to_string(),
        url,
        push_url,
        fetch_refspecs: fetch,
        push_refspecs: push,
    })
}

pub fn list_remotes(ctx: &Ctx) -> Result<RemoteList> {
    let mut remotes = Vec::new();
    for name in ctx.remote_names() {
        if let Ok(info) = remote_info(&ctx.repo, &name) {
            remotes.push(info);
        }
    }
    Ok(RemoteList {
        default_remote: ctx.default_remote(),
        remotes,
    })
}

pub fn print_remotes(ui: &Ui, list: &RemoteList) -> Result<()> {
    if ui.json {
        return ui.print_json(list);
    }
    if list.remotes.is_empty() {
        ui.say("No remotes are configured.");
        ui.say("Add one with: kit remote add origin <url>");
        return Ok(());
    }
    for r in &list.remotes {
        ui.say(&ui.sky(&r.name).to_string());
        ui.say(&format!("  fetch: {}", r.url));
        if let Some(p) = &r.push_url {
            ui.say(&format!("  push:  {p}"));
        }
        for spec in &r.fetch_refspecs {
            ui.say(&format!("  fetch refspec: {spec}"));
        }
    }
    Ok(())
}

fn validate_remote_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.contains(char::is_whitespace) || name.contains('/') {
        return Err(KitError::usage(format!(
            "'{name}' is not a valid remote name. Use a short name without spaces or slashes, like 'origin'."
        )));
    }
    Ok(())
}

fn validate_remote_url(url: &str) -> Result<()> {
    let u = url.trim();
    if u.is_empty() {
        return Err(KitError::usage("A remote URL cannot be empty."));
    }
    if u.chars().any(|c| c.is_control()) {
        return Err(KitError::usage(
            "The remote URL contains control characters.",
        ));
    }
    Ok(())
}

pub fn add_remote(ctx: &Ctx, name: &str, url: &str) -> Result<RemoteInfo> {
    validate_remote_name(name)?;
    validate_remote_url(url)?;
    if ctx.repo.find_remote(name).is_ok() {
        return Err(KitError::safety(format!("Remote '{name}' already exists."))
            .with_changed("Nothing was changed.")
            .with_hints([
                format!("Change its URL with `kit remote set-url {name} <url>`."),
                "Or choose a different remote name.".into(),
            ]));
    }
    let fetch = format!("+refs/heads/*:refs/remotes/{name}/*");
    ctx.repo.remote_with_fetch(name, url, &fetch).kit_with(
        "add remote",
        "The remote was not added.",
        &["Check the remote name and URL."],
    )?;
    remote_info(&ctx.repo, name)
}

pub fn remove_remote(ctx: &Ctx, name: &str) -> Result<()> {
    ctx.repo
        .find_remote(name)
        .map_err(|e| missing_remote(ctx, name, e))?;
    ctx.repo.remote_delete(name).kit_with(
        "remove remote",
        "The remote was not removed.",
        &["Check the remote name with `kit remote`."],
    )?;
    Ok(())
}

pub fn rename_remote(ctx: &Ctx, old: &str, new: &str) -> Result<()> {
    validate_remote_name(new)?;
    ctx.repo
        .find_remote(old)
        .map_err(|e| missing_remote(ctx, old, e))?;
    if ctx.repo.find_remote(new).is_ok() {
        return Err(KitError::safety(format!("Remote '{new}' already exists."))
            .with_changed("Nothing was changed."));
    }
    ctx.repo.remote_rename(old, new).kit_with(
        "rename remote",
        "The remote was not renamed.",
        &["Check that the new name is valid and unused."],
    )?;
    Ok(())
}

pub fn set_remote_url(ctx: &Ctx, name: &str, url: &str, push: bool) -> Result<()> {
    validate_remote_url(url)?;
    ctx.repo
        .find_remote(name)
        .map_err(|e| missing_remote(ctx, name, e))?;
    if push {
        let mut cfg = ctx.repo.config().kit("read configuration")?;
        cfg.set_str(&format!("remote.{name}.pushurl"), url)
            .kit("set push URL")?;
    } else {
        ctx.repo.remote_set_url(name, url).kit_with(
            "set remote URL",
            "The remote URL was not changed.",
            &[],
        )?;
    }
    Ok(())
}

/// Decide which remote a fetch/push/pull should use.
pub fn resolve_remote_name(ctx: &Ctx, explicit: Option<&str>, for_push: bool) -> Result<String> {
    if let Some(name) = explicit {
        if ctx.repo.find_remote(name).is_err() {
            let e = git2::Error::from_str("remote not found");
            return Err(missing_remote(ctx, name, e));
        }
        return Ok(name.to_string());
    }
    let _ = for_push;
    let info = ctx.upstream_info();
    if let Some(r) = info.remote {
        if ctx.repo.find_remote(&r).is_ok() {
            return Ok(r);
        }
    }
    if let Some(r) = ctx.default_remote() {
        return Ok(r);
    }
    let names = ctx.remote_names();
    Err(KitError::usage("No remote is configured.")
        .with_changed("Nothing was changed.")
        .with_hints([
            if names.is_empty() {
                "Add one with `kit remote add origin <url>`.".to_string()
            } else {
                format!(
                    "Configured remotes: {}. Pick one with --remote <name>.",
                    names.join(", ")
                )
            },
            "For a new project, create an empty repository on your host and add its URL.".into(),
        ]))
}

fn remote_for_fetch(ctx: &Ctx, explicit: Option<&str>) -> Result<String> {
    if let Some(r) = explicit {
        if ctx.repo.find_remote(r).is_ok() {
            return Ok(r.to_string());
        }
        return Err(missing_remote(
            ctx,
            r,
            git2::Error::from_str("remote not found"),
        ));
    }
    if let Some(r) = ctx.upstream_info().remote {
        if ctx.repo.find_remote(&r).is_ok() {
            return Ok(r);
        }
    }
    if let Some(r) = ctx.default_remote() {
        return Ok(r);
    }
    resolve_remote_name(ctx, None, false)
}

#[derive(Debug, Clone, Serialize)]
pub struct FetchOutcome {
    pub remote: String,
    pub updates: Vec<RefUpdate>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FetchAllOutcome {
    pub fetches: Vec<FetchOutcome>,
}

pub fn fetch(
    ctx: &Ctx,
    remote: Option<&str>,
    all: bool,
    prune: bool,
    tags: bool,
    ui: &Ui,
) -> Result<()> {
    let names: Vec<String> = if all {
        let names = ctx.remote_names();
        if names.is_empty() {
            return Err(KitError::usage(
                "No remotes are configured, so there is nothing to fetch.",
            )
            .with_hints(["Add one with `kit remote add origin <url>`."]));
        }
        names
    } else {
        vec![remote_for_fetch(ctx, remote)?]
    };
    let mut outcomes = Vec::new();
    for name in names {
        let updates = do_fetch(ctx, &name, prune, tags, ui)?;
        if ui.json {
            outcomes.push(FetchOutcome {
                remote: name.clone(),
                updates,
            });
            continue;
        }
        if updates.is_empty() {
            ui.say(&format!(
                "{}: already up to date (no refs changed).",
                ui.sky(&name)
            ));
        } else {
            ui.say(&format!(
                "Fetched from {}: {} ref{} updated.",
                ui.sky(&name),
                updates.len(),
                if updates.len() == 1 { "" } else { "s" }
            ));
            for u in &updates {
                let short = u
                    .refname
                    .strip_prefix("refs/remotes/")
                    .or_else(|| u.refname.strip_prefix("refs/tags/"))
                    .unwrap_or(&u.refname);
                let old = if u.old.chars().all(|c| c == '0') {
                    "new".to_string()
                } else {
                    short_oid_str(&u.old)
                };
                if !ui.quiet {
                    ui.say(&format!("   {} {}..{}", short, old, short_oid_str(&u.new)));
                }
            }
        }
    }
    if ui.json {
        if all {
            ui.print_json(&FetchAllOutcome { fetches: outcomes })?;
        } else if let Some(first) = outcomes.into_iter().next() {
            ui.print_json(&first)?;
        }
    }
    Ok(())
}

fn short_oid_str(s: &str) -> String {
    s[..s.len().min(7)].to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct PushOutcome {
    #[serde(flatten)]
    pub report: PushReport,
    pub branch: String,
    pub commit: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
}

/// Push the current (or named) branch to a remote.
pub fn push(
    ctx: &Ctx,
    remote: Option<&str>,
    branch: Option<&str>,
    set_upstream: bool,
    tags: bool,
    no_verify: bool,
    ui: &Ui,
) -> Result<PushOutcome> {
    let current = ctx.current_branch();
    let branch_name = match branch {
        Some("HEAD") => current.clone().ok_or_else(|| {
            KitError::usage(
                "HEAD is detached. Name the branch to push: kit push <remote> <branch>.",
            )
        })?,
        Some(b) => b.to_string(),
        None => current.clone().ok_or_else(|| {
            KitError::usage("HEAD is detached, so there is no current branch to push.")
                .with_changed("Nothing was pushed.")
                .with_hints(["Name a branch explicitly: `kit push origin <branch>`."])
        })?,
    };
    let branch_ref = ctx
        .repo
        .find_branch(&branch_name, BranchType::Local)
        .map_err(|_| {
            KitError::not_found(format!("Local branch '{branch_name}' does not exist."))
                .with_changed("Nothing was pushed.")
                .with_hints(["See local branches with `kit branch`."])
        })?;
    let local_oid = branch_ref.get().target().ok_or_else(|| {
        KitError::not_found(format!("Branch '{branch_name}' has no commits to push."))
    })?;
    let remote_name = resolve_remote_name(ctx, remote, true)?;
    let mut refspecs = vec![format!("refs/heads/{branch_name}:refs/heads/{branch_name}")];
    if tags {
        if let Ok(names) = ctx.repo.tag_names(None) {
            for t in names.iter().flatten() {
                refspecs.push(format!("refs/tags/{t}:refs/tags/{t}"));
            }
        }
    }
    // Run pre-push hook before touching the network.
    if ctx.cfg.workflow.run_hooks && !no_verify {
        let url = ctx
            .repo
            .find_remote(&remote_name)
            .ok()
            .and_then(|r| r.url().map(|s| s.to_string()))
            .unwrap_or_default();
        let mut stdin = String::new();
        // Remote-tracking refs give the old remote value when known.
        for spec in &refspecs {
            let dst = spec.split(':').nth(1).unwrap_or("");
            let remote_ref = if let Some(rest) = dst.strip_prefix("refs/heads/") {
                format!("refs/remotes/{remote_name}/{rest}")
            } else {
                dst.to_string()
            };
            let remote_oid = ctx
                .repo
                .refname_to_id(&remote_ref)
                .map(|o| o.to_string())
                .unwrap_or_else(|_| "0".repeat(40));
            let src = spec.split(':').next().unwrap_or("");
            let local_ref_oid = ctx
                .repo
                .refname_to_id(src)
                .map(|o| o.to_string())
                .unwrap_or_else(|_| local_oid.to_string());
            stdin.push_str(&format!("{src} {local_ref_oid} {dst} {remote_oid}\n"));
        }
        run_hook(
            ctx,
            "pre-push",
            &[&remote_name, &url],
            Some(&stdin),
            "Nothing was pushed.",
        )?;
    }

    let report = do_push(ctx, &remote_name, &refspecs)?;

    let upstream = if set_upstream {
        let tracking_name = format!("{remote_name}/{branch_name}");
        let tracking_ref = format!("refs/remotes/{tracking_name}");
        ctx.repo
            .reference(&tracking_ref, local_oid, true, "update by push")
            .kit("record remote-tracking branch")?;
        let mut b = ctx
            .repo
            .find_branch(&branch_name, BranchType::Local)
            .kit("find branch")?;
        b.set_upstream(Some(&tracking_name))
            .kit("set upstream branch")?;
        Some(tracking_name)
    } else {
        let info = ctx.upstream_info();
        info.upstream
    };
    let outcome = PushOutcome {
        report,
        branch: branch_name.clone(),
        commit: local_oid.to_string(),
        upstream,
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else {
        ui.say(&format!(
            "Pushed '{}' ({}) to '{}'.",
            ui.sky(&branch_name),
            short_oid(&local_oid),
            ui.sky(&remote_name)
        ));
        if set_upstream {
            ui.say(&format!(
                "Branch '{}' now tracks '{}'.",
                branch_name,
                outcome.upstream.as_deref().unwrap_or("")
            ));
        }
    }
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize)]
pub struct PublishOutcome {
    #[serde(flatten)]
    pub push: PushOutcome,
}

/// `kit publish`: push the current branch and set its upstream. Adds clear
/// guidance when no remote exists yet.
pub fn publish(
    ctx: &Ctx,
    remote: Option<&str>,
    no_verify: bool,
    ui: &Ui,
) -> Result<PublishOutcome> {
    if ctx.remote_names().is_empty() {
        return Err(KitError::usage(
            "No remote is configured, so there is nowhere to publish yet.",
        )
        .with_changed("Nothing was changed.")
        .with_hints([
            "Create an empty repository on GitHub/GitLab (do not initialize it with a README).",
            "Then connect it: kit remote add origin <repository-url>",
            "And publish: kit publish",
        ]));
    }
    let push_out = push(ctx, remote, None, true, false, no_verify, ui)?;
    Ok(PublishOutcome { push: push_out })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrateMode {
    FfOnly,
    Merge,
    Rebase,
}

impl IntegrateMode {
    pub fn name(self) -> &'static str {
        match self {
            IntegrateMode::FfOnly => "ff-only",
            IntegrateMode::Merge => "merge",
            IntegrateMode::Rebase => "rebase",
        }
    }
    fn parse_cfg(s: &str) -> IntegrateMode {
        match s {
            "rebase" => IntegrateMode::Rebase,
            "merge" => IntegrateMode::Merge,
            _ => IntegrateMode::FfOnly,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IntegrateOutcome {
    /// up-to-date | fast-forward | merged | rebased
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_id: Option<String>,
    pub summary: Option<String>,
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
}

/// Integrate `upstream_name` (a local or remote-tracking ref) into the current
/// branch using `mode`. The caller must have fetched already (where relevant).
pub fn integrate_upstream(
    ctx: &Ctx,
    upstream_name: &str,
    mode: IntegrateMode,
    ui: &Ui,
) -> Result<IntegrateOutcome> {
    ctx.require_worktree("update the current branch")?;
    let repo = &ctx.repo;
    let upstream = resolve_commit(repo, upstream_name)?;
    let up_oid = upstream.id();
    let up_short = short_oid(&up_oid);
    let head_oid = ctx.head_oid().ok_or_else(|| {
        KitError::safety("The current branch has no commits yet.")
            .with_changed("Nothing was changed.")
            .with_hints(["Create the first commit with `kit commit -m \"Initial commit\"` first."])
    })?;

    if head_oid == up_oid {
        return Ok(IntegrateOutcome {
            action: "up-to-date".into(),
            commit: None,
            short_id: None,
            summary: None,
            files_changed: 0,
            insertions: 0,
            deletions: 0,
        });
    }
    let up_ahead_of_local = repo.graph_descendant_of(up_oid, head_oid).unwrap_or(false);
    let local_ahead_of_up = repo.graph_descendant_of(head_oid, up_oid).unwrap_or(false);

    if local_ahead_of_up {
        // Local branch already contains the upstream commit: nothing to integrate.
        return Ok(IntegrateOutcome {
            action: "up-to-date".into(),
            commit: None,
            short_id: None,
            summary: None,
            files_changed: 0,
            insertions: 0,
            deletions: 0,
        });
    }

    match mode {
        IntegrateMode::FfOnly => {
            if up_ahead_of_local {
                let summary = upstream.summary().unwrap_or("").to_string();
                checkout_and_move_head(
                    ctx,
                    up_oid,
                    &format!("pull: fast-forward to {upstream_name}"),
                )?;
                Ok(IntegrateOutcome {
                    action: "fast-forward".into(),
                    commit: Some(up_oid.to_string()),
                    short_id: Some(up_short),
                    summary: Some(summary),
                    files_changed: 0,
                    insertions: 0,
                    deletions: 0,
                })
            } else {
                Err(KitError::safety(format!(
                    "Cannot fast-forward: your branch '{}' and '{upstream_name}' have diverged.",
                    ctx.head_label()
                ))
                .with_changed("Nothing was changed. Your local commits and working tree are untouched.")
                .with_hints([
                    "Integrate with a merge: `kit pull --merge` (or `kit merge " .to_string() + upstream_name + "`).",
                    "Or replay your commits on top: `kit pull --rebase`.".to_string(),
                    "To change the default for this repository: kit config set workflow.default_pull_strategy merge".to_string(),
                    "To push your local commits instead, run `kit push` after checking the divergence.".to_string(),
                ]))
            }
        }
        IntegrateMode::Merge => {
            let mo = MergeOptionsCmd::default();
            let mut out = merge::merge(ctx, upstream_name, &mo, false, None, ui)?;
            // `merge` already printed its own line unless JSON; avoid duplicate.
            Ok(IntegrateOutcome {
                action: if out.fast_forward {
                    "fast-forward".into()
                } else {
                    "merged".into()
                },
                commit: out.commit.take(),
                short_id: out.short_id.take(),
                summary: out.summary.take(),
                files_changed: out.files_changed,
                insertions: out.insertions,
                deletions: out.deletions,
            })
        }
        IntegrateMode::Rebase => {
            if up_ahead_of_local {
                let summary = upstream.summary().unwrap_or("").to_string();
                checkout_and_move_head(
                    ctx,
                    up_oid,
                    &format!("pull --rebase: fast-forward to {upstream_name}"),
                )?;
                return Ok(IntegrateOutcome {
                    action: "fast-forward".into(),
                    commit: Some(up_oid.to_string()),
                    short_id: Some(up_short),
                    summary: Some(summary),
                    files_changed: 0,
                    insertions: 0,
                    deletions: 0,
                });
            }
            let res = rebase::rebase_onto(ctx, upstream_name, ui)?;
            Ok(IntegrateOutcome {
                action: "rebased".into(),
                commit: Some(res.head.to_string()),
                short_id: Some(res.short_id.clone()),
                summary: Some(format!(
                    "{} commit(s) replayed onto {}",
                    res.replayed, upstream_name
                )),
                files_changed: 0,
                insertions: 0,
                deletions: 0,
            })
        }
    }
}

fn integrate_quiet(
    ctx: &Ctx,
    upstream_name: &str,
    mode: IntegrateMode,
    ui: &Ui,
) -> Result<IntegrateOutcome> {
    // For merge mode, avoid merge() printing directly: use a quiet clone.
    if mode == IntegrateMode::Merge {
        let mut q = ui.clone();
        q.quiet = true;
        q.json = false;
        return integrate_upstream(ctx, upstream_name, mode, &q);
    }
    integrate_upstream(ctx, upstream_name, mode, ui)
}

pub fn print_integrate(ui: &Ui, out: &IntegrateOutcome, upstream_name: &str) {
    if ui.json || ui.quiet {
        return;
    }
    match out.action.as_str() {
        "up-to-date" => ui.say(&format!("Already up to date with '{upstream_name}'.")),
        "fast-forward" => ui.say(&format!(
            "Fast-forward: now at {} {}",
            out.short_id.as_deref().unwrap_or(""),
            out.summary.as_deref().unwrap_or("")
        )),
        "merged" => ui.say(&format!(
            "Merged '{}' into '{}' (commit {}).",
            upstream_name,
            ctx_label_placeholder(),
            out.short_id.as_deref().unwrap_or("")
        )),
        "rebased" => ui.say(&format!(
            "Rebased onto '{upstream_name}': {}",
            out.summary
                .as_deref()
                .unwrap_or("your commits were replayed")
        )),
        other => ui.say(&format!("Integrated '{upstream_name}' ({other}).")),
    }
}

fn ctx_label_placeholder() -> &'static str {
    "current branch"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullStrategyFlag {
    Default,
    FfOnly,
    Merge,
    Rebase,
}

fn choose_mode(ctx: &Ctx, flag: PullStrategyFlag) -> IntegrateMode {
    match flag {
        PullStrategyFlag::FfOnly => IntegrateMode::FfOnly,
        PullStrategyFlag::Merge => IntegrateMode::Merge,
        PullStrategyFlag::Rebase => IntegrateMode::Rebase,
        PullStrategyFlag::Default => {
            IntegrateMode::parse_cfg(&ctx.cfg.workflow.default_pull_strategy)
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PullOutcome {
    pub remote: String,
    pub upstream: String,
    pub strategy: String,
    pub fetched: Vec<RefUpdate>,
    #[serde(flatten)]
    pub integrate: IntegrateOutcome,
    pub upstream_configured: bool,
}

/// `kit pull`: fetch the remote, then integrate its branch safely.
pub fn pull(
    ctx: &Ctx,
    remote: Option<&str>,
    branch: Option<&str>,
    strategy: PullStrategyFlag,
    prune: bool,
    ui: &Ui,
) -> Result<PullOutcome> {
    ctx.require_worktree("pull")?;
    let current = ctx.current_branch().ok_or_else(|| {
        KitError::safety("Cannot pull while HEAD is detached.")
            .with_changed("Nothing was changed.")
            .with_hints(["Switch to a branch first with `kit switch <branch>`."])
    })?;
    let info = ctx.upstream_info();
    let remote_name = match remote {
        Some(r) => {
            if ctx.repo.find_remote(r).is_err() {
                return Err(missing_remote(
                    ctx,
                    r,
                    git2::Error::from_str("remote not found"),
                ));
            }
            r.to_string()
        }
        None => match &info.remote {
            Some(r) => r.clone(),
            None => remote_for_fetch(ctx, None)?,
        },
    };
    let branch_name = match branch {
        Some(b) => b.to_string(),
        None => match (&info.remote_branch, &info.remote) {
            (Some(b), Some(r)) if remote.map(|x| x == r).unwrap_or(true) => b.clone(),
            _ => current.clone(),
        },
    };

    let updates = do_fetch(ctx, &remote_name, prune, false, ui)?;

    let remote_ref = format!("refs/remotes/{remote_name}/{branch_name}");
    if ctx.repo.find_reference(&remote_ref).is_err() {
        return Err(KitError::not_found(format!(
            "The remote '{remote_name}' has no branch named '{branch_name}'."
        ))
        .with_changed("The remote was fetched, but your branch and working tree were not changed.")
        .with_hints([
            format!("Check remote branches with `kit branch --all` after `kit fetch {remote_name}`."),
            format!("If the remote uses a different default branch, run: kit pull {remote_name} <branch>"),
        ]));
    }

    let upstream_short = format!("{remote_name}/{branch_name}");
    let mode = choose_mode(ctx, strategy);

    // Record upstream tracking if it isn't set yet (or if remotes/branches were explicit).
    let needs_upstream = info.remote.as_deref() != Some(remote_name.as_str())
        || info.remote_branch.as_deref() != Some(branch_name.as_str());
    let mut configured = !needs_upstream;
    if needs_upstream && remote.is_none() && branch.is_none() {
        // Automatic upstream setup for a same-named remote branch.
        let mut b = ctx
            .repo
            .find_branch(&current, BranchType::Local)
            .kit("find current branch")?;
        if b.set_upstream(Some(&upstream_short)).is_ok() {
            configured = true;
        }
    }

    let integrate = integrate_quiet(ctx, &upstream_short, mode, ui)?;
    let outcome = PullOutcome {
        remote: remote_name,
        upstream: upstream_short,
        strategy: mode.name().to_string(),
        fetched: updates,
        integrate,
        upstream_configured: configured,
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else {
        print_integrate(ui, &outcome.integrate, &outcome.upstream);
        if configured && needs_upstream {
            ui.say(&format!(
                "Branch '{}' now tracks '{}'.",
                current, outcome.upstream
            ));
        }
    }
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncOutcome {
    pub remote: String,
    pub branch: String,
    pub remote_branch_existed: bool,
    pub fetched: Vec<RefUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub integrate: Option<IntegrateOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push: Option<PushOutcome>,
}

/// `kit sync`: fetch the remote, integrate its same-named branch using the
/// configured safe strategy (ff-only by default), then push local commits.
/// Never force-pushes; stops before pushing if integration is not possible.
pub fn sync(
    ctx: &Ctx,
    remote: Option<&str>,
    branch: Option<&str>,
    strategy: PullStrategyFlag,
    prune: bool,
    no_verify: bool,
    ui: &Ui,
) -> Result<SyncOutcome> {
    ctx.require_worktree("sync")?;
    let current = ctx.current_branch().ok_or_else(|| {
        KitError::safety("Cannot sync while HEAD is detached.")
            .with_changed("Nothing was changed.")
            .with_hints(["Switch to a branch first with `kit switch <branch>`."])
    })?;
    let branch_name = branch.unwrap_or(&current).to_string();
    if ctx
        .repo
        .find_branch(&branch_name, BranchType::Local)
        .is_err()
    {
        return Err(
            KitError::not_found(format!("Local branch '{branch_name}' does not exist."))
                .with_hints(["See local branches with `kit branch`."]),
        );
    }
    if branch_name != current {
        return Err(KitError::usage(format!(
            "sync updates the current branch, but '{branch_name}' is not checked out (current: '{current}')."
        ))
        .with_changed("Nothing was changed.")
        .with_hints([format!("Switch first: kit switch {branch_name}")]));
    }
    let remote_name = resolve_remote_name(ctx, remote, true)?;
    let updates = do_fetch(ctx, &remote_name, prune, false, ui)?;
    let remote_ref = format!("refs/remotes/{remote_name}/{branch_name}");
    let remote_branch_existed = ctx.repo.find_reference(&remote_ref).is_ok();
    let mut integrate = None;
    if remote_branch_existed {
        let mode = choose_mode(ctx, strategy);
        let upstream_short = format!("{remote_name}/{branch_name}");
        let result = integrate_quiet(ctx, &upstream_short, mode, ui)?;
        integrate = Some(result);
    }
    let mut push_out = push(
        ctx,
        Some(&remote_name),
        Some(&branch_name),
        true,
        false,
        no_verify,
        ui,
    )?;
    // Ensure the upstream is set for the branch after pushing.
    if push_out.upstream.is_none() {
        push_out.upstream = Some(format!("{remote_name}/{branch_name}"));
    }
    let outcome = SyncOutcome {
        remote: remote_name,
        branch: branch_name,
        remote_branch_existed,
        fetched: updates,
        integrate,
        push: Some(push_out),
    };
    if ui.json {
        ui.print_json(&outcome)?;
    } else if let Some(i) = &outcome.integrate {
        if i.action != "up-to-date" {
            print_integrate(ui, i, &format!("{}/{}", outcome.remote, outcome.branch));
        }
    }
    Ok(outcome)
}

/// Check status before destructive operations; returns a friendly safety error
/// when there are uncommitted changes and `allow_dirty` is false.
pub fn guard_clean_worktree(ctx: &Ctx, action: &str) -> Result<()> {
    let report = collect_status(&ctx.repo)?;
    if report.has_tracked_changes() {
        let mut err = KitError::safety(format!(
            "Cannot {action}: you have uncommitted changes in tracked files."
        ));
        err.changed = Some("Nothing was changed. Your uncommitted work is safe.".into());
        err.hints = vec![
            "Commit them with `kit commit -a -m \"...\"` or `kit add .` then `kit commit`.".into(),
            "Or set them aside with `kit stash` and restore later with `kit stash pop`.".into(),
        ];
        return Err(err);
    }
    Ok(())
}

/// Helper to map an arbitrary git error with a remote context.
pub fn remote_error(e: git2::Error, remote: &str, action: &str) -> KitError {
    let mut err = crate::error::git_error(e, &format!("{action} '{remote}'"));
    if err.kind == ErrorKind::NotFound {
        err.message = format!("Remote '{remote}' is not configured.");
    }
    err
}

#[allow(dead_code)]
fn _local_branch_helper(full: &str) -> Option<&str> {
    local_branch_name(full)
}
