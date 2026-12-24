//! Linked worktrees, hooks, configuration, ignore rules, doctor and the
//! scripting contract (JSON output and stable exit codes).

mod common;

use common::{parse_json, Env};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn write_hook(env: &Env, name: &str, body: &str) {
    let dir = env.repo.join(".git/hooks");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn sh(path: &Path) -> String {
    path.to_str().unwrap().replace('\'', "'\\''")
}

#[test]
fn worktree_add_list_lock_unlock_remove_and_new_branch() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "base\n");
    env.commit_all("base");
    env.ok(&["branch", "existing"]);

    let wt1 = env.root.path().join("wt-one");
    let out = env.ok(&["worktree", "add", wt1.to_str().unwrap()]);
    assert!(out.contains("wt-one"), "{out}");
    assert!(wt1.join("a.txt").is_file());
    // The new branch is named after the folder and is checked out there.
    let head = env.git_in(&wt1, &["symbolic-ref", "--short", "HEAD"]);
    assert!(
        head.status.success(),
        "{}",
        String::from_utf8_lossy(&head.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "wt-one");
    let git_wt = env.git(&["worktree", "list", "--porcelain"]);
    assert!(git_wt.contains(wt1.to_str().unwrap()), "{git_wt}");

    let list = parse_json(&env.ok(&["worktree", "list", "--json"]));
    let items = list["worktrees"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{list}");
    assert_eq!(items[0]["branch"], "main");
    assert!(items.iter().any(|w| w["branch"] == "wt-one"));

    // Work committed in the linked worktree is independent of main.
    env.write_in(&wt1, "wt.txt", "from worktree\n");
    let out = env.kit_in(&wt1, &["add", "wt.txt"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = env.kit_in(&wt1, &["commit", "-m", "worktree commit"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!env.path("wt.txt").exists());
    assert_eq!(
        env.git(&["log", "-1", "--format=%s", "wt-one"]).trim(),
        "worktree commit"
    );
    // Main is still where it was.
    assert_eq!(
        env.git(&["log", "-1", "--format=%s", "main"]).trim(),
        "base"
    );

    // Lock, unlock, remove by folder name.
    env.ok(&["worktree", "lock", "wt-one", "--reason", "testing"]);
    let git_wt = env.git(&["worktree", "list", "--porcelain"]);
    assert!(git_wt.contains("locked"), "{git_wt}");
    // Removing a locked worktree needs --force and confirmation.
    let out = env.kit(&["worktree", "remove", "wt-one", "--yes"]);
    assert!(
        !out.status.success(),
        "locked worktree must not be removed without --force"
    );
    assert!(wt1.exists());
    env.ok(&["worktree", "unlock", "wt-one"]);
    env.ok(&["worktree", "remove", "wt-one", "--yes"]);
    assert!(!wt1.exists());
    assert!(!env.git(&["worktree", "list"]).contains("wt-one"));

    // Existing local branch in another worktree.
    let wt2 = env.root.path().join("wt-two");
    env.ok(&["worktree", "add", wt2.to_str().unwrap(), "existing"]);
    let head = env.git_in(&wt2, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "existing");
    env.ok(&["worktree", "remove", "wt-two", "--yes"]);
    assert!(!wt2.exists());

    // Explicit -b new branch from a start point.
    let wt3 = env.root.path().join("wt-three");
    env.ok(&[
        "worktree",
        "add",
        "-b",
        "fresh",
        wt3.to_str().unwrap(),
        "main",
    ]);
    let head = env.git_in(&wt3, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "fresh");
    assert!(wt3.join("a.txt").is_file());
    env.ok(&["worktree", "remove", "wt-three", "--yes"]);
    assert!(!wt3.exists());

    // Missing worktree removal reports NotFound.
    let out = env.kit(&["worktree", "remove", "does-not-exist", "--yes"]);
    assert_eq!(out.status.code(), Some(9));
}

#[test]
fn hooks_run_in_order_and_can_block_commits_and_pushes() {
    let env = Env::new();
    env.bare_remote("origin", "main");
    env.init_repo();
    env.write("a.txt", "one\n");
    env.commit_all("base");

    let log = env.root.path().join("hook.log");
    let l = sh(&log);
    write_hook(
        &env,
        "pre-commit",
        &format!("echo pre-commit >> '{l}'\nif [ -f '{}/block-pre-commit' ]; then echo blocked >&2; exit 1; fi\nexit 0", sh(&env.repo)),
    );
    write_hook(
        &env,
        "prepare-commit-msg",
        &format!("echo \"prepare-commit-msg:$2\" >> '{l}'"),
    );
    write_hook(
        &env,
        "commit-msg",
        &format!(
            "echo commit-msg >> '{l}'\nif [ -f '{}/block-commit-msg' ]; then echo bad-msg >&2; exit 1; fi\nprintf '\\nSigned-off-by: Hook <hook@example.com>\\n' >> \"$1\"",
            sh(&env.repo)
        ),
    );
    write_hook(&env, "post-commit", &format!("echo post-commit >> '{l}'"));

    env.write("a.txt", "two\n");
    env.ok(&["add", "a.txt"]);

    // pre-commit failure blocks the commit and keeps the index intact.
    std::fs::write(env.repo.join("block-pre-commit"), "1").unwrap();
    let (_, err) = env.fail_code(&["commit", "-m", "blocked by pre-commit"], 8);
    assert!(err.contains("pre-commit"), "{err}");
    assert_eq!(env.git(&["log", "-1", "--format=%s"]).trim(), "base");
    assert_eq!(
        env.git(&["diff", "--cached", "--name-only"]).trim(),
        "a.txt"
    );
    let contents = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(contents.contains("pre-commit"), "{contents}");
    assert!(!contents.contains("post-commit"), "{contents}");
    std::fs::remove_file(env.repo.join("block-pre-commit")).unwrap();
    std::fs::write(&log, "").unwrap();

    // commit-msg failure also blocks without losing staged changes.
    std::fs::write(env.repo.join("block-commit-msg"), "1").unwrap();
    let (_, err) = env.fail_code(&["commit", "-m", "blocked by commit-msg"], 8);
    assert!(
        err.contains("commit-msg") || err.contains("bad-msg"),
        "{err}"
    );
    assert_eq!(env.git(&["log", "-1", "--format=%s"]).trim(), "base");
    std::fs::remove_file(env.repo.join("block-commit-msg")).unwrap();
    std::fs::write(&log, "").unwrap();

    // Now the commit succeeds, hooks run in order, and commit-msg appends trailer.
    env.ok(&["commit", "-m", "hooked commit"]);
    let contents = std::fs::read_to_string(&log).unwrap();
    let pos = |needle: &str| {
        contents
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle} in {contents}"))
    };
    assert!(
        pos("pre-commit") < pos("prepare-commit-msg:message"),
        "{contents}"
    );
    assert!(
        pos("prepare-commit-msg:message") < pos("commit-msg"),
        "{contents}"
    );
    assert!(pos("commit-msg") < pos("post-commit"), "{contents}");
    let body = env.git(&["log", "-1", "--format=%B"]);
    assert!(body.contains("hooked commit"), "{body}");
    assert!(
        body.contains("Signed-off-by: Hook <hook@example.com>"),
        "{body}"
    );

    // --no-verify skips pre-commit and commit-msg (matching Git), while
    // prepare-commit-msg and post-commit still run.
    std::fs::write(&log, "").unwrap();
    env.write("a.txt", "three\n");
    env.ok(&["add", "a.txt"]);
    env.ok(&["commit", "--no-verify", "-m", "no verify"]);
    let contents = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = contents.lines().collect();
    assert!(
        !lines.contains(&"pre-commit"),
        "--no-verify must skip pre-commit: {contents}"
    );
    assert!(
        !lines.contains(&"commit-msg"),
        "--no-verify must skip commit-msg: {contents}"
    );
    assert!(lines.contains(&"prepare-commit-msg:message"), "{contents}");
    assert!(lines.contains(&"post-commit"), "{contents}");
    let body = env.git(&["log", "-1", "--format=%B"]);
    assert!(!body.contains("Signed-off-by"), "{body}");

    // pre-push failure blocks the push; success logs remote name and URL.
    let bare = env.root.path().join("origin.git");
    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    write_hook(
        &env,
        "pre-push",
        &format!(
            "echo \"pre-push:$1:$2\" >> '{l}'\nif [ -f '{}/block-pre-push' ]; then exit 1; fi\nexit 0",
            sh(&env.repo)
        ),
    );
    std::fs::write(env.repo.join("block-pre-push"), "1").unwrap();
    let (_, err) = env.fail_code(&["push", "-u", "origin", "main"], 8);
    assert!(
        err.to_lowercase().contains("pre-push") || err.contains("Nothing was pushed"),
        "{err}"
    );
    let out = env.git_in(&bare, &["rev-parse", "--verify", "refs/heads/main"]);
    assert!(
        !out.status.success(),
        "failed pre-push must not update remote"
    );
    std::fs::remove_file(env.repo.join("block-pre-push")).unwrap();
    env.ok(&["push", "-u", "origin", "main"]);
    let contents = std::fs::read_to_string(&log).unwrap();
    assert!(
        contents.contains(&format!("pre-push:origin:{}", bare.to_str().unwrap())),
        "{contents}"
    );
    let bare_log = env.git_in(&bare, &["log", "-1", "--format=%s", "main"]);
    assert!(!String::from_utf8_lossy(&bare_log.stdout).trim().is_empty());

    // pre-merge-commit can block a merge; post-merge runs afterwards.
    env.ok(&["switch", "-c", "topic"]);
    env.write("topic.txt", "topic\n");
    env.commit_all("topic commit");
    env.ok(&["switch", "main"]);
    write_hook(
        &env,
        "pre-merge-commit",
        &format!(
            "echo pre-merge-commit >> '{l}'\nif [ -f '{}/block-merge' ]; then exit 1; fi\nexit 0",
            sh(&env.repo)
        ),
    );
    write_hook(
        &env,
        "post-merge",
        &format!("echo \"post-merge:$1\" >> '{l}'"),
    );
    std::fs::write(&log, "").unwrap();
    std::fs::write(env.repo.join("block-merge"), "1").unwrap();
    let out = env.kit(&["merge", "--no-ff", "topic"]);
    assert!(
        !out.status.success(),
        "pre-merge-commit failure must block merge"
    );
    // The merge stays paused; finish it with --continue after removing blocker.
    std::fs::remove_file(env.repo.join("block-merge")).unwrap();
    env.ok(&["merge", "--continue"]);
    let contents = std::fs::read_to_string(&log).unwrap();
    assert!(contents.contains("pre-merge-commit"), "{contents}");
    assert!(contents.contains("post-merge"), "{contents}");
    assert!(env.path("topic.txt").exists());
    assert_eq!(
        env.git(&["rev-list", "--parents", "-n", "1", "HEAD"])
            .split_whitespace()
            .count(),
        3
    );
}

#[test]
fn config_layers_global_local_env_and_git_routing() {
    let env = Env::new();
    env.init_repo();

    let list = env.ok(&["config", "list"]);
    assert!(list.contains("ui.theme"), "{list}");
    assert!(list.contains("workflow.default_pull_strategy"), "{list}");
    assert_eq!(env.ok(&["config", "get", "user.name"]).trim(), "Kit Tester");
    assert_eq!(
        env.ok(&["config", "get", "workflow.default_pull_strategy"])
            .trim(),
        "ff-only"
    );

    // Local kit setting.
    env.ok(&["config", "set", "ui.theme", "light"]);
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "light");
    let local = env.repo.join(".kit/config.toml");
    assert!(std::fs::read_to_string(&local).unwrap().contains("light"));
    env.ok(&["config", "unset", "ui.theme"]);
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "dark");

    // Boolean settings must be stored as TOML booleans, even on the first write.
    env.ok(&["config", "set", "ui.mouse", "false"]);
    let raw = std::fs::read_to_string(&local).unwrap();
    assert!(raw.contains("mouse = false"), "{raw}");
    assert!(!raw.contains("mouse = \"false\""), "{raw}");
    assert_eq!(env.ok(&["config", "get", "ui.mouse"]).trim(), "false");
    env.ok(&["config", "set", "ui.mouse", "true"]);
    assert_eq!(env.ok(&["config", "get", "ui.mouse"]).trim(), "true");

    // Invalid values are rejected with a usage error (exit 2) and not written.
    let out = env.kit(&["config", "set", "ui.theme", "neon"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "dark");
    let out = env.kit(&["config", "set", "workflow.default_pull_strategy", "yolo"]);
    assert_eq!(out.status.code(), Some(2));

    // Unknown kit keys are rejected; Git keys are routed to Git config.
    let out = env.kit(&["config", "set", "nonsense.key", "x"]);
    assert_eq!(out.status.code(), Some(2));
    env.ok(&["config", "set", "user.signingkey", "ABC123"]);
    assert_eq!(
        env.git(&["config", "--get", "user.signingkey"]).trim(),
        "ABC123"
    );
    env.ok(&["config", "set", "--git", "kit.testkey", "hello"]);
    assert_eq!(env.git(&["config", "--get", "kit.testkey"]).trim(), "hello");
    env.ok(&["config", "unset", "--git", "kit.testkey"]);
    assert!(!env
        .git_in(&env.repo, &["config", "--get", "kit.testkey"])
        .status
        .success());

    // JSON get/list.
    let got = parse_json(&env.ok(&["config", "get", "user.name", "--json"]));
    assert_eq!(got["value"], "Kit Tester");

    // Global kit config: written under the isolated HOME and inherited by
    // newly initialized repositories (unless overridden by env).
    env.ok(&["config", "set", "--global", "ui.theme", "plain"]);
    let global_file = env.home.path().join(".config/kit/config.toml");
    assert!(
        global_file.is_file(),
        "global config not written at {}",
        global_file.display()
    );
    assert!(std::fs::read_to_string(&global_file)
        .unwrap()
        .contains("plain"));
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "plain");

    env.ok(&["config", "set", "--global", "core.default_branch", "trunk"]);
    let fresh = env.root.path().join("global-default");
    std::fs::create_dir_all(&fresh).unwrap();
    let out = env.kit_in(&fresh, &["init"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let branch = Command::new("git")
        .args(["symbolic-ref", "--short", "HEAD"])
        .current_dir(&fresh)
        .env("HOME", env.home.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "trunk");

    // Environment variable overrides win over configured values.
    let out = env.kit_env(&["config", "get", "ui.theme"], &[("KIT_THEME", "light")]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "light");

    // KIT_DEFAULT_BRANCH overrides for init.
    let env_branch = env.root.path().join("env-default");
    std::fs::create_dir_all(&env_branch).unwrap();
    let out = env.kit_in_env(&env_branch, &["init"], &[("KIT_DEFAULT_BRANCH", "fromenv")]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let branch = Command::new("git")
        .args(["symbolic-ref", "--short", "HEAD"])
        .current_dir(&env_branch)
        .env("HOME", env.home.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "fromenv");

    // KIT_CONFIG_FILE redirects the global config file.
    let custom = env.root.path().join("custom.toml");
    std::fs::write(&custom, "[ui]\ntheme = \"plain\"\n").unwrap();
    let out = env.kit_env(
        &["config", "get", "ui.theme"],
        &[("KIT_CONFIG_FILE", custom.to_str().unwrap())],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "plain");

    // A broken local config is reported as a usage error, never silently
    // replaced by defaults/global values.
    std::fs::write(&local, "[ui]\nmouse = \"not-a-bool\"\n").unwrap();
    let out = env.kit(&["config", "get", "ui.mouse"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn ignore_adds_checks_and_removes_patterns() {
    let env = Env::new();
    env.init_repo();
    env.write("src/main.rs", "fn main() {}\n");
    env.commit_all("base");

    env.ok(&["ignore", "target/", "*.log"]);
    let ignore = env.read(".gitignore");
    assert!(ignore.contains("target/"), "{ignore}");
    assert!(ignore.contains("*.log"), "{ignore}");
    assert!(env.git(&["status", "--porcelain"]).contains(".gitignore"));

    env.write("target/debug/app", "binary\n");
    env.write("debug.log", "log\n");
    env.write("notes.txt", "keep me\n");
    let status = parse_json(&env.ok(&["status", "--json"]));
    let paths: Vec<String> = status["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_string())
        .collect();
    assert!(paths.contains(&"notes.txt".to_string()), "{paths:?}");
    assert!(!paths.iter().any(|p| p.starts_with("target/")), "{paths:?}");
    assert!(!paths.iter().any(|p| p == "debug.log"), "{paths:?}");

    let check = env.ok(&["ignore", "--check", "debug.log"]);
    assert!(check.to_lowercase().contains("ignored"), "{check}");
    let check = env.ok(&["ignore", "--check", "src/main.rs"]);
    assert!(check.to_lowercase().contains("not ignored"), "{check}");

    env.ok(&["ignore", "--remove", "--yes", "*.log"]);
    let ignore = env.read(".gitignore");
    assert!(!ignore.contains("*.log"), "{ignore}");
    assert!(ignore.contains("target/"), "{ignore}");
    let status = parse_json(&env.ok(&["status", "--json"]));
    assert!(status["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["path"] == "debug.log"));
}

#[test]
fn doctor_reports_repository_health_as_text_and_json() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "a\n");
    env.commit_all("base");

    let json = parse_json(&env.ok(&["doctor", "--json"]));
    assert_eq!(json["ok"], true, "{json}");
    assert_eq!(json["version"], "1.0.0");
    assert!(!json["checks"].as_array().unwrap().is_empty());
    assert_eq!(json["repository"]["branch"], "main");
    assert_eq!(json["repository"]["unborn"], false);

    let text = env.ok(&["doctor"]);
    assert!(
        text.to_lowercase().contains("ok") || text.to_lowercase().contains("healthy"),
        "{text}"
    );
    assert!(text.contains("a.txt") || text.contains("repository") || text.len() > 20);

    // A conflicted index is reported, not hidden.
    env.ok(&["switch", "-c", "other"]);
    env.write("a.txt", "other\n");
    env.commit_all("other");
    env.ok(&["switch", "main"]);
    env.write("a.txt", "main\n");
    env.commit_all("main");
    env.fail_code(&["merge", "other"], 4);
    let json = parse_json(&env.ok(&["doctor", "--json"]));
    assert_eq!(json["repository"]["state"], "merge", "{json}");
    // A paused conflict is reported as a warning (not a hard failure).
    let checks = json["checks"].as_array().unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c["status"] == "warn" && c["id"] == "state"),
        "{json}"
    );
    assert!(
        checks
            .iter()
            .any(|c| c["status"] == "warn" && c["id"] == "index"),
        "{json}"
    );
    let text = env.ok(&["doctor"]);
    assert!(text.to_lowercase().contains("warning"), "{text}");
}

#[test]
fn scripting_contract_json_and_exit_codes() {
    let env = Env::new();
    // Not a repository: exit 3, and --json emits a machine-readable error.
    let nonrepo = env.root.path().join("not-a-repo");
    std::fs::create_dir_all(&nonrepo).unwrap();
    let out = env.kit_in(&nonrepo, &["status"]);
    assert_eq!(out.status.code(), Some(3));
    let out = env.kit_in(&nonrepo, &["status", "--json"]);
    assert_eq!(out.status.code(), Some(3));
    // JSON errors are written to stderr so stdout stays clean for data.
    assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
    let json = parse_json(&String::from_utf8_lossy(&out.stderr));
    assert_eq!(json["ok"], false, "{json}");
    assert_eq!(json["error"]["exit_code"], 3, "{json}");
    assert!(
        !json["error"]["kind"].as_str().unwrap().is_empty(),
        "{json}"
    );

    env.init_repo();
    env.write("a.txt", "a\n");
    env.commit_all("base");

    // Usage errors: unknown flag / unknown command / bad arguments → 2.
    assert_eq!(env.kit(&["--definitely-not-a-flag"]).status.code(), Some(2));
    assert_eq!(env.kit(&["frobnicate"]).status.code(), Some(2));
    assert_eq!(env.kit(&["log", "--bogus-flag"]).status.code(), Some(2));

    // Missing path → 9.
    let out = env.kit(&["add", "no-such-file.txt"]);
    assert_eq!(out.status.code(), Some(9));

    // Safety (unconfirmed destructive action in non-interactive run) → 8.
    env.write("a.txt", "dirty\n");
    let out = env.kit(&["restore", "a.txt"]);
    assert_eq!(out.status.code(), Some(8));
    assert_eq!(env.read("a.txt"), "dirty\n");

    // Quiet suppresses normal output but not errors; JSON is stable.
    let out = env.kit(&["status", "-q"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).trim().is_empty());

    let status = parse_json(&env.ok(&["status", "--json", "-q"]));
    assert_eq!(status["branch"], "main");
    assert_eq!(status["clean"], false);

    // --color never emits no ANSI escapes even for diff output.
    let diff = env.ok(&["--color", "never", "diff"]);
    assert!(!diff.contains('\x1b'), "{diff:?}");
    let diff_plain = env.ok(&["diff"]);
    assert!(
        !diff_plain.contains('\x1b'),
        "non-tty output should not be colored: {diff_plain:?}"
    );

    // Exit code table documented by `kit help errors`? At minimum the help
    // overview mentions exit codes.
    let help = env.ok(&["help"]);
    assert!(help.to_lowercase().contains("exit codes"), "{help}");
}
