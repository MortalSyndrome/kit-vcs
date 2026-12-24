//! Core CLI behaviour: init, status, add, diff, commit, log, show, aliases,
//! help and JSON output. Verified against real `git`.

mod common;

use common::{parse_json, Env};
use std::os::unix::fs::PermissionsExt;

#[test]
fn init_add_commit_status_roundtrip() {
    let env = Env::new();
    env.init_repo();

    assert_eq!(
        env.git(&["rev-parse", "--is-inside-work-tree"]).trim(),
        "true"
    );
    assert_eq!(env.git(&["symbolic-ref", "HEAD"]).trim(), "refs/heads/main");

    env.write("a.txt", "alpha\n");
    env.write("dir/b.txt", "beta\n");

    let out = env.ok(&["status"]);
    assert!(out.contains("a.txt"), "{out}");
    assert!(out.contains("dir/b.txt"), "{out}");

    let json = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(json["branch"], "main");
    assert_eq!(json["unborn"], true);
    assert_eq!(json["files"].as_array().unwrap().len(), 2);

    env.ok(&["add", "."]);
    // The real git index must agree with what kit staged.
    let staged = env.git(&["diff", "--cached", "--name-only"]);
    let mut names: Vec<&str> = staged.lines().collect();
    names.sort();
    assert_eq!(names, vec!["a.txt", "dir/b.txt"]);

    env.ok(&["commit", "-m", "first snapshot"]);
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "first snapshot"
    );
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert_eq!(env.git(&["rev-list", "--count", "HEAD"]).trim(), "1");

    let log = parse_json(&env.ok(&["log", "--json"]));
    assert_eq!(log["commits"].as_array().unwrap().len(), 1);
    assert_eq!(log["commits"][0]["summary"], "first snapshot");
    assert_eq!(log["commits"][0]["author_name"], "Kit Tester");

    let status = env.ok(&["status"]);
    assert!(
        status.contains("Nothing to commit") || status.contains("clean"),
        "{status}"
    );
}

#[test]
fn understands_repository_created_by_git() {
    let env = Env::new();
    std::fs::create_dir_all(&env.repo).unwrap();
    env.git(&["init", "-b", "main"]);
    env.git(&["config", "user.name", "Git Author"]);
    env.git(&["config", "user.email", "git@example.com"]);
    env.write("hello.txt", "from git\n");
    env.git(&["add", "hello.txt"]);
    env.git(&["commit", "-m", "made with git"]);

    let status = parse_json(&env.ok(&["status", "--json"]));
    assert_eq!(status["clean"], true);
    assert_eq!(status["branch"], "main");

    env.write("hello.txt", "changed by kit\n");
    env.ok(&["commit", "-a", "-m", "made with kit"]);
    assert_eq!(
        env.git(&["log", "-1", "--format=%an <%ae>"]).trim(),
        "Git Author <git@example.com>"
    );
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "made with kit"
    );
    // git fsck must consider the repository healthy.
    let fsck = env.git(&["fsck", "--strict"]);
    assert!(fsck.trim().is_empty(), "fsck: {fsck}");
}

#[test]
fn status_unstage_restore_and_diff() {
    let env = Env::new();
    env.init_repo();
    env.write("README.md", "one\n");
    env.commit_all("base");
    env.write("other.txt", "other\n");
    env.commit_all("add other");
    // Remember this revision, then move HEAD on so restoring from it differs.
    let older = env.git(&["rev-parse", "HEAD"]).trim().to_string();
    env.write("other.txt", "other v2\n");
    env.commit_all("change other");

    // Working tree + staged changes.
    env.write("README.md", "one\ntwo\n");
    env.write("new.txt", "new\n");
    env.write("other.txt", "other changed\n");
    env.ok(&["add", "README.md", "new.txt"]);

    let st = parse_json(&env.ok(&["status", "--json"]));
    let files = st["files"].as_array().unwrap();
    assert!(files
        .iter()
        .any(|f| f["path"] == "new.txt" && f["staged"] == "A"));
    assert!(files
        .iter()
        .any(|f| f["path"] == "other.txt" && f["unstaged"] == "M"));

    let staged = env.ok(&["diff", "--staged"]);
    assert!(staged.contains("+two"), "{staged}");
    assert!(staged.contains("new.txt"), "{staged}");
    assert!(!staged.contains("other changed"), "{staged}");
    let work = env.ok(&["diff"]);
    assert!(work.contains("+other changed"), "{work}");
    assert!(!work.contains("new.txt"), "{work}");

    let stat = env.ok(&["diff", "--stat"]);
    assert!(stat.contains("1 file changed"), "{stat}");

    // Unstage one file; its content stays in the working tree.
    env.ok(&["restore", "--staged", "new.txt"]);
    assert_eq!(env.read("new.txt"), "new\n");
    assert_eq!(
        env.git(&["diff", "--cached", "--name-only"]).trim(),
        "README.md"
    );

    // `untrack` is an alias for unstage.
    env.ok(&["untrack", "README.md"]);
    assert_eq!(env.git(&["diff", "--cached", "--name-only"]).trim(), "");

    // `restore` discards working tree changes (confirmed with --yes).
    env.ok(&["restore", "--yes", "README.md"]);
    assert_eq!(env.read("README.md"), "one\n");

    // Restore a file from an older revision into index and working tree.
    let out = env.kit(&["restore", "--source", &older[..7], "other.txt", "--yes"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(env.read("other.txt"), "other\n");
    assert_eq!(
        env.git(&["diff", "--cached", "--name-only"]).trim(),
        "other.txt"
    );
}

#[test]
fn diff_pathspec_and_staged_alias() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "a\n");
    env.write("b.txt", "b\n");
    env.commit_all("base");
    env.write("a.txt", "a2\n");
    env.write("b.txt", "b2\n");
    env.ok(&["add", "."]);

    let only_a = env.ok(&["diff", "--staged", "a.txt"]);
    assert!(only_a.contains("a2"), "{only_a}");
    assert!(!only_a.contains("b2"), "{only_a}");
    // `--cached` behaves like git's alias.
    let cached = env.ok(&["diff", "--cached"]);
    assert!(cached.contains("b2"), "{cached}");

    let json = parse_json(&env.ok(&["diff", "--staged", "--json"]));
    assert_eq!(json["files_changed"], 2);
    assert_eq!(json["insertions"], 2);
    assert_eq!(json["deletions"], 2);
}

#[test]
fn commit_variants_amend_author_empty_and_editor() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "1\n");
    env.commit_all("first");

    // -a stages modifications to tracked files.
    env.write("f.txt", "2\n");
    env.ok(&["commit", "-a", "-m", "second"]);
    assert_eq!(env.git(&["log", "-1", "--format=%s"]).trim(), "second");

    // amend rewrites the last commit without adding a new one.
    env.ok(&["commit", "--amend", "-m", "second (amended)"]);
    assert_eq!(env.git(&["rev-list", "--count", "HEAD"]).trim(), "2");
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "second (amended)"
    );

    // Nothing staged: refused cleanly, then allowed with --allow-empty.
    let (_, err) = env.fail_code(&["commit", "-m", "nothing"], 8);
    assert!(err.to_lowercase().contains("nothing"), "{err}");
    env.ok(&["commit", "--allow-empty", "-m", "empty commit"]);
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "empty commit"
    );

    // --author overrides the author while keeping the committer identity.
    env.ok(&[
        "commit",
        "--allow-empty",
        "--author",
        "Alice Example <alice@example.org>",
        "-m",
        "by alice",
    ]);
    assert_eq!(
        env.git(&["log", "-1", "--format=%an <%ae>"]).trim(),
        "Alice Example <alice@example.org>"
    );
    assert_eq!(env.git(&["log", "-1", "--format=%cn"]).trim(), "Kit Tester");

    // Editor-driven commit. The fake editor receives the message file path.
    let editor = env.home.path().join("fake-editor.sh");
    std::fs::write(
        &editor,
        "#!/bin/sh\nprintf 'subject from editor\\n\\nbody line\\n' > \"$1\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    env.write("f.txt", "3\n");
    env.ok(&["add", "f.txt"]);
    let out = env.kit_env(&["commit"], &[("KIT_EDITOR", editor.to_str().unwrap())]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "subject from editor"
    );
    assert_eq!(env.git(&["log", "-1", "--format=%b"]).trim(), "body line");

    // An empty edited message aborts the commit.
    env.write("f.txt", "4\n");
    env.ok(&["add", "f.txt"]);
    let blank = env.home.path().join("blank-editor.sh");
    std::fs::write(&blank, "#!/bin/sh\n: > \"$1\"\n").unwrap();
    std::fs::set_permissions(&blank, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = env.kit_env(&["commit"], &[("KIT_EDITOR", blank.to_str().unwrap())]);
    assert!(!out.status.success(), "empty message must not commit");
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "subject from editor"
    );
}

#[test]
fn commit_requires_identity_with_helpful_error() {
    let env = Env::new();
    std::fs::create_dir_all(&env.repo).unwrap();
    let out = env.kit(&["init"]);
    assert!(out.status.success());
    // No identity configured at all.
    env.write("a.txt", "a\n");
    assert!(env.kit(&["add", "a.txt"]).status.success());
    let out = env.kit(&["commit", "-m", "no identity"]);
    assert_eq!(out.status.code(), Some(8));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("user.name") || err.contains("identity"),
        "{err}"
    );
    assert!(err.contains("kit config set user.name"), "{err}");
    // Nothing was committed.
    let head = env.git_in(&env.repo, &["rev-parse", "--verify", "HEAD"]);
    assert!(
        !head.status.success(),
        "commit should not have been created"
    );
}

#[test]
fn log_options_and_json() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "1\n");
    env.commit_all("one");
    env.write("b.txt", "2\n");
    env.commit_all("two");
    env.write("a.txt", "3\n");
    env.commit_all("three");

    let oneline = env.ok(&["log", "--oneline"]);
    assert_eq!(oneline.lines().count(), 3, "{oneline}");
    assert!(oneline.lines().next().unwrap().contains("three"));

    let limited = env.ok(&["log", "--oneline", "-n", "2"]);
    assert_eq!(limited.lines().count(), 2, "{limited}");

    let graph = env.ok(&["log", "--oneline", "--graph"]);
    assert!(graph.contains('*'), "{graph}");

    let stat = env.ok(&["log", "-n", "1", "--stat"]);
    assert!(stat.contains("a.txt"), "{stat}");

    let patch = env.ok(&["log", "-n", "1", "--patch"]);
    assert!(patch.contains("diff --git"), "{patch}");
    assert!(patch.contains("+3"), "{patch}");

    let file_log = env.ok(&["log", "--oneline", "--file", "b.txt"]);
    assert_eq!(file_log.lines().count(), 1, "{file_log}");
    assert!(file_log.contains("two"));

    let json = parse_json(&env.ok(&["log", "--json"]));
    assert_eq!(json["commits"].as_array().unwrap().len(), 3);
    let sha = env.git(&["rev-parse", "HEAD"]).trim().to_string();
    assert_eq!(json["commits"][0]["id"], sha);
}

#[test]
fn log_filters_branches_author_and_merges() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "base\n");
    env.commit_all("base");
    env.ok(&["switch", "-c", "side"]);
    env.write("side.txt", "side\n");
    env.commit_all("side work");
    env.ok(&["switch", "main"]);
    env.write("main.txt", "main\n");
    env.commit_all("main work");
    env.ok(&["merge", "--no-ff", "side"]);
    env.ok(&[
        "commit",
        "--allow-empty",
        "--author",
        "Bob Builder <bob@example.org>",
        "-m",
        "bob empty",
    ]);

    let all = env.ok(&["log", "--oneline", "--all"]);
    assert!(all.contains("side work"), "{all}");
    assert!(all.contains("bob empty"), "{all}");

    let no_merges = env.ok(&["log", "--oneline", "--no-merges"]);
    assert!(!no_merges.to_lowercase().contains("merge"), "{no_merges}");
    assert!(no_merges.contains("bob empty"), "{no_merges}");

    let by_bob = env.ok(&["log", "--oneline", "--author", "bob"]);
    assert_eq!(by_bob.lines().count(), 1, "{by_bob}");
    assert!(by_bob.contains("bob empty"));
}

#[test]
fn show_compare_and_friendly_aliases() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "one\n");
    env.commit_all("one");
    env.write("a.txt", "two\n");
    env.commit_all("two");

    let show = env.ok(&["show"]);
    assert!(show.contains("two"), "{show}");
    let show_stat = env.ok(&["show", "--stat"]);
    assert!(show_stat.contains("1 file changed"), "{show_stat}");

    let cmp = env.ok(&["compare", "HEAD~1", "HEAD"]);
    assert!(cmp.contains("-one"), "{cmp}");
    assert!(cmp.contains("+two"), "{cmp}");
    let cmp_stat = env.ok(&["compare", "HEAD~1", "HEAD", "--stat"]);
    assert!(cmp_stat.contains("1 file changed"), "{cmp_stat}");

    // Friendly aliases: inspect=status, track=add, save=commit, history=log.
    env.write("b.txt", "b\n");
    let inspect = parse_json(&env.ok(&["inspect", "--json"]));
    assert_eq!(inspect["branch"], "main");
    env.ok(&["track", "b.txt"]);
    assert_eq!(
        env.git(&["diff", "--cached", "--name-only"]).trim(),
        "b.txt"
    );
    env.ok(&["save", "-m", "aliased save"]);
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "aliased save"
    );
    let history = parse_json(&env.ok(&["history", "--json"]));
    assert_eq!(history["commits"].as_array().unwrap().len(), 3);
}

#[test]
fn help_explain_examples_completions_and_version() {
    let env = Env::new();
    let version = env.ok(&["--version"]);
    assert!(version.contains("1.0.0"), "{version}");

    let help = env.ok(&["help"]);
    assert!(help.contains("commit"), "{help}");
    let help_commit = env.ok(&["help", "commit"]);
    assert!(help_commit.contains("USAGE"), "{help_commit}");
    assert!(help_commit.contains("save"), "{help_commit}");
    let explain = env.ok(&["explain", "rebase"]);
    assert!(explain.to_lowercase().contains("rebase"), "{explain}");
    let examples = env.ok(&["examples"]);
    assert!(examples.contains("kit init"), "{examples}");
    let bash = env.ok(&["completions", "bash"]);
    assert!(bash.contains("complete") || bash.contains("_kit"), "{bash}");
    let zsh = env.ok(&["completions", "zsh"]);
    assert!(zsh.contains("compdef"), "{zsh}");
    let fish = env.ok(&["completions", "fish"]);
    assert!(fish.contains("complete"), "{fish}");
    let unknown = env.kit(&["help", "definitely-not-a-command"]);
    assert!(!unknown.status.success());
    let _ = env.kit(&["help", "add"]);
}

#[test]
fn non_interactive_bare_kit_prints_help() {
    let env = Env::new();
    env.init_repo();
    let out = env.kit(&[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("kit") && stdout.contains("commit"),
        "{stdout}"
    );
}

#[test]
fn commit_message_with_multiple_paragraphs_and_clean_message() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "a\n");
    env.ok(&["add", "a.txt"]);
    env.ok(&["commit", "-m", "Subject line", "-m", "Body paragraph."]);
    let msg = env.git(&["log", "-1", "--format=%B"]);
    let msg = msg.trim();
    assert!(msg.starts_with("Subject line"), "{msg}");
    assert!(msg.contains("Body paragraph."), "{msg}");
}
