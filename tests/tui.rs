//! Dashboard tests driven through `ratatui::backend::TestBackend`.
//!
//! These run the real TUI state machine (`App::new`, key/mouse events and
//! `App::render`) against real repositories. Only environment variables are
//! process-wide, so tests in this file are serialized with a mutex.

mod common;

use common::Env;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use kit::ctx::Ctx;
use kit::tui::{App, Screen};
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::Terminal;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn setup() -> (Env, std::sync::MutexGuard<'static, ()>) {
    let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = Env::new();
    for key in [
        "KIT_THEME",
        "KIT_MOUSE",
        "KIT_PULL_STRATEGY",
        "KIT_DEFAULT_BRANCH",
        "KIT_EDITOR",
    ] {
        std::env::remove_var(key);
    }
    // Keep the in-process config loader away from the real user config.
    let cfg = env.home.path().join("kit-test-config.toml");
    std::env::set_var("KIT_CONFIG_FILE", &cfg);
    env.init_repo();
    (env, guard)
}

fn open_app(env: &Env, screen: Option<&str>) -> App {
    let repo = git2::Repository::open(&env.repo).expect("open repo");
    let ctx = Ctx::from_repo(repo).expect("ctx");
    App::new(ctx, screen).expect("app")
}

fn render_to(app: &mut App, width: u16, height: u16) -> (String, Color) {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal.draw(|f| app.render(f)).expect("draw");
    let buf = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..height {
        for x in 0..width {
            text.push_str(buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "));
        }
        text.push('\n');
    }
    let bg = buf.cell((0u16, 0u16)).map(|c| c.bg).unwrap_or(Color::Reset);
    (text, bg)
}

fn render(app: &mut App) -> String {
    render_to(app, 112, 40).0
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn chr(app: &mut App, c: char) {
    press(app, KeyCode::Char(c));
}

fn ctrl(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        chr(app, c);
    }
}

fn assert_ok_footer(app: &mut App, what: &str) {
    let text = render(app);
    assert!(
        text.contains('✓'),
        "expected a success footer after {what}, screen:\n{text}"
    );
    assert!(
        !text.contains('✗'),
        "unexpected error footer after {what}, screen:\n{text}"
    );
}

fn assert_error_footer(app: &mut App, what: &str) -> String {
    let text = render(app);
    assert!(
        text.contains('✗'),
        "expected an error footer after {what}, screen:\n{text}"
    );
    text
}

fn head(env: &Env) -> String {
    env.git(&["rev-parse", "HEAD"]).trim().to_string()
}

fn branch_exists(env: &Env, name: &str) -> bool {
    env.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"])
        .lines()
        .any(|l| l.trim() == name)
}

fn stash_list(env: &Env) -> String {
    env.git(&["stash", "list"])
}

#[test]
fn dashboard_navigation_changes_diff_discard_and_commit() {
    let (env, _guard) = setup();
    env.write("a.txt", "one\n");
    env.commit_all("initial commit");
    env.write("a.txt", "one changed\n");
    env.write("b.txt", "new file\n");

    let mut app = open_app(&env, None);
    assert_eq!(app.screen(), Screen::Overview);
    let text = render(&mut app);
    assert!(text.contains("kit"), "{text}");
    assert!(text.contains("Overview"), "{text}");
    assert!(text.contains("Changes"), "{text}");
    assert!(text.contains("initial commit"), "{text}");
    assert!(text.contains("1 unstaged"), "{text}");
    assert!(text.contains("1 untracked"), "{text}");
    assert!(text.contains("Screens"), "{text}");

    // Tab / BackTab and number shortcuts navigate every screen.
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.screen(), Screen::Changes);
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.screen(), Screen::Overview);
    chr(&mut app, '2');
    assert_eq!(app.screen(), Screen::Changes);
    chr(&mut app, '3');
    assert_eq!(app.screen(), Screen::Diff);
    chr(&mut app, '1');
    assert_eq!(app.screen(), Screen::Overview);
    chr(&mut app, '0');
    assert_eq!(app.screen(), Screen::Settings);
    let settings = render(&mut app);
    assert!(settings.contains("ui.theme"), "{settings}");
    chr(&mut app, '1');

    // Help overlay returns to where it was opened from.
    chr(&mut app, '?');
    assert_eq!(app.screen(), Screen::Help);
    let help = render(&mut app);
    assert!(help.contains("kit dashboard"), "{help}");
    assert!(help.contains("Global shortcuts"), "{help}");
    assert!(help.contains("Ctrl+S"), "{help}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), Screen::Overview);

    // Changes screen: selection, diff viewer, staged toggle.
    chr(&mut app, '2');
    assert_eq!(app.screen(), Screen::Changes);
    let changes = render(&mut app);
    assert!(changes.contains("a.txt"), "{changes}");
    assert!(changes.contains("b.txt"), "{changes}");
    assert_eq!(app.selected_index(), 0);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Up);
    assert_eq!(app.selected_index(), 0);
    chr(&mut app, 'd');
    assert_eq!(app.screen(), Screen::Diff);
    let diff = render(&mut app);
    assert!(diff.contains("Diff"), "{diff}");
    assert!(diff.contains("a.txt"), "{diff}");
    assert!(diff.contains("one changed"), "{diff}");
    chr(&mut app, 't');
    let staged_diff = render(&mut app);
    assert!(staged_diff.contains("staged"), "{staged_diff}");
    chr(&mut app, 'w');
    let work_diff = render(&mut app);
    assert!(work_diff.contains("one changed"), "{work_diff}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), Screen::Changes);

    // Stage/unstage selected, then stage/unstage everything.
    chr(&mut app, 's');
    assert_eq!(
        env.git(&["diff", "--cached", "--name-only"]).trim(),
        "a.txt"
    );
    assert!(
        app.status_text().contains("Staged"),
        "{}",
        app.status_text()
    );
    chr(&mut app, 'u');
    assert_eq!(env.git(&["diff", "--cached", "--name-only"]).trim(), "");
    assert!(
        app.status_text().contains("Unstaged"),
        "{}",
        app.status_text()
    );
    chr(&mut app, 'S');
    let staged = env.git(&["diff", "--cached", "--name-only"]);
    assert!(
        staged.contains("a.txt") && staged.contains("b.txt"),
        "{staged}"
    );
    assert!(
        app.status_text().contains("Staged all"),
        "{}",
        app.status_text()
    );
    chr(&mut app, 'U');
    assert_eq!(env.git(&["diff", "--cached", "--name-only"]).trim(), "");
    assert!(
        app.status_text().contains("Unstaged"),
        "{}",
        app.status_text()
    );

    // Discard asks first; cancelling keeps the file, confirming restores it.
    press(&mut app, KeyCode::Home);
    chr(&mut app, 'x');
    let confirm = render(&mut app);
    assert!(confirm.contains("Confirm"), "{confirm}");
    assert!(
        confirm.contains("Discard working tree changes to 'a.txt'?"),
        "{confirm}"
    );
    chr(&mut app, 'n');
    assert!(
        app.status_text().contains("Cancelled"),
        "{}",
        app.status_text()
    );
    assert_eq!(env.read("a.txt"), "one changed\n");
    chr(&mut app, 'x');
    chr(&mut app, 'y');
    assert_eq!(env.read("a.txt"), "one\n");
    assert_ok_footer(&mut app, "discard");

    // Commit editor: empty message is refused, Q types instead of quitting,
    // Esc cancels without committing, Ctrl+C clears.
    chr(&mut app, 'S');
    chr(&mut app, 'C');
    assert_eq!(app.screen(), Screen::Commit);
    let editor = render(&mut app);
    assert!(editor.contains("Ctrl+S"), "{editor}");
    ctrl(&mut app, 's');
    assert!(
        app.status_text().contains("Write a commit message first"),
        "{}",
        app.status_text()
    );
    chr(&mut app, 'Q');
    assert!(
        !app.should_quit(),
        "Q inside the commit editor must type, not quit"
    );
    type_text(&mut app, "first tui commit");
    let typed = render(&mut app);
    assert!(typed.contains("first tui commit"), "{typed}");
    ctrl(&mut app, 'c');
    assert!(
        app.status_text().contains("Cleared"),
        "{}",
        app.status_text()
    );
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), Screen::Changes);
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "initial commit"
    );

    chr(&mut app, 'C');
    assert_eq!(app.screen(), Screen::Commit);
    type_text(&mut app, "add b from tui");
    ctrl(&mut app, 's');
    assert_eq!(
        env.git(&["log", "-1", "--format=%s"]).trim(),
        "add b from tui"
    );
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert_eq!(app.screen(), Screen::Changes);
    assert_ok_footer(&mut app, "commit");
    let after = render(&mut app);
    assert!(after.contains("clean"), "{after}");

    // Q quits from normal screens.
    chr(&mut app, 'Q');
    assert!(app.should_quit());

    // Unknown screen names are a usage error.
    let repo = git2::Repository::open(&env.repo).unwrap();
    let ctx = Ctx::from_repo(repo).unwrap();
    let err = App::new(ctx, Some("not-a-screen"))
        .err()
        .expect("unknown screen must error");
    assert_eq!(err.exit_code(), 2);
    assert_eq!(
        env.kit(&["ui", "--screen", "not-a-screen"]).status.code(),
        Some(2)
    );
}

#[test]
fn dashboard_branches_history_tags_stash_and_recovery() {
    let (env, _guard) = setup();
    env.write("a.txt", "one\n");
    env.commit_all("initial commit");
    env.write("b.txt", "b\n");
    env.commit_all("second commit");

    let mut app = open_app(&env, Some("branches"));
    assert_eq!(app.screen(), Screen::Branches);
    let text = render(&mut app);
    assert!(text.contains("Branches"), "{text}");
    assert!(text.contains("main"), "{text}");

    // Create a branch through the prompt.
    chr(&mut app, 'n');
    let prompt = render(&mut app);
    assert!(prompt.contains("New branch name"), "{prompt}");
    type_text(&mut app, "feature");
    press(&mut app, KeyCode::Enter);
    assert!(branch_exists(&env, "feature"));
    assert!(
        app.status_text().contains("feature"),
        "{}",
        app.status_text()
    );
    assert_ok_footer(&mut app, "create branch");

    // Cancel a branch prompt with Esc: nothing is created.
    chr(&mut app, 'n');
    type_text(&mut app, "nope");
    press(&mut app, KeyCode::Esc);
    assert!(!branch_exists(&env, "nope"));
    assert!(
        app.status_text().contains("Cancelled"),
        "{}",
        app.status_text()
    );

    // Selection follows the current branch (main); move up to feature and rename.
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Up);
    assert_eq!(app.selected_index(), 0);
    chr(&mut app, 'r');
    let rename = render(&mut app);
    assert!(rename.contains("Rename branch 'feature' to"), "{rename}");
    ctrl(&mut app, 'u');
    type_text(&mut app, "topic");
    press(&mut app, KeyCode::Enter);
    assert!(!branch_exists(&env, "feature"));
    assert!(branch_exists(&env, "topic"));
    assert!(
        app.status_text().contains("Renamed"),
        "{}",
        app.status_text()
    );

    // Toggle remote-tracking branch visibility.
    let before = render(&mut app);
    assert!(before.contains("hide remote"), "{before}");
    chr(&mut app, 'a');
    let hidden = render(&mut app);
    assert!(hidden.contains("show remote"), "{hidden}");
    chr(&mut app, 'a');

    // Switch to topic, make a commit there through the UI.
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        env.git(&["symbolic-ref", "--short", "HEAD"]).trim(),
        "topic"
    );
    assert_ok_footer(&mut app, "switch to topic");

    env.write("topic.txt", "topic work\n");
    chr(&mut app, '2');
    chr(&mut app, 'S');
    chr(&mut app, 'C');
    type_text(&mut app, "topic work commit");
    ctrl(&mut app, 's');
    assert_eq!(
        env.git(&["log", "-1", "--format=%s", "topic"]).trim(),
        "topic work commit"
    );

    // Switch back to main, merge topic, then delete the merged branch.
    chr(&mut app, '5');
    assert_eq!(app.screen(), Screen::Branches);
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["symbolic-ref", "--short", "HEAD"]).trim(), "main");
    press(&mut app, KeyCode::Down);
    chr(&mut app, 'M');
    assert_eq!(env.read("topic.txt"), "topic work\n");
    assert_ok_footer(&mut app, "merge topic");
    // After a merge, refresh selects the current branch (main); pick topic again.
    press(&mut app, KeyCode::Down);
    chr(&mut app, 'd');
    assert!(!branch_exists(&env, "topic"));
    assert!(
        app.status_text().contains("Deleted branch"),
        "{}",
        app.status_text()
    );

    // Unmerged branch: plain delete reports an error; force delete asks first.
    chr(&mut app, 'n');
    type_text(&mut app, "scratch");
    press(&mut app, KeyCode::Enter);
    assert!(branch_exists(&env, "scratch"));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        env.git(&["symbolic-ref", "--short", "HEAD"]).trim(),
        "scratch"
    );
    env.write("scratch.txt", "scratch work\n");
    chr(&mut app, '2');
    chr(&mut app, 'S');
    chr(&mut app, 'C');
    type_text(&mut app, "scratch commit");
    ctrl(&mut app, 's');
    assert_eq!(
        env.git(&["log", "-1", "--format=%s", "scratch"]).trim(),
        "scratch commit"
    );
    chr(&mut app, '5');
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["symbolic-ref", "--short", "HEAD"]).trim(), "main");
    press(&mut app, KeyCode::Down);
    chr(&mut app, 'd');
    let err = assert_error_footer(&mut app, "unmerged delete");
    assert!(err.contains("scratch"), "{err}");
    assert!(branch_exists(&env, "scratch"));
    // A failed operation refreshes the list and returns selection to the
    // current branch (main); move back down to scratch before force-deleting.
    press(&mut app, KeyCode::Down);
    chr(&mut app, 'x');
    let confirm = render(&mut app);
    assert!(confirm.contains("Confirm"), "{confirm}");
    assert!(
        confirm.contains("Force-delete branch 'scratch'?"),
        "{confirm}"
    );
    chr(&mut app, 'n');
    assert!(branch_exists(&env, "scratch"));
    chr(&mut app, 'x');
    chr(&mut app, 'y');
    assert!(!branch_exists(&env, "scratch"));
    assert_ok_footer(&mut app, "force delete");

    // History screen: selection, filters, commit diff and tags.
    chr(&mut app, '6');
    assert_eq!(app.screen(), Screen::History);
    let hist = render(&mut app);
    assert!(hist.contains("History"), "{hist}");
    assert!(hist.contains("second commit"), "{hist}");
    assert!(hist.contains("topic work commit"), "{hist}");
    assert_eq!(app.selected_index(), 0);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Up);
    chr(&mut app, 'a');
    let branch_only = render(&mut app);
    assert!(branch_only.contains("current branch only"), "{branch_only}");
    chr(&mut app, 'a');
    let all = render(&mut app);
    assert!(all.contains("all branches"), "{all}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen(), Screen::Diff);
    let commit_diff = render(&mut app);
    assert!(commit_diff.contains("Diff"), "{commit_diff}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), Screen::History);

    chr(&mut app, 't');
    let tag_prompt = render(&mut app);
    assert!(tag_prompt.contains("Tag name"), "{tag_prompt}");
    type_text(&mut app, "v0.1.0");
    press(&mut app, KeyCode::Enter);
    let tag_msg = render(&mut app);
    assert!(tag_msg.contains("Message for tag 'v0.1.0'"), "{tag_msg}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["cat-file", "-t", "v0.1.0"]).trim(), "commit");
    assert_ok_footer(&mut app, "lightweight tag");

    chr(&mut app, 't');
    type_text(&mut app, "v0.2.0");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "release two");
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["cat-file", "-t", "v0.2.0"]).trim(), "tag");
    assert!(env.git(&["tag", "-n9", "v0.2.0"]).contains("release two"));
    assert_ok_footer(&mut app, "annotated tag");

    // Stash screen: stash with message, view, pop, stash plain, drop confirm,
    // apply keeping the stash.
    chr(&mut app, '8');
    assert_eq!(app.screen(), Screen::Stash);
    let empty = render(&mut app);
    assert!(empty.contains("Stash · 0 saved"), "{empty}");
    env.write("a.txt", "stash me\n");
    chr(&mut app, 'm');
    let stash_prompt = render(&mut app);
    assert!(stash_prompt.contains("Stash message"), "{stash_prompt}");
    type_text(&mut app, "tui wip");
    press(&mut app, KeyCode::Enter);
    assert!(stash_list(&env).contains("tui wip"), "{}", stash_list(&env));
    assert_eq!(env.read("a.txt"), "one\n");
    assert_ok_footer(&mut app, "stash push with message");
    let listed = render(&mut app);
    assert!(listed.contains("stash@{0}"), "{listed}");
    assert!(listed.contains("tui wip"), "{listed}");

    chr(&mut app, 'v');
    assert_eq!(app.screen(), Screen::Diff);
    let view = render(&mut app);
    assert!(view.contains("stash@{0}"), "{view}");
    assert!(view.contains("stash me"), "{view}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), Screen::Stash);

    chr(&mut app, 'p');
    assert_eq!(env.read("a.txt"), "stash me\n");
    assert_eq!(stash_list(&env).trim(), "");
    assert_ok_footer(&mut app, "stash pop");

    chr(&mut app, 's');
    assert_eq!(env.read("a.txt"), "one\n");
    assert_eq!(stash_list(&env).lines().count(), 1);
    let listed = render(&mut app);
    assert!(listed.contains("stash@{0}"), "{listed}");

    chr(&mut app, 'd');
    let confirm = render(&mut app);
    assert!(confirm.contains("Confirm"), "{confirm}");
    assert!(confirm.contains("Drop stash@{0}?"), "{confirm}");
    chr(&mut app, 'n');
    assert_eq!(stash_list(&env).lines().count(), 1);
    assert!(
        app.status_text().contains("Cancelled"),
        "{}",
        app.status_text()
    );
    chr(&mut app, 'd');
    chr(&mut app, 'y');
    assert_eq!(stash_list(&env).trim(), "");
    assert!(
        app.status_text().contains("Dropped"),
        "{}",
        app.status_text()
    );

    // Enter applies and keeps the stash entry.
    env.write("a.txt", "apply me\n");
    chr(&mut app, 's');
    assert_eq!(env.read("a.txt"), "one\n");
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.read("a.txt"), "apply me\n");
    assert_eq!(stash_list(&env).lines().count(), 1);
    assert_ok_footer(&mut app, "stash apply");
    chr(&mut app, 'd');
    chr(&mut app, 'y');
    assert_eq!(stash_list(&env).trim(), "");
    // Restore the tracked file to HEAD so later steps start clean.
    env.write("a.txt", "one\n");
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");

    // Recovery screen: undo with confirmation, then restore via the reflog.
    chr(&mut app, '9');
    assert_eq!(app.screen(), Screen::Recovery);
    let rec = render(&mut app);
    assert!(rec.contains("Recovery"), "{rec}");
    assert!(rec.contains("HEAD"), "{rec}");
    let before = head(&env);
    chr(&mut app, 'u');
    let confirm = render(&mut app);
    assert!(confirm.contains("Confirm"), "{confirm}");
    assert!(confirm.contains("Undo the last commit?"), "{confirm}");
    chr(&mut app, 'n');
    assert_eq!(head(&env), before);
    assert!(
        app.status_text().contains("Cancelled"),
        "{}",
        app.status_text()
    );

    chr(&mut app, 'u');
    chr(&mut app, 'y');
    let after_undo = head(&env);
    assert_ne!(after_undo, before);
    assert_eq!(after_undo, env.git(&["rev-parse", "HEAD~0"]).trim());
    let expected_parent = env
        .git(&["rev-parse", &format!("{before}^")])
        .trim()
        .to_string();
    assert_eq!(after_undo, expected_parent);
    assert!(env.git(&["status", "--porcelain"]).contains("A  topic.txt"));
    assert_ok_footer(&mut app, "undo");

    // Entry [0] is the undo itself; entry [1] produced the pre-undo commit.
    let rec = render(&mut app);
    assert!(rec.contains("[0]"), "{rec}");
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Enter);
    let confirm = render(&mut app);
    assert!(confirm.contains("Confirm"), "{confirm}");
    assert!(
        confirm.contains("Restore your branch and tracked files to"),
        "{confirm}"
    );
    chr(&mut app, 'n');
    assert_eq!(head(&env), after_undo);
    press(&mut app, KeyCode::Enter);
    chr(&mut app, 'y');
    assert_eq!(head(&env), before);
    assert_eq!(env.git(&["status", "--porcelain"]).trim(), "");
    assert_ok_footer(&mut app, "recover restore");
    assert!(env.repo.join("topic.txt").is_file());
}

#[test]
fn dashboard_remotes_push_fetch_pull_and_management() {
    let (env, _guard) = setup();
    env.write("a.txt", "one\n");
    env.commit_all("initial commit");
    let bare1 = env.bare_remote("origin", "main");
    let bare2 = env.bare_remote("mirror", "main");
    let bare1_s = bare1.to_str().unwrap().to_string();
    let bare2_s = bare2.to_str().unwrap().to_string();

    let mut app = open_app(&env, Some("remotes"));
    assert_eq!(app.screen(), Screen::Remotes);
    let text = render(&mut app);
    assert!(text.contains("Remotes · 0 configured"), "{text}");

    // Add a remote through the two-step prompt.
    chr(&mut app, 'a');
    let prompt = render(&mut app);
    assert!(prompt.contains("Remote name"), "{prompt}");
    type_text(&mut app, "origin");
    press(&mut app, KeyCode::Enter);
    let url_prompt = render(&mut app);
    assert!(
        url_prompt.contains("Remote URL for 'origin'"),
        "{url_prompt}"
    );
    type_text(&mut app, &bare1_s);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["remote"]).trim(), "origin");
    assert_eq!(env.git(&["remote", "get-url", "origin"]).trim(), bare1_s);
    assert_ok_footer(&mut app, "add remote");
    let listed = render(&mut app);
    assert!(listed.contains("origin"), "{listed}");
    assert!(listed.contains(&bare1_s), "{listed}");

    // Push sets upstream; pull, fetch and sync succeed with no changes.
    chr(&mut app, 'p');
    assert_ok_footer(&mut app, "push");
    let bare_head = env.git_in(&bare1, &["rev-parse", "refs/heads/main"]);
    assert!(
        bare_head.status.success(),
        "{}",
        String::from_utf8_lossy(&bare_head.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&bare_head.stdout).trim(),
        head(&env)
    );
    let after_push = render(&mut app);
    assert!(after_push.contains("origin/main"), "{after_push}");

    chr(&mut app, 'l');
    assert_ok_footer(&mut app, "pull (up to date)");
    chr(&mut app, 'f');
    assert_ok_footer(&mut app, "fetch");
    chr(&mut app, 's');
    assert_ok_footer(&mut app, "sync");

    // Rename remote and back.
    chr(&mut app, 'n');
    let rename = render(&mut app);
    assert!(rename.contains("Rename remote 'origin' to"), "{rename}");
    ctrl(&mut app, 'u');
    type_text(&mut app, "upstream");
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["remote"]).trim(), "upstream");
    assert_ok_footer(&mut app, "rename remote");
    chr(&mut app, 'n');
    ctrl(&mut app, 'u');
    type_text(&mut app, "origin");
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["remote"]).trim(), "origin");
    assert_ok_footer(&mut app, "rename remote back");

    // Change URL to the mirror and back.
    chr(&mut app, 'e');
    let edit = render(&mut app);
    assert!(edit.contains("New URL for remote 'origin'"), "{edit}");
    ctrl(&mut app, 'u');
    type_text(&mut app, &bare2_s);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["remote", "get-url", "origin"]).trim(), bare2_s);
    assert_ok_footer(&mut app, "set remote url");
    chr(&mut app, 'e');
    ctrl(&mut app, 'u');
    type_text(&mut app, &bare1_s);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.git(&["remote", "get-url", "origin"]).trim(), bare1_s);

    // Remove asks first; cancelling keeps it, confirming removes it.
    chr(&mut app, 'r');
    let confirm = render(&mut app);
    assert!(confirm.contains("Confirm"), "{confirm}");
    assert!(confirm.contains("Remove remote 'origin'?"), "{confirm}");
    chr(&mut app, 'n');
    assert_eq!(env.git(&["remote"]).trim(), "origin");
    assert!(
        app.status_text().contains("Cancelled"),
        "{}",
        app.status_text()
    );
    chr(&mut app, 'r');
    chr(&mut app, 'y');
    assert_eq!(env.git(&["remote"]).trim(), "");
    assert_eq!(app.selected_index(), 0);
    assert_ok_footer(&mut app, "remove remote");
    let empty = render(&mut app);
    assert!(empty.contains("Remotes · 0 configured"), "{empty}");

    // Pushing with no remote configured shows an error footer, not a crash.
    // Uppercase P is the global push shortcut; lowercase p acts on the
    // selected remote, and there is none left here.
    chr(&mut app, 'P');
    let err = assert_error_footer(&mut app, "push without remotes");
    assert!(err.contains("remote") || err.contains("Remote"), "{err}");
}

#[test]
fn dashboard_settings_themes_mouse_and_small_terminal() {
    let (env, _guard) = setup();
    env.write("a.txt", "one\n");
    env.commit_all("initial commit");
    for i in 1..=5 {
        env.write(&format!("u{i}.txt"), &format!("untracked {i}\n"));
    }

    let mut app = open_app(&env, Some("settings"));
    let initial = render(&mut app);
    assert!(initial.contains("Settings"), "{initial}");
    assert!(initial.contains("ui.theme"), "{initial}");
    assert!(initial.contains("[kit]"), "{initial}");
    assert!(initial.contains("user.name"), "{initial}");
    assert!(initial.contains("[Git]"), "{initial}");
    assert_eq!(app.selected_index(), 0);

    // Theme cycling writes local config and changes the rendered palette.
    let (_, dark_bg) = render_to(&mut app, 112, 40);
    chr(&mut app, '1');
    chr(&mut app, '0');
    assert_eq!(app.screen(), Screen::Settings);
    press(&mut app, KeyCode::Enter);
    let (light_text, light_bg) = render_to(&mut app, 112, 40);
    assert!(light_text.contains("light"), "{light_text}");
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "light");
    assert_ne!(light_bg, dark_bg);
    press(&mut app, KeyCode::Enter);
    let (plain_text, plain_bg) = render_to(&mut app, 112, 40);
    assert!(plain_text.contains("plain"), "{plain_text}");
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "plain");
    assert_ne!(plain_bg, light_bg);
    assert_ne!(plain_bg, dark_bg);
    press(&mut app, KeyCode::Enter);
    let (dark_text, dark_bg2) = render_to(&mut app, 112, 40);
    assert!(dark_text.contains("dark"), "{dark_text}");
    assert_eq!(env.ok(&["config", "get", "ui.theme"]).trim(), "dark");
    assert_eq!(dark_bg2, dark_bg);

    // Toggle mouse off, verify wheel and sidebar clicks are ignored.
    assert_eq!(app.selected_index(), 0);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.ok(&["config", "get", "ui.mouse"]).trim(), "false");
    chr(&mut app, '2');
    assert_eq!(app.screen(), Screen::Changes);
    let _ = render(&mut app);
    press(&mut app, KeyCode::Home);
    assert_eq!(app.selected_index(), 0);
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 40,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(
        app.selected_index(),
        0,
        "scroll must be ignored when ui.mouse = false"
    );
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: 7, // History row in the sidebar
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(
        app.screen(),
        Screen::Changes,
        "sidebar click must be ignored when ui.mouse = false"
    );

    // Toggle mouse back on from Settings.
    chr(&mut app, '0');
    assert_eq!(app.screen(), Screen::Settings);
    assert_eq!(app.selected_index(), 1);
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.ok(&["config", "get", "ui.mouse"]).trim(), "true");
    chr(&mut app, '2');
    let _ = render(&mut app);
    press(&mut app, KeyCode::Home);
    assert_eq!(app.selected_index(), 0);
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 40,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.selected_index(), 3, "wheel scrolls by three rows");
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 40,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.selected_index(), 0);
    // Click a row in the main list to select it.
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 40,
        row: 3, // second row of the list (inner rows start at y = 2)
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.selected_index(), 1);
    // Sidebar clicks switch screens.
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: 7, // History (index 5 -> row 2 + 5)
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.screen(), Screen::History);
    let _ = render(&mut app);
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: 11, // Settings (index 9 -> row 2 + 9)
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(app.screen(), Screen::Settings);

    // Settings: text prompts validate and write through to kit/Git config.
    let _ = render(&mut app);
    press(&mut app, KeyCode::Home);
    for _ in 0..8 {
        press(&mut app, KeyCode::Down);
    }
    assert_eq!(app.selected_index(), 8);
    let selected = render(&mut app);
    assert!(selected.contains("core.default_branch"), "{selected}");
    press(&mut app, KeyCode::Enter);
    let prompt = render(&mut app);
    assert!(prompt.contains("Value for core.default_branch"), "{prompt}");
    ctrl(&mut app, 'u');
    press(&mut app, KeyCode::Enter);
    let invalid = render(&mut app);
    assert!(
        invalid.contains("This setting cannot be empty."),
        "{invalid}"
    );
    assert_eq!(
        env.ok(&["config", "get", "core.default_branch"]).trim(),
        "main"
    );
    type_text(&mut app, "trunk");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        env.ok(&["config", "get", "core.default_branch"]).trim(),
        "trunk"
    );
    assert_ok_footer(&mut app, "set core.default_branch");
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'u');
    type_text(&mut app, "main");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        env.ok(&["config", "get", "core.default_branch"]).trim(),
        "main"
    );

    // core.editor (index 9) is a kit setting; user.name (index 10) is Git.
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 9);
    press(&mut app, KeyCode::Enter);
    let editor_prompt = render(&mut app);
    assert!(
        editor_prompt.contains("Value for core.editor"),
        "{editor_prompt}"
    );
    ctrl(&mut app, 'u');
    type_text(&mut app, "vi");
    press(&mut app, KeyCode::Enter);
    assert_eq!(env.ok(&["config", "get", "core.editor"]).trim(), "vi");
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_index(), 10);
    press(&mut app, KeyCode::Enter);
    let name_prompt = render(&mut app);
    assert!(name_prompt.contains("Value for user.name"), "{name_prompt}");
    ctrl(&mut app, 'u');
    type_text(&mut app, "TUI Tester");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        env.git(&["config", "--get", "user.name"]).trim(),
        "TUI Tester"
    );
    assert_ok_footer(&mut app, "set user.name");
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'u');
    type_text(&mut app, "Kit Tester");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        env.git(&["config", "--get", "user.name"]).trim(),
        "Kit Tester"
    );

    // Cycle workflow.default_pull_strategy (index 4) through its values.
    press(&mut app, KeyCode::Home);
    for _ in 0..4 {
        press(&mut app, KeyCode::Down);
    }
    assert_eq!(app.selected_index(), 4);
    for expected in ["merge", "rebase", "ff-only"] {
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            env.ok(&["config", "get", "workflow.default_pull_strategy"])
                .trim(),
            expected
        );
    }

    // Tiny terminals render an explanatory message instead of panicking.
    let tiny = TestBackend::new(20, 5);
    let mut terminal = Terminal::new(tiny).expect("tiny terminal");
    terminal.draw(|f| app.render(f)).expect("draw tiny");
    let buf = terminal.backend().buffer();
    let mut tiny_text = String::new();
    for y in 0..5 {
        for x in 0..20 {
            tiny_text.push_str(buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "));
        }
        tiny_text.push('\n');
    }
    assert!(tiny_text.contains("Terminal too small"), "{tiny_text}");
}
