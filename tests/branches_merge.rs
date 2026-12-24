//! Branches, switching, merging and conflict handling.

mod common;

use common::{parse_json, Env};

#[test]
fn branch_create_list_rename_delete_and_switch() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "base\n");
    env.commit_all("base");

    let out = env.ok(&["branch", "feature"]);
    assert!(out.contains("feature"), "{out}");
    assert!(env
        .git(&["branch", "--list", "feature"])
        .contains("feature"));

    let list = parse_json(&env.ok(&["branch", "--json"]));
    let branches = list["branches"].as_array().unwrap();
    assert!(branches
        .iter()
        .any(|b| b["name"] == "feature" && b["remote"] == false));
    assert!(branches
        .iter()
        .any(|b| b["name"] == "main" && b["current"] == true));
    assert_eq!(list["current"], "main");

    env.ok(&["switch", "feature"]);
    assert_eq!(
        env.git(&["symbolic-ref", "--short", "HEAD"]).trim(),
        "feature"
    );
    env.write("feature.txt", "feature work\n");
    env.commit_all("feature work");

    // Switching back restores main's tree.
    env.ok(&["switch", "main"]);
    assert_eq!(env.git(&["symbolic-ref", "--short", "HEAD"]).trim(), "main");
    assert!(!env.path("feature.txt").exists());

    // Rename the branch we are not on.
    env.ok(&["branch", "-m", "feature", "topic"]);
    assert!(env.git(&["branch", "--list", "topic"]).contains("topic"));
    assert!(env.git(&["branch", "--list", "feature"]).trim().is_empty());

    // Delete a branch that is not fully merged into main: refused without -D.
    let out = env.kit(&["branch", "-d", "topic"]);
    assert!(
        !out.status.success(),
        "unmerged branch deletion should fail"
    );
    assert!(env.git(&["branch", "--list", "topic"]).contains("topic"));

    // Force deletion in a non-interactive test requires confirmation: --yes.
    let out = env.kit(&["branch", "-D", "topic"]);
    assert!(
        !out.status.success(),
        "force delete needs --yes outside a terminal"
    );
    assert!(env.git(&["branch", "--list", "topic"]).contains("topic"));
    env.ok(&["branch", "-D", "topic", "--yes"]);
    assert!(env.git(&["branch", "--list", "topic"]).trim().is_empty());

    // A merged branch can be deleted safely with -d.
    env.ok(&["branch", "merged"]);
    env.ok(&["branch", "-d", "merged"]);
    assert!(env.git(&["branch", "--list", "merged"]).trim().is_empty());

    // Current branch cannot be deleted.
    let out = env.kit(&["branch", "-d", "main"]);
    assert!(!out.status.success());
}

#[test]
fn switch_create_from_revision_and_detach() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "one\n");
    env.commit_all("one");
    let first = env.git(&["rev-parse", "HEAD"]).trim().to_string();
    env.write("f.txt", "two\n");
    env.commit_all("two");

    env.ok(&["switch", "-c", "experiment"]);
    assert_eq!(
        env.git(&["symbolic-ref", "--short", "HEAD"]).trim(),
        "experiment"
    );
    assert_eq!(
        env.git(&["rev-parse", "HEAD"]).trim(),
        env.git(&["rev-parse", "main"]).trim()
    );

    // Creating from an older revision.
    env.ok(&["switch", "main"]);
    env.ok(&["branch", "from-first", &first[..7]]);
    assert_eq!(env.git(&["rev-parse", "from-first"]).trim(), first);

    env.ok(&["switch", "-c", "from-first-2", "--from", &first[..7]]);
    assert_eq!(env.git(&["rev-parse", "HEAD"]).trim(), first);
    assert_eq!(env.read("f.txt"), "one\n");

    // Detached HEAD.
    env.ok(&["switch", "--detach", "main"]);
    assert!(
        !env.git_in(&env.repo, &["symbolic-ref", "-q", "HEAD"])
            .status
            .success(),
        "HEAD should be detached"
    );
    assert_eq!(
        env.git(&["rev-parse", "HEAD"]).trim(),
        env.git(&["rev-parse", "main"]).trim()
    );

    // Creating an existing branch with switch -c fails.
    let out = env.kit(&["switch", "-c", "main"]);
    assert!(!out.status.success());
    // Switching to a nonexistent branch fails cleanly (exit 9 NotFound).
    let out = env.kit(&["switch", "no-such-branch"]);
    assert_eq!(out.status.code(), Some(9));
}

#[test]
fn merge_fast_forward_no_ff_and_ff_only() {
    let env = Env::new();
    env.init_repo();
    env.write("base.txt", "base\n");
    env.commit_all("base");

    env.ok(&["switch", "-c", "feature"]);
    env.write("feature.txt", "feature\n");
    env.commit_all("feature commit");
    let feature_oid = env.git(&["rev-parse", "feature"]).trim().to_string();
    env.ok(&["switch", "main"]);

    // Fast-forward merge.
    env.ok(&["merge", "feature"]);
    assert_eq!(env.git(&["rev-parse", "HEAD"]).trim(), feature_oid);
    assert_eq!(env.read("feature.txt"), "feature\n");
    assert_eq!(env.git(&["rev-list", "--count", "HEAD"]).trim(), "2");

    // --no-ff creates a merge commit even when fast-forward is possible.
    env.ok(&["switch", "-c", "topic"]);
    env.write("topic.txt", "topic\n");
    env.commit_all("topic commit");
    env.ok(&["switch", "main"]);
    env.ok(&["merge", "--no-ff", "topic"]);
    let parents = env.git(&["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "merge commit needs two parents: {parents}"
    );
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    let fsck = env.git(&["fsck", "--strict"]);
    assert!(fsck.trim().is_empty(), "{fsck}");

    // Now diverge main and branch "diverge", and ask for --ff-only.
    env.ok(&["switch", "-c", "diverge"]);
    env.write("diverge.txt", "d\n");
    env.commit_all("diverge commit");
    env.ok(&["switch", "main"]);
    env.write("main.txt", "m\n");
    env.commit_all("main commit");
    let (_, err) = env.fail_code(&["merge", "--ff-only", "diverge"], 8);
    assert!(err.to_lowercase().contains("fast-forward"), "{err}");
    // Nothing changed and no merge state was left behind.
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert!(!env.path(".git/MERGE_HEAD").exists());
    assert_eq!(env.git(&["log", "-1", "--format=%s"]).trim(), "main commit");
}

#[test]
fn merge_conflict_continue_and_abort() {
    let env = Env::new();
    env.init_repo();
    env.write("f.txt", "line1\nline2\nline3\n");
    env.commit_all("base");

    env.ok(&["switch", "-c", "feature"]);
    env.write("f.txt", "line1\nFEATURE\nline3\n");
    env.commit_all("feature edit");
    env.ok(&["switch", "main"]);
    env.write("f.txt", "line1\nMAIN\nline3\n");
    env.commit_all("main edit");

    // --- Conflict, then abort ---
    let (_, err) = env.fail_code(&["merge", "feature"], 4);
    assert!(err.contains("f.txt"), "{err}");
    assert!(env.path(".git/MERGE_HEAD").exists());
    let content = env.read("f.txt");
    assert!(content.contains("<<<<<<<"), "{content}");
    assert!(
        content.contains("FEATURE") && content.contains("MAIN"),
        "{content}"
    );
    let st = parse_json(&env.ok(&["status", "--json"]));
    assert!(st["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["conflicted"] == true));
    // A normal commit must not silently commit the conflicted index.
    let out = env.kit(&["commit", "-m", "should not work"]);
    assert!(!out.status.success(), "cannot commit unresolved conflicts");
    // Switching branches is refused while a merge is in progress.
    let out = env.kit(&["switch", "feature"]);
    assert!(!out.status.success());
    env.ok(&["merge", "--abort"]);
    assert!(!env.path(".git/MERGE_HEAD").exists());
    assert_eq!(env.read("f.txt"), "line1\nMAIN\nline3\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert_eq!(env.git(&["log", "-1", "--format=%s"]).trim(), "main edit");

    // --- Conflict, resolve, continue ---
    let (_, _) = env.fail_code(&["merge", "feature"], 4);
    env.write("f.txt", "line1\nRESOLVED\nline3\n");
    env.ok(&["add", "f.txt"]);
    let out = env.ok(&["merge", "--continue"]);
    assert!(
        out.contains("Merge") || out.to_lowercase().contains("merge"),
        "{out}"
    );
    assert!(!env.path(".git/MERGE_HEAD").exists());
    let parents = env.git(&["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3, "{parents}");
    assert_eq!(env.read("f.txt"), "line1\nRESOLVED\nline3\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    let msg = env.git(&["log", "-1", "--format=%s"]);
    assert!(msg.to_lowercase().contains("merge"), "{msg}");
    let fsck = env.git(&["fsck", "--strict"]);
    assert!(fsck.trim().is_empty(), "{fsck}");

    // `merge --continue` with nothing in progress is a clean usage error.
    let out = env.kit(&["merge", "--continue"]);
    assert!(!out.status.success());
}

#[test]
fn merge_up_to_date_and_safety_with_dirty_worktree() {
    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "a\n");
    env.commit_all("base");
    env.ok(&["branch", "other"]);
    let out = env.ok(&["merge", "other"]);
    assert!(out.to_lowercase().contains("already"), "{out}");

    // Dirty tracked changes can block a fast-forward that would overwrite them.
    env.ok(&["switch", "other"]);
    env.write("a.txt", "other change\n");
    env.commit_all("other edit");
    env.ok(&["switch", "main"]);
    env.write("a.txt", "uncommitted\n");
    let out = env.kit(&["merge", "other"]);
    assert!(
        !out.status.success(),
        "merge must not destroy uncommitted work"
    );
    assert_eq!(env.read("a.txt"), "uncommitted\n");
    assert!(!env.path(".git/MERGE_HEAD").exists());
}
