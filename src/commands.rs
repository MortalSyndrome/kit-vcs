//! Dispatch from parsed CLI arguments to repository operations.

use crate::cli::*;
use crate::ctx::Ctx;
use crate::interact::{clean_message, edit_file};
use crate::ops::*;
use crate::term::{ColorChoice, Ui};
use kit_core::config::KitConfig;
use kit_core::error::{ErrorKind, KitError, Result};
use serde_json::json;

pub fn ui_from_cli(cli: &Cli) -> Ui {
    let color = match cli.color {
        ColorChoiceArg::Auto => ColorChoice::Auto,
        ColorChoiceArg::Always => ColorChoice::Always,
        ColorChoiceArg::Never => ColorChoice::Never,
    };
    Ui::new(cli.json, color, cli.quiet, cli.verbose)
}

pub fn run(cli: Cli) -> Result<()> {
    let ui = ui_from_cli(&cli);
    let command = match cli.command {
        Some(c) => c,
        None => {
            // Bare `kit`: launch the interactive dashboard when possible;
            // otherwise print friendly help.
            match crate::tui::launch_default(&ui) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind == ErrorKind::NotRepository => return Err(e),
                Err(e) => return Err(e),
            }
        }
    };
    match command {
        Command::Init(a) => {
            let out = init::init(a.path.as_deref(), a.bare, a.branch.as_deref())?;
            init::print_init(&ui, &out)?;
            Ok(())
        }
        Command::New(a) => {
            init::new_project(&a.name, a.branch.as_deref(), &ui)?;
            Ok(())
        }
        Command::Clone(a) => {
            init::clone(&a.url, a.dir.as_deref(), a.branch.as_deref(), a.bare, &ui)?;
            Ok(())
        }
        Command::Ui(a) => {
            let ctx = Ctx::discover()?;
            crate::tui::run(&ctx, a.screen.as_deref(), &ui)?;
            Ok(())
        }
        Command::Status(a) => status_cmd(&ui, &a),
        Command::Add(a) => add_cmd(&ui, &a),
        Command::Unstage(a) => unstage_cmd(&ui, &a),
        Command::Diff(a) => diff_cmd(&ui, &a),
        Command::Commit(a) => commit_cmd(&ui, &a),
        Command::Log(a) => log_cmd(&ui, &a),
        Command::Show(a) => show_cmd(&ui, &a),
        Command::Branch(a) => branch_cmd(&ui, &a),
        Command::Switch(a) => switch_cmd(&ui, &a),
        Command::Merge(a) => merge_cmd(&ui, &a),
        Command::Rebase(a) => rebase_cmd(&ui, &a),
        Command::Pull(a) => pull_cmd(&ui, &a),
        Command::Push(a) => push_cmd(&ui, &a),
        Command::Fetch(a) => fetch_cmd(&ui, &a),
        Command::Sync(a) => sync_cmd(&ui, &a),
        Command::Publish(a) => publish_cmd(&ui, &a),
        Command::Remote(a) => remote_cmd(&ui, &a),
        Command::Restore(a) => restore_cmd(&ui, &a),
        Command::Undo(a) => {
            let ctx = Ctx::discover()?;
            undo::undo(&ctx, a.yes, &ui)?;
            Ok(())
        }
        Command::Recover(a) => recover_cmd(&ui, &a),
        Command::Revert(a) => revert_cmd(&ui, &a),
        Command::CherryPick(a) => cherry_pick_cmd(&ui, &a),
        Command::Stash(a) => stash_cmd(&ui, &a),
        Command::Tag(a) => tag_cmd(&ui, &a),
        Command::Compare(a) => compare_cmd(&ui, &a),
        Command::Doctor(a) => doctor_cmd(&ui, &a),
        Command::Ignore(a) => ignore_cmd(&ui, &a),
        Command::Config(a) => config_cmd(&ui, &a),
        Command::Worktree(a) => worktree_cmd(&ui, &a),
        Command::Help(a) => crate::help::print_help(a.command.as_deref()),
        Command::Explain(a) => crate::help::print_explain(&a.command),
        Command::Examples(a) => crate::help::print_examples(a.command.as_deref()),
        Command::Completions(a) => {
            let text = crate::help::completions(&a.shell)?;
            print!("{text}");
            Ok(())
        }
        Command::Version => {
            if ui.json {
                ui.print_json(&json!({"name": "kit", "version": crate::version()}))?;
            } else {
                println!("kit {}", crate::version());
            }
            Ok(())
        }
    }
}

fn ctx() -> Result<Ctx> {
    Ctx::discover()
}

fn status_cmd(ui: &Ui, a: &StatusArgs) -> Result<()> {
    let ctx = ctx()?;
    let report = status::collect_status(&ctx.repo)?;
    if a.short && !ui.json {
        for f in &report.files {
            if !ui.quiet {
                println!("{} {}", f.code, f.path);
            }
        }
        return Ok(());
    }
    status::print_status(ui, &report)
}

fn add_cmd(ui: &Ui, a: &AddArgs) -> Result<()> {
    let ctx = ctx()?;
    let raw: Vec<String> = if a.all {
        vec!["*".to_string()]
    } else if a.paths.is_empty() {
        return Err(KitError::usage(
            "Specify files to stage: kit add <paths...>  (use `.` for everything)",
        )
        .with_hints([
            "Examples: kit add README.md   •   kit add src/   •   kit add .",
            "Stage every tracked change everywhere: kit add --all",
        ]));
    } else {
        a.paths.clone()
    };
    let specs = status::normalize_pathspecs(&ctx, &raw)?;
    let matched = status::stage_specs(&ctx, &specs)?;
    if ui.json {
        ui.print_json(&json!({"staged": matched, "count": matched.len()}))?;
    } else if matched.is_empty() {
        ui.say("Nothing to stage: no files matched.");
    } else {
        ui.say(&format!(
            "Staged {} path{}:",
            matched.len(),
            if matched.len() == 1 { "" } else { "s" }
        ));
        for p in matched.iter().take(20) {
            ui.say(&format!("  {}", ui.green(&format!("+ {p}"))));
        }
        if matched.len() > 20 {
            ui.say(&format!("  … and {} more", matched.len() - 20));
        }
        ui.say("Next: save a snapshot with `kit commit -m \"Describe your change\"`.");
    }
    Ok(())
}

fn unstage_cmd(ui: &Ui, a: &UnstageArgs) -> Result<()> {
    let ctx = ctx()?;
    let raw: Vec<String> = if a.all {
        vec!["*".to_string()]
    } else if a.paths.is_empty() {
        return Err(KitError::usage(
            "Specify files to unstage: kit unstage <paths...>  (use `.` for everything)",
        ));
    } else {
        a.paths.clone()
    };
    let specs = status::normalize_pathspecs(&ctx, &raw)?;
    status::unstage_specs(&ctx, &specs)?;
    if ui.json {
        ui.print_json(&json!({"unstaged": specs}))?;
    } else {
        ui.say("Unstaged. Your changes are still in the working tree and were not discarded.");
    }
    Ok(())
}

fn diff_cmd(ui: &Ui, a: &DiffArgs) -> Result<()> {
    let ctx = ctx()?;
    let specs = if a.paths.is_empty() {
        Vec::new()
    } else {
        status::normalize_pathspecs(&ctx, &a.paths)?
    };
    let with_patch = !a.stat;
    let out = if a.staged {
        diff::diff_staged(&ctx, &specs, with_patch, ui)?
    } else {
        diff::diff_worktree(&ctx, &specs, with_patch, ui)?
    };
    diff::print_diff(ui, &out, a.stat, None)
}

fn commit_cmd(ui: &Ui, a: &CommitArgs) -> Result<()> {
    let ctx = ctx()?;
    let opts = commit::CommitOptions {
        messages: a.messages.clone(),
        all: a.all,
        amend: a.amend,
        allow_empty: a.allow_empty,
        sign: if a.sign {
            Some(true)
        } else if a.no_sign {
            Some(false)
        } else {
            None
        },
        no_verify: a.no_verify,
        author: a.author.clone(),
    };
    commit::commit(&ctx, &opts, ui)?;
    Ok(())
}

fn log_cmd(ui: &Ui, a: &LogArgs) -> Result<()> {
    let ctx = ctx()?;
    let opts = log::LogOptions {
        rev: a.rev.clone(),
        all: a.all,
        limit: a.limit,
        file: a.file.clone(),
        graph: a.graph,
        oneline: a.oneline,
        patch: a.patch,
        stat: a.stat,
        no_merges: a.no_merges,
        author: a.author.clone(),
    };
    log::history(&ctx, &opts, ui)
}

fn show_cmd(ui: &Ui, a: &ShowArgs) -> Result<()> {
    let ctx = ctx()?;
    let rev = a.rev.as_deref().unwrap_or("HEAD");
    log::show(&ctx, rev, a.stat, a.patch, ui)
}

fn branch_cmd(ui: &Ui, a: &BranchArgs) -> Result<()> {
    let ctx = ctx()?;
    if let Some(pair) = &a.rename {
        if pair.len() != 2 {
            return Err(KitError::usage(
                "Rename needs two names: kit branch -m <old> <new>",
            ));
        }
        let info = branch::rename_branch(&ctx, &pair[0], &pair[1])?;
        if ui.json {
            ui.print_json(&info)?;
        } else {
            ui.say(&format!(
                "Renamed branch '{}' to '{}'.",
                ui.sky(&pair[0]),
                ui.sky(&info.name)
            ));
        }
        return Ok(());
    }
    if let Some(name) = &a.force_delete {
        if ctx.cfg.workflow.confirm_destructive_actions {
            crate::interact::confirm(
                ui,
                a.yes,
                &format!("Force-delete branch '{name}'? Commits only on that branch may become hard to find."),
            )
            .map_err(|mut e| {
                if e.kind == ErrorKind::Cancelled {
                    e.changed = Some("Nothing was changed.".into());
                }
                e
            })?;
        }
        branch::delete_branch(&ctx, name, true)?;
        if ui.json {
            ui.print_json(&json!({"deleted": name, "forced": true}))?;
        } else {
            ui.say(&format!("Force-deleted branch '{}'.", ui.sky(name)));
            ui.say("If that was a mistake, recent commits may still be listed by `kit recover`.");
        }
        return Ok(());
    }
    if let Some(name) = &a.delete {
        branch::delete_branch(&ctx, name, false)?;
        if ui.json {
            ui.print_json(&json!({"deleted": name, "forced": false}))?;
        } else {
            ui.say(&format!(
                "Deleted branch '{}' (it was fully merged).",
                ui.sky(name)
            ));
        }
        return Ok(());
    }
    if let Some(name) = &a.name {
        let info = branch::create_branch(&ctx, name, a.start.as_deref())?;
        if ui.json {
            ui.print_json(&info)?;
        } else {
            ui.say(&format!(
                "Created branch '{}' at {}{}.",
                ui.sky(&info.name),
                info.short_id,
                if a.start.is_some() {
                    ""
                } else {
                    " (from HEAD)"
                }
            ));
            ui.say(&format!("Switch to it with: kit switch {}", info.name));
        }
        return Ok(());
    }
    let list = branch::list_branches(&ctx, a.all)?;
    branch::print_branches(ui, &list)
}

fn switch_cmd(ui: &Ui, a: &SwitchArgs) -> Result<()> {
    let ctx = ctx()?;
    let Some(target) = a.target.as_deref() else {
        return Err(KitError::usage("Specify a branch to switch to: kit switch <branch>")
            .with_hints(["See local branches with `kit branch` or create one with `kit switch -c <new-branch>`."]));
    };
    if a.create {
        branch::create_branch(&ctx, target, a.from.as_deref())?;
        return branch::switch(&ctx, target, false, false, ui);
    }
    branch::switch(&ctx, target, false, a.detach, ui)
}

fn merge_cmd(ui: &Ui, a: &MergeArgs) -> Result<()> {
    let ctx = ctx()?;
    if a.continue_ && a.abort {
        return Err(KitError::usage(
            "Choose either --continue or --abort, not both.",
        ));
    }
    if a.continue_ {
        return merge::continue_merge(&ctx, a.no_verify, None, ui);
    }
    if a.abort {
        return merge::abort_merge(&ctx, ui);
    }
    let Some(target) = a.branch.as_deref() else {
        return Err(KitError::usage(
            "Specify the branch to merge into the current branch: kit merge <branch>",
        )
        .with_hints([
            "If you were resolving a merge conflict, use `kit merge --continue`.",
            "To cancel a paused merge, use `kit merge --abort`.",
        ]));
    };
    let opts = merge::MergeOptionsCmd {
        no_ff: a.no_ff,
        ff_only: a.ff_only,
    };
    merge::merge(&ctx, target, &opts, a.no_verify, None, ui)?;
    Ok(())
}

fn rebase_cmd(ui: &Ui, a: &RebaseArgs) -> Result<()> {
    let ctx = ctx()?;
    if a.continue_ && a.abort {
        return Err(KitError::usage(
            "Choose either --continue or --abort, not both.",
        ));
    }
    if a.continue_ {
        let out = rebase::rebase_continue(&ctx, ui)?;
        if ui.json {
            return ui.print_json(&out);
        }
        ui.say(&format!(
            "Rebase continued: replayed {} commit(s). Now at {}.",
            out.replayed,
            ui.yellow(&out.short_id)
        ));
        return Ok(());
    }
    if a.abort {
        return rebase::rebase_abort(&ctx, ui);
    }
    let Some(upstream) = a.upstream.as_deref() else {
        return Err(
            KitError::usage("Specify where to replay your commits: kit rebase <upstream>")
                .with_hints([
                    "Example: kit rebase main   (or kit rebase origin/main after `kit fetch`)",
                ]),
        );
    };
    let out = rebase::rebase_onto(&ctx, upstream, ui)?;
    rebase::print_rebase(ui, &out, upstream)
}

fn strategy_from_flags(
    rebase_flag: bool,
    merge_flag: bool,
    ff_only: bool,
) -> remote::PullStrategyFlag {
    if rebase_flag {
        remote::PullStrategyFlag::Rebase
    } else if merge_flag {
        remote::PullStrategyFlag::Merge
    } else if ff_only {
        remote::PullStrategyFlag::FfOnly
    } else {
        remote::PullStrategyFlag::Default
    }
}

fn pull_cmd(ui: &Ui, a: &PullArgs) -> Result<()> {
    let ctx = ctx()?;
    let strategy = strategy_from_flags(a.rebase, a.merge, a.ff_only);
    remote::pull(
        &ctx,
        a.remote.as_deref(),
        a.branch.as_deref(),
        strategy,
        a.prune,
        ui,
    )?;
    Ok(())
}

fn push_cmd(ui: &Ui, a: &PushArgs) -> Result<()> {
    let ctx = ctx()?;
    remote::push(
        &ctx,
        a.remote.as_deref(),
        a.branch.as_deref(),
        a.set_upstream,
        a.tags,
        a.no_verify,
        ui,
    )?;
    Ok(())
}

fn fetch_cmd(ui: &Ui, a: &FetchArgs) -> Result<()> {
    let ctx = ctx()?;
    remote::fetch(&ctx, a.remote.as_deref(), a.all, a.prune, a.tags, ui)
}

fn sync_cmd(ui: &Ui, a: &SyncArgs) -> Result<()> {
    let ctx = ctx()?;
    let strategy = strategy_from_flags(a.rebase, a.merge, a.ff_only);
    remote::sync(
        &ctx,
        a.remote.as_deref(),
        a.branch.as_deref(),
        strategy,
        a.prune,
        a.no_verify,
        ui,
    )?;
    Ok(())
}

fn publish_cmd(ui: &Ui, a: &PublishArgs) -> Result<()> {
    let ctx = ctx()?;
    remote::publish(&ctx, a.remote.as_deref(), a.no_verify, ui)?;
    Ok(())
}

fn remote_usage() -> KitError {
    KitError::usage("Unknown remote action.")
        .with_changed("Nothing was changed.")
        .with_hints([
            "kit remote                         list remotes",
            "kit remote add <name> <url>        connect a remote (for example: kit remote add origin <url>)",
            "kit remote remove <name>           forget a remote (keeps your local commits)",
            "kit remote rename <old> <new>      rename a remote",
            "kit remote set-url <name> <url>    change a remote's URL (add --push for push URL)",
            "kit remote show <name>             show details for one remote",
        ])
}

fn remote_cmd(ui: &Ui, a: &RemoteArgs) -> Result<()> {
    let ctx = ctx()?;
    let parts: Vec<&str> = a.args.iter().map(|s| s.as_str()).collect();
    match parts.as_slice() {
        [] | ["list"] | ["-v"] | ["--verbose"] | ["show"] => {
            let list = remote::list_remotes(&ctx)?;
            remote::print_remotes(ui, &list)
        }
        ["add", name, url] => {
            let info = remote::add_remote(&ctx, name, url)?;
            if ui.json {
                ui.print_json(&info)?;
            } else {
                ui.say(&format!(
                    "Added remote '{}' → {}",
                    ui.sky(&info.name),
                    info.url
                ));
                ui.say(&format!(
                    "Download its history with `kit fetch {}`.",
                    info.name
                ));
            }
            Ok(())
        }
        ["add"] | ["add", _] => Err(KitError::usage("Use: kit remote add <name> <url>")
            .with_hints(["Example: kit remote add origin https://github.com/you/project.git"])),
        ["remove" | "rm", name] => {
            if ctx.cfg.workflow.confirm_destructive_actions {
                crate::interact::confirm(
                    ui,
                    a.yes,
                    &format!("Remove the remote '{name}'? Your local commits are kept; remote-tracking branches for it are removed."),
                )?;
            }
            remote::remove_remote(&ctx, name)?;
            if ui.json {
                ui.print_json(&json!({"removed": name}))?;
            } else {
                ui.say(&format!(
                    "Removed remote '{}'. Your local branches and commits are untouched.",
                    ui.sky(name)
                ));
            }
            Ok(())
        }
        ["remove" | "rm"] => Err(KitError::usage("Use: kit remote remove <name>")),
        ["rename", old, new] => {
            remote::rename_remote(&ctx, old, new)?;
            if ui.json {
                ui.print_json(&json!({"renamed": old, "to": new}))?;
            } else {
                ui.say(&format!("Renamed remote '{}' to '{}'.", old, new));
            }
            Ok(())
        }
        ["rename"] | ["rename", _] => Err(KitError::usage("Use: kit remote rename <old> <new>")),
        ["set-url", name, url] => {
            remote::set_remote_url(&ctx, name, url, a.push)?;
            if ui.json {
                ui.print_json(&json!({"remote": name, "url": url, "push": a.push}))?;
            } else {
                ui.say(&format!(
                    "Set {} URL for '{}' to {}.",
                    if a.push { "push" } else { "fetch" },
                    name,
                    url
                ));
            }
            Ok(())
        }
        ["set-url"] | ["set-url", _] => Err(KitError::usage(
            "Use: kit remote set-url <name> <url> [--push]",
        )),
        ["show", name] => {
            let info = remote::remote_info(&ctx.repo, name)?;
            if ui.json {
                ui.print_json(&info)?;
            } else {
                ui.say(&ui.sky(&info.name).to_string());
                ui.say(&format!("  fetch URL: {}", info.url));
                if let Some(p) = &info.push_url {
                    ui.say(&format!("  push URL:  {p}"));
                }
                for f in &info.fetch_refspecs {
                    ui.say(&format!("  fetch: {f}"));
                }
                for p in &info.push_refspecs {
                    ui.say(&format!("  push:  {p}"));
                }
            }
            Ok(())
        }
        _ => Err(remote_usage()),
    }
}

fn restore_cmd(ui: &Ui, a: &RestoreArgs) -> Result<()> {
    let ctx = ctx()?;
    let opts = restore::RestoreOptions {
        paths: a.paths.clone(),
        staged: a.staged,
        worktree: a.worktree,
        source: a.source.clone(),
        yes: a.yes,
    };
    restore::restore(&ctx, &opts, ui)
}

fn recover_cmd(ui: &Ui, a: &RecoverArgs) -> Result<()> {
    let ctx = ctx()?;
    match &a.to {
        Some(target) => {
            undo::recover_to(&ctx, target, a.yes, ui)?;
            Ok(())
        }
        None => {
            let list = undo::recover_list(&ctx)?;
            undo::print_recover(ui, &list)
        }
    }
}

fn revert_cmd(ui: &Ui, a: &RevertArgs) -> Result<()> {
    let ctx = ctx()?;
    if a.continue_ && a.abort {
        return Err(KitError::usage(
            "Choose either --continue or --abort, not both.",
        ));
    }
    if a.abort {
        return sequence::abort_operation(&ctx, a.yes, ui);
    }
    if a.continue_ {
        sequence::continue_operation(&ctx, ui)?;
        return Ok(());
    }
    if a.revs.is_empty() {
        return Err(
            KitError::usage("Specify a commit to revert: kit revert <commit>").with_hints([
                "Example: kit revert HEAD   •   kit revert abc1234   •   kit revert v1.0..v1.1",
            ]),
        );
    }
    sequence::revert(&ctx, &a.revs, a.mainline, a.no_commit, ui)?;
    Ok(())
}

fn cherry_pick_cmd(ui: &Ui, a: &CherryPickArgs) -> Result<()> {
    let ctx = ctx()?;
    if a.continue_ && a.abort {
        return Err(KitError::usage(
            "Choose either --continue or --abort, not both.",
        ));
    }
    if a.abort {
        return sequence::abort_operation(&ctx, a.yes, ui);
    }
    if a.continue_ {
        sequence::continue_operation(&ctx, ui)?;
        return Ok(());
    }
    if a.revs.is_empty() {
        return Err(
            KitError::usage("Specify a commit to copy: kit cherry-pick <commit>").with_hints([
                "Example: kit cherry-pick feature~1   •   kit cherry-pick main..feature",
            ]),
        );
    }
    sequence::cherry_pick(&ctx, &a.revs, a.mainline, a.no_commit, ui)?;
    Ok(())
}

fn stash_cmd(ui: &Ui, a: &StashArgs) -> Result<()> {
    let ctx = ctx()?;
    let action = a.action.as_deref().unwrap_or("push");
    match action {
        "push" | "save" => {
            stash::push(&ctx, a.message.as_deref(), a.include_untracked, ui)?;
            Ok(())
        }
        "list" => {
            stash::list(&ctx, ui)?;
            Ok(())
        }
        "apply" => stash::apply(&ctx, a.index.unwrap_or(0), false, ui),
        "pop" => stash::apply(&ctx, a.index.unwrap_or(0), true, ui),
        "drop" => {
            let idx = a.index.unwrap_or(0);
            if ctx.cfg.workflow.confirm_destructive_actions {
                crate::interact::confirm(ui, a.yes, &format!("Drop stash@{{{idx}}}? This cannot be undone by kit (commits may linger until cleanup)."))?;
            }
            stash::drop_entry(&ctx, idx, ui)
        }
        "show" => stash::show(&ctx, a.index.unwrap_or(0), a.stat, ui),
        other => Err(
            KitError::usage(format!("Unknown stash action '{other}'.")).with_hints([
                "kit stash [-u] [-m \"note\"]      save current changes",
                "kit stash list                    list saved stashes",
                "kit stash apply [n]               re-apply without removing",
                "kit stash pop [n]                 re-apply and remove",
                "kit stash drop n                  discard a stash",
                "kit stash show [n] [--stat]       inspect a stash",
            ]),
        ),
    }
}

fn tag_cmd(ui: &Ui, a: &TagArgs) -> Result<()> {
    let ctx = ctx()?;
    if let Some(name) = &a.delete {
        if ctx.cfg.workflow.confirm_destructive_actions {
            crate::interact::confirm(ui, a.yes, &format!("Delete tag '{name}'?"))?;
        }
        return tag::delete_tag(&ctx, name, ui);
    }
    if let Some(name) = &a.show {
        return tag::show_tag(&ctx, name, ui);
    }
    if a.list || (a.name.is_none() && !a.annotate && a.message.is_none()) {
        let tags = tag::list_tags(&ctx)?;
        return tag::print_tags(ui, &tags);
    }
    let name = a.name.as_deref().ok_or_else(|| {
        KitError::usage("Specify a tag name: kit tag v1.0.0 [-m \"Release 1.0.0\"]")
    })?;
    let rev = a.rev.as_deref().unwrap_or("HEAD");
    let annotated = a.annotate || a.message.is_some();
    if annotated {
        let message = match &a.message {
            Some(m) => m.clone(),
            None => {
                // Open the editor for an annotated tag message.
                let path = ctx.git_dir.join("TAG_EDITMSG");
                let initial = format!(
                    "\n# Write a message for tag {name}. Lines starting with '#' are ignored.\n# Tagging {rev}\n"
                );
                std::fs::write(&path, &initial).map_err(|e| {
                    KitError::generic(format!("Could not write tag message file: {e}"))
                })?;
                if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                    return Err(KitError::usage(
                        "Pass the annotation message with -m when not in an interactive terminal.",
                    )
                    .with_hints([format!("Example: kit tag -a {name} -m \"Release notes\"")]));
                }
                edit_file(&ctx, &path, &initial)?;
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let cleaned = clean_message(&ctx, &text);
                if cleaned.trim().is_empty() {
                    return Err(KitError::safety(
                        "The tag message is empty; the tag was not created.",
                    )
                    .with_changed("Nothing was changed."));
                }
                cleaned
            }
        };
        tag::create_tag(&ctx, name, rev, Some(&message), ui)?;
    } else {
        tag::create_tag(&ctx, name, rev, None, ui)?;
    }
    Ok(())
}

fn compare_cmd(ui: &Ui, a: &CompareArgs) -> Result<()> {
    let ctx = ctx()?;
    if !a.paths.is_empty() {
        return Err(KitError::usage(
            "`kit compare` compares whole revisions; restricting it to paths is not supported.",
        )
        .with_hints([
            "Compare the working tree for specific files with: kit diff -- <paths>",
            "Compare the last commit for specific files with: kit show HEAD --stat",
        ]));
    }
    let with_patch = !a.stat;
    let out = match (&a.base, &a.target) {
        (None, None) => diff::compare(&ctx, &[], with_patch, ui)?,
        (Some(base), None) => diff::compare(&ctx, std::slice::from_ref(base), with_patch, ui)?,
        (Some(base), Some(target)) => {
            diff::compare(&ctx, &[base.clone(), target.clone()], with_patch, ui)?
        }
        (None, Some(target)) => {
            return Err(KitError::usage(format!(
                "Specify both revisions, or one base: kit compare <base> <target> (got only '{target}')"
            )))
        }
    };
    if ui.json {
        return ui.print_json(&out);
    }
    if a.stat {
        diff::print_stat(ui, &out, true);
        Ok(())
    } else if let Some(patch) = &out.patch {
        if out.files.is_empty() {
            ui.say("No differences.");
        } else {
            ui.patch(&diff::colorize_patch(ui, patch));
            if !patch.ends_with('\n') {
                ui.patch("\n");
            }
        }
        Ok(())
    } else {
        diff::print_stat(ui, &out, false);
        Ok(())
    }
}

fn doctor_cmd(ui: &Ui, a: &DoctorArgs) -> Result<()> {
    let ctx = ctx()?;
    let report = doctor::run(&ctx, a.network, ui)?;
    doctor::print_report(ui, &report)?;
    if !report.ok {
        return Err(KitError::integrity(format!(
            "kit doctor found {} problem(s).",
            report.checks.iter().filter(|c| c.status == "fail").count()
        ))
        .with_changed("Doctor is read-only; nothing was changed."));
    }
    Ok(())
}

fn ignore_cmd(ui: &Ui, a: &IgnoreArgs) -> Result<()> {
    let ctx = ctx()?;
    if a.check {
        if a.patterns.is_empty() {
            return Err(KitError::usage(
                "Specify a path to check: kit ignore --check <path>",
            ));
        }
        ignore::check(&ctx, &a.patterns, ui)?;
        return Ok(());
    }
    if a.remove {
        if a.patterns.len() != 1 {
            return Err(KitError::usage(
                "Remove exactly one pattern: kit ignore --remove <pattern>",
            ));
        }
        ignore::remove(&ctx, &a.patterns[0], a.yes, ui)?;
        return Ok(());
    }
    if a.patterns.is_empty() {
        let list = ignore::list_rules(&ctx);
        return ignore::print_list(ui, &list);
    }
    ignore::add(&ctx, &a.patterns, ui)?;
    Ok(())
}

fn config_usage() -> KitError {
    KitError::usage("Unknown config action.").with_hints([
        "kit config                          show current settings",
        "kit config get <key>                read one setting",
        "kit config set <key> <value>        change a setting (add --global for all repositories)",
        "kit config unset <key>              restore the default",
        "kit config edit                     open the kit settings file in your editor",
        "Settings: ui.theme, ui.mouse, workflow.default_pull_strategy, core.editor, core.default_branch, user.name, user.email, commit.gpgsign",
    ])
}

fn config_cmd(ui: &Ui, a: &ConfigArgs) -> Result<()> {
    // Config also works outside a repository with --global. An invalid local
    // configuration is a real error, though: never silently fall back to
    // global defaults when a repository exists but cannot be read.
    let ctx_owned: Option<Ctx> = match Ctx::discover() {
        Ok(c) => Some(c),
        Err(e) if e.kind == kit_core::error::ErrorKind::NotRepository => None,
        Err(e) => return Err(e),
    };
    let ctx_opt: Option<&Ctx> = ctx_owned.as_ref();
    let parts: Vec<&str> = a.args.iter().map(|s| s.as_str()).collect();
    match parts.as_slice() {
        [] | ["list"] => {
            let listing = config_cmd::list(ctx_opt, a.git)?;
            config_cmd::print_listing(ui, &listing)
        }
        ["get", key] => {
            let v = config_cmd::get(ctx_opt, key, a.global, a.git)?;
            config_cmd::print_value(ui, &v)
        }
        ["get"] => Err(KitError::usage("Use: kit config get <key>")),
        ["set", key, rest @ ..] if !rest.is_empty() => {
            let value = rest.join(" ");
            let v = config_cmd::set(ctx_opt, key, &value, a.global, a.git)?;
            if ui.json {
                ui.print_json(&v)?;
            } else {
                ui.say(&format!(
                    "Set {} = {} ({}).",
                    ui.sky(&v.key),
                    ui.bold(v.value.as_deref().unwrap_or("")),
                    v.source
                ));
                if v.key == "user.name" || v.key == "user.email" {
                    ui.say("Commits will now use this identity.");
                }
            }
            Ok(())
        }
        ["set"] | ["set", _] => Err(KitError::usage("Use: kit config set <key> <value>")),
        ["unset", key] => {
            let v = config_cmd::unset(ctx_opt, key, a.global, a.git)?;
            if ui.json {
                ui.print_json(&v)?;
            } else {
                ui.say(&format!("Unset {} ({}).", ui.sky(&v.key), v.source));
            }
            Ok(())
        }
        ["unset"] => Err(KitError::usage("Use: kit config unset <key>")),
        ["edit"] => config_cmd::edit(ctx_opt, a.global, ui),
        _ => Err(config_usage()),
    }
}

fn worktree_usage() -> KitError {
    KitError::usage("Unknown worktree action.").with_hints([
        "kit worktree                              list worktrees",
        "kit worktree add <path>                    new branch named after the folder, checked out at <path>",
        "kit worktree add <path> <branch>           existing branch (or commit) checked out at <path>",
        "kit worktree add -b <new> <path> [<start>]  new branch from <start> (default HEAD)",
        "kit worktree remove <name|path> [--force] [--yes]",
        "kit worktree lock <name> [--reason \"...\"]",
        "kit worktree unlock <name>",
    ])
}

fn worktree_cmd(ui: &Ui, a: &WorktreeArgs) -> Result<()> {
    let ctx = Ctx::discover()?;
    let parts: Vec<&str> = a.args.iter().map(|s| s.as_str()).collect();
    // Optional --new-branch flag is passed in the args list for convenience.
    match parts.as_slice() {
        [] | ["list"] => {
            let list = worktree::list_worktrees(&ctx)?;
            worktree::print_worktrees(ui, &list)
        }
        ["add", path] => {
            worktree::add_worktree(&ctx, path, a.new_branch.as_deref(), a.new_branch.is_some(), None, ui)?;
            Ok(())
        }
        ["add", path, start_or_branch] => {
            if let Some(nb) = a.new_branch.as_deref() {
                worktree::add_worktree(&ctx, path, Some(nb), true, Some(start_or_branch), ui)?;
            } else {
                worktree::add_worktree(&ctx, path, Some(start_or_branch), false, None, ui)?;
            }
            Ok(())
        }
        ["add", ..] => Err(KitError::usage("Use: kit worktree add <path> [<branch>] or kit worktree add -b <new-branch> <path> [<start>]")),
        ["remove" | "rm", target] => worktree::remove_worktree(&ctx, target, a.force, a.yes, ui),
        ["remove" | "rm"] => Err(KitError::usage("Use: kit worktree remove <name|path> [--force] [--yes]")),
        ["lock", target] => worktree::lock_worktree(&ctx, target, false, a.reason.as_deref(), ui),
        ["unlock", target] => worktree::lock_worktree(&ctx, target, true, None, ui),
        ["lock"] | ["unlock"] => Err(KitError::usage("Use: kit worktree lock <name> [--reason \"...\"] or kit worktree unlock <name>")),
        _ => Err(worktree_usage()),
    }
}

/// Reload kit configuration after a TUI setting change.
pub fn reload_cfg_for_tui(ctx: &mut Ctx) -> Result<()> {
    ctx.cfg = KitConfig::load(Some(&ctx.root))?;
    Ok(())
}
