//! Creating commits: staging validation, message editing, hooks, signing,
//! amend and friendly summaries.

use crate::ctx::{now_signature, parse_author, short_oid, update_head_ref, Ctx};
use crate::error::GitResultExt;
use crate::interact::{clean_message, edit_file, editor_configured, run_hook};
use crate::ops::diff;
use crate::term::Ui;
use git2::{Commit, Oid, Repository};
use kit_core::error::{KitError, Result};
use serde::Serialize;
use std::fs;
use std::io::IsTerminal;

#[derive(Debug, Clone, Default)]
pub struct CommitOptions {
    pub messages: Vec<String>,
    pub all: bool,
    pub amend: bool,
    pub allow_empty: bool,
    pub sign: Option<bool>,
    pub no_verify: bool,
    pub author: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitOutcome {
    pub commit: String,
    pub short_id: String,
    pub branch: Option<String>,
    pub summary: String,
    pub parents: Vec<String>,
    pub amended: bool,
    pub signed: bool,
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
    pub root: bool,
}

fn conflict_paths(repo: &Repository) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(index) = repo.index() {
        if let Ok(conflicts) = index.conflicts() {
            for c in conflicts.flatten() {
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

fn template(ctx: &Ctx, status_line: &str, is_amend: bool, amend_summary: &str) -> String {
    let comment = ctx
        .repo
        .config()
        .ok()
        .and_then(|c| c.get_string("core.commentChar").ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "#".to_string());
    let mut s = String::new();
    s.push('\n');
    if is_amend {
        s.push_str(&format!("{comment} Amending commit: {amend_summary}\n"));
    }
    s.push_str(&format!(
        "{comment} Please enter the commit message for your changes. Lines starting\n{comment} with '{comment}' will be ignored, and an empty message aborts the commit.\n{comment}\n{comment} {status_line}\n"
    ));
    s
}

fn resolve_signing(ctx: &Ctx, sign: Option<bool>) -> bool {
    match sign {
        Some(v) => v,
        None => ctx
            .repo
            .config()
            .ok()
            .and_then(|c| c.get_bool("commit.gpgsign").ok())
            .unwrap_or(false),
    }
}

/// Sign `content` with GPG and return the armored detached signature.
fn gpg_sign(ctx: &Ctx, content: &str) -> Result<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let key = ctx
        .repo
        .config()
        .ok()
        .and_then(|c| c.get_string("user.signingkey").ok())
        .filter(|k| !k.trim().is_empty());
    let mut cmd = Command::new("gpg");
    cmd.arg("--armor").arg("--detach-sign").arg("--batch");
    if let Some(k) = &key {
        cmd.arg("--local-user").arg(k);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        KitError::safety(format!("Could not start gpg to sign the commit: {e}"))
            .with_changed("Nothing was committed.")
            .with_hints([
                "Install GPG and configure a signing key, or commit without --sign.",
                "To turn off automatic signing: kit config set commit.gpgsign false",
            ])
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(content.as_bytes())
            .map_err(|e| KitError::safety(format!("Could not send commit data to gpg: {e}")))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| KitError::safety(format!("Failed while waiting for gpg: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let short: String = stderr.lines().take(6).collect::<Vec<_>>().join("\n");
        return Err(KitError::safety(format!(
            "GPG could not sign the commit (exit {}).",
            output
                .status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".into())
        ))
        .with_detail(short)
        .with_changed("Nothing was committed.")
        .with_hints([
            "Check that your GPG key is available: gpg --list-secret-keys",
            "Configure user.signingkey, or omit --sign for an unsigned commit.",
        ]));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Create a commit from the current index.
pub fn commit(ctx: &Ctx, opts: &CommitOptions, ui: &Ui) -> Result<CommitOutcome> {
    ctx.require_worktree("commit")?;
    let repo = &ctx.repo;

    let state = repo.state();
    if state == git2::RepositoryState::Merge {
        // Finishing an in-progress merge with `kit commit` is a natural Git workflow.
        let msg = if opts.messages.is_empty() {
            None
        } else {
            Some(opts.messages.join("\n\n"))
        };
        return crate::ops::merge::continue_merge_with_message(
            ctx,
            msg,
            opts.no_verify,
            opts.sign,
            ui,
        );
    }
    if crate::ctx::operation_in_progress(repo).is_some() {
        let op = crate::ctx::operation_in_progress(repo).unwrap_or("operation");
        return Err(KitError::safety(format!(
            "A {op} is in progress; finish or abort it before making a regular commit."
        ))
        .with_changed("Nothing was committed.")
        .with_hints([format!("Use `kit {op} --continue` or `kit {op} --abort`.")]));
    }

    // `-a` stages tracked modifications/deletions, never untracked files.
    if opts.all {
        let mut index = repo.index().kit("read the index")?;
        index
            .update_all(["*"], None)
            .kit("stage tracked changes for commit")?;
        index.write().kit("write the index")?;
    }

    let mut index = repo.index().kit("read the index")?;
    if index.has_conflicts() {
        let paths = conflict_paths(repo);
        let mut err = KitError::conflict(format!(
            "Cannot commit while there are unresolved conflicts in {} file(s): {}",
            paths.len(),
            paths.join(", ")
        ));
        err.changed =
            Some("Nothing was committed. Your conflict markers are still in place.".into());
        err.hints = vec![
            "Edit each conflicted file to keep the right result and remove the <<<<<<< / ======= / >>>>>>> markers."
                .into(),
            "Stage the resolved files with `kit add <file>`.".into(),
            "Then run `kit commit` again (or `kit merge --continue` if you are merging).".into(),
        ];
        return Err(err);
    }

    let head_commit: Option<Commit<'_>> = match repo.head() {
        Ok(h) => Some(h.peel_to_commit().kit("read HEAD commit")?),
        Err(_) => None,
    };
    if opts.amend && head_commit.is_none() {
        return Err(KitError::safety("There is no commit to amend yet.")
            .with_hints(["Create the first commit with `kit commit -m \"Initial commit\"`."]));
    }

    let tree_id = index.write_tree().kit("write the staged tree")?;
    let tree = repo.find_tree(tree_id).kit("read the staged tree")?;

    // Refuse empty commits unless requested (or amending, like Git).
    if !opts.allow_empty && !opts.amend {
        let head_tree = head_commit.as_ref().map(|c| c.tree_id());
        if head_tree == Some(tree_id) {
            return Err(KitError::safety("Nothing to commit: no staged changes.")
                .with_changed("Nothing was committed. Your working tree is unchanged.")
                .with_hints([
                    "Stage changes with `kit add <file>` (or `kit add .`).",
                    "Commit already tracked modifications directly with `kit commit -a -m \"...\"`.",
                    "Use --allow-empty only if you really need an empty commit.",
                ]));
        }
    }

    let sig = ctx.signature()?;
    let amend = opts.amend;
    let prev_summary = head_commit
        .as_ref()
        .map(|c| {
            let s = c.summary().unwrap_or("(no message)").to_string();
            format!("{} {}", short_oid(&c.id()), s)
        })
        .unwrap_or_default();
    let has_message_arg = !opts.messages.is_empty();
    let mut message = if has_message_arg {
        clean_message(ctx, &opts.messages.join("\n\n"))
    } else {
        String::new()
    };

    let hooks_enabled = ctx.cfg.workflow.run_hooks;
    let msg_path = ctx.git_dir.join("COMMIT_EDITMSG");
    // A configured editor (KIT_EDITOR, core.editor, $VISUAL/$EDITOR) can be
    // launched even when stdin is not a terminal; the automatic fallback
    // editor list is only used interactively.
    let interactive = (std::io::stdin().is_terminal() && std::io::stderr().is_terminal())
        || editor_configured(ctx);

    if message.is_empty() && !(amend && !interactive) && !interactive {
        return Err(KitError::usage(
            "A commit message is required when not running in an interactive terminal.",
        )
        .with_changed("Nothing was committed.")
        .with_hints(["Pass a message: kit commit -m \"Describe your change\"."]));
    }

    // pre-commit hook can reject before we open the editor for a message.
    if hooks_enabled && !opts.no_verify {
        run_hook(ctx, "pre-commit", &[], None, "Nothing was committed.")?;
    }

    // Build the final message (possibly through the editor + commit-msg hook).
    let need_editor = message.is_empty() && (!amend || interactive);
    let initial = if amend && message.is_empty() {
        let prev = head_commit
            .as_ref()
            .map(|c| c.message().unwrap_or("").to_string())
            .unwrap_or_default();
        // Start with previous message, then template comments below.
        if interactive {
            Some(prev)
        } else {
            message = clean_message(ctx, &prev);
            None
        }
    } else {
        None
    };

    if need_editor || !opts.messages.is_empty() || amend {
        let start = if let Some(text) = initial {
            format!(
                "{text}\n{}",
                template(
                    ctx,
                    &format!("On branch {}", ctx.head_label()),
                    amend,
                    &prev_summary
                )
            )
        } else if message.is_empty() {
            template(
                ctx,
                &format!("On branch {}", ctx.head_label()),
                amend,
                &prev_summary,
            )
        } else {
            format!(
                "{message}\n{}",
                template(
                    ctx,
                    &format!("On branch {}", ctx.head_label()),
                    amend,
                    &prev_summary
                )
            )
        };
        fs::write(&msg_path, &start)?;
        // prepare-commit-msg hook.
        if hooks_enabled {
            let mut args: Vec<String> = vec![msg_path.to_string_lossy().to_string()];
            if amend {
                if let Some(h) = &head_commit {
                    args.push("commit".into());
                    args.push(h.id().to_string());
                }
            } else if has_message_arg {
                args.push("message".into());
            }
            let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            run_hook(
                ctx,
                "prepare-commit-msg",
                &arg_refs,
                None,
                "Nothing was committed.",
            )?;
        }
        if need_editor {
            let current = fs::read_to_string(&msg_path).unwrap_or_else(|_| start.clone());
            // Do not pass the comment template to the editor as "content" when
            // a previous message exists: the file already contains both.
            edit_file(ctx, &msg_path, &current)?;
        }
        let edited = fs::read_to_string(&msg_path).unwrap_or_default();
        let cleaned = clean_message(ctx, &edited);
        if cleaned.is_empty() {
            return Err(
                KitError::safety("The commit message is empty; the commit was aborted.")
                    .with_changed("Nothing was committed.")
                    .with_hints([
                        "Run `kit commit` again and write a message describing the change.",
                    ]),
            );
        }
        if cleaned != message || message.is_empty() {
            message = cleaned;
        }
        if hooks_enabled && !opts.no_verify {
            let arg = msg_path.to_string_lossy().to_string();
            run_hook(ctx, "commit-msg", &[&arg], None, "Nothing was committed.")?;
            let after_hook = clean_message(ctx, &fs::read_to_string(&msg_path).unwrap_or_default());
            if after_hook.is_empty() {
                return Err(KitError::safety(
                    "The commit-msg hook left the commit message empty; the commit was aborted.",
                )
                .with_changed("Nothing was committed."));
            }
            message = after_hook;
        }
    }
    let message = clean_message(ctx, &message);
    if message.is_empty() {
        return Err(
            KitError::safety("The commit message is empty; the commit was aborted.")
                .with_changed("Nothing was committed."),
        );
    }

    // Author / committer signatures.
    let committer = sig.clone();
    let (author, parent_ids): (git2::Signature<'_>, Vec<Oid>) = if amend {
        let hc = head_commit.as_ref().unwrap();
        let author = if let Some(a) = &opts.author {
            let (name, email) = parse_author(a)?;
            now_signature(&name, &email)?
        } else {
            hc.author().to_owned()
        };
        (author, hc.parent_ids().collect())
    } else if let Some(a) = &opts.author {
        let (name, email) = parse_author(a)?;
        (
            now_signature(&name, &email)?,
            head_commit.iter().map(|c| c.id()).collect(),
        )
    } else {
        (sig.clone(), head_commit.iter().map(|c| c.id()).collect())
    };

    let mut parent_commits: Vec<Commit<'_>> = Vec::new();
    for pid in &parent_ids {
        parent_commits.push(repo.find_commit(*pid).kit("read parent commit")?);
    }
    let parent_refs: Vec<&Commit<'_>> = parent_commits.iter().collect();

    let signed = resolve_signing(ctx, opts.sign);
    let new_oid: Oid = if signed {
        let buf = repo
            .commit_create_buffer(&author, &committer, &message, &tree, &parent_refs)
            .kit("build commit")?;
        let content = String::from_utf8_lossy(&buf).to_string();
        let signature = gpg_sign(ctx, &content)?;
        let oid = repo
            .commit_signed(&content, &signature, None)
            .kit("store signed commit")?;
        update_head_ref(
            repo,
            oid,
            &format!(
                "commit{}: {}",
                if amend { " (amend)" } else { "" },
                first_line(&message)
            ),
        )?;
        oid
    } else if amend {
        // libgit2's commit(Some("HEAD"), …) refuses to move HEAD to a commit
        // whose first parent is not the current tip, so amended commits are
        // written first and then the branch (or detached HEAD) is moved.
        let oid = repo
            .commit(None, &author, &committer, &message, &tree, &parent_refs)
            .kit_with(
                "create commit",
                "The commit was not created; the index and working tree are unchanged.",
                &["Check repository permissions and run `kit doctor`."],
            )?;
        update_head_ref(
            repo,
            oid,
            &format!("commit (amend): {}", first_line(&message)),
        )?;
        oid
    } else {
        repo.commit(
            Some("HEAD"),
            &author,
            &committer,
            &message,
            &tree,
            &parent_refs,
        )
        .kit_with(
            "create commit",
            "The commit was not created; the index and working tree are unchanged.",
            &["Check repository permissions and run `kit doctor`."],
        )?
    };

    // post-commit hook (informational; a failure never undoes the commit).
    if hooks_enabled {
        if let Err(e) = run_hook(
            ctx,
            "post-commit",
            &[],
            None,
            "The commit was already created.",
        ) {
            ui.note(&format!("warning: {e}"));
        }
    }

    // Summarize the new commit against its first parent (or the empty tree).
    let new_commit = repo.find_commit(new_oid).kit("read new commit")?;
    let parent_for_diff = if parent_ids.is_empty() {
        None
    } else {
        Some(repo.find_commit(parent_ids[0]).kit("read parent commit")?)
    };
    let diff_out = diff::diff_commits(repo, parent_for_diff.as_ref(), &new_commit, &[], false, ui)?;

    let outcome = CommitOutcome {
        commit: new_oid.to_string(),
        short_id: short_oid(&new_oid),
        branch: ctx.current_branch(),
        summary: new_commit.summary().unwrap_or("").to_string(),
        parents: parent_ids.iter().map(|p| p.to_string()).collect(),
        amended: amend,
        signed,
        files_changed: diff_out.files_changed,
        insertions: diff_out.insertions,
        deletions: diff_out.deletions,
        root: parent_ids.is_empty(),
    };

    if ui.json {
        ui.print_json(&outcome)?;
    } else {
        let where_ = match &outcome.branch {
            Some(b) => format!("{} ", b),
            None => "detached HEAD ".to_string(),
        };
        let tags = format!(
            "{}{}",
            if outcome.root { " (root-commit)" } else { "" },
            if outcome.amended { " (amend)" } else { "" }
        );
        ui.say(&format!(
            "[{}{}] {} {}",
            where_,
            tags,
            ui.yellow(&outcome.short_id),
            outcome.summary
        ));
        ui.say(&format!(
            " {} file{} changed, {} insertion{}(+), {} deletion{}(-){}",
            outcome.files_changed,
            if outcome.files_changed == 1 { "" } else { "s" },
            outcome.insertions,
            if outcome.insertions == 1 { "" } else { "s" },
            outcome.deletions,
            if outcome.deletions == 1 { "" } else { "s" },
            if outcome.signed { " [signed]" } else { "" },
        ));
    }
    Ok(outcome)
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

/// Helper used by merge/revert/cherry-pick/rebase code to create a commit on
/// top of the current HEAD with an explicit set of parents.
#[allow(clippy::too_many_arguments)]
pub fn create_commit_with_parents(
    repo: &Repository,
    message: &str,
    author: &git2::Signature<'_>,
    committer: &git2::Signature<'_>,
    tree_id: Oid,
    parents: &[Oid],
    update_head: bool,
    reflog_msg: &str,
) -> Result<Oid> {
    let tree = repo.find_tree(tree_id).kit("read tree")?;
    let parent_commits: Vec<Commit<'_>> = parents
        .iter()
        .map(|p| repo.find_commit(*p).kit("read parent commit"))
        .collect::<Result<Vec<_>>>()?;
    let parent_refs: Vec<&Commit<'_>> = parent_commits.iter().collect();
    if update_head {
        repo.commit(
            Some("HEAD"),
            author,
            committer,
            message,
            &tree,
            &parent_refs,
        )
        .kit("create commit")
    } else {
        repo.commit(None, author, committer, message, &tree, &parent_refs)
            .kit("create commit")
    }
    .inspect(|_oid| {
        let _ = reflog_msg;
    })
}
