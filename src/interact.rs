//! Interactive helpers: confirmation prompts, editor selection and Git hooks.

use crate::ctx::Ctx;
use crate::term::Ui;
use kit_core::error::{KitError, Result};
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Ask for explicit confirmation before a destructive action.
///
/// Non-interactive invocations must pass `yes = true` (the `--yes` flag);
/// otherwise the operation is refused without changing anything.
pub fn confirm(_ui: &Ui, yes: bool, prompt: &str) -> Result<()> {
    if yes {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(
            KitError::safety(format!("This action needs confirmation: {prompt}"))
                .with_changed("Nothing was changed.")
                .with_hints([
                    "Re-run the command with --yes if you are sure.",
                    "In scripts and CI, --yes is required for destructive operations.",
                ]),
        );
    }
    eprint!("{prompt} [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| KitError::generic(format!("Could not read your answer: {e}")))?;
    let answer = line.trim().to_ascii_lowercase();
    if answer == "y" || answer == "yes" {
        Ok(())
    } else {
        Err(KitError::cancelled())
    }
}

/// Split a configured editor command into program and arguments, honouring
/// simple single/double quotes.
fn split_command(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '\'' | '"' => quote = Some(c),
                c if c.is_whitespace() => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                }
                _ => cur.push(c),
            },
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn command_exists(program: &str) -> bool {
    let p = Path::new(program);
    if p.components().count() > 1 {
        return p.is_file();
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(program);
            if cand.is_file() {
                return true;
            }
        }
    }
    false
}

/// True when the user has explicitly chosen an editor (configuration or
/// $VISUAL/$EDITOR), as opposed to only the automatic fallback list.
pub fn editor_configured(ctx: &Ctx) -> bool {
    if ctx
        .cfg
        .core
        .editor
        .as_ref()
        .map(|e| !e.trim().is_empty())
        .unwrap_or(false)
    {
        return true;
    }
    if let Ok(cfg) = ctx.repo.config() {
        if cfg
            .get_string("core.editor")
            .map(|e| !e.trim().is_empty())
            .unwrap_or(false)
        {
            return true;
        }
    }
    ["VISUAL", "EDITOR"].iter().any(|v| {
        std::env::var(v)
            .map(|e| !e.trim().is_empty())
            .unwrap_or(false)
    })
}

/// Choose the editor: kit config → Git `core.editor` → $VISUAL → $EDITOR →
/// first available of nano, vim, vi, notepad.
pub fn resolve_editor(ctx: &Ctx) -> Result<Vec<String>> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(e) = &ctx.cfg.core.editor {
        if !e.trim().is_empty() {
            candidates.push(e.clone());
        }
    }
    if let Ok(cfg) = ctx.repo.config() {
        if let Ok(e) = cfg.get_string("core.editor") {
            if !e.trim().is_empty() {
                candidates.push(e);
            }
        }
    }
    for var in ["VISUAL", "EDITOR"] {
        if let Ok(e) = std::env::var(var) {
            if !e.trim().is_empty() {
                candidates.push(e);
            }
        }
    }
    for e in ["nano", "vim", "vi", "notepad"] {
        candidates.push(e.to_string());
    }
    for cand in candidates {
        let parts = split_command(&cand);
        if let Some(prog) = parts.first() {
            if command_exists(prog) {
                return Ok(parts);
            }
        }
    }
    Err(
        KitError::safety("No text editor was found to write your commit message.")
            .with_changed("Nothing was committed.")
            .with_hints([
                "Pass the message directly: kit commit -m \"Your message\"",
                "Or configure one: kit config set core.editor \"nano\"",
                "Or set the EDITOR environment variable.",
            ]),
    )
}

/// Write `initial` to the commit message file and open the configured editor.
pub fn edit_file(ctx: &Ctx, path: &Path, initial: &str) -> Result<()> {
    let editor = resolve_editor(ctx)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, initial)?;
    let mut cmd = Command::new(&editor[0]);
    cmd.args(&editor[1..]).arg(path);
    let status = cmd.status().map_err(|e| {
        KitError::generic(format!("Could not start editor '{}': {e}", editor[0])).with_hints([
            "Check that the editor exists, or pass the commit message with -m.",
            "Set a different one with: kit config set core.editor \"nano\"",
        ])
    })?;
    if !status.success() {
        return Err(KitError::cancelled().with_changed("Nothing was committed."));
    }
    Ok(())
}

/// Strip comment lines (default `#`, or Git's `core.commentChar`) and
/// normalize trailing whitespace of an edited message.
pub fn clean_message(ctx: &Ctx, raw: &str) -> String {
    let comment = ctx
        .repo
        .config()
        .ok()
        .and_then(|c| c.get_string("core.commentChar").ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "#".to_string());
    let mut lines: Vec<&str> = raw
        .lines()
        .filter(|l| !l.trim_start().starts_with(&comment))
        .collect();
    // Drop leading and trailing blank lines, collapse runs of 3+ blank lines.
    while lines.first().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.remove(0);
    }
    while lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.pop();
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut blanks = 0;
    for l in lines {
        let trimmed = l.trim_end();
        if trimmed.is_empty() {
            blanks += 1;
            if blanks > 2 {
                continue;
            }
        } else {
            blanks = 0;
        }
        out.push(trimmed.to_string());
    }
    out.join("\n").trim_end().to_string()
}

/// Directory containing hooks: `core.hooksPath` if set, else `<gitdir>/hooks`.
pub fn hooks_dir(ctx: &Ctx) -> PathBuf {
    if let Ok(cfg) = ctx.repo.config() {
        if let Ok(p) = cfg.get_string("core.hooksPath") {
            if !p.trim().is_empty() {
                let pb = PathBuf::from(p);
                if pb.is_absolute() {
                    return pb;
                }
                return ctx.root.join(pb);
            }
        }
    }
    // Use the common dir for linked worktrees when available.
    let common = ctx.repo.commondir().to_path_buf();
    common.join("hooks")
}

/// Public wrapper used by diagnostics.
pub fn is_executable_file(path: &Path) -> bool {
    path.is_file() && is_executable(path)
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Run a Git hook if it exists and is executable. Returns `Ok(())` when the
/// hook is missing or succeeds; returns a Safety error (nothing changed) when
/// the hook fails.
pub fn run_hook(
    ctx: &Ctx,
    name: &str,
    args: &[&str],
    stdin_data: Option<&str>,
    what: &str,
) -> Result<()> {
    let hook = hooks_dir(ctx).join(name);
    if !hook.exists() || !is_executable(&hook) {
        return Ok(());
    }
    let mut cmd = Command::new(&hook);
    cmd.args(args)
        .current_dir(&ctx.root)
        .env("GIT_DIR", &ctx.git_dir)
        .env("GIT_WORK_TREE", &ctx.root)
        .env("GIT_INDEX_FILE", ctx.git_dir.join("index"));
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().map_err(|e| {
        KitError::safety(format!(
            "Could not run {name} hook ({}): {e}",
            hook.display()
        ))
        .with_changed(what.to_string())
    })?;
    if let Some(data) = stdin_data {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data.as_bytes());
        }
    }
    let status = child.wait().map_err(|e| {
        KitError::safety(format!("Failed while waiting for {name} hook: {e}"))
            .with_changed(what.to_string())
    })?;
    if !status.success() {
        let code = status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".into());
        return Err(KitError::safety(format!(
            "The {name} hook failed (exit {code})."
        ))
        .with_changed(what.to_string())
        .with_hints([
            format!("Fix the problem reported by the hook ({}), then retry.", hook.display()),
            "Hooks are in .git/hooks (or core.hooksPath). Use --no-verify to skip pre-commit/commit-msg hooks.".into(),
        ]));
    }
    Ok(())
}
