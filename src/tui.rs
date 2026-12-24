//! Interactive terminal dashboard (Ratatui + Crossterm).
//!
//! The dashboard is a thin visual layer over the same repository operations
//! the CLI uses. Every action performs a real operation; nothing is simulated.
//! Output that operations print is captured in memory and shown in the status
//! bar so it never corrupts the screen.

use crate::ctx::{operation_in_progress, resolve_commit, short_oid, Ctx};
use crate::error::git_error;
use crate::ops::config_cmd::{self, KIT_KEYS};
use crate::ops::{
    branch, commit, diff, log, merge, rebase, remote, restore, stash, status, tag, undo,
};
use crate::term::Ui;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use kit_core::config::KitConfig;
use kit_core::error::{ErrorKind, KitError, Result};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use ratatui::{Frame, Terminal};
use std::io::{IsTerminal, Stdout};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy)]
struct Palette {
    bg: Color,
    panel_bg: Color,
    header_bg: Color,
    footer_bg: Color,
    popup_bg: Color,
    confirm_bg: Color,
    sel_bg: Color,
    sky: Color,
    sky_dim: Color,
    text: Color,
    bright: Color,
    muted: Color,
    green: Color,
    red: Color,
    yellow: Color,
    orange: Color,
    on_accent: Color,
}

impl Palette {
    fn from_name(name: &str) -> Palette {
        match name.trim().to_ascii_lowercase().as_str() {
            "light" => Palette {
                bg: Color::Rgb(244, 247, 251),
                panel_bg: Color::Rgb(255, 255, 255),
                header_bg: Color::Rgb(224, 235, 246),
                footer_bg: Color::Rgb(232, 240, 247),
                popup_bg: Color::Rgb(240, 246, 252),
                confirm_bg: Color::Rgb(252, 246, 230),
                sel_bg: Color::Rgb(198, 226, 246),
                sky: Color::Rgb(8, 108, 158),
                sky_dim: Color::Rgb(104, 142, 170),
                text: Color::Rgb(24, 34, 46),
                bright: Color::Rgb(8, 16, 26),
                muted: Color::Rgb(98, 116, 134),
                green: Color::Rgb(20, 124, 66),
                red: Color::Rgb(184, 44, 54),
                yellow: Color::Rgb(148, 100, 0),
                orange: Color::Rgb(180, 88, 18),
                on_accent: Color::Rgb(255, 255, 255),
            },
            "plain" => Palette {
                bg: Color::Reset,
                panel_bg: Color::Reset,
                header_bg: Color::Reset,
                footer_bg: Color::Reset,
                popup_bg: Color::Reset,
                confirm_bg: Color::Reset,
                sel_bg: Color::Reset,
                sky: Color::Cyan,
                sky_dim: Color::DarkGray,
                text: Color::Reset,
                bright: Color::Reset,
                muted: Color::DarkGray,
                green: Color::Green,
                red: Color::Red,
                yellow: Color::Yellow,
                orange: Color::LightRed,
                on_accent: Color::Black,
            },
            _ => Palette {
                bg: Color::Rgb(8, 13, 20),
                panel_bg: Color::Rgb(11, 18, 27),
                header_bg: Color::Rgb(13, 22, 33),
                footer_bg: Color::Rgb(11, 18, 27),
                popup_bg: Color::Rgb(14, 24, 36),
                confirm_bg: Color::Rgb(20, 22, 24),
                sel_bg: Color::Rgb(22, 56, 80),
                sky: Color::Rgb(135, 215, 255),
                sky_dim: Color::Rgb(72, 118, 148),
                text: Color::Rgb(226, 236, 244),
                bright: Color::Rgb(250, 252, 255),
                muted: Color::Rgb(132, 152, 170),
                green: Color::Rgb(126, 217, 150),
                red: Color::Rgb(240, 113, 120),
                yellow: Color::Rgb(240, 200, 110),
                orange: Color::Rgb(240, 160, 96),
                on_accent: Color::Rgb(8, 13, 20),
            },
        }
    }
}

const SETTING_KEYS: &[&str] = &[
    "ui.theme",
    "ui.mouse",
    "ui.animations",
    "ui.dashboard_on_start",
    "workflow.default_pull_strategy",
    "workflow.confirm_destructive_actions",
    "workflow.automatic_recovery",
    "workflow.run_hooks",
    "core.default_branch",
    "core.editor",
    "user.name",
    "user.email",
    "commit.gpgsign",
];

/// Dashboard screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Overview,
    Changes,
    Diff,
    Commit,
    Branches,
    History,
    Remotes,
    Stash,
    Recovery,
    Settings,
    Help,
}

impl Screen {
    pub const ALL: [Screen; 11] = [
        Screen::Overview,
        Screen::Changes,
        Screen::Diff,
        Screen::Commit,
        Screen::Branches,
        Screen::History,
        Screen::Remotes,
        Screen::Stash,
        Screen::Recovery,
        Screen::Settings,
        Screen::Help,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Screen::Overview => "Overview",
            Screen::Changes => "Changes",
            Screen::Diff => "Diff",
            Screen::Commit => "Commit",
            Screen::Branches => "Branches",
            Screen::History => "History",
            Screen::Remotes => "Remotes",
            Screen::Stash => "Stash",
            Screen::Recovery => "Recovery",
            Screen::Settings => "Settings",
            Screen::Help => "Help",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Screen::Overview => "◆",
            Screen::Changes => "±",
            Screen::Diff => "≋",
            Screen::Commit => "✎",
            Screen::Branches => "⑂",
            Screen::History => "◷",
            Screen::Remotes => "⇅",
            Screen::Stash => "▣",
            Screen::Recovery => "↺",
            Screen::Settings => "⚙",
            Screen::Help => "?",
        }
    }

    fn from_name(name: &str) -> Option<Screen> {
        match name.trim().to_ascii_lowercase().as_str() {
            "overview" | "home" | "dashboard" => Some(Screen::Overview),
            "changes" | "change" | "status" => Some(Screen::Changes),
            "diff" | "difference" | "differences" => Some(Screen::Diff),
            "commit" | "editor" | "save" => Some(Screen::Commit),
            "branches" | "branch" => Some(Screen::Branches),
            "history" | "log" => Some(Screen::History),
            "remotes" | "remote" | "sync" => Some(Screen::Remotes),
            "stash" | "stashes" => Some(Screen::Stash),
            "recovery" | "recover" | "reflog" => Some(Screen::Recovery),
            "settings" | "setting" | "config" | "preferences" => Some(Screen::Settings),
            "help" | "keys" => Some(Screen::Help),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DiffMode {
    Worktree,
    Staged,
    File(String),
    Commit(String),
    Text(String, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Info,
    Ok,
    Error,
}

#[derive(Debug, Clone)]
struct SettingItem {
    key: String,
    value: Option<String>,
    is_git: bool,
}

#[derive(Debug, Clone)]
enum PromptKind {
    NewBranch,
    RenameBranch(String),
    AddRemoteName,
    AddRemoteUrl(String),
    RemoteSetUrl(String),
    RenameRemote(String),
    TagName,
    TagMessage { name: String, oid: String },
    NewStashMessage,
    SettingValue(String),
}

#[derive(Debug, Clone)]
struct Prompt {
    title: String,
    value: String,
    kind: PromptKind,
    error: String,
    secret: bool,
}

#[derive(Debug, Clone)]
enum ConfirmAction {
    Undo,
    DropStash(usize),
    DeleteBranch(String, bool),
    RemoveRemote(String),
    DiscardFile(String),
    RestoreRecovery(usize),
}

#[derive(Debug, Clone)]
struct Confirm {
    prompt: String,
    action: ConfirmAction,
}

/// Geometry remembered from the last frame for mouse clicks.
#[derive(Debug, Clone, Copy, Default)]
struct Geometry {
    sidebar: Rect,
    sidebar_len: usize,
    main: Rect,
    main_is_list: bool,
    list_start: usize,
    list_height: usize,
}

/// The dashboard application state.
pub struct App {
    ctx: Ctx,
    screen: Screen,
    prev_screen: Screen,
    should_quit: bool,
    ui: Ui,
    buf: Arc<Mutex<Vec<String>>>,
    status: String,
    detail: String,
    status_kind: StatusKind,

    report: Option<status::StatusReport>,
    overview_recent: Vec<log::LogEntry>,

    changes_sel: usize,
    diff_mode: DiffMode,
    diff_title: String,
    diff_lines: Vec<String>,
    view_scroll: usize,
    view_height: usize,
    view_len: usize,

    commit_msg: String,

    branch_sel: usize,
    branch_include_remote: bool,
    branches: Vec<branch::BranchInfo>,

    history_sel: usize,
    history_all: bool,
    history_entries: Vec<log::LogEntry>,

    remote_sel: usize,
    remotes: Vec<remote::RemoteInfo>,

    stash_sel: usize,
    stash_entries: Vec<stash::StashEntry>,

    recovery_sel: usize,
    recovery_entries: Vec<undo::RecoverEntry>,

    settings_sel: usize,
    settings: Vec<SettingItem>,

    prompt: Option<Prompt>,
    confirm: Option<Confirm>,
    geom: Geometry,
    help_scroll: usize,
    pal: Palette,
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Open the dashboard from a parsed `kit ui` command.
pub fn run(ctx: &Ctx, screen: Option<&str>, _ui: &Ui) -> Result<()> {
    let repo =
        git2::Repository::discover(&ctx.root).map_err(|e| git_error(e, "open repository"))?;
    let owned = Ctx::from_repo(repo)?;
    let mut app = App::new(owned, screen)?;
    run_terminal(&mut app)
}

/// Bare `kit`: open the dashboard when interactive; otherwise print the overview.
pub fn launch_default(_ui: &Ui) -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        let _ = crate::help::print_help(None);
        return Ok(());
    }
    let ctx = match Ctx::discover() {
        Ok(c) => c,
        Err(mut e) if e.kind == ErrorKind::NotRepository => {
            e.hints = vec![
                "Change into a repository and run `kit` again, or create one with `kit init`."
                    .into(),
                "Run `kit help` for the command overview and `kit examples` for recipes.".into(),
            ];
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    if !ctx.cfg.ui.dashboard_on_start {
        // The user prefers a plain overview from bare `kit`.
        let plain = Ui::capturing(false).0;
        let report = status::collect_status(&ctx.repo)?;
        status::print_status(&plain, &report)?;
        let opts = log::LogOptions {
            limit: Some(5),
            oneline: true,
            ..Default::default()
        };
        let out = log::LogOutput {
            commits: log::collect_log(&ctx, &opts, &plain)?,
        };
        if !out.commits.is_empty() {
            plain.say("");
            log::print_log(&plain, &out, &opts)?;
        }
        plain.say("");
        plain.say("Dashboard disabled (ui.dashboard_on_start = false). Run `kit ui` to open it, or `kit config set ui.dashboard_on_start true`.");
        return Ok(());
    }
    let mut app = App::new(ctx, None)?;
    run_terminal(&mut app)
}

fn io_err(e: std::io::Error) -> KitError {
    KitError::generic(format!("Terminal error: {e}"))
}

/// Restores the terminal even if the event loop panics or returns early.
struct TerminalGuard {
    mouse: bool,
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut out = std::io::stdout();
        if self.mouse {
            let _ = execute!(out, DisableMouseCapture);
        }
        let _ = execute!(out, LeaveAlternateScreen, crossterm::cursor::Show);
    }
}

fn run_terminal(app: &mut App) -> Result<()> {
    let mouse = app.ctx.cfg.ui.mouse;
    enable_raw_mode().map_err(io_err)?;
    let _guard = TerminalGuard { mouse };
    {
        let mut stdout = std::io::stdout();
        execute!(stdout, EnterAlternateScreen).map_err(io_err)?;
        if mouse {
            execute!(stdout, EnableMouseCapture).map_err(io_err)?;
        }
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend).map_err(io_err)?;
        let res = event_loop(&mut terminal, app);
        let _ = terminal.show_cursor();
        res
    }
}

type KitTerminal = Terminal<CrosstermBackend<Stdout>>;

fn event_loop(terminal: &mut KitTerminal, app: &mut App) -> Result<()> {
    loop {
        terminal.draw(|f| app.render(f)).map_err(io_err)?;
        if app.should_quit {
            return Ok(());
        }
        let ev = event::read().map_err(io_err)?;
        app.handle_event(ev);
    }
}

// ---------------------------------------------------------------------------
// App construction and data refresh
// ---------------------------------------------------------------------------

impl App {
    /// Build the dashboard state for `ctx`, optionally starting on a screen.
    pub fn new(ctx: Ctx, screen: Option<&str>) -> Result<Self> {
        let start = match screen {
            Some(name) => Screen::from_name(name).ok_or_else(|| {
                KitError::usage(format!("Unknown dashboard screen '{name}'.")).with_hints([
                    format!(
                        "Available screens: {}.",
                        Screen::ALL
                            .iter()
                            .map(|s| s.title().to_ascii_lowercase())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ])
            })?,
            None => Screen::Overview,
        };
        let (ui, buf) = Ui::capturing(false);
        let mut app = App {
            ctx,
            screen: start,
            prev_screen: Screen::Overview,
            should_quit: false,
            ui,
            buf,
            status: String::new(),
            detail: String::new(),
            status_kind: StatusKind::Info,
            report: None,
            overview_recent: Vec::new(),
            changes_sel: 0,
            diff_mode: DiffMode::Worktree,
            diff_title: String::new(),
            diff_lines: Vec::new(),
            view_scroll: 0,
            view_height: 10,
            view_len: 0,
            commit_msg: String::new(),
            branch_sel: 0,
            branch_include_remote: true,
            branches: Vec::new(),
            history_sel: 0,
            history_all: true,
            history_entries: Vec::new(),
            remote_sel: 0,
            remotes: Vec::new(),
            stash_sel: 0,
            stash_entries: Vec::new(),
            recovery_sel: 0,
            recovery_entries: Vec::new(),
            settings_sel: 0,
            settings: Vec::new(),
            prompt: None,
            confirm: None,
            geom: Geometry::default(),
            help_scroll: 0,
            pal: Palette::from_name("dark"),
        };
        app.refresh();
        app.set_info("Ready. Press ? for keys and help, Q to quit.");
        Ok(app)
    }

    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Current status-bar message (used by tests).
    pub fn status_text(&self) -> &str {
        &self.status
    }

    /// Index of the selected row on the current list screen (used by tests).
    pub fn selected_index(&self) -> usize {
        self.current_sel()
    }

    fn clear_capture(&self) {
        if let Ok(mut b) = self.buf.lock() {
            b.clear();
        }
    }

    fn drain_capture(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(mut b) = self.buf.lock() {
            out.extend(b.drain(..));
        }
        out
    }

    fn set_info(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.detail.clear();
        self.status_kind = StatusKind::Info;
    }

    fn set_ok(&mut self, msg: impl Into<String>, detail: impl Into<String>) {
        self.status = msg.into();
        self.detail = detail.into();
        self.status_kind = StatusKind::Ok;
    }

    fn set_err(&mut self, e: KitError) {
        if e.kind == ErrorKind::Cancelled {
            self.set_info(e.message);
            return;
        }
        let mut det = String::new();
        if let Some(c) = &e.changed {
            det.push_str(c);
        }
        for (i, h) in e.hints.iter().enumerate() {
            if !det.is_empty() {
                det.push_str("  ");
            }
            if i < 4 {
                det.push_str("→ ");
                det.push_str(h);
            }
        }
        self.status = e.message;
        self.detail = det;
        self.status_kind = StatusKind::Error;
    }

    /// Consume buffered operation output and update the status bar.
    /// Returns true on success.
    fn finish(&mut self, res: Result<()>, success: Option<String>) -> bool {
        let lines = self.drain_capture();
        match res {
            Ok(()) => {
                let mut nonempty = lines.iter().filter(|l| !l.trim().is_empty());
                let first = nonempty.next().cloned();
                let rest: Vec<String> = nonempty.cloned().collect();
                let msg = first.or(success).unwrap_or_else(|| "Done.".to_string());
                let detail = rest.join("  ");
                self.set_ok(msg, detail);
                true
            }
            Err(e) => {
                if !lines.is_empty() {
                    self.clear_capture();
                }
                self.set_err(e);
                false
            }
        }
    }

    fn run_op<F>(&mut self, success: Option<String>, f: F)
    where
        F: FnOnce(&Ctx, &Ui) -> Result<()>,
    {
        self.clear_capture();
        let res = {
            let ctx = &self.ctx;
            let ui = &self.ui;
            f(ctx, ui)
        };
        self.finish(res, success);
        self.refresh();
    }

    fn compute_diff(&self, mode: &DiffMode) -> Result<(String, String)> {
        let ctx = &self.ctx;
        let ui = &self.ui;
        match mode {
            DiffMode::Worktree => {
                let out = diff::diff_worktree(ctx, &[], true, ui)?;
                Ok((
                    "Working tree · changes not yet staged".to_string(),
                    out.patch.unwrap_or_default(),
                ))
            }
            DiffMode::Staged => {
                let out = diff::diff_staged(ctx, &[], true, ui)?;
                Ok((
                    "Staged changes · what the next commit will contain".to_string(),
                    out.patch.unwrap_or_default(),
                ))
            }
            DiffMode::File(p) => {
                let specs = vec![p.clone()];
                let out = diff::diff_worktree(ctx, &specs, true, ui)?;
                let patch = out.patch.unwrap_or_default();
                if patch.trim().is_empty() {
                    let staged = diff::diff_staged(ctx, &specs, true, ui)?;
                    Ok((
                        format!("{p} · staged changes"),
                        staged.patch.unwrap_or_default(),
                    ))
                } else {
                    Ok((format!("{p} · working tree changes"), patch))
                }
            }
            DiffMode::Commit(rev) => {
                let commit = resolve_commit(&ctx.repo, rev)?;
                let parent = commit.parent(0).ok();
                let out = diff::diff_commits(&ctx.repo, parent.as_ref(), &commit, &[], true, ui)?;
                let title = format!(
                    "Commit {} · {}",
                    short_oid(&commit.id()),
                    commit.summary().unwrap_or("")
                );
                Ok((title, out.patch.unwrap_or_default()))
            }
            DiffMode::Text(title, text) => Ok((title.clone(), text.clone())),
        }
    }

    fn refresh(&mut self) {
        self.clear_capture();
        match self.screen {
            Screen::Overview => {
                let rep = status::collect_status(&self.ctx.repo);
                match rep {
                    Ok(r) => {
                        if r.conflicted_count > 0 {
                            self.changes_sel =
                                self.changes_sel.min(r.files.len().saturating_sub(1));
                        }
                        self.report = Some(r);
                    }
                    Err(e) => self.set_err(e),
                }
                let opts = log::LogOptions {
                    limit: Some(5),
                    ..Default::default()
                };
                let entries = log::collect_log(&self.ctx, &opts, &self.ui);
                self.overview_recent = entries.unwrap_or_default();
            }
            Screen::Changes | Screen::Commit => {
                let rep = status::collect_status(&self.ctx.repo);
                match rep {
                    Ok(r) => self.report = Some(r),
                    Err(e) => self.set_err(e),
                }
            }
            Screen::Diff => {
                let mode = self.diff_mode.clone();
                let res = self.compute_diff(&mode);
                match res {
                    Ok((title, patch)) => {
                        self.diff_title = title;
                        self.diff_lines = if patch.trim().is_empty() {
                            Vec::new()
                        } else {
                            patch.lines().map(|l| l.to_string()).collect()
                        };
                    }
                    Err(e) => {
                        self.diff_title = "Diff".into();
                        self.diff_lines.clear();
                        let _ = self.finish(Err(e), None);
                    }
                }
            }
            Screen::Branches => {
                let res = branch::list_branches(&self.ctx, self.branch_include_remote);
                match res {
                    Ok(list) => {
                        let cur = list.current.as_deref();
                        let cur_idx = list
                            .branches
                            .iter()
                            .position(|b| Some(b.name.as_str()) == cur);
                        self.branches = list.branches;
                        if let Some(i) = cur_idx {
                            self.branch_sel = i;
                        }
                    }
                    Err(e) => self.set_err(e),
                }
            }
            Screen::History => {
                let opts = log::LogOptions {
                    all: self.history_all,
                    limit: Some(500),
                    graph: true,
                    ..Default::default()
                };
                let res = log::collect_log(&self.ctx, &opts, &self.ui);
                match res {
                    Ok(entries) => self.history_entries = entries,
                    Err(_) => self.history_entries.clear(),
                }
            }
            Screen::Remotes => {
                let res = remote::list_remotes(&self.ctx);
                match res {
                    Ok(list) => self.remotes = list.remotes,
                    Err(e) => self.set_err(e),
                }
            }
            Screen::Stash => {
                let res = stash::list(&self.ctx, &self.ui);
                match res {
                    Ok(list) => self.stash_entries = list,
                    Err(e) => self.set_err(e),
                }
            }
            Screen::Recovery => {
                let res = undo::recover_list(&self.ctx);
                match res {
                    Ok(list) => self.recovery_entries = list.entries,
                    Err(e) => {
                        self.recovery_entries.clear();
                        self.set_err(e);
                    }
                }
            }
            Screen::Settings => self.reload_settings(),
            Screen::Help => {}
        }
        let len = self.current_len();
        let cur = self.current_sel();
        if len == 0 {
            self.set_current_sel(0);
        } else if cur >= len {
            self.set_current_sel(len - 1);
        }
        self.drain_capture();
    }

    fn reload_settings(&mut self) {
        let mut items = Vec::new();
        for key in SETTING_KEYS {
            let value = config_cmd::get(Some(&self.ctx), key, false, false)
                .ok()
                .and_then(|v| v.value);
            items.push(SettingItem {
                key: (*key).to_string(),
                value,
                is_git: !KIT_KEYS.contains(key),
            });
        }
        self.settings = items;
    }

    fn apply_setting(&mut self, key: &str, value: &str) {
        self.clear_capture();
        let res = config_cmd::set(Some(&self.ctx), key, value, false, false).map(|_| ());
        if res.is_ok() {
            match KitConfig::load(Some(&self.ctx.root)) {
                Ok(c) => self.ctx.cfg = c,
                Err(e) => {
                    self.set_err(e);
                    self.refresh();
                    return;
                }
            }
            self.finish(res, Some(format!("Set {key} = {value}.")));
        } else {
            self.finish(res, None);
        }
        self.refresh();
    }

    // -----------------------------------------------------------------------
    // Selection helpers
    // -----------------------------------------------------------------------

    fn current_len(&self) -> usize {
        match self.screen {
            Screen::Changes | Screen::Commit => {
                self.report.as_ref().map(|r| r.files.len()).unwrap_or(0)
            }
            Screen::Branches => self.branches.len(),
            Screen::History => self.history_entries.len(),
            Screen::Remotes => self.remotes.len(),
            Screen::Stash => self.stash_entries.len(),
            Screen::Recovery => self.recovery_entries.len(),
            Screen::Settings => self.settings.len(),
            _ => 0,
        }
    }

    fn current_sel(&self) -> usize {
        match self.screen {
            Screen::Changes | Screen::Commit => self.changes_sel,
            Screen::Branches => self.branch_sel,
            Screen::History => self.history_sel,
            Screen::Remotes => self.remote_sel,
            Screen::Stash => self.stash_sel,
            Screen::Recovery => self.recovery_sel,
            Screen::Settings => self.settings_sel,
            _ => 0,
        }
    }

    fn set_current_sel(&mut self, v: usize) {
        match self.screen {
            Screen::Changes | Screen::Commit => self.changes_sel = v,
            Screen::Branches => self.branch_sel = v,
            Screen::History => self.history_sel = v,
            Screen::Remotes => self.remote_sel = v,
            Screen::Stash => self.stash_sel = v,
            Screen::Recovery => self.recovery_sel = v,
            Screen::Settings => self.settings_sel = v,
            _ => {}
        }
    }

    fn is_text_view(&self) -> bool {
        matches!(self.screen, Screen::Overview | Screen::Diff | Screen::Help)
    }

    fn list_height_guess(&self) -> usize {
        if self.geom.main_is_list && self.geom.list_height > 0 {
            self.geom.list_height
        } else {
            10
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.is_text_view() {
            if self.screen == Screen::Help {
                self.help_scroll = self.scroll_clamped(self.help_scroll, delta, self.view_len);
            } else {
                self.view_scroll = self.scroll_clamped(self.view_scroll, delta, self.view_len);
            }
            return;
        }
        let len = self.current_len();
        if len == 0 {
            return;
        }
        let cur = self.current_sel() as isize;
        let next = (cur + delta).clamp(0, len as isize - 1) as usize;
        self.set_current_sel(next);
    }

    fn scroll_clamped(&self, cur: usize, delta: isize, len: usize) -> usize {
        let height = self.view_height.max(1);
        let max = len.saturating_sub(height);
        let next = if delta >= 0 {
            cur.saturating_add(delta as usize)
        } else {
            cur.saturating_sub(delta.unsigned_abs())
        };
        next.min(max)
    }

    fn page(&mut self, dir: isize) {
        if self.is_text_view() {
            let step = (self.view_height.max(4) as isize) - 2;
            let target = if self.screen == Screen::Help {
                self.scroll_clamped(self.help_scroll, dir * step, self.view_len)
            } else {
                self.scroll_clamped(self.view_scroll, dir * step, self.view_len)
            };
            if self.screen == Screen::Help {
                self.help_scroll = target;
            } else {
                self.view_scroll = target;
            }
        } else {
            let step = self.list_height_guess().max(1) as isize;
            self.move_selection(dir * step);
        }
    }

    fn home_end(&mut self, home: bool) {
        if self.is_text_view() {
            let target = if home { 0 } else { usize::MAX / 4 };
            if self.screen == Screen::Help {
                self.help_scroll = target.min(self.view_len);
            } else {
                self.view_scroll = target.min(self.view_len);
            }
        } else {
            let len = self.current_len();
            if len > 0 {
                self.set_current_sel(if home { 0 } else { len - 1 });
            }
        }
    }

    // -----------------------------------------------------------------------
    // Navigation
    // -----------------------------------------------------------------------

    fn goto(&mut self, screen: Screen) {
        if self.screen == screen {
            return;
        }
        if self.screen != Screen::Help {
            self.prev_screen = self.screen;
        }
        self.screen = screen;
        self.view_scroll = 0;
        self.refresh();
    }

    fn cycle_screen(&mut self, dir: isize) {
        let idx = Screen::ALL
            .iter()
            .position(|s| *s == self.screen)
            .unwrap_or(0) as isize;
        let n = Screen::ALL.len() as isize;
        let next = ((idx + dir) % n + n) % n;
        // Tab from Help returns to the previous screen without losing place.
        self.goto(Screen::ALL[next as usize]);
    }

    fn go_back(&mut self) {
        let target = if self.prev_screen == self.screen || self.screen == Screen::Overview {
            Screen::Overview
        } else {
            self.prev_screen
        };
        self.screen = target;
        if target == Screen::Help {
            self.prev_screen = Screen::Overview;
        }
        self.view_scroll = 0;
        self.refresh();
    }

    fn open_help(&mut self) {
        if self.screen == Screen::Help {
            return;
        }
        self.prev_screen = self.screen;
        self.screen = Screen::Help;
        self.help_scroll = 0;
        self.refresh();
    }

    fn open_diff(&mut self, mode: DiffMode) {
        if self.screen != Screen::Diff {
            self.prev_screen = self.screen;
        }
        self.screen = Screen::Diff;
        self.diff_mode = mode;
        self.view_scroll = 0;
        self.refresh();
    }

    fn open_commit_screen(&mut self) {
        if self.screen == Screen::Commit {
            return;
        }
        self.prev_screen = self.screen;
        self.screen = Screen::Commit;
        self.view_scroll = 0;
        self.refresh();
    }

    // -----------------------------------------------------------------------
    // Events
    // -----------------------------------------------------------------------

    /// Handle a terminal event (public so tests can drive the app).
    pub fn handle_event(&mut self, ev: Event) {
        match ev {
            Event::Key(k) if k.kind == KeyEventKind::Press => self.handle_key(k),
            Event::Mouse(m) if self.ctx.cfg.ui.mouse => {
                self.handle_mouse(m);
            }
            _ => {}
        }
    }

    /// Handle one key press.
    pub fn handle_key(&mut self, key: KeyEvent) {
        if self.confirm.is_some() {
            self.handle_confirm_key(key);
            return;
        }
        if self.prompt.is_some() {
            self.handle_prompt_key(key);
            return;
        }
        if self.screen == Screen::Commit {
            self.handle_commit_key(key);
            return;
        }

        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if let KeyCode::Char(c) = key.code {
            if !ctrl && !alt {
                match c {
                    'q' | 'Q' => {
                        self.should_quit = true;
                        return;
                    }
                    '?' => {
                        self.open_help();
                        return;
                    }
                    'S' => {
                        self.stage_all();
                        return;
                    }
                    'U' => {
                        self.unstage_all();
                        return;
                    }
                    'C' => {
                        self.open_commit_screen();
                        return;
                    }
                    'D' => {
                        self.open_diff(DiffMode::Worktree);
                        return;
                    }
                    'B' => {
                        self.goto(Screen::Branches);
                        return;
                    }
                    'H' => {
                        self.goto(Screen::History);
                        return;
                    }
                    'P' => {
                        self.do_push(None);
                        return;
                    }
                    'F' => {
                        self.do_fetch(None, false, false, false);
                        return;
                    }
                    'L' => {
                        self.do_pull(None);
                        return;
                    }
                    _ => {}
                }
            }
        }
        // Number keys jump straight to a screen (sidebar shows 1–9, 0 = Settings, ? = Help).
        if let KeyCode::Char(c) = key.code {
            if !ctrl && !alt {
                let target = match c {
                    '1'..='9' => Screen::ALL.get((c as u8 - b'1') as usize).copied(),
                    '0' => Some(Screen::Settings),
                    _ => None,
                };
                if let Some(screen) = target {
                    self.goto(screen);
                    return;
                }
            }
        }
        match key.code {
            KeyCode::Tab => {
                self.cycle_screen(1);
                return;
            }
            KeyCode::BackTab => {
                self.cycle_screen(-1);
                return;
            }
            KeyCode::Esc => {
                self.handle_escape();
                return;
            }
            _ => {}
        }
        match key.code {
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::PageUp => self.page(-1),
            KeyCode::PageDown => self.page(1),
            KeyCode::Home => self.home_end(true),
            KeyCode::End => self.home_end(false),
            KeyCode::Enter => self.activate(),
            KeyCode::Char(c) if !ctrl && !alt => self.screen_char(c),
            _ => {}
        }
    }

    fn handle_escape(&mut self) {
        match self.screen {
            Screen::Overview => {
                self.set_info("Press Q to quit, or ? for help.");
            }
            Screen::Help | Screen::Diff => {
                if self.prev_screen == self.screen {
                    self.prev_screen = Screen::Overview;
                }
                self.screen = self.prev_screen;
                self.view_scroll = 0;
                self.refresh();
            }
            Screen::Commit => {
                self.go_back();
            }
            _ => {
                self.goto(Screen::Overview);
            }
        }
    }

    fn handle_mouse(&mut self, m: MouseEvent) {
        match m.kind {
            MouseEventKind::ScrollDown => {
                if self.confirm.is_none() && self.prompt.is_none() && self.screen != Screen::Commit
                {
                    self.move_selection(3);
                }
            }
            MouseEventKind::ScrollUp => {
                if self.confirm.is_none() && self.prompt.is_none() && self.screen != Screen::Commit
                {
                    self.move_selection(-3);
                }
            }
            MouseEventKind::Down(_) => {
                if self.confirm.is_some() || self.prompt.is_some() {
                    return;
                }
                let g = self.geom;
                if g.sidebar_len > 0
                    && m.column >= g.sidebar.x
                    && m.column < g.sidebar.x + g.sidebar.width
                    && m.row >= g.sidebar.y
                    && m.row < g.sidebar.y + g.sidebar.height
                {
                    let inner_top = g.sidebar.y + 1;
                    if m.row >= inner_top {
                        let idx = (m.row - inner_top) as usize;
                        if idx < Screen::ALL.len() {
                            self.goto(Screen::ALL[idx]);
                        }
                    }
                    return;
                }
                if g.main_is_list
                    && m.column >= g.main.x
                    && m.column < g.main.x + g.main.width
                    && m.row > g.main.y
                    && m.row < g.main.y + 1 + g.list_height as u16
                {
                    let row = (m.row - (g.main.y + 1)) as usize;
                    let idx = g.list_start + row;
                    let len = self.current_len();
                    if idx < len {
                        self.set_current_sel(idx);
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_commit_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.go_back();
            }
            KeyCode::Char('s') if ctrl => self.do_commit(),
            KeyCode::Char('c') if ctrl => {
                self.commit_msg.clear();
                self.set_info("Cleared the commit message.");
            }
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.commit_msg.push(c);
            }
            KeyCode::Enter => self.commit_msg.push('\n'),
            KeyCode::Tab => self.commit_msg.push_str("  "),
            KeyCode::Backspace => {
                self.commit_msg.pop();
            }
            _ => {}
        }
    }

    fn handle_prompt_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(prompt) = self.prompt.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.prompt = None;
                self.set_info("Cancelled. Nothing was changed.");
            }
            KeyCode::Enter => self.submit_prompt(),
            KeyCode::Backspace => {
                prompt.value.pop();
                prompt.error.clear();
            }
            KeyCode::Char('u') if ctrl => {
                prompt.value.clear();
                prompt.error.clear();
            }
            KeyCode::Char(c)
                if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) && !c.is_control() =>
            {
                prompt.value.push(c);
                prompt.error.clear();
            }
            _ => {}
        }
    }

    fn handle_confirm_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                if let Some(c) = self.confirm.take() {
                    self.execute_confirm(c.action);
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.confirm = None;
                self.set_info("Cancelled. Nothing was changed.");
            }
            _ => {}
        }
    }

    fn ask_confirm(&mut self, prompt: impl Into<String>, action: ConfirmAction) {
        self.confirm = Some(Confirm {
            prompt: prompt.into(),
            action,
        });
    }

    fn ask_prompt(&mut self, title: impl Into<String>, value: impl Into<String>, kind: PromptKind) {
        self.prompt = Some(Prompt {
            title: title.into(),
            value: value.into(),
            kind,
            error: String::new(),
            secret: false,
        });
    }

    fn prompt_error(&mut self, msg: &str) {
        if let Some(p) = self.prompt.as_mut() {
            p.error = msg.to_string();
        }
    }

    fn submit_prompt(&mut self) {
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let raw = prompt.value.trim().to_string();
        match &prompt.kind {
            PromptKind::NewBranch => {
                if raw.is_empty() {
                    self.prompt_error("Type a branch name.");
                    return;
                }
                self.prompt = None;
                let name = raw;
                self.run_op(Some(format!("Created branch '{name}'.")), |ctx, _ui| {
                    branch::create_branch(ctx, &name, None).map(|_| ())
                });
                if self.status_kind != StatusKind::Error {
                    self.set_ok(
                        format!("Created branch '{name}'."),
                        "Press Enter on it to switch, or d to delete it.",
                    );
                }
            }
            PromptKind::RenameBranch(old) => {
                if raw.is_empty() {
                    self.prompt_error("Type the new branch name.");
                    return;
                }
                let old = old.clone();
                self.prompt = None;
                self.run_op(
                    Some(format!("Renamed branch '{old}' to '{raw}'.")),
                    |ctx, _ui| branch::rename_branch(ctx, &old, &raw).map(|_| ()),
                );
            }
            PromptKind::AddRemoteName => {
                if raw.is_empty() {
                    self.prompt_error("Type a remote name such as origin.");
                    return;
                }
                if raw.chars().any(|c| c.is_whitespace()) {
                    self.prompt_error("Remote names cannot contain spaces.");
                    return;
                }
                self.prompt = Some(Prompt {
                    title: format!("Remote URL for '{raw}' (HTTPS or SSH)"),
                    value: String::new(),
                    kind: PromptKind::AddRemoteUrl(raw),
                    error: String::new(),
                    secret: false,
                });
            }
            PromptKind::AddRemoteUrl(name) => {
                if raw.is_empty() {
                    self.prompt_error("Type the repository URL.");
                    return;
                }
                let name = name.clone();
                self.prompt = None;
                self.run_op(Some(format!("Added remote '{name}'.")), |ctx, _ui| {
                    remote::add_remote(ctx, &name, &raw).map(|_| ())
                });
            }
            PromptKind::RemoteSetUrl(name) => {
                if raw.is_empty() {
                    self.prompt_error("Type the new URL.");
                    return;
                }
                let name = name.clone();
                self.prompt = None;
                self.run_op(Some(format!("Updated URL for '{name}'.")), |ctx, _ui| {
                    remote::set_remote_url(ctx, &name, &raw, false)
                });
            }
            PromptKind::RenameRemote(old) => {
                if raw.is_empty() {
                    self.prompt_error("Type the new remote name.");
                    return;
                }
                let old = old.clone();
                self.prompt = None;
                self.run_op(
                    Some(format!("Renamed remote '{old}' to '{raw}'.")),
                    |ctx, _ui| remote::rename_remote(ctx, &old, &raw),
                );
            }
            PromptKind::TagName => {
                if raw.is_empty() {
                    self.prompt_error("Type a tag name such as v1.0.0.");
                    return;
                }
                let oid = self
                    .history_entries
                    .get(self.history_sel)
                    .map(|e| e.commit.id.clone())
                    .unwrap_or_else(|| "HEAD".to_string());
                self.prompt = Some(Prompt {
                    title: format!("Message for tag '{raw}' (leave empty for a lightweight tag)"),
                    value: String::new(),
                    kind: PromptKind::TagMessage { name: raw, oid },
                    error: String::new(),
                    secret: false,
                });
            }
            PromptKind::TagMessage { name, oid } => {
                let name = name.clone();
                let oid = oid.clone();
                let message = raw.clone();
                self.prompt = None;
                self.run_op(Some(format!("Created tag '{name}'.")), |ctx, ui| {
                    let msg = if message.is_empty() {
                        None
                    } else {
                        Some(message.as_str())
                    };
                    tag::create_tag(ctx, &name, &oid, msg, ui).map(|_| ())
                });
            }
            PromptKind::NewStashMessage => {
                let message = if raw.is_empty() {
                    None
                } else {
                    Some(raw.clone())
                };
                self.prompt = None;
                self.run_op(
                    Some("Saved changes to the stash.".to_string()),
                    move |ctx, ui| stash::push(ctx, message.as_deref(), false, ui).map(|_| ()),
                );
            }
            PromptKind::SettingValue(key) => {
                let key = key.clone();
                if matches!(
                    key.as_str(),
                    "core.default_branch" | "user.name" | "user.email"
                ) && raw.is_empty()
                {
                    self.prompt_error("This setting cannot be empty.");
                    return;
                }
                self.prompt = None;
                self.apply_setting(&key, &raw);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Actions
    // -----------------------------------------------------------------------

    fn activate(&mut self) {
        match self.screen {
            Screen::Overview => {
                if self.report.as_ref().map(|r| !r.clean).unwrap_or(false) {
                    self.goto(Screen::Changes);
                } else {
                    self.open_commit_screen();
                }
            }
            Screen::Changes => {
                if let Some(path) = self.selected_change_path() {
                    self.open_diff(DiffMode::File(path));
                }
            }
            Screen::Branches => self.switch_selected_branch(),
            Screen::History => {
                if let Some(entry) = self.history_entries.get(self.history_sel) {
                    let rev = entry.commit.id.clone();
                    self.open_diff(DiffMode::Commit(rev));
                }
            }
            Screen::Remotes => {
                if let Some(remote) = self.remotes.get(self.remote_sel).cloned() {
                    self.do_fetch(Some(remote.name), false, false, false);
                }
            }
            Screen::Stash => {
                let idx = self
                    .stash_entries
                    .get(self.stash_sel)
                    .map(|s| s.index)
                    .unwrap_or(self.stash_sel);
                self.run_op(Some(format!("Applied stash@{{{idx}}}.")), move |ctx, ui| {
                    stash::apply(ctx, idx, false, ui)
                });
            }
            Screen::Recovery => {
                if let Some(entry) = self.recovery_entries.get(self.recovery_sel).cloned() {
                    self.ask_confirm(
                        format!(
                            "Restore your branch and tracked files to {}?\n{}\nUncommitted tracked changes will be discarded; untracked files are kept.",
                            entry.short_id, entry.message
                        ),
                        ConfirmAction::RestoreRecovery(entry.index),
                    );
                }
            }
            Screen::Settings => self.edit_selected_setting(),
            Screen::Help | Screen::Diff | Screen::Commit => {}
        }
    }

    fn selected_change_path(&self) -> Option<String> {
        self.report
            .as_ref()
            .and_then(|r| r.files.get(self.changes_sel))
            .map(|c| c.path.clone())
    }

    fn screen_char(&mut self, c: char) {
        match self.screen {
            Screen::Overview => match c {
                'c' => self.open_commit_screen(),
                'r' => {
                    self.refresh();
                    self.set_info("Refreshed.");
                }
                's' | 'S' => self.stage_all(),
                'u' => self.unstage_all(),
                _ => {}
            },
            Screen::Changes => match c {
                's' => self.stage_selected(),
                'u' => self.unstage_selected(),
                'x' => {
                    if let Some(path) = self.selected_change_path() {
                        self.ask_confirm(
                            format!(
                                "Discard working tree changes to '{path}'?\nThis cannot be undone by kit (staged changes are kept)."
                            ),
                            ConfirmAction::DiscardFile(path),
                        );
                    }
                }
                'a' => self.stage_all(),
                'd' => {
                    if let Some(path) = self.selected_change_path() {
                        self.open_diff(DiffMode::File(path));
                    } else {
                        self.open_diff(DiffMode::Worktree);
                    }
                }
                'c' => self.open_commit_screen(),
                'r' => {
                    self.refresh();
                    self.set_info("Refreshed.");
                }
                _ => {}
            },
            Screen::Diff => match c {
                't' => {
                    let next = match self.diff_mode {
                        DiffMode::Staged => DiffMode::Worktree,
                        _ => DiffMode::Staged,
                    };
                    self.diff_mode = next;
                    self.view_scroll = 0;
                    self.refresh();
                }
                'w' => {
                    self.diff_mode = DiffMode::Worktree;
                    self.view_scroll = 0;
                    self.refresh();
                }
                's' => {
                    self.diff_mode = DiffMode::Staged;
                    self.view_scroll = 0;
                    self.refresh();
                }
                'r' => {
                    self.refresh();
                    self.set_info("Refreshed.");
                }
                'u' | 'j' => self.move_selection(1),
                'k' => self.move_selection(-1),
                _ => {}
            },
            Screen::Branches => match c {
                'a' => {
                    self.branch_include_remote = !self.branch_include_remote;
                    self.refresh();
                }
                'n' => self.ask_prompt(
                    "New branch name (created at HEAD)",
                    "",
                    PromptKind::NewBranch,
                ),
                'r' => {
                    if let Some(b) = self.branches.get(self.branch_sel).cloned() {
                        if b.remote {
                            self.set_err(KitError::usage(
                                "Remote-tracking branches cannot be renamed. Switch to it first to create a local branch.",
                            ));
                        } else {
                            self.ask_prompt(
                                format!("Rename branch '{}' to", b.name),
                                b.name.clone(),
                                PromptKind::RenameBranch(b.name),
                            );
                        }
                    }
                }
                'd' => self.delete_selected_branch(false),
                'x' => self.delete_selected_branch(true),
                'M' => self.merge_selected_branch(),
                'R' => self.rebase_onto_selected_branch(),
                _ => {}
            },
            Screen::History => match c {
                'a' => {
                    self.history_all = !self.history_all;
                    self.view_scroll = 0;
                    self.refresh();
                }
                'r' => {
                    self.refresh();
                    self.set_info("Refreshed.");
                }
                't' if self.history_entries.get(self.history_sel).is_some() => {
                    self.ask_prompt(
                        "Tag name (for the selected commit)",
                        "",
                        PromptKind::TagName,
                    );
                }
                _ => {}
            },
            Screen::Remotes => match c {
                'a' => self.ask_prompt(
                    "Remote name (for example origin)",
                    "",
                    PromptKind::AddRemoteName,
                ),
                'e' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.ask_prompt(
                            format!("New URL for remote '{}'", r.name),
                            r.url,
                            PromptKind::RemoteSetUrl(r.name),
                        );
                    }
                }
                'n' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.ask_prompt(
                            format!("Rename remote '{}' to", r.name),
                            r.name.clone(),
                            PromptKind::RenameRemote(r.name),
                        );
                    }
                }
                'r' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.ask_confirm(
                            format!(
                                "Remove remote '{}'?\nYour local commits and branches are kept.",
                                r.name
                            ),
                            ConfirmAction::RemoveRemote(r.name),
                        );
                    }
                }
                'f' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.do_fetch(Some(r.name), false, false, false);
                    }
                }
                'p' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.do_push(Some(r.name));
                    }
                }
                'l' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.do_pull(Some(r.name));
                    }
                }
                's' => {
                    if let Some(r) = self.remotes.get(self.remote_sel).cloned() {
                        self.do_sync(Some(r.name));
                    }
                }
                _ => {}
            },
            Screen::Stash => match c {
                's' => {
                    self.run_op(
                        Some("Saved changes to the stash.".to_string()),
                        |ctx, ui| stash::push(ctx, None, false, ui).map(|_| ()),
                    );
                }
                'm' => self.ask_prompt("Stash message (optional)", "", PromptKind::NewStashMessage),
                'a' => {
                    let idx = self
                        .stash_entries
                        .get(self.stash_sel)
                        .map(|s| s.index)
                        .unwrap_or(self.stash_sel);
                    self.run_op(Some(format!("Applied stash@{{{idx}}}.")), move |ctx, ui| {
                        stash::apply(ctx, idx, false, ui)
                    });
                }
                'p' => {
                    let idx = self
                        .stash_entries
                        .get(self.stash_sel)
                        .map(|s| s.index)
                        .unwrap_or(self.stash_sel);
                    self.run_op(Some(format!("Popped stash@{{{idx}}}.")), move |ctx, ui| {
                        stash::apply(ctx, idx, true, ui)
                    });
                }
                'd' => {
                    if let Some(s) = self.stash_entries.get(self.stash_sel).cloned() {
                        self.ask_confirm(
                            format!("Drop stash@{{{}}}? This cannot be undone by kit.", s.index),
                            ConfirmAction::DropStash(s.index),
                        );
                    }
                }
                'v' => {
                    if let Some(s) = self.stash_entries.get(self.stash_sel).cloned() {
                        self.clear_capture();
                        let idx = s.index;
                        let res = stash::show(&self.ctx, idx, false, &self.ui);
                        let lines = self.drain_capture();
                        if let Err(e) = res {
                            self.set_err(e);
                        } else {
                            let body = lines.join("\n");
                            let title = format!("stash@{{{idx}}} · {}", s.message);
                            self.open_diff(DiffMode::Text(title, body));
                        }
                    }
                }
                'r' => {
                    self.refresh();
                    self.set_info("Refreshed.");
                }
                _ => {}
            },
            Screen::Recovery => match c {
                'u' => {
                    self.ask_confirm(
                        "Undo the last commit? Its changes stay staged in the working tree.",
                        ConfirmAction::Undo,
                    );
                }
                'r' => {
                    self.refresh();
                    self.set_info("Refreshed.");
                }
                _ => {}
            },
            Screen::Settings => {
                if c == 'r' {
                    self.refresh();
                    self.set_info("Reloaded settings.");
                }
            }
            Screen::Help => match c {
                'u' | 'j' => {
                    self.help_scroll = self.scroll_clamped(self.help_scroll, 1, self.view_len);
                }
                'k' => {
                    self.help_scroll = self.scroll_clamped(self.help_scroll, -1, self.view_len);
                }
                _ => {}
            },
            Screen::Commit => {}
        }
    }

    fn stage_all(&mut self) {
        self.run_op(Some("Staged all changes.".to_string()), |ctx, _ui| {
            let specs = vec!["*".to_string()];
            status::stage_specs(ctx, &specs)?;
            Ok(())
        });
        if self.status_kind == StatusKind::Ok && self.screen == Screen::Changes {
            self.changes_sel = 0;
        }
    }

    fn unstage_all(&mut self) {
        self.run_op(Some("Unstaged all changes.".to_string()), |ctx, _ui| {
            let specs = vec!["*".to_string()];
            status::unstage_specs(ctx, &specs).map_err(|mut e| {
                if e.kind == ErrorKind::NotFound {
                    e.message = "There is nothing staged to unstage.".into();
                }
                e
            })
        });
    }

    fn stage_selected(&mut self) {
        let Some(path) = self.selected_change_path() else {
            self.set_info("No file selected.");
            return;
        };
        self.run_op(Some(format!("Staged '{path}'.")), move |ctx, _ui| {
            status::stage_specs(ctx, std::slice::from_ref(&path))?;
            Ok(())
        });
    }

    fn unstage_selected(&mut self) {
        let Some(path) = self.selected_change_path() else {
            self.set_info("No file selected.");
            return;
        };
        self.run_op(Some(format!("Unstaged '{path}'.")), move |ctx, _ui| {
            status::unstage_specs(ctx, std::slice::from_ref(&path))
        });
    }

    fn do_commit(&mut self) {
        let message = self.commit_msg.trim().to_string();
        if message.is_empty() {
            self.set_info("Write a commit message first, then press Ctrl+S.");
            return;
        }
        self.clear_capture();
        let opts = commit::CommitOptions {
            messages: vec![message],
            all: false,
            amend: false,
            allow_empty: false,
            sign: None,
            no_verify: false,
            author: None,
        };
        let res = commit::commit(&self.ctx, &opts, &self.ui).map(|_| ());
        if self.finish(res, None) {
            self.commit_msg.clear();
            let back = if self.prev_screen == Screen::Commit {
                Screen::Overview
            } else {
                self.prev_screen
            };
            self.prev_screen = Screen::Overview;
            self.screen = if back == Screen::Commit {
                Screen::Changes
            } else {
                back
            };
            self.view_scroll = 0;
            self.refresh();
        } else {
            self.refresh();
        }
    }

    fn switch_selected_branch(&mut self) {
        let Some(b) = self.branches.get(self.branch_sel).cloned() else {
            return;
        };
        if b.remote {
            let short = b
                .name
                .split_once('/')
                .map(|(_, n)| n.to_string())
                .unwrap_or_else(|| b.name.clone());
            self.run_op(
                Some(format!(
                    "Switched to new branch '{short}' tracking '{}'.",
                    b.name
                )),
                move |ctx, ui| branch::switch(ctx, &short, false, false, ui),
            );
        } else {
            let name = b.name.clone();
            self.run_op(
                Some(format!("Switched to branch '{name}'.")),
                move |ctx, ui| branch::switch(ctx, &name, false, false, ui),
            );
        }
    }

    fn delete_selected_branch(&mut self, force: bool) {
        let Some(b) = self.branches.get(self.branch_sel).cloned() else {
            return;
        };
        if b.remote {
            self.set_info("Remote-tracking branches are read-only here. Delete them on the server, then fetch --prune.");
            return;
        }
        if b.current {
            self.set_err(
                KitError::safety("Cannot delete the branch you are currently on.")
                    .with_changed("Nothing was changed.")
                    .with_hints(["Switch to another branch first, then delete this one."]),
            );
            return;
        }
        if force {
            self.ask_confirm(
                format!(
                    "Force-delete branch '{}'?\nUnmerged commits may become hard to find (kit recover can help).",
                    b.name
                ),
                ConfirmAction::DeleteBranch(b.name, true),
            );
        } else {
            let name = b.name.clone();
            self.run_op(
                Some(format!("Deleted branch '{name}'.")),
                move |ctx, _ui| branch::delete_branch(ctx, &name, false),
            );
            if self.status_kind == StatusKind::Error {
                if let Some(p) = self.status.find("unmerged") {
                    let _ = p;
                    self.detail.push_str(
                        "  → Press x on the branch to force-delete it with confirmation.",
                    );
                }
            }
        }
    }

    fn merge_selected_branch(&mut self) {
        let Some(b) = self.branches.get(self.branch_sel).cloned() else {
            return;
        };
        if b.current {
            self.set_info("The selected branch is already the current branch.");
            return;
        }
        let target = b.name.clone();
        let opts = merge::MergeOptionsCmd {
            no_ff: false,
            ff_only: false,
        };
        self.run_op(Some(format!("Merged '{target}'.")), move |ctx, ui| {
            merge::merge(ctx, &target, &opts, false, None, ui).map(|_| ())
        });
    }

    fn rebase_onto_selected_branch(&mut self) {
        let Some(b) = self.branches.get(self.branch_sel).cloned() else {
            return;
        };
        if b.current {
            self.set_info("Cannot rebase the current branch onto itself.");
            return;
        }
        let upstream = b.name.clone();
        self.run_op(
            Some(format!("Rebased onto '{upstream}'.")),
            move |ctx, ui| rebase::rebase_onto(ctx, &upstream, ui).map(|_| ()),
        );
    }

    fn do_push(&mut self, remote_name: Option<String>) {
        self.run_op(None, move |ctx, ui| {
            remote::push(ctx, remote_name.as_deref(), None, true, false, false, ui).map(|_| ())
        });
    }

    fn do_fetch(&mut self, remote_name: Option<String>, all: bool, prune: bool, tags: bool) {
        self.run_op(None, move |ctx, ui| {
            remote::fetch(ctx, remote_name.as_deref(), all, prune, tags, ui)
        });
    }

    fn do_pull(&mut self, remote_name: Option<String>) {
        self.run_op(None, move |ctx, ui| {
            remote::pull(
                ctx,
                remote_name.as_deref(),
                None,
                remote::PullStrategyFlag::Default,
                false,
                ui,
            )
            .map(|_| ())
        });
    }

    fn do_sync(&mut self, remote_name: Option<String>) {
        self.run_op(None, move |ctx, ui| {
            remote::sync(
                ctx,
                remote_name.as_deref(),
                None,
                remote::PullStrategyFlag::Default,
                false,
                false,
                ui,
            )
            .map(|_| ())
        });
    }

    fn execute_confirm(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::Undo => {
                self.run_op(None, |ctx, ui| undo::undo(ctx, true, ui).map(|_| ()));
            }
            ConfirmAction::DropStash(idx) => {
                self.run_op(Some(format!("Dropped stash@{{{idx}}}.")), move |ctx, ui| {
                    stash::drop_entry(ctx, idx, ui)
                });
            }
            ConfirmAction::DeleteBranch(name, force) => {
                self.run_op(
                    Some(format!("Deleted branch '{name}'.")),
                    move |ctx, _ui| branch::delete_branch(ctx, &name, force),
                );
            }
            ConfirmAction::RemoveRemote(name) => {
                self.run_op(
                    Some(format!("Removed remote '{name}'.")),
                    move |ctx, _ui| remote::remove_remote(ctx, &name),
                );
            }
            ConfirmAction::DiscardFile(path) => {
                let opts = restore::RestoreOptions {
                    paths: vec![path.clone()],
                    staged: false,
                    worktree: false,
                    source: None,
                    yes: true,
                };
                self.run_op(
                    Some(format!("Restored '{path}' from the index.")),
                    move |ctx, ui| restore::restore(ctx, &opts, ui),
                );
            }
            ConfirmAction::RestoreRecovery(index) => {
                self.run_op(None, move |ctx, ui| {
                    undo::recover_to(ctx, &index.to_string(), true, ui).map(|_| ())
                });
            }
        }
    }

    fn edit_selected_setting(&mut self) {
        let Some(item) = self.settings.get(self.settings_sel).cloned() else {
            return;
        };
        let cur = item.value.clone().unwrap_or_default();
        let next: Option<String> = match item.key.as_str() {
            "ui.theme" => Some(cycle_value(&cur, &["dark", "light", "plain"])),
            "workflow.default_pull_strategy" => {
                Some(cycle_value(&cur, &["ff-only", "merge", "rebase"]))
            }
            "ui.mouse"
            | "ui.animations"
            | "ui.dashboard_on_start"
            | "workflow.confirm_destructive_actions"
            | "workflow.automatic_recovery"
            | "workflow.run_hooks"
            | "commit.gpgsign" => {
                let default = !item.key.ends_with("commit.gpgsign");
                let now = parse_bool(&cur, default);
                Some(if !now { "true" } else { "false" }.to_string())
            }
            _ => None,
        };
        if let Some(value) = next {
            self.apply_setting(&item.key, &value);
        } else {
            self.ask_prompt(
                format!(
                    "Value for {} ({} setting)",
                    item.key,
                    if item.is_git { "Git" } else { "kit" }
                ),
                cur,
                PromptKind::SettingValue(item.key),
            );
        }
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    /// Render one frame (public so tests can use a Ratatui TestBackend).
    pub fn render(&mut self, frame: &mut Frame) {
        self.pal = Palette::from_name(&self.ctx.cfg.ui.theme);
        let area = frame.area();
        frame.render_widget(
            Block::default().style(Style::default().bg(self.pal.bg).fg(self.pal.text)),
            area,
        );
        if area.width < 30 || area.height < 8 {
            let msg = Paragraph::new(vec![
                Line::from("Terminal too small"),
                Line::from("need 30 × 8"),
            ])
            .style(Style::default().fg(self.pal.yellow));
            frame.render_widget(msg, area);
            return;
        }
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(2),
        ])
        .areas::<3>(area);

        self.render_header(frame, header);

        let show_sidebar = area.width >= 68;
        let main_area = if show_sidebar {
            let [side, main] =
                Layout::horizontal([Constraint::Length(22), Constraint::Min(20)]).areas::<2>(body);
            self.geom.sidebar = side;
            self.geom.sidebar_len = Screen::ALL.len();
            self.render_sidebar(frame, side);
            main
        } else {
            self.geom.sidebar = Rect::default();
            self.geom.sidebar_len = 0;
            body
        };
        self.geom.main = main_area;
        self.geom.main_is_list = false;
        self.geom.list_start = 0;

        match self.screen {
            Screen::Overview => self.render_overview(frame, main_area),
            Screen::Changes => self.render_changes(frame, main_area),
            Screen::Diff => self.render_diff(frame, main_area),
            Screen::Commit => self.render_commit(frame, main_area),
            Screen::Branches => self.render_branches(frame, main_area),
            Screen::History => self.render_history(frame, main_area),
            Screen::Remotes => self.render_remotes(frame, main_area),
            Screen::Stash => self.render_stash(frame, main_area),
            Screen::Recovery => self.render_recovery(frame, main_area),
            Screen::Settings => self.render_settings(frame, main_area),
            Screen::Help => self.render_help(frame, main_area),
        }

        self.render_footer(frame, footer);
        if self.prompt.is_some() {
            self.render_prompt(frame, area);
        }
        if self.confirm.is_some() {
            self.render_confirm(frame, area);
        }
    }

    fn render_header(&mut self, frame: &mut Frame, area: Rect) {
        let branch = self.ctx.head_label();
        let head = self
            .ctx
            .head_oid()
            .map(|o| short_oid(&o))
            .unwrap_or_else(|| "no commits".to_string());
        let up = self.ctx.upstream_info();
        let mut spans: Vec<Span<'static>> = vec![
            Span::styled(
                " kit ",
                Style::default()
                    .fg(self.pal.on_accent)
                    .bg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" v{}  ", crate::version()),
                Style::default().fg(self.pal.muted),
            ),
            Span::styled("⑂ ", Style::default().fg(self.pal.sky_dim)),
            Span::styled(
                branch,
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" @ {head}"), Style::default().fg(self.pal.yellow)),
        ];
        if let Some(upstream) = &up.upstream {
            spans.push(Span::styled(
                format!("  → {upstream}"),
                Style::default().fg(self.pal.muted),
            ));
            if up.ahead > 0 {
                spans.push(Span::styled(
                    format!("  ↑{}", up.ahead),
                    Style::default().fg(self.pal.green),
                ));
            }
            if up.behind > 0 {
                spans.push(Span::styled(
                    format!("  ↓{}", up.behind),
                    Style::default().fg(self.pal.orange),
                ));
            }
        }
        if self.ctx.bare {
            spans.push(Span::styled(
                "  (bare repository)",
                Style::default().fg(self.pal.yellow),
            ));
        }
        spans.push(Span::styled(
            format!("   {}", self.screen.title()),
            Style::default()
                .fg(self.pal.bright)
                .add_modifier(Modifier::BOLD),
        ));
        let line = Line::from(spans);
        frame.render_widget(
            Paragraph::new(line).style(Style::default().bg(self.pal.header_bg)),
            area,
        );
    }

    fn render_sidebar(&mut self, frame: &mut Frame, area: Rect) {
        let block = Block::bordered()
            .title(Span::styled(
                " Screens ",
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ))
            .border_style(Style::default().fg(self.pal.sky_dim))
            .style(Style::default().bg(self.pal.panel_bg));
        let inner = inner_rect(area);
        let mut lines: Vec<Line<'static>> = Vec::new();
        for (i, s) in Screen::ALL.iter().enumerate() {
            let selected = *s == self.screen;
            let num = sidebar_key(i);
            let style = if selected {
                Style::default()
                    .fg(self.pal.on_accent)
                    .bg(self.pal.sky)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(self.pal.text)
            };
            let prefix = if selected { "▸ " } else { "  " };
            lines.push(Line::from(vec![
                Span::styled(prefix.to_string(), style),
                Span::styled(format!("{} {}", s.glyph(), s.title()), style),
                Span::styled(
                    " ".repeat(24usize.saturating_sub(s.title().len() + 4 + prefix.len() + 5)),
                    Style::default().bg(if selected {
                        self.pal.sky
                    } else {
                        self.pal.panel_bg
                    }),
                ),
                Span::styled(
                    num,
                    Style::default()
                        .fg(if selected {
                            self.pal.bg
                        } else {
                            self.pal.muted
                        })
                        .bg(if selected {
                            self.pal.sky
                        } else {
                            self.pal.panel_bg
                        }),
                ),
            ]));
        }
        frame.render_widget(Paragraph::new(lines).block(block), area);
        let _ = inner;
    }

    fn render_footer(&mut self, frame: &mut Frame, area: Rect) {
        let kind_color = match self.status_kind {
            StatusKind::Info => self.pal.text,
            StatusKind::Ok => self.pal.green,
            StatusKind::Error => self.pal.red,
        };
        let marker = match self.status_kind {
            StatusKind::Info => "•",
            StatusKind::Ok => "✓",
            StatusKind::Error => "✗",
        };
        let detail = if self.detail.is_empty() {
            self.context_hint().to_string()
        } else {
            self.detail.clone()
        };
        let detail_style = if self.detail.is_empty() {
            Style::default().fg(self.pal.muted)
        } else if self.status_kind == StatusKind::Error {
            Style::default().fg(self.pal.yellow)
        } else {
            Style::default().fg(self.pal.muted)
        };
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    format!(" {marker} "),
                    Style::default().fg(kind_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(self.status.clone(), Style::default().fg(kind_color)),
            ]),
            Line::from(Span::styled(format!("   {detail}"), detail_style)),
        ];
        frame.render_widget(
            Paragraph::new(lines).style(Style::default().bg(self.pal.footer_bg)),
            area,
        );
    }

    fn context_hint(&self) -> &'static str {
        match self.screen {
            Screen::Overview => "Enter: changes/commit · C: commit · S: stage all · U: unstage all · F: fetch · P: push · L: pull · ?: help · Q: quit",
            Screen::Changes => "↑↓ select · Enter/d: diff · s: stage · u: unstage · x: discard · a: stage all · c: commit · Tab: next screen · ?: help · Q: quit",
            Screen::Diff => "↑↓/PgUp/PgDn: scroll · t: toggle staged/working tree · Esc: back · Tab: next screen · ?: help · Q: quit",
            Screen::Commit => "Type your message · Ctrl+S: save commit · Ctrl+C: clear message · Esc: cancel and go back",
            Screen::Branches => "↑↓ select · Enter: switch · n: new branch · r: rename · d: delete · x: force delete · M: merge into current · R: rebase onto · a: toggle remote branches · ?: help",
            Screen::History => "↑↓ select · Enter: view commit diff · t: tag selected · a: toggle all branches · Tab: next screen · ?: help · Q: quit",
            Screen::Remotes => "↑↓ select · Enter/f: fetch · p: push · l: pull · s: sync · a: add · e: set URL · n: rename · r: remove · ?: help · Q: quit",
            Screen::Stash => "↑↓ select · Enter/a: apply · p: pop · d: drop · s: stash changes · m: stash with message · v: view · ?: help · Q: quit",
            Screen::Recovery => "↑↓ select · Enter: restore selected state · u: undo last commit · r: refresh · ?: help · Q: quit",
            Screen::Settings => "↑↓ select · Enter: change value · r: reload · ?: help · Q: quit",
            Screen::Help => "↑↓/PgUp/PgDn: scroll · Esc: back · Tab: next screen · Q: quit",
        }
    }

    fn render_list_panel(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        title: String,
        lines: Vec<Line<'static>>,
        sel: usize,
    ) {
        let block = Block::bordered()
            .title(Span::styled(
                format!(" {title} "),
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ))
            .border_style(Style::default().fg(self.pal.sky_dim))
            .style(Style::default().bg(self.pal.panel_bg));
        let inner = inner_rect(area);
        let height = inner.height as usize;
        let len = lines.len();
        let start = list_window(sel, len, height);
        let visible: Vec<Line<'static>> = lines.into_iter().skip(start).take(height).collect();
        let mut visible = visible;
        if len == 0 {
            visible.push(Line::from(Span::styled(
                "  (nothing here yet)",
                Style::default().fg(self.pal.muted),
            )));
        }
        frame.render_widget(Paragraph::new(visible).block(block), area);
        self.geom.main_is_list = true;
        self.geom.list_start = start;
        self.geom.list_height = height;
        self.list_height_guess_set(height);
    }

    fn list_height_guess_set(&mut self, height: usize) {
        // `page()` uses view_height as a general page size for non-text screens.
        self.view_height = height.max(1);
    }

    fn render_scroll_panel(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        title: &str,
        lines: Vec<Line<'static>>,
        scroll: usize,
    ) -> usize {
        let block = Block::bordered()
            .title(Span::styled(
                format!(" {title} "),
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ))
            .border_style(Style::default().fg(self.pal.sky_dim))
            .style(Style::default().bg(self.pal.panel_bg));
        let inner = inner_rect(area);
        let height = inner.height as usize;
        let len = lines.len();
        self.view_len = len;
        self.view_height = height.max(1);
        let max_scroll = len.saturating_sub(height);
        let scroll = scroll.min(max_scroll);
        let visible: Vec<Line<'static>> = lines.into_iter().skip(scroll).take(height).collect();
        frame.render_widget(Paragraph::new(visible).block(block), area);
        scroll
    }

    fn render_overview(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let head = self.ctx.head_oid();
        let branch = self.ctx.head_label();
        let up = self.ctx.upstream_info();
        let state = operation_in_progress(&self.ctx.repo);

        lines.push(section(&self.pal, "Repository"));
        lines.push(kv(&self.pal, "Path", self.ctx.root.display().to_string()));
        lines.push(kv(
            &self.pal,
            "Branch",
            match (&head, self.ctx.current_branch()) {
                (Some(oid), Some(_)) => format!("{} at {}", branch, short_oid(oid)),
                (Some(oid), None) => format!("detached HEAD at {}", short_oid(oid)),
                (None, _) => format!("{branch} (no commits yet)"),
            },
        ));
        if let Some(op) = &state {
            lines.push(kv_colored(
                &self.pal,
                "State",
                format!("{op} in progress — finish or abort it from the CLI (kit {op} --continue / --abort)"),
                self.pal.orange,
            ));
        } else {
            lines.push(kv_colored(
                &self.pal,
                "State",
                "clean — no operation in progress".to_string(),
                self.pal.green,
            ));
        }
        match &up.upstream {
            Some(u) => lines.push(kv(
                &self.pal,
                "Upstream",
                format!("{u}  ·  ↑{} ahead  ↓{} behind", up.ahead, up.behind),
            )),
            None => lines.push(kv(
                &self.pal,
                "Upstream",
                "not set (P publishes, F fetches)".to_string(),
            )),
        }
        lines.push(Line::default());

        lines.push(section(&self.pal, "Working tree"));
        match &self.report {
            Some(r) if r.clean => {
                lines.push(kv_colored(
                    &self.pal,
                    "Status",
                    "clean — everything is committed".to_string(),
                    self.pal.green,
                ));
            }
            Some(r) => {
                lines.push(kv(
                    &self.pal,
                    "Status",
                    format!(
                        "{} staged · {} unstaged · {} untracked{}",
                        r.staged_count,
                        r.unstaged_count,
                        r.untracked_count,
                        if r.conflicted_count > 0 {
                            format!(" · {} conflicted", r.conflicted_count)
                        } else {
                            String::new()
                        }
                    ),
                ));
                for c in r.files.iter().take(6) {
                    let color = change_color(&self.pal, c);
                    let label = change_label(c);
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {:<3} ", c.code),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(c.path.clone(), Style::default().fg(self.pal.text)),
                        Span::styled(format!("  {label}"), Style::default().fg(self.pal.muted)),
                    ]));
                }
                if r.files.len() > 6 {
                    lines.push(Line::from(Span::styled(
                        format!("  … and {} more (Enter opens Changes)", r.files.len() - 6),
                        Style::default().fg(self.pal.muted),
                    )));
                }
                if r.has_conflicts() {
                    lines.push(Line::from(Span::styled(
                        "  Conflicts: edit the files, press S to stage all, then press C to finish the merge commit.",
                        Style::default().fg(self.pal.orange),
                    )));
                } else if !r.files.is_empty() {
                    lines.push(Line::from(Span::styled(
                        "  Press S to stage everything, U to unstage, C to write a commit.",
                        Style::default().fg(self.pal.muted),
                    )));
                }
            }
            None => {
                lines.push(kv(&self.pal, "Status", "unavailable".to_string()));
            }
        }
        lines.push(Line::default());

        lines.push(section(&self.pal, "Recent commits"));
        if self.overview_recent.is_empty() {
            lines.push(Line::from(Span::styled(
                "  No commits yet. Stage files with S, then press C to save the first snapshot.",
                Style::default().fg(self.pal.muted),
            )));
        } else {
            for e in &self.overview_recent {
                let mut spans = vec![
                    Span::styled(
                        format!("  {}  ", e.commit.short_id),
                        Style::default().fg(self.pal.yellow),
                    ),
                    Span::styled(e.commit.summary.clone(), Style::default().fg(self.pal.text)),
                ];
                if !e.commit.refs.is_empty() {
                    spans.push(Span::styled(
                        format!("  [{}]", e.commit.refs.join(", ")),
                        Style::default().fg(self.pal.sky),
                    ));
                }
                spans.push(Span::styled(
                    format!("  {} · {}", e.commit.author_name, e.commit.date),
                    Style::default().fg(self.pal.muted),
                ));
                lines.push(Line::from(spans));
            }
            lines.push(Line::from(Span::styled(
                "  H opens the full history explorer.",
                Style::default().fg(self.pal.muted),
            )));
        }
        if let Some(remote) = self.remotes.first() {
            let _ = remote;
        }
        let scroll = self.view_scroll;
        let clamped = self.render_scroll_panel(frame, area, "Overview", lines, scroll);
        self.view_scroll = clamped;
    }

    fn render_changes(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let title;
        let sel = self.changes_sel;
        match &self.report {
            Some(r) => {
                title = if r.files.is_empty() {
                    "Changes · clean".to_string()
                } else {
                    format!(
                        "Changes · {} staged · {} unstaged · {} untracked",
                        r.staged_count, r.unstaged_count, r.untracked_count
                    )
                };
                for (i, c) in r.files.iter().enumerate() {
                    let selected = i == sel;
                    let color = change_color(&self.pal, c);
                    let label = change_label(c);
                    let path_text = match &c.old_path {
                        Some(old) => format!("{old} → {}", c.path),
                        None => c.path.clone(),
                    };
                    let spans = vec![
                        (
                            format!("{:<3}", c.code),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        (format!(" {:<14}", label), Style::default().fg(color)),
                        (path_text, Style::default().fg(self.pal.text)),
                    ];
                    lines.push(row(&self.pal, selected, spans));
                }
            }
            None => {
                title = "Changes".into();
            }
        }
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_diff(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        if self.diff_lines.is_empty() {
            lines.push(Line::from(Span::styled(
                "  No differences to show.",
                Style::default().fg(self.pal.muted),
            )));
            lines.push(Line::from(Span::styled(
                "  Press t to switch between working tree and staged changes, or Esc to go back.",
                Style::default().fg(self.pal.muted),
            )));
        } else {
            for raw in &self.diff_lines {
                lines.push(Line::from(Span::styled(
                    raw.clone(),
                    patch_line_style(&self.pal, raw),
                )));
            }
        }
        let title = format!(
            "Diff · {}  ({} lines · {})",
            self.diff_title,
            self.diff_lines.len(),
            match self.diff_mode {
                DiffMode::Staged => "staged",
                DiffMode::Worktree => "working tree",
                DiffMode::File(_) => "file",
                DiffMode::Commit(_) => "commit",
                DiffMode::Text(_, _) => "text",
            }
        );
        let scroll = self.view_scroll;
        let clamped = self.render_scroll_panel(frame, area, &title, lines, scroll);
        self.view_scroll = clamped;
    }

    fn render_commit(&mut self, frame: &mut Frame, area: Rect) {
        let [top, bottom] =
            Layout::vertical([Constraint::Length(7), Constraint::Min(4)]).areas::<2>(area);
        let title = match &self.report {
            Some(r) if r.has_conflicts() => {
                "Commit · finishing a merge (resolve conflicts, stage, then save)".to_string()
            }
            Some(r) => format!(
                "Commit · {} staged file{} ready",
                r.files
                    .iter()
                    .filter(|f| f.staged_change && !f.conflicted)
                    .count(),
                if r.files
                    .iter()
                    .filter(|f| f.staged_change && !f.conflicted)
                    .count()
                    == 1
                {
                    ""
                } else {
                    "s"
                }
            ),
            None => "Commit".into(),
        };
        let block = Block::bordered()
            .title(Span::styled(
                format!(" {title} "),
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ))
            .border_style(Style::default().fg(self.pal.sky))
            .style(Style::default().bg(self.pal.panel_bg));
        let msg_lines: Vec<&str> = self.commit_msg.split('\n').collect();
        let mut msg_display: Vec<Line<'static>> = Vec::new();
        if self.commit_msg.is_empty() {
            msg_display.push(Line::from(Span::styled(
                "Write a commit message here (first line = summary)…",
                Style::default()
                    .fg(self.pal.muted)
                    .add_modifier(Modifier::ITALIC),
            )));
        } else {
            for l in &msg_lines {
                msg_display.push(Line::from(Span::styled(
                    (*l).to_string(),
                    Style::default().fg(self.pal.text),
                )));
            }
        }
        let inner_h = inner_rect(top).height as usize;
        if msg_display.len() > inner_h && inner_h > 0 {
            let start = msg_display.len() - inner_h;
            msg_display = msg_display.split_off(start);
        }
        frame.render_widget(Paragraph::new(msg_display).block(block), top);

        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(Line::from(vec![
            Span::styled(
                "  Ctrl+S",
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" save commit   ", Style::default().fg(self.pal.text)),
            Span::styled(
                "Ctrl+C",
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" clear message   ", Style::default().fg(self.pal.text)),
            Span::styled(
                "Esc",
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" cancel", Style::default().fg(self.pal.text)),
        ]));
        lines.push(Line::default());
        if let Some(r) = &self.report {
            let staged: Vec<&status::Change> = r
                .files
                .iter()
                .filter(|f| f.staged_change || f.conflicted)
                .collect();
            if staged.is_empty() {
                lines.push(Line::from(Span::styled(
                    "  Nothing is staged yet. Press Esc, then S on the Changes screen to stage your work.",
                    Style::default().fg(self.pal.muted),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    "  Included in this commit:",
                    Style::default().fg(self.pal.sky),
                )));
                for c in staged.iter().take(50) {
                    let color = change_color(&self.pal, c);
                    let label = change_label(c);
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {:<3} ", c.code),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!("{:<14} ", label), Style::default().fg(color)),
                        Span::styled(c.path.clone(), Style::default().fg(self.pal.text)),
                    ]));
                }
                if staged.len() > 50 {
                    lines.push(Line::from(Span::styled(
                        format!("  … and {} more", staged.len() - 50),
                        Style::default().fg(self.pal.muted),
                    )));
                }
            }
        }
        self.render_list_panel(frame, bottom, "Staged changes".to_string(), lines, 0);
        self.geom.main_is_list = false;
        self.geom.main = bottom;
    }

    fn render_branches(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let sel = self.branch_sel;
        for (i, b) in self.branches.iter().enumerate() {
            let selected = i == sel;
            let (marker, color) = if b.current {
                ("● ", self.pal.sky)
            } else if b.remote {
                ("◇ ", self.pal.muted)
            } else {
                ("○ ", self.pal.text)
            };
            let mut spans: Vec<(String, Style)> = vec![
                (
                    format!("{marker}{}", b.name),
                    Style::default().fg(color).add_modifier(if b.current {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
                ),
                (
                    format!("  {}", b.short_id),
                    Style::default().fg(self.pal.yellow),
                ),
            ];
            if b.ahead > 0 || b.behind > 0 {
                let mut ab = String::new();
                if b.ahead > 0 {
                    ab.push_str(&format!(" ↑{}", b.ahead));
                }
                if b.behind > 0 {
                    ab.push_str(&format!(" ↓{}", b.behind));
                }
                spans.push((
                    ab,
                    Style::default().fg(if b.ahead > 0 {
                        self.pal.green
                    } else {
                        self.pal.orange
                    }),
                ));
            }
            spans.push((
                format!("  {}", b.summary),
                Style::default().fg(self.pal.muted),
            ));
            lines.push(row(&self.pal, selected, spans));
        }
        let count = self.branches.iter().filter(|b| !b.remote).count();
        let title = format!(
            "Branches · {count} local{} · a: {}",
            if self.branch_include_remote {
                " + remote-tracking"
            } else {
                ""
            },
            if self.branch_include_remote {
                "hide remote"
            } else {
                "show remote"
            }
        );
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_history(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let sel = self.history_sel;
        for (i, e) in self.history_entries.iter().enumerate() {
            let selected = i == sel;
            let mut spans: Vec<(String, Style)> = Vec::new();
            if let Some(g) = &e.graph_prefix {
                spans.push((g.clone(), Style::default().fg(self.pal.sky_dim)));
            }
            spans.push((
                format!("{} ", e.commit.short_id),
                Style::default().fg(self.pal.yellow),
            ));
            if !e.commit.refs.is_empty() {
                spans.push((
                    format!("({}) ", e.commit.refs.join(", ")),
                    Style::default()
                        .fg(self.pal.sky)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            spans.push((e.commit.summary.clone(), Style::default().fg(self.pal.text)));
            spans.push((
                format!("  {} · {}", e.commit.author_name, e.commit.date),
                Style::default().fg(self.pal.muted),
            ));
            lines.push(row(&self.pal, selected, spans));
        }
        let title = format!(
            "History · {} commit{} · {}",
            self.history_entries.len(),
            if self.history_entries.len() == 1 {
                ""
            } else {
                "s"
            },
            if self.history_all {
                "all branches (a)"
            } else {
                "current branch only (a)"
            }
        );
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_remotes(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let sel = self.remote_sel;
        for (i, r) in self.remotes.iter().enumerate() {
            let selected = i == sel;
            let mut spans: Vec<(String, Style)> = vec![
                (
                    r.name.to_string(),
                    Style::default()
                        .fg(self.pal.sky)
                        .add_modifier(Modifier::BOLD),
                ),
                (format!("  {}", r.url), Style::default().fg(self.pal.text)),
            ];
            if let Some(p) = &r.push_url {
                if p != &r.url {
                    spans.push((
                        format!("  (push: {p})"),
                        Style::default().fg(self.pal.muted),
                    ));
                }
            }
            lines.push(row(&self.pal, selected, spans));
        }
        let title = format!("Remotes · {} configured", self.remotes.len());
        // Extra context after the list for small lists.
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_stash(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let sel = self.stash_sel;
        for (i, s) in self.stash_entries.iter().enumerate() {
            let selected = i == sel;
            lines.push(row(
                &self.pal,
                selected,
                vec![
                    (
                        format!("stash@{{{}}}", s.index),
                        Style::default()
                            .fg(self.pal.sky)
                            .add_modifier(Modifier::BOLD),
                    ),
                    (
                        format!("  {}  ", s.short_id),
                        Style::default().fg(self.pal.yellow),
                    ),
                    (s.message.clone(), Style::default().fg(self.pal.text)),
                ],
            ));
        }
        let title = format!("Stash · {} saved", self.stash_entries.len());
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_recovery(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let sel = self.recovery_sel;
        for (i, e) in self.recovery_entries.iter().enumerate() {
            let selected = i == sel;
            let mut spans: Vec<(String, Style)> = vec![
                (
                    format!("[{}] ", e.index),
                    Style::default().fg(if e.current {
                        self.pal.sky
                    } else {
                        self.pal.muted
                    }),
                ),
                (
                    format!("{} ", e.short_id),
                    Style::default().fg(self.pal.yellow),
                ),
                (
                    if e.current {
                        "● HEAD  ".to_string()
                    } else {
                        "        ".to_string()
                    },
                    Style::default().fg(self.pal.sky),
                ),
                (e.message.clone(), Style::default().fg(self.pal.text)),
                (
                    format!("  {}  {}", e.date, e.committer),
                    Style::default().fg(self.pal.muted),
                ),
            ];
            if !e.restorable && !e.current {
                spans.push((
                    "  [not restorable]".to_string(),
                    Style::default().fg(self.pal.red),
                ));
            }
            lines.push(row(&self.pal, selected, spans));
        }
        let title = "Recovery · recent states from HEAD's reflog (newest first)".to_string();
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_settings(&mut self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let sel = self.settings_sel;
        for (i, item) in self.settings.iter().enumerate() {
            let selected = i == sel;
            let value = item
                .value
                .clone()
                .unwrap_or_else(|| "(default)".to_string());
            let is_toggle = matches!(
                item.key.as_str(),
                "ui.mouse"
                    | "ui.animations"
                    | "ui.dashboard_on_start"
                    | "workflow.confirm_destructive_actions"
                    | "workflow.automatic_recovery"
                    | "workflow.run_hooks"
                    | "commit.gpgsign"
            );
            let badged = format!(
                "{} {}",
                item.key,
                if item.is_git { "[Git]" } else { "[kit]" }
            );
            lines.push(row(
                &self.pal,
                selected,
                vec![
                    (
                        format!("{:<42}", badged),
                        Style::default().fg(if item.is_git {
                            self.pal.muted
                        } else {
                            self.pal.sky
                        }),
                    ),
                    (
                        format!("{value:<14}"),
                        Style::default()
                            .fg(self.pal.text)
                            .add_modifier(Modifier::BOLD),
                    ),
                    (
                        if is_toggle {
                            "Enter: toggle".to_string()
                        } else {
                            "Enter: edit".to_string()
                        },
                        Style::default().fg(self.pal.muted),
                    ),
                ],
            ));
        }
        let title =
            "Settings · repository scope · saved to .kit/config.toml or .git/config".to_string();
        self.render_list_panel(frame, area, title, lines, sel);
    }

    fn render_help(&mut self, frame: &mut Frame, area: Rect) {
        let lines = help_lines(&self.pal);
        let scroll = self.help_scroll;
        let clamped =
            self.render_scroll_panel(frame, area, "Help · keys & concepts", lines, scroll);
        self.help_scroll = clamped;
    }

    fn render_prompt(&mut self, frame: &mut Frame, area: Rect) {
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let width = area.width.saturating_sub(6).clamp(30, 76);
        let height = if prompt.error.is_empty() { 5 } else { 6 };
        let x = area.x + (area.width.saturating_sub(width)) / 2;
        let y = area.y + (area.height.saturating_sub(height)) / 2;
        let popup = Rect::new(x, y, width, height);
        frame.render_widget(Clear, popup);
        let block = Block::bordered()
            .title(Span::styled(
                format!(" {} ", prompt.title),
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ))
            .border_style(Style::default().fg(self.pal.sky))
            .style(Style::default().bg(self.pal.popup_bg).fg(self.pal.text));
        let masked: String = if prompt.secret {
            "•".repeat(prompt.value.chars().count())
        } else {
            prompt.value.clone()
        };
        let mut lines = vec![Line::from(vec![
            Span::styled(
                " › ",
                Style::default()
                    .fg(self.pal.sky)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(masked, Style::default().fg(self.pal.bright)),
            Span::styled("▏", Style::default().fg(self.pal.sky)),
        ])];
        if !prompt.error.is_empty() {
            lines.push(Line::from(Span::styled(
                format!(" {}", prompt.error),
                Style::default().fg(self.pal.red),
            )));
        }
        lines.push(Line::from(Span::styled(
            " Enter: save   ·   Esc: cancel   ·   Ctrl+U: clear",
            Style::default().fg(self.pal.muted),
        )));
        let inner_h = inner_rect(popup).height as usize;
        if lines.len() > inner_h {
            lines.truncate(inner_h.max(1));
        }
        frame.render_widget(Paragraph::new(lines).block(block), popup);
    }

    fn render_confirm(&mut self, frame: &mut Frame, area: Rect) {
        let Some(confirm) = self.confirm.clone() else {
            return;
        };
        let text_lines: Vec<String> = confirm.prompt.lines().map(|s| s.to_string()).collect();
        let width = area.width.saturating_sub(6).clamp(34, 78);
        let wanted = (text_lines.len() + 4) as u16;
        let height = wanted.min(area.height.saturating_sub(2)).max(5);
        let x = area.x + (area.width.saturating_sub(width)) / 2;
        let y = area.y + (area.height.saturating_sub(height)) / 2;
        let popup = Rect::new(x, y, width, height);
        frame.render_widget(Clear, popup);
        let block = Block::bordered()
            .title(Span::styled(
                " Confirm ",
                Style::default()
                    .fg(self.pal.yellow)
                    .add_modifier(Modifier::BOLD),
            ))
            .border_style(Style::default().fg(self.pal.yellow))
            .style(Style::default().bg(self.pal.confirm_bg).fg(self.pal.text));
        let inner_w = inner_rect(popup).width as usize;
        let mut lines: Vec<Line<'static>> = Vec::new();
        for l in text_lines.iter().take(height as usize - 3) {
            let wrapped = wrap_text(l, inner_w.saturating_sub(2).max(10));
            for w in wrapped {
                lines.push(Line::from(Span::styled(
                    format!(" {w}"),
                    Style::default().fg(self.pal.text),
                )));
            }
        }
        lines.push(Line::from(vec![
            Span::styled(
                " [y]",
                Style::default()
                    .fg(self.pal.green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Yes    ", Style::default().fg(self.pal.text)),
            Span::styled(
                "[n]",
                Style::default()
                    .fg(self.pal.red)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Cancel", Style::default().fg(self.pal.text)),
        ]));
        frame.render_widget(Paragraph::new(lines).block(block), popup);
    }
}

// ---------------------------------------------------------------------------
// Rendering helpers
// ---------------------------------------------------------------------------

fn inner_rect(r: Rect) -> Rect {
    if r.width > 2 && r.height > 2 {
        Rect::new(r.x + 1, r.y + 1, r.width - 2, r.height - 2)
    } else {
        Rect::new(r.x, r.y, 0, 0)
    }
}

fn list_window(sel: usize, len: usize, height: usize) -> usize {
    if height == 0 || len <= height {
        0
    } else if sel >= height {
        (sel + 1 - height).min(len.saturating_sub(height))
    } else {
        0
    }
}

fn section(pal: &Palette, title: &str) -> Line<'static> {
    Line::from(Span::styled(
        format!("▌ {title}"),
        Style::default().fg(pal.sky).add_modifier(Modifier::BOLD),
    ))
}

fn kv(pal: &Palette, key: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("  {:<10}", key), Style::default().fg(pal.muted)),
        Span::styled(value, Style::default().fg(pal.text)),
    ])
}

fn kv_colored(pal: &Palette, key: &str, value: String, color: Color) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("  {:<10}", key), Style::default().fg(pal.muted)),
        Span::styled(value, Style::default().fg(color)),
    ])
}

fn row(pal: &Palette, selected: bool, spans: Vec<(String, Style)>) -> Line<'static> {
    let marker_style = Style::default()
        .fg(if selected { pal.sky } else { pal.bg })
        .bg(if selected { pal.sel_bg } else { pal.bg });
    let mut parts: Vec<Span<'static>> = vec![Span::styled(
        if selected { "▸ " } else { "  " },
        marker_style,
    )];
    for (text, st) in spans {
        let st = if selected { st.bg(pal.sel_bg) } else { st };
        parts.push(Span::styled(text, st));
    }
    Line::from(parts)
}

fn change_color(pal: &Palette, c: &status::Change) -> Color {
    if c.conflicted {
        pal.orange
    } else if c.kind == "untracked" {
        pal.muted
    } else if c.staged_change && !c.unstaged_change {
        pal.green
    } else {
        pal.red
    }
}

fn change_label(c: &status::Change) -> &'static str {
    if c.conflicted {
        "conflicted"
    } else {
        match c.kind.as_str() {
            "added" => "new file",
            "modified" => "modified",
            "deleted" => "deleted",
            "renamed" => "renamed",
            "typechange" => "type changed",
            "untracked" => "untracked",
            _ => "changed",
        }
    }
}

fn patch_line_style(pal: &Palette, line: &str) -> Style {
    if line.starts_with("diff --git") {
        Style::default().fg(pal.sky).add_modifier(Modifier::BOLD)
    } else if line.starts_with("+++") || line.starts_with("---") {
        Style::default().fg(pal.bright).add_modifier(Modifier::BOLD)
    } else if line.starts_with("@@") {
        Style::default().fg(pal.sky)
    } else if line.starts_with('+') {
        Style::default().fg(pal.green)
    } else if line.starts_with('-') {
        Style::default().fg(pal.red)
    } else if line.starts_with("index ")
        || line.starts_with("new file")
        || line.starts_with("deleted file")
        || line.starts_with("similarity")
        || line.starts_with("rename ")
        || line.starts_with("old mode")
        || line.starts_with("new mode")
    {
        Style::default().fg(pal.muted)
    } else {
        Style::default().fg(pal.text)
    }
}

fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn cycle_value(cur: &str, options: &[&str]) -> String {
    let idx = options.iter().position(|o| *o == cur);
    match idx {
        Some(i) => options[(i + 1) % options.len()].to_string(),
        None => options.first().copied().unwrap_or("").to_string(),
    }
}

fn parse_bool(cur: &str, default: bool) -> bool {
    match cur.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => true,
        "false" | "no" | "off" | "0" => false,
        _ => default,
    }
}

/// Keyboard shortcut shown beside each sidebar row. Screens 1–9 use their
/// number, Settings uses 0 and Help uses ? so every displayed key works.
fn sidebar_key(index: usize) -> String {
    match index {
        0..=8 => (index + 1).to_string(),
        9 => "0".to_string(),
        _ => "?".to_string(),
    }
}

fn heading(pal: &Palette, text: &str) -> Line<'static> {
    Line::from(Span::styled(
        text.to_string(),
        Style::default().fg(pal.sky).add_modifier(Modifier::BOLD),
    ))
}

fn body(pal: &Palette, text: &str) -> Line<'static> {
    Line::from(Span::styled(
        text.to_string(),
        Style::default().fg(pal.text),
    ))
}

fn key_line(pal: &Palette, key: &str, desc: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("  {key:<16}"),
            Style::default().fg(pal.yellow).add_modifier(Modifier::BOLD),
        ),
        Span::styled(desc.to_string(), Style::default().fg(pal.text)),
    ])
}

fn help_lines(pal: &Palette) -> Vec<Line<'static>> {
    let mut l: Vec<Line<'static>> = vec![
        heading(pal, "kit dashboard — help"),
        body(
            pal,
            "  A friendly visual layer over the same safe Git-compatible operations as the CLI.",
        ),
        Line::default(),
        heading(pal, "Global shortcuts"),
    ];
    l.push(key_line(
        pal,
        "S",
        "Stage all changes in the repository (including deletions)",
    ));
    l.push(key_line(
        pal,
        "U",
        "Unstage everything (your edits are kept)",
    ));
    l.push(key_line(
        pal,
        "C",
        "Open the commit editor (Ctrl+S saves, Esc cancels)",
    ));
    l.push(key_line(
        pal,
        "D",
        "Open the diff viewer for working tree changes",
    ));
    l.push(key_line(pal, "B", "Branches screen"));
    l.push(key_line(pal, "H", "History explorer"));
    l.push(key_line(
        pal,
        "P",
        "Push the current branch (never forces; sets upstream)",
    ));
    l.push(key_line(pal, "F", "Fetch from the default remote"));
    l.push(key_line(
        pal,
        "L",
        "Pull safely using your configured pull strategy",
    ));
    l.push(key_line(
        pal,
        "?",
        "Open this help screen; Esc returns to where you were",
    ));
    l.push(key_line(pal, "Tab / Shift+Tab", "Next / previous screen"));
    l.push(key_line(
        pal,
        "1–9, 0",
        "Jump straight to a screen (0 = Settings, ? = Help)",
    ));
    l.push(key_line(
        pal,
        "Q",
        "Quit the dashboard (or q outside the commit editor)",
    ));
    l.push(Line::default());
    l.push(heading(pal, "Navigation"));
    l.push(key_line(
        pal,
        "↑ / ↓",
        "Move the selection, or scroll a diff/help page",
    ));
    l.push(key_line(pal, "PgUp / PgDn", "Page up / down"));
    l.push(key_line(pal, "Home / End", "First / last item or line"));
    l.push(key_line(pal, "Enter", "Open or apply the selected item"));
    l.push(key_line(pal, "Esc", "Go back to the previous screen"));
    l.push(key_line(pal, "Mouse", "Wheel scrolls; click a screen in the sidebar; click a row to select (when ui.mouse = true)"));
    l.push(Line::default());
    l.push(heading(pal, "Changes screen"));
    l.push(key_line(pal, "s", "Stage the selected file"));
    l.push(key_line(pal, "u", "Unstage the selected file"));
    l.push(key_line(
        pal,
        "x",
        "Discard working tree changes to the selected file (asks first)",
    ));
    l.push(key_line(pal, "a", "Stage all changes"));
    l.push(key_line(pal, "d / Enter", "View the selected file's diff"));
    l.push(Line::default());
    l.push(heading(pal, "Diff screen"));
    l.push(key_line(
        pal,
        "t",
        "Toggle between staged changes and working tree changes",
    ));
    l.push(Line::default());
    l.push(heading(pal, "Branches screen"));
    l.push(key_line(
        pal,
        "Enter",
        "Switch to the selected local branch (or create a local tracking branch from a remote one)",
    ));
    l.push(key_line(pal, "n", "Create a new branch at HEAD"));
    l.push(key_line(pal, "r", "Rename the selected local branch"));
    l.push(key_line(
        pal,
        "d",
        "Delete the selected branch (only if it is fully merged)",
    ));
    l.push(key_line(
        pal,
        "x",
        "Force-delete the selected branch (asks first)",
    ));
    l.push(key_line(
        pal,
        "M",
        "Merge the selected branch into the current branch",
    ));
    l.push(key_line(
        pal,
        "R",
        "Rebase the current branch onto the selected branch",
    ));
    l.push(key_line(pal, "a", "Show/hide remote-tracking branches"));
    l.push(Line::default());
    l.push(heading(pal, "History screen"));
    l.push(key_line(pal, "Enter", "View the selected commit's changes"));
    l.push(key_line(
        pal,
        "t",
        "Tag the selected commit (empty message = lightweight tag)",
    ));
    l.push(key_line(
        pal,
        "a",
        "Toggle between all branches and the current branch only",
    ));
    l.push(Line::default());
    l.push(heading(pal, "Remotes screen"));
    l.push(key_line(pal, "Enter / f", "Fetch from the selected remote"));
    l.push(key_line(
        pal,
        "p / l / s",
        "Push to / pull from / sync with the selected remote",
    ));
    l.push(key_line(pal, "a", "Add a remote (name, then URL)"));
    l.push(key_line(pal, "e", "Change the selected remote's fetch URL"));
    l.push(key_line(pal, "n", "Rename the selected remote"));
    l.push(key_line(
        pal,
        "r",
        "Remove the selected remote (asks first; local commits are kept)",
    ));
    l.push(Line::default());
    l.push(heading(pal, "Stash screen"));
    l.push(key_line(
        pal,
        "s / m",
        "Stash tracked changes (m asks for a message first)",
    ));
    l.push(key_line(
        pal,
        "Enter / a",
        "Apply the selected stash, keeping it in the list",
    ));
    l.push(key_line(
        pal,
        "p",
        "Pop the selected stash (apply and remove)",
    ));
    l.push(key_line(pal, "d", "Drop the selected stash (asks first)"));
    l.push(key_line(pal, "v", "View the stash contents"));
    l.push(Line::default());
    l.push(heading(pal, "Recovery screen"));
    l.push(key_line(
        pal,
        "Enter",
        "Restore your branch and tracked files to the selected reflog state (asks first)",
    ));
    l.push(key_line(
        pal,
        "u",
        "Undo the last commit, keeping its changes staged (asks first)",
    ));
    l.push(body(pal, "  Reflog entries record commits, switches, merges, rebases and resets. Restoring is a hard"));
    l.push(body(
        pal,
        "  reset of tracked files; untracked files are never deleted.",
    ));
    l.push(Line::default());
    l.push(heading(pal, "Settings screen"));
    l.push(key_line(
        pal,
        "Enter",
        "Toggle or cycle a value, or type a new value",
    ));
    l.push(body(pal, "  Changes apply to this repository (.kit/config.toml for kit settings, .git/config for Git"));
    l.push(body(pal, "  settings). Edit the TOML directly or use `kit config --global` for machine-wide defaults."));
    l.push(Line::default());
    l.push(heading(pal, "Safety"));
    l.push(body(
        pal,
        "  · Destructive actions always ask for confirmation first (y/n).",
    ));
    l.push(body(
        pal,
        "  · kit never force-pushes and never rewrites shared history automatically.",
    ));
    l.push(body(pal, "  · Pull defaults to ff-only; configure workflow.default_pull_strategy to merge or rebase."));
    l.push(body(
        pal,
        "  · Nothing is committed or discarded behind your back.",
    ));
    l.push(Line::default());
    l.push(heading(pal, "Need the command line?"));
    l.push(body(
        pal,
        "  Esc then Q to leave the dashboard. `kit help`, `kit explain <command>`, `kit examples`",
    ));
    l.push(body(
        pal,
        "  and `kit <command> --help` document every operation.",
    ));
    l
}
