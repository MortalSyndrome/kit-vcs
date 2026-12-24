//! Remotes, cloning, fetch, pull, push, sync and publish against local bare
//! repositories. Real Git reads the resulting repositories.

mod common;

use common::{parse_json, Env};
use std::path::Path;

fn git_in(env: &Env, cwd: &Path, args: &[&str]) -> String {
    let out = env.git_in(cwd, args);
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn kit_in_ok(env: &Env, cwd: &Path, args: &[&str]) -> String {
    let out = env.kit_in(cwd, args);
    assert!(
        out.status.success(),
        "kit {:?} failed (exit {:?})\nstdout:\n{}\nstderr:\n{}",
        args,
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn remote_management_add_list_set_url_rename_remove() {
    let env = Env::new();
    env.init_repo();
    env.seed_commit();

    let out = env.ok(&["remote"]);
    assert!(out.contains("No remotes"), "{out}");

    let out = env.ok(&[
        "remote",
        "add",
        "origin",
        "https://example.invalid/repo.git",
    ]);
    assert!(out.contains("origin"), "{out}");
    assert_eq!(
        env.git(&["config", "--get", "remote.origin.url"]).trim(),
        "https://example.invalid/repo.git"
    );

    let list = parse_json(&env.ok(&["remote", "--json"]));
    assert_eq!(list["remotes"].as_array().unwrap().len(), 1);
    assert_eq!(list["remotes"][0]["name"], "origin");

    env.ok(&[
        "remote",
        "set-url",
        "origin",
        "ssh://git@example.invalid/repo.git",
    ]);
    assert_eq!(
        env.git(&["config", "--get", "remote.origin.url"]).trim(),
        "ssh://git@example.invalid/repo.git"
    );

    env.ok(&["remote", "rename", "origin", "upstream"]);
    assert_eq!(
        env.git(&["config", "--get", "remote.upstream.url"]).trim(),
        "ssh://git@example.invalid/repo.git"
    );
    assert!(!env
        .git_in(&env.repo, &["config", "--get", "remote.origin.url"])
        .status
        .success());
    let list = parse_json(&env.ok(&["remote", "--json"]));
    let names: Vec<&str> = list["remotes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["upstream"]);

    // Removing a remote needs --yes when not interactive.
    let out = env.kit(&["remote", "remove", "upstream"]);
    assert!(!out.status.success());
    env.ok(&["remote", "remove", "upstream", "--yes"]);
    let leftover = env.git_in(&env.repo, &["config", "--get-regexp", "^remote\\."]);
    assert!(String::from_utf8_lossy(&leftover.stdout).trim().is_empty());

    // Invalid URLs and missing remotes fail with usage / not found.
    let out = env.kit(&["remote", "add", "bad name", "https://x.invalid/r.git"]);
    assert!(!out.status.success());
    let out = env.kit(&["remote", "remove", "missing", "--yes"]);
    assert_eq!(out.status.code(), Some(9));
}

#[test]
fn publish_clone_push_fetch_pull_roundtrip() {
    let env = Env::new();
    let bare = env.bare_remote("origin", "main");
    env.init_repo();
    env.write("hello.txt", "hello\n");
    env.commit_all("first");

    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let published = env.ok(&["publish"]);
    assert!(
        published.contains("Pushed") || published.contains("publish"),
        "{published}"
    );
    assert!(git_in(&env, &bare, &["log", "--oneline", "--all"]).contains("first"));
    assert_eq!(
        env.git(&["config", "--get", "branch.main.remote"]).trim(),
        "origin"
    );
    assert_eq!(
        env.git(&["config", "--get", "branch.main.merge"]).trim(),
        "refs/heads/main"
    );
    let status = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(status["upstream"]["upstream"], "origin/main");
    assert_eq!(status["upstream"]["ahead"], 0);
    assert_eq!(status["upstream"]["behind"], 0);

    // Clone with kit, then verify with git.
    let d2 = env.clone_to(&bare, "clone2");
    assert_eq!(
        std::fs::read_to_string(d2.join("hello.txt")).unwrap(),
        "hello\n"
    );
    assert_eq!(
        git_in(&env, &d2, &["symbolic-ref", "--short", "HEAD"]).trim(),
        "main"
    );
    assert_eq!(git_in(&env, &d2, &["status", "--porcelain"]).trim(), "");
    assert_eq!(
        git_in(&env, &d2, &["log", "--oneline", "--all"])
            .lines()
            .count(),
        1
    );
    let out = kit_in_ok(&env, &d2, &["status"]);
    assert!(out.contains("origin/main"), "{out}");

    // New commit in clone2, push, then fetch + pull in the original repo.
    env.write_in(&d2, "hello.txt", "hello from clone2\n");
    kit_in_ok(&env, &d2, &["commit", "-a", "-m", "clone2 change"]);
    kit_in_ok(&env, &d2, &["push"]);

    let st = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(st["upstream"]["behind"], 0, "not fetched yet: {st}");
    let fetched = env.ok(&["fetch"]);
    assert!(fetched.contains("origin/main"), "{fetched}");
    let st = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(st["upstream"]["behind"], 1, "{st}");

    let pulled = env.ok(&["pull"]);
    assert!(
        pulled.to_lowercase().contains("fast-forward") || pulled.contains("updated"),
        "{pulled}"
    );
    assert_eq!(env.read("hello.txt"), "hello from clone2\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");

    // `send` is an alias for push; `update` is an alias for sync.
    env.write("hello.txt", "from original\n");
    env.commit_all("original change");
    let out = env.ok(&["send"]);
    assert!(out.contains("Pushed"), "{out}");
    assert!(git_in(&env, &bare, &["log", "-1", "--format=%s", "main"]).contains("original change"));
    let out = env.ok(&["update"]);
    assert!(!out.is_empty());

    // Fetch --all --prune --tags works with tags too.
    env.ok(&["tag", "v1.0.0"]);
    env.ok(&["push", "--tags"]);
    kit_in_ok(&env, &d2, &["fetch", "--all", "--prune", "--tags"]);
    assert!(git_in(&env, &d2, &["tag", "--list"]).contains("v1.0.0"));

    // `remote show` reports details.
    let show = env.ok(&["remote", "show", "origin"]);
    assert!(show.contains("fetch URL"), "{show}");
    assert!(show.contains(bare.to_str().unwrap()), "{show}");
}

#[test]
fn pull_defaults_to_ff_only_and_reports_divergence_safely() {
    let env = Env::new();
    let bare = env.bare_remote("origin", "main");
    env.init_repo();
    env.write("a.txt", "base\n");
    env.commit_all("base");
    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    env.ok(&["publish"]);
    let d2 = env.clone_to(&bare, "clone2");

    // Advance d2 and push.
    env.write_in(&d2, "b.txt", "from clone2\n");
    kit_in_ok(&env, &d2, &["add", "b.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "clone2 work"]);
    kit_in_ok(&env, &d2, &["push"]);

    // Advance main repo independently -> diverged.
    env.write("a.txt", "local work\n");
    env.commit_all("local work");
    let local_head = env.git(&["rev-parse", "HEAD"]).trim().to_string();
    let bare_head = git_in(&env, &bare, &["rev-parse", "refs/heads/main"])
        .trim()
        .to_string();

    // Default pull strategy is ff-only and refuses to merge automatically.
    let (_, err) = env.fail_code(&["pull"], 8);
    assert!(
        err.to_lowercase().contains("diverge") || err.to_lowercase().contains("fast-forward"),
        "{err}"
    );
    assert_eq!(env.git(&["rev-parse", "HEAD"]).trim(), local_head);
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    // sync must refuse the same way instead of force-pushing.
    let (_, err) = env.fail_code(&["sync"], 8);
    assert!(
        err.to_lowercase().contains("diverge") || err.to_lowercase().contains("fast-forward"),
        "{err}"
    );
    assert_eq!(
        git_in(&env, &bare, &["rev-parse", "refs/heads/main"]).trim(),
        bare_head
    );
    assert_eq!(env.git(&["rev-parse", "HEAD"]).trim(), local_head);

    // With --merge the same pull integrates cleanly.
    let out = env.ok(&["pull", "--merge"]);
    assert!(!out.is_empty());
    let parents = env.git(&["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3, "{parents}");
    assert_eq!(env.read("b.txt"), "from clone2\n");
    assert_eq!(env.read("a.txt"), "local work\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    env.ok(&["push"]);

    // Configured strategy: rebase. Diverge again and pull with --rebase.
    // clone2 catches up first, then both sides commit independently.
    kit_in_ok(&env, &d2, &["pull"]);
    env.ok(&["config", "set", "workflow.default_pull_strategy", "rebase"]);
    env.write_in(&d2, "c.txt", "from clone2 again\n");
    kit_in_ok(&env, &d2, &["add", "c.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "clone2 second"]);
    kit_in_ok(&env, &d2, &["push"]);
    env.write("d.txt", "local again\n");
    env.commit_all("local second");
    let out = env.ok(&["pull"]);
    assert!(!out.is_empty());
    assert_eq!(env.read("c.txt"), "from clone2 again\n");
    assert_eq!(env.read("d.txt"), "local again\n");
    // Linear history: no merge commit after rebasing.
    let parents = env.git(&["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        2,
        "rebase should be linear: {parents}"
    );
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    env.ok(&["push"]);

    // Environment override KIT_PULL_STRATEGY=ff-only wins over configuration.
    kit_in_ok(&env, &d2, &["pull"]);
    env.ok(&["config", "set", "workflow.default_pull_strategy", "merge"]);
    env.write_in(&d2, "e.txt", "e\n");
    kit_in_ok(&env, &d2, &["add", "e.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "clone2 third"]);
    kit_in_ok(&env, &d2, &["push"]);
    env.write("f.txt", "f\n");
    env.commit_all("local third");
    let out = env.kit_env(&["pull"], &[("KIT_PULL_STRATEGY", "ff-only")]);
    assert_eq!(
        out.status.code(),
        Some(8),
        "env override should force ff-only"
    );
}

#[test]
fn sync_integrates_and_pushes_without_force() {
    let env = Env::new();
    let bare = env.bare_remote("origin", "main");
    env.init_repo();
    env.write("a.txt", "base\n");
    env.commit_all("base");
    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    env.ok(&["publish"]);
    let d2 = env.clone_to(&bare, "clone2");

    // Local ahead → sync just pushes.
    env.write("local1.txt", "1\n");
    env.commit_all("local1");
    let out = env.ok(&["sync"]);
    assert!(out.contains("Pushed"), "{out}");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");

    // Behind only → sync fast-forwards then pushes (nothing to push).
    // clone2 must first catch up with the commit the original repo pushed.
    kit_in_ok(&env, &d2, &["pull"]);
    env.write_in(&d2, "remote1.txt", "r1\n");
    kit_in_ok(&env, &d2, &["add", "remote1.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "remote1"]);
    kit_in_ok(&env, &d2, &["push"]);
    let out = env.ok(&["sync"]);
    assert_eq!(env.read("remote1.txt"), "r1\n");
    assert!(!out.is_empty());
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");

    // Diverged with --merge → integrates then pushes.
    env.write_in(&d2, "remote2.txt", "r2\n");
    kit_in_ok(&env, &d2, &["add", "remote2.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "remote2"]);
    kit_in_ok(&env, &d2, &["push"]);
    env.write("local2.txt", "l2\n");
    env.commit_all("local2");
    let out = env.ok(&["sync", "--merge"]);
    assert!(!out.is_empty());
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    let bare_head = git_in(&env, &bare, &["rev-parse", "refs/heads/main"])
        .trim()
        .to_string();
    assert_eq!(bare_head, env.git(&["rev-parse", "HEAD"]).trim());
    // Both sides' work is present on the remote.
    let bare_log = git_in(&env, &bare, &["log", "--oneline", "main"]);
    assert!(bare_log.contains("remote2"), "{bare_log}");
    assert!(bare_log.contains("local2"), "{bare_log}");
}

#[test]
fn push_never_forces_and_reports_rejected_non_fast_forward() {
    let env = Env::new();
    let bare = env.bare_remote("origin", "main");
    env.init_repo();
    env.write("a.txt", "base\n");
    env.commit_all("base");
    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let out = env.ok(&["push", "-u", "origin", "main"]);
    assert!(out.contains("tracks") || out.contains("Pushed"), "{out}");
    assert_eq!(
        env.git(&["config", "--get", "branch.main.remote"]).trim(),
        "origin"
    );
    assert_eq!(
        env.git(&["config", "--get", "branch.main.merge"]).trim(),
        "refs/heads/main"
    );

    // Rewind local main (simulating rewritten local history) and try to push.
    env.git(&["reset", "--hard", "HEAD~0"]);
    env.git(&["commit", "--allow-empty", "-m", "local only"]);

    let d2 = env.clone_to(&bare, "clone2");
    env.write_in(&d2, "remote.txt", "remote\n");
    kit_in_ok(&env, &d2, &["add", "remote.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "remote commit"]);
    kit_in_ok(&env, &d2, &["push"]);
    let remote_head = git_in(&env, &bare, &["rev-parse", "refs/heads/main"])
        .trim()
        .to_string();

    // Local still has a different commit based on the old tip: non-ff push rejected.
    let (_, err) = env.fail_code(&["push"], 8);
    assert!(
        err.to_lowercase().contains("remote") || err.to_lowercase().contains("reject"),
        "{err}"
    );
    assert_eq!(
        git_in(&env, &bare, &["rev-parse", "refs/heads/main"]).trim(),
        remote_head
    );
    // Force-push syntax is not a thing in kit.
    let out = env.kit(&["push", "--force"]);
    assert_eq!(out.status.code(), Some(2), "no --force flag exists");
}

#[test]
fn status_reports_ahead_behind_and_diverged() {
    let env = Env::new();
    let bare = env.bare_remote("origin", "main");
    env.init_repo();
    env.write("a.txt", "base\n");
    env.commit_all("base");
    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    env.ok(&["publish"]);
    let d2 = env.clone_to(&bare, "clone2");

    env.write("a.txt", "local ahead\n");
    env.commit_all("local ahead");
    let st = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(st["upstream"]["ahead"], 1);
    assert_eq!(st["upstream"]["behind"], 0);

    env.write_in(&d2, "b.txt", "remote ahead\n");
    kit_in_ok(&env, &d2, &["add", "b.txt"]);
    kit_in_ok(&env, &d2, &["commit", "-m", "remote ahead"]);
    kit_in_ok(&env, &d2, &["push"]);
    env.ok(&["fetch"]);
    let st = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(st["upstream"]["ahead"], 1);
    assert_eq!(st["upstream"]["behind"], 1);
    let branch = parse_json(&env.ok(&["branch", "--json"]));
    let main = branch["branches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "main")
        .unwrap()
        .clone();
    assert_eq!(main["ahead"], 1);
    assert_eq!(main["behind"], 1);
}

#[test]
fn clone_recovers_when_remote_head_points_to_missing_branch() {
    let env = Env::new();
    // Bare remote whose HEAD points at "master" (git's default), while the
    // published work lives on "main".
    let bare = env.bare_remote("legacy", "master");
    env.init_repo();
    env.write("a.txt", "a\n");
    env.commit_all("first");
    env.ok(&["remote", "add", "origin", bare.to_str().unwrap()]);
    env.ok(&["publish"]);

    let d2 = env.clone_to(&bare, "clone-main");
    assert_eq!(
        git_in(&env, &d2, &["symbolic-ref", "--short", "HEAD"]).trim(),
        "main"
    );
    assert_eq!(std::fs::read_to_string(d2.join("a.txt")).unwrap(), "a\n");
    assert_eq!(
        git_in(&env, &d2, &["log", "-1", "--format=%s"]).trim(),
        "first"
    );
    assert_eq!(git_in(&env, &d2, &["status", "--porcelain"]).trim(), "");
}

#[test]
fn clone_empty_bare_repository_is_usable() {
    let env = Env::new();
    let bare = env.bare_remote("empty", "main");
    let d = env.clone_to(&bare, "empty-clone");
    assert_eq!(
        git_in(&env, &d, &["symbolic-ref", "--short", "HEAD"]).trim(),
        "main"
    );
    env.write_in(&d, "first.txt", "hello\n");
    kit_in_ok(&env, &d, &["add", "first.txt"]);
    kit_in_ok(&env, &d, &["commit", "-m", "first"]);
    kit_in_ok(&env, &d, &["push", "-u", "origin", "main"]);
    assert!(git_in(&env, &bare, &["log", "--oneline", "main"]).contains("first"));
}
