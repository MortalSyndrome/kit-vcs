//! CLI definitions for `kit` (clap derive).

use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(Debug, Parser)]
#[command(
    name = "kit",
    version,
    about = "kit — human-friendly version control that speaks Git (1.0.0)",
    long_about = "kit is a friendly, safe version control system fully compatible with Git repositories.\n\nRun `kit` with no arguments inside a repository to open the interactive dashboard, or use `kit <command>`. Run `kit help <command>` for details and `kit examples` for everyday recipes.",
    disable_help_subcommand = true,
    subcommand_required = false,
    arg_required_else_help = false,
    after_help = "Friendly aliases: track=add, save=commit, history=log, inspect=status, send=push, update=sync.\nStart here:  kit init   •   kit clone <url>   •   kit status   •   kit commit -m \"...\"   •   kit ui"
)]
pub struct Cli {
    /// Machine-readable JSON output
    #[arg(long, global = true)]
    pub json: bool,

    /// When to colorize output: auto, always or never
    #[arg(long, value_enum, default_value_t = ColorChoiceArg::Auto, global = true)]
    pub color: ColorChoiceArg,

    /// Suppress normal output (errors still print)
    #[arg(short = 'q', long, global = true)]
    pub quiet: bool,

    /// Show more detail (repeat for debug output)
    #[arg(short = 'v', long, global = true, action = ArgAction::Count)]
    pub verbose: u8,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoiceArg {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a new repository
    Init(InitArgs),
    /// Create a new project folder with a repository
    New(NewArgs),
    /// Download a repository from a URL (HTTPS or SSH)
    Clone(CloneArgs),
    /// Open the interactive dashboard (also launched by plain `kit`)
    Ui(UiArgs),
    /// Show what changed and what is staged
    #[command(alias = "inspect")]
    Status(StatusArgs),
    /// Start tracking files (stage their changes)
    #[command(alias = "track")]
    Add(AddArgs),
    /// Stop tracking staged changes (unstage files)
    #[command(alias = "untrack")]
    Unstage(UnstageArgs),
    /// Compare changes: working tree, staged, or revisions
    Diff(DiffArgs),
    /// Save a snapshot of your staged changes
    #[command(alias = "save")]
    Commit(CommitArgs),
    /// Browse commit history
    #[command(alias = "history")]
    Log(LogArgs),
    /// Show one commit and its changes
    Show(ShowArgs),
    /// List, create, rename or delete branches
    Branch(BranchArgs),
    /// Move to another branch or commit
    Switch(SwitchArgs),
    /// Join another branch into the current branch
    Merge(MergeArgs),
    /// Replay your commits on top of another branch
    Rebase(RebaseArgs),
    /// Fetch from the remote and safely update your branch
    Pull(PullArgs),
    /// Send your commits to a remote
    #[command(alias = "send")]
    Push(PushArgs),
    /// Download new commits and refs from a remote
    Fetch(FetchArgs),
    /// Fetch, integrate safely and push (safe update)
    #[command(alias = "update")]
    Sync(SyncArgs),
    /// Push the current branch and set it to track the remote
    Publish(PublishArgs),
    /// Manage remotes
    Remote(RemoteArgs),
    /// Discard working tree changes, or restore files
    Restore(RestoreArgs),
    /// Undo the last commit but keep its changes
    Undo(UndoArgs),
    /// Inspect recent states and recover a previous one
    Recover(RecoverArgs),
    /// Create a commit that undoes an earlier commit
    Revert(RevertArgs),
    /// Copy commits onto the current branch
    #[command(name = "cherry-pick")]
    CherryPick(CherryPickArgs),
    /// Set changes aside and restore them later
    Stash(StashArgs),
    /// List, create or delete tags
    Tag(TagArgs),
    /// Compare two revisions or the working tree
    Compare(CompareArgs),
    /// Check repository health and configuration
    Doctor(DoctorArgs),
    /// Manage ignored files (.gitignore)
    Ignore(IgnoreArgs),
    /// View or change settings
    Config(ConfigArgs),
    /// Work with multiple working trees
    Worktree(WorktreeArgs),
    /// Show friendly help for a command
    Help(HelpArgs),
    /// Explain a command in plain language
    Explain(ExplainArgs),
    /// Show everyday examples
    Examples(ExamplesArgs),
    /// Print shell completions
    Completions(CompletionsArgs),
    /// Print version information
    Version,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Directory to initialize (default: current directory)
    pub path: Option<PathBuf>,
    /// Create a bare repository (no working tree)
    #[arg(long)]
    pub bare: bool,
    /// Initial branch name (default: configured default, usually main)
    #[arg(short = 'b', long)]
    pub branch: Option<String>,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// Folder to create
    pub name: String,
    /// Initial branch name
    #[arg(short = 'b', long)]
    pub branch: Option<String>,
    /// Accepted for symmetry; new projects are never bare
    #[arg(long, hide = true)]
    pub bare: bool,
}

#[derive(Debug, Args)]
pub struct CloneArgs {
    /// Repository URL (https://…, ssh://… or git@host:path)
    pub url: String,
    /// Folder to clone into (default: derived from the URL)
    pub dir: Option<PathBuf>,
    /// Branch to check out
    #[arg(short = 'b', long)]
    pub branch: Option<String>,
    /// Clone without a working tree
    #[arg(long)]
    pub bare: bool,
    /// Accepted for Git familiarity; full history is always fetched
    #[arg(long, hide = true)]
    pub depth: Option<u32>,
}

#[derive(Debug, Args)]
pub struct UiArgs {
    /// Start on a specific screen (overview, changes, history, branches, remotes, stash, recovery, settings)
    #[arg(long)]
    pub screen: Option<String>,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Compact list of changed paths
    #[arg(short = 's', long)]
    pub short: bool,
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Files or folders to start tracking / stage. Use `.` for everything here.
    pub paths: Vec<String>,
    /// Stage all changes everywhere in the repository (including removals)
    #[arg(short = 'A', long)]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct UnstageArgs {
    /// Files or folders to unstage. Use `.` for everything here.
    pub paths: Vec<String>,
    /// Unstage everything
    #[arg(short = 'A', long)]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// Compare staged changes against the last commit
    #[arg(long, alias = "cached")]
    pub staged: bool,
    /// Show only a summary of changed files
    #[arg(long)]
    pub stat: bool,
    /// Restrict to these files or folders
    pub paths: Vec<String>,
}

#[derive(Debug, Args)]
pub struct CommitArgs {
    /// Commit message (repeat -m for extra paragraphs)
    #[arg(short = 'm', long = "message", action = ArgAction::Append)]
    pub messages: Vec<String>,
    /// Automatically stage modified and deleted tracked files (not new files)
    #[arg(short = 'a', long)]
    pub all: bool,
    /// Replace the last commit with a new one
    #[arg(long)]
    pub amend: bool,
    /// Allow a commit that changes nothing
    #[arg(long)]
    pub allow_empty: bool,
    /// Sign this commit with GPG (overrides commit.gpgsign)
    #[arg(short = 'S', long)]
    pub sign: bool,
    /// Do not sign this commit
    #[arg(long, conflicts_with = "sign")]
    pub no_sign: bool,
    /// Skip pre-commit and commit-msg hooks
    #[arg(long)]
    pub no_verify: bool,
    /// Override the author, as "Name <email>"
    #[arg(long)]
    pub author: Option<String>,
}

#[derive(Debug, Args)]
pub struct LogArgs {
    /// Limit the number of commits shown
    #[arg(short = 'n', long = "max-count", alias = "limit")]
    pub limit: Option<usize>,
    /// Include all branches, remotes and tags
    #[arg(long)]
    pub all: bool,
    /// Draw a commit graph
    #[arg(long)]
    pub graph: bool,
    /// One compact line per commit
    #[arg(long)]
    pub oneline: bool,
    /// Show the patch for each commit
    #[arg(short = 'p', long)]
    pub patch: bool,
    /// Show a diffstat for each commit
    #[arg(long)]
    pub stat: bool,
    /// Hide merge commits
    #[arg(long)]
    pub no_merges: bool,
    /// Only commits by this author (name or email substring)
    #[arg(long)]
    pub author: Option<String>,
    /// Only commits that touched this file
    #[arg(long)]
    pub file: Option<String>,
    /// Starting revision (default: current branch)
    pub rev: Option<String>,
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    /// Revision to show (default: HEAD)
    pub rev: Option<String>,
    /// Show only the diffstat summary
    #[arg(long)]
    pub stat: bool,
    /// Also show the patch (with --stat)
    #[arg(short = 'p', long)]
    pub patch: bool,
}

#[derive(Debug, Args)]
pub struct BranchArgs {
    /// New branch name (when creating)
    pub name: Option<String>,
    /// Starting revision for a new branch (default: HEAD)
    pub start: Option<String>,
    /// Include remote-tracking branches
    #[arg(short = 'a', long)]
    pub all: bool,
    /// Delete a branch (refuses unmerged branches)
    #[arg(short = 'd', long, value_name = "NAME")]
    pub delete: Option<String>,
    /// Force-delete a branch and discard its unmerged commits
    #[arg(short = 'D', long = "force-delete", value_name = "NAME")]
    pub force_delete: Option<String>,
    /// Rename a branch: -m OLD NEW
    #[arg(short = 'm', long = "move", num_args = 2, value_names = ["OLD", "NEW"])]
    pub rename: Option<Vec<String>>,
    /// Skip confirmation for forced deletion
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct SwitchArgs {
    /// Branch, remote branch or commit to switch to
    pub target: Option<String>,
    /// Create a new branch at HEAD (or at --from) and switch to it
    #[arg(short = 'c', long)]
    pub create: bool,
    /// Start a new branch from this revision with -c
    #[arg(short = 'b', long)]
    pub from: Option<String>,
    /// Detach HEAD at a commit instead of switching branch
    #[arg(long)]
    pub detach: bool,
}

#[derive(Debug, Args)]
pub struct MergeArgs {
    /// Branch or revision to merge into the current branch
    pub branch: Option<String>,
    /// Always create a merge commit, even when fast-forward is possible
    #[arg(long)]
    pub no_ff: bool,
    /// Refuse anything but a fast-forward
    #[arg(long)]
    pub ff_only: bool,
    /// Complete a merge after resolving conflicts
    #[arg(long)]
    pub continue_: bool,
    /// Cancel an in-progress merge
    #[arg(long)]
    pub abort: bool,
    /// Skip pre-merge-commit and post-merge hooks
    #[arg(long)]
    pub no_verify: bool,
}

#[derive(Debug, Args)]
pub struct RebaseArgs {
    /// Upstream branch or revision to replay onto
    pub upstream: Option<String>,
    /// Continue a paused rebase after resolving conflicts
    #[arg(long)]
    pub continue_: bool,
    /// Cancel a paused rebase and return to where you started
    #[arg(long)]
    pub abort: bool,
}

#[derive(Debug, Args)]
pub struct PullArgs {
    /// Remote to pull from (default: tracking remote)
    pub remote: Option<String>,
    /// Remote branch to pull (default: tracked branch)
    pub branch: Option<String>,
    /// Replay local commits on top of the remote branch
    #[arg(long, conflicts_with = "merge")]
    pub rebase: bool,
    /// Create a merge commit when branches diverged
    #[arg(long)]
    pub merge: bool,
    /// Only allow a fast-forward
    #[arg(long)]
    pub ff_only: bool,
    /// Delete remote-tracking refs that no longer exist on the remote
    #[arg(long)]
    pub prune: bool,
}

#[derive(Debug, Args)]
pub struct PushArgs {
    /// Remote to push to (default: tracking remote)
    pub remote: Option<String>,
    /// Branch to push (default: current branch)
    pub branch: Option<String>,
    /// Set the pushed branch as the upstream of the current branch
    #[arg(short = 'u', long = "set-upstream")]
    pub set_upstream: bool,
    /// Also push tags
    #[arg(long)]
    pub tags: bool,
    /// Skip the pre-push hook
    #[arg(long)]
    pub no_verify: bool,
}

#[derive(Debug, Args)]
pub struct FetchArgs {
    /// Remote to fetch from (default: tracking remote or origin)
    pub remote: Option<String>,
    /// Fetch from every configured remote
    #[arg(long)]
    pub all: bool,
    /// Delete remote-tracking refs that no longer exist on the remote
    #[arg(long)]
    pub prune: bool,
    /// Also fetch all tags
    #[arg(short = 't', long)]
    pub tags: bool,
}

#[derive(Debug, Args)]
pub struct SyncArgs {
    /// Remote to sync with (default: tracking remote or origin)
    pub remote: Option<String>,
    /// Branch to sync (default: current branch)
    pub branch: Option<String>,
    /// Replay local commits instead of creating a merge commit
    #[arg(long, conflicts_with = "merge")]
    pub rebase: bool,
    /// Create a merge commit when branches diverged
    #[arg(long)]
    pub merge: bool,
    /// Only allow a fast-forward during the update step
    #[arg(long)]
    pub ff_only: bool,
    /// Delete remote-tracking refs that no longer exist on the remote
    #[arg(long)]
    pub prune: bool,
    /// Skip the pre-push hook
    #[arg(long)]
    pub no_verify: bool,
}

#[derive(Debug, Args)]
pub struct PublishArgs {
    /// Remote to publish to (default: tracking remote or origin)
    pub remote: Option<String>,
    /// Skip the pre-push hook
    #[arg(long)]
    pub no_verify: bool,
}

#[derive(Debug, Args)]
pub struct RemoteArgs {
    /// Action: (none)=list, add <name> <url>, remove <name>, rename <old> <new>, set-url <name> <url>, show <name>
    pub args: Vec<String>,
    /// Set the push URL instead of the fetch URL for set-url
    #[arg(long)]
    pub push: bool,
    /// Skip confirmation for destructive actions
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct RestoreArgs {
    /// Files or folders to restore
    pub paths: Vec<String>,
    /// Restore the index (unstage) to the source instead of the working tree
    #[arg(long, short = 'S')]
    pub staged: bool,
    /// Restore working tree files (default unless --staged only)
    #[arg(long, short = 'W')]
    pub worktree: bool,
    /// Source revision (default: the last commit)
    #[arg(long, short = 's')]
    pub source: Option<String>,
    /// Skip confirmation for discarding working tree changes
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct UndoArgs {
    /// Skip confirmation
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct RecoverArgs {
    /// Restore the state at this history index or commit id
    #[arg(long)]
    pub to: Option<String>,
    /// Confirm restoring without prompting (discards uncommitted tracked changes)
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct RevertArgs {
    /// Commits or ranges (a..b) to revert
    pub revs: Vec<String>,
    /// Mainline parent (1-based) when reverting a merge commit
    #[arg(long, default_value_t = 0)]
    pub mainline: u32,
    /// Apply the inverse changes but do not commit them yet
    #[arg(short = 'n', long)]
    pub no_commit: bool,
    /// Continue a paused revert after resolving conflicts
    #[arg(long)]
    pub continue_: bool,
    /// Cancel a paused revert and return to the starting state
    #[arg(long)]
    pub abort: bool,
    /// Skip confirmation for abort
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct CherryPickArgs {
    /// Commits or ranges (a..b) to copy
    pub revs: Vec<String>,
    /// Mainline parent (1-based) when cherry-picking a merge commit
    #[arg(long, default_value_t = 0)]
    pub mainline: u32,
    /// Apply the changes but do not commit them yet
    #[arg(short = 'n', long)]
    pub no_commit: bool,
    /// Continue a paused cherry-pick after resolving conflicts
    #[arg(long)]
    pub continue_: bool,
    /// Cancel a paused cherry-pick and return to the starting state
    #[arg(long)]
    pub abort: bool,
    /// Skip confirmation for abort
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct StashArgs {
    /// Action: (none) or push, list, apply [n], pop [n], drop n, show [n]
    pub action: Option<String>,
    /// Stash index for apply/pop/drop/show (default 0)
    pub index: Option<usize>,
    /// Include untracked files when saving a stash
    #[arg(short = 'u', long)]
    pub include_untracked: bool,
    /// Description for the saved stash
    #[arg(short = 'm', long)]
    pub message: Option<String>,
    /// Show only a diffstat with `show`
    #[arg(long)]
    pub stat: bool,
    /// Skip confirmation for drop
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct TagArgs {
    /// Tag name to create (when not listing/deleting)
    pub name: Option<String>,
    /// Revision to tag (default: HEAD)
    pub rev: Option<String>,
    /// List existing tags
    #[arg(short = 'l', long)]
    pub list: bool,
    /// Create an annotated tag (requires or opens a message)
    #[arg(short = 'a', long)]
    pub annotate: bool,
    /// Tag message (implies an annotated tag)
    #[arg(short = 'm', long)]
    pub message: Option<String>,
    /// Delete a tag
    #[arg(short = 'd', long)]
    pub delete: Option<String>,
    /// Show details for a tag instead of creating/deleting
    #[arg(long)]
    pub show: Option<String>,
    /// Skip confirmation for deletion
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct CompareArgs {
    /// Base revision (default: working tree vs HEAD when omitted)
    pub base: Option<String>,
    /// Target revision (when omitted with a base: working tree vs base)
    pub target: Option<String>,
    /// Show only a diffstat
    #[arg(long)]
    pub stat: bool,
    /// Restrict to these files (only with two revisions or working tree comparisons)
    #[arg(last = true)]
    pub paths: Vec<String>,
}

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Also test that each remote is reachable (uses network and credentials)
    #[arg(long)]
    pub network: bool,
}

#[derive(Debug, Args)]
pub struct IgnoreArgs {
    /// Patterns to add, or the pattern to remove with --remove
    pub patterns: Vec<String>,
    /// Remove a pattern from .gitignore
    #[arg(long)]
    pub remove: bool,
    /// Check whether a path is ignored instead of adding patterns
    #[arg(long)]
    pub check: bool,
    /// Skip confirmation when removing
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct ConfigArgs {
    /// Action: (none)/list, get <key>, set <key> <value>, unset <key>, edit
    pub args: Vec<String>,
    /// Use the global (all repositories) configuration
    #[arg(short = 'g', long)]
    pub global: bool,
    /// Read/write a Git setting instead of a kit setting
    #[arg(long)]
    pub git: bool,
    /// Skip opening the editor (not used by config)
    #[arg(long, hide = true)]
    pub no_edit: bool,
}

#[derive(Debug, Args)]
pub struct WorktreeArgs {
    /// Action: (none)/list, add <path> [<branch>], remove <name|path>, lock <name> [--reason], unlock <name>
    pub args: Vec<String>,
    /// With `worktree add`: create this new branch (from <start> or HEAD)
    #[arg(short = 'b', long = "new-branch", value_name = "BRANCH")]
    pub new_branch: Option<String>,
    /// Force removal of a locked or dirty worktree
    #[arg(long)]
    pub force: bool,
    /// Skip confirmation for removal
    #[arg(long)]
    pub yes: bool,
    /// Reason shown when locking a worktree
    #[arg(long)]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct HelpArgs {
    /// Command to show help for
    pub command: Option<String>,
}

#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// Command to explain
    pub command: String,
}

#[derive(Debug, Args)]
pub struct ExamplesArgs {
    /// Show examples for one command only
    pub command: Option<String>,
}

#[derive(Debug, Args)]
pub struct CompletionsArgs {
    /// Shell: bash, zsh or fish
    pub shell: String,
}
