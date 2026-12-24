//! Stash, tags, revert, cherry-pick, rebase, undo and recovery.

mod common;

use common::{parse_json, Env};

fn head(env: &Env) -> String {
    env.git(&["rev-parse", "HEAD"]).trim().to_string()
}

fn assert_clean_git(env: &Env) {
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    // Deleted annotated tags legitimately leave dangling tag objects; ignore
    // those while still failing on corrupt or missing objects.
    let fsck = env.git(&["fsck", "--strict", "--no-dangling"]);
    assert!(fsck.trim().is_empty(), "git fsck: {fsck}");
}

#[test]
fn stash_push_list_show_apply_pop_drop_with_untracked() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "base\n");
    env.commit_all("base");

    env.write("a.txt", "changed\n");
    env.write("new.txt", "untracked\n");
    let out = env.ok(&["stash", "push", "-u", "-m", "work in progress"]);
    assert!(!out.is_empty());
    assert_eq!(env.read("a.txt"), "base\n");
    assert!(!env.path("new.txt").exists());
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");

    let list = env.ok(&["stash", "list"]);
    assert!(list.contains("work in progress"), "{list}");
    let json = parse_json(&env.ok(&["stash", "list", "--json"]));
    assert_eq!(json["stashes"].as_array().unwrap().len(), 1);

    let show = env.ok(&["stash", "show", "0"]);
    assert!(show.contains("changed"), "{show}");
    let show_stat = env.ok(&["stash", "show", "0", "--stat"]);
    assert!(show_stat.contains("a.txt"), "{show_stat}");

    // apply keeps the stash; pop removes it.
    env.ok(&["stash", "apply", "0"]);
    assert_eq!(env.read("a.txt"), "changed\n");
    assert_eq!(env.read("new.txt"), "untracked\n");
    assert!(
        parse_json(&env.ok(&["stash", "list", "--json"]))["stashes"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );

    env.ok(&["stash", "drop", "0", "--yes"]);
    assert_eq!(
        parse_json(&env.ok(&["stash", "list", "--json"]))["stashes"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // push and pop restore and remove in one step.
    env.write("a.txt", "second\n");
    env.ok(&["stash", "push", "-m", "second wip"]);
    assert_eq!(env.read("a.txt"), "base\n");
    env.ok(&["stash", "pop"]);
    assert_eq!(env.read("a.txt"), "second\n");
    assert_eq!(
        parse_json(&env.ok(&["stash", "list", "--json"]))["stashes"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Pop with an empty stash list is a clean not-found error.
    let out = env.kit(&["stash", "pop"]);
    assert_eq!(out.status.code(), Some(9));
}

#[test]
fn tags_lightweight_annotated_show_delete() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "one\n");
    env.commit_all("one");

    env.ok(&["tag", "v1.0.0"]);
    let out = env.ok(&["tag", "-m", "Release 2.0", "v2.0.0"]);
    assert!(!out.is_empty());
    env.ok(&["tag", "v3.0.0", "HEAD"]);

    let list = env.ok(&["tag", "--list"]);
    for t in ["v1.0.0", "v2.0.0", "v3.0.0"] {
        assert!(list.contains(t), "{list}");
    }
    // Real Git agrees, and sees the object types.
    let git_tags = env.git(&["tag", "--list"]);
    for t in ["v1.0.0", "v2.0.0", "v3.0.0"] {
        assert!(git_tags.lines().any(|l| l.trim() == t), "{git_tags}");
    }
    assert_eq!(env.git(&["cat-file", "-t", "v1.0.0"]).trim(), "commit");
    assert_eq!(env.git(&["cat-file", "-t", "v2.0.0"]).trim(), "tag");
    assert!(env.git(&["tag", "-n", "v2.0.0"]).contains("Release 2.0"));

    let show = env.ok(&["tag", "--show", "v2.0.0"]);
    assert!(show.contains("Release 2.0"), "{show}");
    let json = parse_json(&env.ok(&["tag", "--list", "--json"]));
    assert_eq!(json["tags"].as_array().unwrap().len(), 3);

    env.ok(&["tag", "-d", "v1.0.0", "--yes"]);
    assert!(env
        .git(&["tag", "--list"])
        .lines()
        .all(|l| l.trim() != "v1.0.0"));
    env.ok(&["tag", "-d", "v2.0.0", "--yes"]);
    assert_eq!(env.git(&["tag", "--list"]).trim(), "v3.0.0");
    assert_clean_git(&env);
}

#[test]
fn revert_creates_inverse_commit_and_cleans_sequence_state() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "one\n");
    env.write("b.txt", "keep\n");
    env.commit_all("one");
    env.write("a.txt", "two\n");
    env.commit_all("two");

    let out = env.ok(&["revert", "HEAD"]);
    assert!(
        out.contains("Revert") || out.to_lowercase().contains("revert"),
        "{out}"
    );
    assert_eq!(env.read("a.txt"), "one\n");
    assert_eq!(env.read("b.txt"), "keep\n");
    assert_eq!(env.git(&["rev-list", "--count", "HEAD"]).trim(), "3");
    assert!(env.git(&["log", "-1", "--format=%s"]).contains("Revert"));
    assert!(!env.path(".git/KIT_SEQUENCE").exists());
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    let fsck = env.git(&["fsck", "--strict"]);
    assert!(fsck.trim().is_empty(), "{fsck}");

    // JSON output reports the new commit.
    env.write("b.txt", "changed\n");
    env.commit_all("change b");
    let json = parse_json(&env.ok(&["revert", "HEAD", "--json"]));
    assert!(!json["commits"].as_array().unwrap().is_empty(), "{json}");
    assert!(!json["head"].as_str().unwrap_or("").is_empty(), "{json}");
    assert!(!env.path(".git/KIT_SEQUENCE").exists());
    assert_eq!(env.read("b.txt"), "keep\n");
}

#[test]
fn revert_conflict_continue_and_abort() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "base\n");
    env.commit_all("base");
    env.write("f.txt", "first change\n");
    env.commit_all("first");
    let first_commit = head(&env);
    env.write("f.txt", "second change\n");
    env.commit_all("second");

    // Reverting the first change conflicts with the second.
    let (_, err) = env.fail_code(&["revert", &first_commit], 4);
    assert!(err.contains("f.txt"), "{err}");
    assert!(
        env.read("f.txt").contains("<<<<<<<"),
        "{}",
        env.read("f.txt")
    );

    env.ok(&["revert", "--abort", "--yes"]);
    assert_eq!(env.read("f.txt"), "second change\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert!(!env.path(".git/KIT_SEQUENCE").exists());

    // Conflict again, resolve it, and continue.
    let (_, _) = env.fail_code(&["revert", &first_commit], 4);
    env.write("f.txt", "resolved revert\n");
    env.ok(&["add", "f.txt"]);
    let out = env.ok(&["revert", "--continue"]);
    assert!(!out.is_empty());
    assert_eq!(env.read("f.txt"), "resolved revert\n");
    assert!(!env.path(".git/KIT_SEQUENCE").exists());
    assert_write_git_ok(&env);
}

fn assert_write_git_ok(env: &Env) {
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    let fsck = env.git(&["fsck", "--strict"]);
    assert!(fsck.trim().is_empty(), "{fsck}");
}

#[test]
fn cherry_pick_commit_range_conflict_abort_continue() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "line1\nline2\n");
    env.commit_all("base");

    env.ok(&["switch", "-c", "feature"]);
    env.write("feature.txt", "from feature\n");
    env.commit_all("feature adds file");
    let adds_file = head(&env);
    env.write("f.txt", "line1\nFEATURE\n");
    env.commit_all("feature edits f");
    let edits_f = head(&env);

    env.ok(&["switch", "main"]);
    // Simple cherry-pick.
    env.ok(&["cherry-pick", &adds_file]);
    assert_eq!(env.read("feature.txt"), "from feature\n");
    assert!(env
        .git(&["log", "-1", "--format=%s"])
        .contains("feature adds file"));
    assert!(!env.path(".git/KIT_SEQUENCE").exists());

    // Main also edits the same lines, so picking the feature edit conflicts.
    env.write("f.txt", "line1\nMAIN\n");
    env.commit_all("main edits f");

    // Conflicting cherry-pick, abort leaves state untouched.
    let before = head(&env);
    let (_, err) = env.fail_code(&["cherry-pick", &edits_f], 4);
    assert!(err.contains("f.txt"), "{err}");
    env.ok(&["cherry-pick", "--abort", "--yes"]);
    assert_eq!(head(&env), before);
    assert_eq!(env.read("f.txt"), "line1\nMAIN\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert!(!env.path(".git/KIT_SEQUENCE").exists());

    // Conflicting cherry-pick, resolve and continue.
    let (_, _) = env.fail_code(&["cherry-pick", &edits_f], 4);
    env.write("f.txt", "line1\nRESOLVED\n");
    env.ok(&["add", "f.txt"]);
    env.ok(&["cherry-pick", "--continue"]);
    assert_eq!(env.read("f.txt"), "line1\nRESOLVED\n");
    assert!(env
        .git(&["log", "-1", "--format=%s"])
        .contains("feature edits f"));
    assert!(!env.path(".git/KIT_SEQUENCE").exists());
    assert_write_git_ok(&env);

    // A range copies multiple commits; --no-commit leaves them staged.
    env.ok(&["switch", "-c", "range", "-b", "main~2"]);
    env.write("r1.txt", "1\n");
    env.commit_all("r1");
    env.write("r2.txt", "2\n");
    env.commit_all("r2");
    env.ok(&["switch", "main"]);
    let before_count = env.git(&["rev-list", "--count", "HEAD"]).trim().to_string();
    env.ok(&["cherry-pick", "--no-commit", "range~2..range"]);
    assert!(env.path("r1.txt").exists());
    assert!(env.path("r2.txt").exists());
    assert_eq!(
        env.git(&["rev-list", "--count", "HEAD"]).trim(),
        before_count
    );
    assert!(!env
        .git(&["diff", "--cached", "--name-only"])
        .trim()
        .is_empty());
    env.ok(&["commit", "-m", "picked r1 and r2"]);
    assert_eq!(
        env.git(&["rev-list", "--count", "HEAD"]).trim(),
        (before_count.parse::<usize>().unwrap() + 1).to_string()
    );
}

#[test]
fn rebase_replays_cleanly_and_handles_conflicts() {
    let env = Env::new();
    env.init_repo();
    env.write("base.txt", "base\n");
    env.commit_all("base");
    let base = head(&env);

    env.ok(&["switch", "-c", "feature"]);
    env.write("feature.txt", "feature\n");
    env.commit_all("feature work");
    env.write("feature2.txt", "more\n");
    env.commit_all("feature more");
    let old_feature_tip = head(&env);

    env.ok(&["switch", "main"]);
    env.write("main.txt", "main\n");
    env.commit_all("main work");

    env.ok(&["switch", "feature"]);
    let out = env.ok(&["rebase", "main"]);
    assert!(!out.is_empty());
    assert_eq!(env.read("main.txt"), "main\n");
    assert_eq!(env.read("feature.txt"), "feature\n");
    assert_eq!(env.read("feature2.txt"), "more\n");
    assert_eq!(
        env.git(&["rev-list", "--count", "main..feature"]).trim(),
        "2"
    );
    let parents = env.git(&["rev-list", "--parents", "-n", "1", "HEAD~1"]);
    assert_eq!(parents.split_whitespace().count(), 2, "{parents}");
    // The pre-rebase feature tip is no longer part of the rewritten history.
    assert!(!env
        .git_in(
            &env.repo,
            &["merge-base", "--is-ancestor", &old_feature_tip, "feature"]
        )
        .status
        .success());
    assert!(env
        .git_in(
            &env.repo,
            &["merge-base", "--is-ancestor", &base, "feature"]
        )
        .status
        .success());
    assert_write_git_ok(&env);

    // --- Conflict: abort ---
    env.ok(&["switch", "main"]);
    env.write("base.txt", "main edit\n");
    env.commit_all("main edits base");
    env.ok(&["switch", "-c", "conflict-feature", "-b", "feature"]);
    env.write("base.txt", "feature edit\n");
    env.commit_all("feature edits base");
    let feature_head = head(&env);

    let (_, err) = env.fail_code(&["rebase", "main"], 4);
    assert!(err.contains("base.txt"), "{err}");
    assert!(
        env.read("base.txt").contains("<<<<<<<"),
        "{}",
        env.read("base.txt")
    );
    env.ok(&["rebase", "--abort"]);
    assert_eq!(head(&env), feature_head);
    assert_eq!(env.read("base.txt"), "feature edit\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert!(!env.path(".git/rebase-merge").exists());
    assert!(!env.path(".git/rebase-apply").exists());

    // --- Conflict: resolve and continue ---
    let (_, _) = env.fail_code(&["rebase", "main"], 4);
    env.write("base.txt", "resolved base\n");
    env.ok(&["add", "base.txt"]);
    let out = env.ok(&["rebase", "--continue"]);
    assert!(!out.is_empty());
    assert_eq!(env.read("base.txt"), "resolved base\n");
    assert_eq!(
        env.git(&["rev-list", "--count", "main..conflict-feature"])
            .trim(),
        "3"
    );
    assert_eq!(
        env.git(&["symbolic-ref", "--short", "HEAD"]).trim(),
        "conflict-feature"
    );
    assert_write_git_ok(&env);
    assert!(!env.path(".git/rebase-merge").exists());
    assert!(!env.path(".git/rebase-apply").exists());
}

#[test]
fn undo_walks_back_and_root_commit_undo_keeps_files() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "one\n");
    env.commit_all("one");
    let one = head(&env);
    env.write("a.txt", "two\n");
    env.commit_all("two");
    let two = head(&env);
    env.write("a.txt", "three\n");
    env.commit_all("three");
    let three = head(&env);

    let out = env.ok(&["undo", "--yes"]);
    assert!(!out.is_empty());
    assert_eq!(head(&env), two);
    // undo is a soft reset: work from the undone commit stays in the tree.
    assert_eq!(env.read("a.txt"), "three\n");

    env.ok(&["undo", "--yes"]);
    assert_eq!(head(&env), one);

    env.ok(&["undo", "--yes"]);
    // Undoing the root commit leaves the branch unborn but keeps the files.
    let out = env.git_in(&env.repo, &["rev-parse", "--verify", "HEAD"]);
    assert!(
        !out.status.success(),
        "HEAD should be unborn after root undo"
    );
    assert_eq!(env.read("a.txt"), "three\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "A  a.txt");

    let out = env.kit(&["undo", "--yes"]);
    assert_eq!(out.status.code(), Some(9));
    let _ = (three, one);
}

#[test]
fn undo_ignores_checkout_reflog_entries() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "A\n");
    env.commit_all("A");
    let a = head(&env);
    env.write("b.txt", "B\n");
    env.commit_all("B");
    let b = head(&env);
    env.ok(&["switch", "-c", "feature"]);
    env.write("f.txt", "C\n");
    env.commit_all("C");
    assert_ne!(head(&env), b);
    env.ok(&["switch", "main"]);
    assert_eq!(head(&env), b);

    // Switching back from feature left a "checkout: moving from feature to
    // main" entry in HEAD's reflog. Undo must walk past it and undo commit B
    // on main (back to A), not jump to the feature branch's commit.
    env.ok(&["undo", "--yes"]);
    assert_eq!(head(&env), a);
    assert!(!env.path("f.txt").exists());
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "A  b.txt");
}

#[test]
fn undo_requires_confirmation_without_yes_or_tty() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "one\n");
    env.commit_all("one");
    env.write("a.txt", "two\n");
    env.commit_all("two");
    let before = head(&env);
    let out = env.kit(&["undo"]);
    assert!(!out.status.success());
    assert_eq!(head(&env), before);
}

#[test]
fn recover_lists_reflog_and_restores_state() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "one\n");
    env.commit_all("one");
    env.write("a.txt", "two\n");
    env.commit_all("two");
    let two = head(&env);
    env.write("a.txt", "three\n");
    env.commit_all("three");
    let three = head(&env);
    env.ok(&["undo", "--yes"]);
    assert_eq!(head(&env), two);

    let list = env.ok(&["recover"]);
    assert!(
        list.contains(&two[..7]) || list.contains("three") || list.contains("two"),
        "{list}"
    );
    let json = parse_json(&env.ok(&["recover", "--json"]));
    let entries = json["entries"].as_array().unwrap();
    assert!(entries.len() >= 3, "{json}");
    assert!(entries.iter().any(|e| e["new"] == two));

    // Restore the undone commit by id (also rewrites the working tree).
    let out = env.ok(&["recover", "--to", &three, "--yes"]);
    assert!(!out.is_empty());
    assert_eq!(head(&env), three);
    assert_eq!(env.read("a.txt"), "three\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");

    // Unknown recovery target is NotFound (exit 9).
    let out = env.kit(&["recover", "--to", "deadbeefdeadbeef", "--yes"]);
    assert_eq!(out.status.code(), Some(9));
}
