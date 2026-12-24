//! Friendly built-in help, explanations, examples and shell completions.

use kit_core::error::{KitError, Result};

fn canonical(topic: &str) -> String {
    let t = topic
        .trim()
        .trim_start_matches("kit")
        .trim()
        .to_ascii_lowercase();
    match t.as_str() {
        "inspect" | "st" => "status".into(),
        "track" => "add".into(),
        "untrack" => "unstage".into(),
        "save" => "commit".into(),
        "history" => "log".into(),
        "send" => "push".into(),
        "update" => "sync".into(),
        "checkout" => "switch".into(),
        "cherrypick" | "cherry_pick" => "cherry-pick".into(),
        "recover" | "undo" => t,
        "version" | "--version" | "-v" => "version".into(),
        other => other.to_string(),
    }
}

const OVERVIEW: &str = r#"kit 1.0.0 — human-friendly version control that speaks Git

USAGE
  kit                          Open the interactive dashboard (in a repository)
  kit <command> [options]      Run a command
  kit help <command>           Detailed help for one command
  kit explain <command>        What a command does, in plain language
  kit examples [command]       Copy-paste recipes
  kit --json status            Machine-readable output for scripts

EVERYDAY FLOW
  kit init                         Start a repository here
  kit clone <url>                  Download a project
  kit new <folder>                 Create a new project folder + repository
  kit status                       What changed, what is staged
  kit add <paths...>               Stage files (kit add . for everything)
  kit commit -m "message"          Save a snapshot
  kit log                          Browse history
  kit branch / kit switch          Manage and move between branches
  kit merge <branch>               Join another branch
  kit fetch / kit pull / kit push  Work with remotes
  kit sync                         Fetch, integrate safely, then push
  kit stash                        Set changes aside; kit stash pop later

ALIASES (both spellings work)
  add = track      unstage = untrack     commit = save
  log = history    status = inspect      push = send
  sync = update    diff --staged = diff --cached

EVERYDAY EXTRAS
  kit diff [--staged] [--stat]     Review changes before committing
  kit show <rev>                   Inspect one commit
  kit restore <paths>              Discard working changes (asks first)
  kit restore --staged <paths>     Unstage without losing changes
  kit undo                         Undo the last commit, keep its changes staged
  kit recover [--to <index|id>]    Go back to a recorded earlier state
  kit revert <rev>                 Create a commit that undoes another commit
  kit cherry-pick <rev>            Copy a commit onto the current branch
  kit rebase <upstream>            Replay your commits on top of another branch
  kit tag [-a] <name> [-m "msg"]   Mark a release
  kit compare [base] [target]      Compare revisions or the working tree
  kit remote add origin <url>      Connect a remote
  kit publish                      First push, sets upstream tracking
  kit worktree add <path> [branch] Extra working folder sharing one repo
  kit config get/set/unset/list    Settings (kit TOML + common Git settings)
  kit ignore <pattern>             Add a .gitignore pattern
  kit doctor [--network]           Check repository health
  kit ui [--screen changes]        Open the interactive dashboard
  kit completions bash|zsh|fish    Shell completion script

TUI SHORTCUTS (inside the dashboard)
  S stage all · U unstage all · C commit · D diff · B branches · H history
  P push · F fetch · L pull · ? help · Q quit · Tab/Shift-Tab change screen
  Arrow keys select · Enter open/apply · Esc back · ? help on every screen

GLOBAL OPTIONS
  --json             Machine-readable JSON output
  --color <when>     auto (default), always, never
  -q, --quiet        Suppress normal output
  -v, --verbose      More detail (-vv for debug)
  -h, --help         Show help          -V, --version   Show version

SAFETY
  kit never force-pushes, never rewrites public history silently, and never
  discards uncommitted work without an explicit confirmation (or --yes).
  Destructive commands refuse to run non-interactively without --yes.

SCRIPTING AND EXIT CODES
  Add --json to status, history/log, branch, remote, diff, stash, tag,
  recover, doctor, worktree and most commands for stable JSON on stdout.
  Errors go to stderr as a JSON object {"ok":false,"error":{...}} when
  --json is set, so stdout stays parseable.
    0  success
    1  generic error
    2  usage error (bad flag, bad argument, invalid setting)
    3  not inside a repository
    4  conflict (merge, rebase, cherry-pick or revert needs attention)
    5  authentication failed
    6  network or remote transport error
    7  repository integrity error
    8  safety refusal (destructive action not confirmed, non-fast-forward push)
    9  not found (missing path, branch, tag, commit or stash)
   10  unsupported operation
  130  cancelled by the user
"#;

struct CmdHelp {
    names: &'static [&'static str],
    usage: &'static str,
    summary: &'static str,
    details: &'static str,
    examples: &'static [&'static str],
    explain: &'static str,
}

const COMMANDS: &[CmdHelp] = &[
    CmdHelp {
        names: &["init"],
        usage: "kit init [path] [--bare] [-b|--branch <name>]",
        summary: "Create a new Git-compatible repository.",
        details: "Creates a repository in the current directory (or <path>) on the configured default branch (default: main). Existing repositories are reinitialized safely without touching commits or files. --bare creates a repository with no working tree, for use as a remote.",
        examples: &["kit init", "kit init my-project", "kit init --bare server.git", "kit init -b trunk"],
        explain: "`kit init` prepares a folder so that kit — and Git — can start tracking its files. It creates the hidden .git folder where snapshots (commits) live. Nothing is saved until you stage files with `kit add` and run `kit commit`.",
    },
    CmdHelp {
        names: &["new"],
        usage: "kit new <folder> [-b|--branch <name>]",
        summary: "Create a new project folder and initialize a repository inside it.",
        details: "A friendly wrapper around creating an empty folder and running init. It never overwrites a non-empty folder. Follow the printed steps to add files and make the first commit.",
        examples: &["kit new my-app", "cd my-app", "kit add .", "kit commit -m \"Initial commit\""],
        explain: "`kit new` makes a fresh folder for a project and sets up version control inside it. It does not create a commit for you; you decide what the first snapshot contains.",
    },
    CmdHelp {
        names: &["clone"],
        usage: "kit clone <url> [folder] [-b|--branch <branch>] [--bare]",
        summary: "Download a repository over HTTPS or SSH.",
        details: "Clones the full repository and checks out the default branch (or the branch given with --branch). The remote is saved as origin. HTTPS uses your Git credential helper (for example `gh auth login`) or KIT_TOKEN; SSH uses ssh-agent or ~/.ssh keys (or KIT_SSH_KEY).",
        examples: &["kit clone https://github.com/user/project.git", "kit clone git@github.com:user/project.git my-folder", "kit clone <url> -b develop"],
        explain: "`kit clone` copies a project from a server onto your computer, including its history. After cloning you can work offline, make commits, and send them back with `kit push` or `kit sync`.",
    },
    CmdHelp {
        names: &["ui"],
        usage: "kit ui [--screen <name>]",
        summary: "Open the interactive terminal dashboard.",
        details: "Screens: Overview, Changes, Diff, Commit, Branches, History, Remotes, Stash, Recovery, Settings, Help. Move with Tab/Shift-Tab or number keys; select with arrow keys; press ? for the key reference. Every action shown in the interface performs the real operation through the same code as the CLI. Mouse wheel scrolls lists and diffs when ui.mouse is true.",
        examples: &["kit", "kit ui", "kit ui --screen changes"],
        explain: "The dashboard is a visual way to do everyday version control without remembering commands. It shows your repository's real state and its shortcuts call the same safe operations as the command line.",
    },
    CmdHelp {
        names: &["status", "inspect"],
        usage: "kit status [-s|--short] [--json]",
        summary: "Show the current branch, staged changes, unstaged changes and untracked files.",
        details: "Lists conflicts, staged changes (ready to commit), unstaged modifications and untracked files, plus how your branch compares to its upstream. With --json, emits a structured report including branch, head, upstream ahead/behind, each file's codes and counts.",
        examples: &["kit status", "kit status -s", "kit status --json | jq .staged_count"],
        explain: "`kit status` answers 'what is going on right now?' — which branch you are on, what you have changed since the last snapshot, and what is ready to be saved. It never changes anything.",
    },
    CmdHelp {
        names: &["add", "track"],
        usage: "kit add <paths...> | kit add --all | kit add .",
        summary: "Start tracking files and stage their changes for the next commit.",
        details: "Stages new files, modifications and deletions matching the given paths (relative to the current folder). Paths outside the repository are rejected. `kit add .` stages everything in the current folder and below; `--all` stages every change in the repository. Files matching .gitignore are skipped.",
        examples: &["kit add README.md", "kit add src/ main.rs", "kit add .", "kit add --all"],
        explain: "Before kit saves a snapshot, you choose which changes belong in it. `kit add` puts changes into a waiting area called the index (or staging area). Nothing is permanently saved until you run `kit commit`.",
    },
    CmdHelp {
        names: &["unstage", "untrack"],
        usage: "kit unstage <paths...> | kit unstage --all",
        summary: "Remove changes from the staging area without discarding them.",
        details: "Resets the index entries for the given paths back to the last commit. New files become untracked again; modifications remain in your working tree. Works on branches with no commits yet.",
        examples: &["kit unstage secret.txt", "kit unstage .", "kit unstage --all"],
        explain: "`kit unstage` takes changes back out of the waiting area so they will not be part of the next snapshot. It never throws away your edits — you can change your mind and stage them again.",
    },
    CmdHelp {
        names: &["diff"],
        usage: "kit diff [--staged|--cached] [--stat] [-- <paths...>]",
        summary: "Show line-by-line changes not yet staged, or staged changes with --staged.",
        details: "Without flags, compares the working tree with the staging area (what you changed but have not staged). With --staged, compares the staging area with the last commit (what the next commit would contain). Rename detection is on. --stat shows a compact per-file summary instead of the full patch. JSON output contains per-file counts and the patch.",
        examples: &["kit diff", "kit diff --staged", "kit diff --stat", "kit diff -- src/"],
        explain: "`kit diff` shows exactly which lines changed. Use it before committing to check your work, or with --staged to review what is about to be saved.",
    },
    CmdHelp {
        names: &["commit", "save"],
        usage: "kit commit [-m <message>]... [-a] [--amend] [--allow-empty] [--sign|--no-sign] [--no-verify] [--author \"Name <email>\"]",
        summary: "Save the staged changes as a new snapshot with a message.",
        details: "If no -m is given, kit opens your editor (configured with `kit config set core.editor`, Git's core.editor, $VISUAL, $EDITOR, or nano/vim/vi). -a automatically stages modifications and deletions of already-tracked files. --amend replaces the previous commit. --sign signs with GPG (or commit.gpgsign=true). Hooks pre-commit, prepare-commit-msg and commit-msg run unless --no-verify; post-commit runs after success. Conflicted files block committing. Empty commits require --allow-empty. During a merge, `kit commit` finishes the merge commit.",
        examples: &["kit commit -m \"Fix login redirect\"", "kit commit -am \"Update docs\"", "kit commit --amend -m \"Better message\"", "kit commit -m \"Title\" -m \"Longer explanation\"", "kit commit --sign -m \"Signed release\""],
        explain: "A commit is a saved snapshot of your project with a message explaining what changed and who did it. `kit commit` takes what you have staged and permanently records it in history. Because kit uses the standard Git format, every Git tool can read these snapshots.",
    },
    CmdHelp {
        names: &["log", "history"],
        usage: "kit log [-n <count>] [--all] [--graph] [--oneline] [-p|--patch] [--stat] [--no-merges] [--author <text>] [--file <path>] [<rev>]",
        summary: "Browse commit history.",
        details: "Shows commits newest first. --all includes every branch, remote-tracking branch and tag. --graph draws lanes for branches and merges; --oneline gives one line per commit. -p/--patch shows each commit's diff; --stat shows diffstats. --file limits history to commits touching a path. --author matches name or email. --json returns full structured commits including parents, timestamps, refs and optional diffs.",
        examples: &["kit log --oneline -n 10", "kit log --graph --oneline --all", "kit log --file src/main.rs", "kit log --author maya -n 5", "kit log --stat -n 3"],
        explain: "`kit log` lists the project's snapshots from newest to oldest, with author, date and message. It reads the same history Git records, including branches, merges and tags.",
    },
    CmdHelp {
        names: &["show"],
        usage: "kit show [rev] [--stat] [-p|--patch]",
        summary: "Show a single commit's details and changes.",
        details: "Defaults to HEAD. Prints commit metadata, message, refs pointing at it and a diff against its first parent (or the empty tree for the first commit). --stat limits to a diffstat; adding --patch shows the patch too. --json includes metadata and full diff data.",
        examples: &["kit show", "kit show HEAD~1", "kit show v1.0 --stat"],
        explain: "`kit show` lets you inspect one snapshot in detail: who made it, when, why, and exactly which files changed.",
    },
    CmdHelp {
        names: &["branch"],
        usage: "kit branch [--all] | kit branch <name> [<start>] | kit branch -d <name> | kit branch -D <name> [--yes] | kit branch -m <old> <new>",
        summary: "List, create, rename or delete branches.",
        details: "A branch is a movable name for a line of work. Listing shows the current branch, its commit and tracking info (ahead/behind). Creating makes a new branch at the start revision (default HEAD) without switching to it. -d deletes only fully merged branches; -D force-deletes and asks for confirmation. -m renames.",
        examples: &["kit branch", "kit branch --all", "kit branch feature/login", "kit branch -m old-name new-name", "kit branch -d merged-branch", "kit branch -D experiment --yes"],
        explain: "Branches let you try ideas safely: your main line of work stays untouched while you build something on a separate branch. Creating a branch is instant and costs almost nothing; merging brings its work back.",
    },
    CmdHelp {
        names: &["switch"],
        usage: "kit switch <branch> | kit switch -c <new-branch> [-b <start>] | kit switch --detach <commit>",
        summary: "Move to another branch, or create and move to a new one.",
        details: "Refuses to overwrite uncommitted changes (nothing is lost; commit or stash first). If <branch> does not exist locally but exactly one remote has it, kit creates a local tracking branch automatically (preferring origin if several do). The reflog records every switch. --detach puts HEAD directly at a commit without a branch.",
        examples: &["kit switch main", "kit switch -c feature/search", "kit switch -c hotfix -b v1.0", "kit switch --detach HEAD~2"],
        explain: "Switching branches changes your working folder to match another line of work. If you have unsaved edits that would be overwritten, kit stops and tells you rather than losing them.",
    },
    CmdHelp {
        names: &["merge"],
        usage: "kit merge <branch> [--no-ff|--ff-only] | kit merge --continue | kit merge --abort",
        summary: "Join another branch into the current branch.",
        details: "When the current branch is behind the target, kit fast-forwards (unless --no-ff). When histories diverged, it performs a three-way merge with rename detection and creates a merge commit if there are no conflicts. If files conflict, the merge pauses, conflict markers are written to the files and the index, and nothing is committed. Resolve the files, `kit add` them, then `kit merge --continue`; `kit merge --abort` returns to the pre-merge commit. `--ff-only` refuses to create a merge commit.",
        examples: &["kit merge feature/login", "kit merge --no-ff release", "kit merge --continue", "kit merge --abort"],
        explain: "Merging combines the work from one branch into another. When both branches edited different parts of a file, kit combines them automatically. When they edited the same lines, kit stops and shows both versions so you can choose — it does not guess.",
    },
    CmdHelp {
        names: &["rebase"],
        usage: "kit rebase <upstream> | kit rebase --continue | kit rebase --abort",
        summary: "Replay your local commits on top of another branch for a clean, linear history.",
        details: "Rewrites your unpublished commits so they sit after <upstream>. If applying a commit conflicts, the rebase pauses with conflict markers; resolve, `kit add`, then `kit rebase --continue`. `kit rebase --abort` restores your branch to exactly where it started. Never rebase commits that others already pulled without coordinating.",
        examples: &["kit fetch", "kit rebase origin/main", "kit rebase --continue", "kit rebase --abort"],
        explain: "Rebasing moves your local commits so they appear to have been written after the latest changes from another branch. The result is a tidy straight line of history, but the commit ids change — so it is for commits you have not shared yet.",
    },
    CmdHelp {
        names: &["fetch"],
        usage: "kit fetch [remote] [--all] [--prune] [--tags]",
        summary: "Download new commits and refs without changing your branch or files.",
        details: "Updates remote-tracking branches such as origin/main. Safe to run at any time; it never modifies your local branches or working tree. --all fetches every remote; --prune removes remote-tracking refs that no longer exist on the server; --tags fetches all tags. Uses credential helpers/tokens for HTTPS and ssh-agent/keys for SSH.",
        examples: &["kit fetch", "kit fetch origin", "kit fetch --all --prune --tags"],
        explain: "`kit fetch` asks the server 'what is new?' and updates your local copy of its branches. It only downloads information; it does not touch your work until you merge or pull.",
    },
    CmdHelp {
        names: &["pull"],
        usage: "kit pull [remote] [branch] [--ff-only|--merge|--rebase] [--prune]",
        summary: "Fetch from a remote and safely update your current branch.",
        details: "Fetches first, then integrates the remote branch. The default strategy comes from workflow.default_pull_strategy (default: ff-only — fast-forward only). If your branch has local commits and has diverged, ff-only stops without changing anything and suggests `kit pull --merge`, `kit pull --rebase` or `kit push`. Set a repository preference with `kit config set workflow.default_pull_strategy merge|rebase`. If no upstream is configured and the remote has a same-named branch, tracking is set up automatically.",
        examples: &["kit pull", "kit pull origin main", "kit pull --rebase", "kit pull --merge", "kit config set workflow.default_pull_strategy rebase"],
        explain: "Pulling means getting other people's new commits and adding them to your branch. kit's default is deliberately cautious: it only moves your branch forward when it has no own commits to reconcile, so it never surprises you with an unexpected merge or rebase.",
    },
    CmdHelp {
        names: &["push", "send"],
        usage: "kit push [remote] [branch] [-u|--set-upstream] [--tags] [--no-verify]",
        summary: "Send your commits to a remote.",
        details: "Pushes the current branch to the same-named branch on the remote. Never forces: if the remote has commits you do not have, the push is rejected with guidance to run `kit sync` (or fetch and integrate). -u records upstream tracking so later `kit push`, `kit pull` and `kit status` work without arguments. --tags also pushes tags. Runs the pre-push hook unless --no-verify.",
        examples: &["kit push", "kit push -u origin feature/login", "kit push origin main --tags"],
        explain: "Pushing uploads your saved snapshots to a server such as GitHub or GitLab. If someone else pushed changes in the meantime, the server rejects your push — kit then asks you to bring their work in first, rather than overwriting it.",
    },
    CmdHelp {
        names: &["sync", "update"],
        usage: "kit sync [remote] [branch] [--ff-only|--merge|--rebase] [--prune] [--no-verify]",
        summary: "Safe two-way update: fetch, integrate remote work, then push your work.",
        details: "Steps: (1) fetch, (2) if the remote branch exists and your branch is behind, integrate it using the configured strategy (ff-only by default; --merge or --rebase override), (3) push, setting upstream tracking. If integration hits conflicts, sync stops before pushing. It never force-pushes. Use it when you and a teammate have both committed.",
        examples: &["kit sync", "kit sync --rebase", "kit sync origin main", "kit sync --merge"],
        explain: "`kit sync` is the safe one-step update: it downloads the latest changes, folds them into your branch in the way you configured, and only then uploads your commits. If anything conflicts, it pauses and changes nothing on the server.",
    },
    CmdHelp {
        names: &["publish"],
        usage: "kit publish [remote] [--no-verify]",
        summary: "Push the current branch for the first time and set upstream tracking.",
        details: "Equivalent to pushing the current branch with -u. If no remote exists, prints step-by-step instructions for creating an empty server repository and adding it.",
        examples: &["kit remote add origin <url>", "kit publish"],
        explain: "Publishing is the first upload of a branch to a remote. Afterwards plain `kit push` and `kit pull` know where the branch belongs.",
    },
    CmdHelp {
        names: &["remote"],
        usage: "kit remote [-v] | kit remote add <name> <url> | kit remote remove <name> [--yes] | kit remote rename <old> <new> | kit remote set-url <name> <url> [--push] | kit remote show <name>",
        summary: "Manage remote repositories (connections to servers).",
        details: "Remotes are named URLs, conventionally origin. Adding one configures fetch tracking for all branches. Removing a remote keeps your local commits. --push on set-url changes only the push URL. URLs may be HTTPS or SSH.",
        examples: &["kit remote", "kit remote add origin https://github.com/you/app.git", "kit remote set-url origin git@github.com:you/app.git", "kit remote remove old-origin --yes"],
        explain: "A remote is a nickname for a project hosted somewhere else, such as on GitHub. `kit remote` shows your nicknames and lets you add or change them.",
    },
    CmdHelp {
        names: &["restore"],
        usage: "kit restore [--source <rev>] [--staged] [--worktree] [--yes] <paths...>",
        summary: "Restore files or unstage changes.",
        details: "Default: discards working tree changes to the given paths by restoring them from the index; asks for confirmation unless --yes or the configured confirmation is off. --staged: resets the index entries to the last commit (or --source), keeping your working tree edits. --source <rev>: restores both index and working tree from that revision. With --staged only, it behaves like unstage. Never resurrects conflicts; refuses when unresolved conflicts exist.",
        examples: &["kit restore --staged .", "kit restore src/main.rs", "kit restore --source HEAD~1 config.toml"],
        explain: "`kit restore` has two modes. With --staged it simply unstages files — your edits are safe. Without it, it throws away working changes to those files and puts back the last saved version, so kit asks first.",
    },
    CmdHelp {
        names: &["undo"],
        usage: "kit undo [--yes]",
        summary: "Undo the last commit but keep all its changes staged.",
        details: "Moves the current branch back one position using a soft reset: the index and working tree are untouched, so the undone commit's changes appear as staged modifications. Works for the first commit too, leaving the branch unborn with files still staged. Records ORIG_HEAD and a reflog entry so `kit recover` can return. Asks for confirmation unless --yes.",
        examples: &["kit undo", "kit undo --yes"],
        explain: "`kit undo` is the forgiving version of removing the last commit: the commit disappears from history, but every change it contained stays right where it was, staged and ready to edit or commit again. Nothing is thrown away.",
    },
    CmdHelp {
        names: &["recover"],
        usage: "kit recover | kit recover --to <history-index|commit-id> [--yes]",
        summary: "List recorded recent states and restore one.",
        details: "Shows the HEAD reflog: every commit, switch, merge, rebase and reset, newest first, with an index. `--to <index>` restores the branch and tracked files to the commit recorded as the result of that entry; `--to <commit>` accepts any revision/commit id. This is a hard reset: uncommitted tracked changes are discarded (a warning is included in the prompt). Untracked files are kept. Asks for confirmation unless --yes.",
        examples: &["kit recover", "kit recover --to 2", "kit recover --to abc1234 --yes"],
        explain: "`kit recover` is your safety net. Git-style history records every place your branch has been, even some that are no longer reachable from any branch. If a merge, rebase or reset went wrong, `kit recover` lists those states and puts your branch and files back to the one you pick.",
    },
    CmdHelp {
        names: &["revert"],
        usage: "kit revert <commit|range> [--mainline <n>] [-n|--no-commit] | kit revert --continue | kit revert --abort",
        summary: "Create a new commit that undoes an earlier commit — safe for shared history.",
        details: "Computes the inverse of each commit and applies it to the current branch, creating new commits (original commits stay in history). Ranges a..b are reverted newest first. Reverting a merge needs --mainline <parent-number>. Conflicts pause the operation; resolve, `kit add`, `kit revert --continue`, or cancel with `kit revert --abort`. --no-commit leaves the inverse changes staged.",
        examples: &["kit revert HEAD", "kit revert abc1234", "kit revert HEAD~3..HEAD --no-commit", "kit revert --continue"],
        explain: "Reverting creates a new snapshot that cancels out an old snapshot's changes. Because it adds rather than erases history, it is the right tool for commits that others may already have.",
    },
    CmdHelp {
        names: &["cherry-pick"],
        usage: "kit cherry-pick <commit|range> [--mainline <n>] [-n|--no-commit] | kit cherry-pick --continue | kit cherry-pick --abort",
        summary: "Copy commits from elsewhere onto the current branch.",
        details: "Takes the changes introduced by each commit and replays them on top of HEAD as new commits, preserving the original author and message. Ranges a..b are applied oldest first. Merges need --mainline. Conflicts pause with markers; resolve, `kit add`, `kit cherry-pick --continue`, or cancel with `kit cherry-pick --abort`.",
        examples: &["kit cherry-pick abc1234", "kit cherry-pick main..feature", "kit cherry-pick -n abc1234"],
        explain: "Cherry-picking copies a specific piece of work from one branch to another without bringing the whole branch along.",
    },
    CmdHelp {
        names: &["stash"],
        usage: "kit stash [-u] [-m <note>] | kit stash list | kit stash apply [n] | kit stash pop [n] | kit stash drop [n] [--yes] | kit stash show [n] [--stat]",
        summary: "Temporarily set changes aside and bring them back later.",
        details: "`kit stash` (or `kit stash push`) saves modifications to tracked files and resets them to HEAD, with untracked files included when -u is given. Entries are numbered newest-first as stash@{0}, stash@{1}, … Stored as standard Git stash commits readable by Git. `apply` brings one back while keeping it stored; `pop` applies and removes; `drop` discards. Conflicts on apply are reported and the stash entry is kept.",
        examples: &["kit stash", "kit stash -u -m \"wip: login form\"", "kit stash list", "kit stash pop", "kit stash apply 1", "kit stash show 0 --stat", "kit stash drop 0 --yes"],
        explain: "A stash is a drawer for unfinished work. When you need a clean workspace for a moment — to switch branches or pull — stash your edits, do the other thing, then pop the drawer to get them back.",
    },
    CmdHelp {
        names: &["tag"],
        usage: "kit tag [-l] | kit tag <name> [<rev>] | kit tag -a <name> [-m <message>] | kit tag -d <name> [--yes] | kit tag --show <name>",
        summary: "Mark important commits, usually releases.",
        details: "Creates a lightweight tag by default, or an annotated tag (with tagger, date and message) when -a or -m is given. -a without -m opens your editor. Tags are standard Git tags and are pushed with `kit push --tags`. Deleting asks for confirmation.",
        examples: &["kit tag v1.0.0", "kit tag -a v1.0.0 -m \"First stable release\"", "kit tag -l", "kit tag --show v1.0.0", "kit tag -d v0.9 --yes"],
        explain: "Tags are permanent bookmarks on snapshots, like 'v1.0.0'. Annotated tags also store who made the tag, when, and a note about it.",
    },
    CmdHelp {
        names: &["compare"],
        usage: "kit compare [base] [target] [--stat]",
        summary: "Compare two revisions or a revision with your working tree.",
        details: "No arguments: working tree plus staged changes compared with HEAD. One argument: working tree compared with that revision. Two arguments: first revision compared with second. Shows a patch, or --stat for a summary; --json returns structured output. Rename detection is enabled.",
        examples: &["kit compare", "kit compare HEAD~2", "kit compare v1.0 v1.1", "kit compare main feature --stat"],
        explain: "`kit compare` shows what is different between two points in history, or between a point in history and what you have in your folder right now.",
    },
    CmdHelp {
        names: &["doctor"],
        usage: "kit doctor [--network] [--json]",
        summary: "Check repository health, identity, configuration, hooks and remotes.",
        details: "Runs local checks: repository readability, HEAD state, operation in progress, identity, references and object presence, index/conflicts, configuration readability, lock files, hooks and worktrees. --network additionally opens a read-only connection to each remote to test reachability and authentication. It never modifies the repository. For a full object-by-object audit, use `git fsck` (kit's owner recommends Git as the oracle for deep checks). Exit status is non-zero if any check fails.",
        examples: &["kit doctor", "kit doctor --network", "kit doctor --json"],
        explain: "`kit doctor` is a quick health check. It tells you whether your repository opens cleanly, whether your identity is set, whether a half-finished merge or stale lock might get in your way, and whether your remotes are reachable.",
    },
    CmdHelp {
        names: &["ignore"],
        usage: "kit ignore | kit ignore <pattern>... | kit ignore --remove <pattern> [--yes] | kit ignore --check <path>",
        summary: "Manage .gitignore patterns and test whether files are ignored.",
        details: "With no arguments, lists rules from .gitignore and .git/info/exclude. With patterns, appends them to .gitignore (duplicates skipped). --remove deletes an exact line with confirmation. --check reports whether each path is ignored and which file/line matched. Already-tracked files stay tracked after adding a rule.",
        examples: &["kit ignore", "kit ignore target/ '*.log'", "kit ignore --check target/debug/app", "kit ignore --remove '*.log' --yes"],
        explain: "Ignoring tells kit to pretend matching files do not exist — ideal for build output, logs and editor files. They never show up as untracked or get committed by accident.",
    },
    CmdHelp {
        names: &["config"],
        usage: "kit config | kit config get <key> | kit config set <key> <value> | kit config unset <key> | kit config edit",
        summary: "View and change kit settings and the common Git settings.",
        details: "By default changes apply to the current repository only; add --global for all repositories. kit settings live in TOML (.kit/config.toml locally, ~/.config/kit/config.toml globally) and are layered: defaults < global < local < environment (KIT_EDITOR, KIT_DEFAULT_BRANCH, KIT_THEME, KIT_PULL_STRATEGY, KIT_MOUSE).\n\nkit settings: core.editor, core.default_branch, ui.theme (dark|light|plain), ui.animations, ui.mouse, ui.dashboard_on_start, workflow.default_pull_strategy (ff-only|merge|rebase), workflow.confirm_destructive_actions, workflow.automatic_recovery, workflow.run_hooks, performance.parallel.\n\nCommon Git settings (stored in .git/config or ~/.gitconfig): user.name, user.email, user.signingkey, commit.gpgsign, core.hooksPath, init.defaultBranch, pull.rebase, remote.*, branch.*. Use --git to address a Git setting explicitly (for example core.editor).",
        examples: &["kit config list", "kit config set user.name \"Maya Chen\"", "kit config set user.email maya@example.com --global", "kit config set ui.theme light", "kit config set workflow.default_pull_strategy merge", "kit config unset ui.theme", "kit config get workflow.default_pull_strategy"],
        explain: "`kit config` stores your preferences: who you are in commits (user.name and user.email, which Git tools also read), which editor opens for commit messages, how kit behaves when pulling, and how the dashboard looks.",
    },
    CmdHelp {
        names: &["worktree"],
        usage: "kit worktree | kit worktree add <path> [<branch>] | kit worktree remove <name|path> [--force] [--yes] | kit worktree lock <name> [--reason <text>] | kit worktree unlock <name>",
        summary: "Check out more than one branch at a time in separate folders.",
        details: "Each linked worktree shares the same repository and history but has its own working tree and index. `add <path>` creates a new branch named after the folder; `add <path> <branch>` checks out an existing local branch (or a remote-tracking name/commit to create it). The same branch cannot be checked out in two worktrees. Removal refuses locked worktrees and worktrees with uncommitted changes unless --force (and confirmation).",
        examples: &["kit worktree list", "kit worktree add ../hotfix", "kit worktree add ../review feature/login", "kit worktree remove ../hotfix --yes", "kit worktree lock ../review --reason \"testing\""],
        explain: "Worktrees let you have two working folders open for the same repository at once — for example, fix an urgent bug in one folder while your unfinished feature stays untouched in another.",
    },
    CmdHelp {
        names: &["help", "explain", "examples", "completions", "version", "ui"],
        usage: "kit help [command] | kit explain <command> | kit examples [command] | kit completions bash|zsh|fish | kit version",
        summary: "Built-in documentation and shell completions.",
        details: "help prints detailed reference help; explain describes a command in plain language; examples prints recipes; completions prints a completion script for bash, zsh or fish; version prints the version (or JSON with --json).",
        examples: &["kit help commit", "kit explain merge", "kit examples", "kit completions bash > ~/.local/share/bash-completion/completions/kit"],
        explain: "These commands help you learn kit without leaving the terminal.",
    },
];

fn find(topic: &str) -> Option<&'static CmdHelp> {
    let c = canonical(topic);
    COMMANDS.iter().find(|h| h.names.contains(&c.as_str()))
}

pub fn print_help(topic: Option<&str>) -> Result<()> {
    let Some(t) = topic.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        print!("{OVERVIEW}");
        return Ok(());
    };
    let c = canonical(t);
    if c == "all" {
        print!("{OVERVIEW}\n\nDETAILED COMMAND HELP\n");
        for h in COMMANDS {
            print!("\n{}\n  {}\n  {}\n", h.usage, h.summary, h.details);
        }
        return Ok(());
    }
    match find(t) {
        Some(h) => {
            println!("{} — {}", h.names[0], h.summary);
            println!();
            println!("USAGE");
            println!("  {}", h.usage);
            if h.names.len() > 1 {
                let aliases: Vec<&str> = h.names[1..].to_vec();
                println!();
                println!("ALSO KNOWN AS");
                println!("  {}", aliases.join(", "));
            }
            println!();
            println!("DESCRIPTION");
            for line in textwrap_like(h.details, 78) {
                println!("  {line}");
            }
            if !h.examples.is_empty() {
                println!();
                println!("EXAMPLES");
                for e in h.examples {
                    println!("  {e}");
                }
            }
            println!();
            println!("Global options (--json, --color, -q, -v) work with this command. Run `kit explain {}` for a plain-language explanation.", h.names[0]);
            Ok(())
        }
        None => Err(
            KitError::not_found(format!("No detailed help for '{t}'.")).with_hints([
                "Run `kit help` for the overview and command list.",
                "Aliases work too: kit help save, kit help history.",
            ]),
        ),
    }
}

fn textwrap_like(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split("\n\n") {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if !line.is_empty() && line.len() + 1 + word.len() > width {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            out.push(line);
        }
        out.push(String::new());
    }
    while out.last().map(|l| l.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out
}

pub fn print_explain(topic: &str) -> Result<()> {
    match find(topic) {
        Some(h) => {
            println!("{} — in plain language", h.names[0]);
            println!();
            for line in textwrap_like(h.explain, 78) {
                println!("{line}");
            }
            println!();
            println!("Typical use:");
            for e in h.examples.iter().take(3) {
                println!("  {e}");
            }
            Ok(())
        }
        None => Err(KitError::not_found(format!(
            "No plain-language explanation for '{topic}'."
        ))
        .with_hints([
            "Try one of: init, clone, status, add, commit, log, branch, switch, merge, rebase, fetch, pull, push, sync, restore, undo, recover, revert, cherry-pick, stash, tag, compare, config, ignore, doctor, worktree, ui.",
        ])),
    }
}

const GENERAL_EXAMPLES: &str = r#"EVERYDAY RECIPES

Start a new project
  kit new my-app
  cd my-app
  kit add .
  kit commit -m "Initial commit"

Configure identity once (Git tools read the same settings)
  kit config set user.name "Maya Chen" --global
  kit config set user.email "maya@example.com" --global

Start tracking an existing folder as a repository
  cd existing-folder
  kit init
  kit status

Save work on an existing project
  kit status
  kit diff
  kit add .
  kit commit -m "Add search filter to the dashboard"

Make a change to an already-tracked file and save everything at once
  kit commit -am "Fix typo in README"

Work on a feature
  kit switch -c feature/search
  ... edit, add, commit ...
  kit switch main
  kit merge feature/search
  kit branch -d feature/search

Experiment safely, then throw it away
  kit switch -c experiment
  ... edit ...
  kit switch main
  kit branch -D experiment --yes

Undo a commit but keep the work
  kit undo
  kit commit -m "Better version of the change"

Undo a shared commit with a new commit
  kit revert HEAD

Recover after a bad merge or reset
  kit recover
  kit recover --to 1

Share a project on GitHub/GitLab (create an EMPTY repository first)
  kit remote add origin git@github.com:you/project.git
  kit publish

Work with a teammate
  kit sync                 # fetch + integrate (ff-only by default) + push
  kit sync --rebase        # or replay your commits on top
  kit sync --merge         # or create a merge commit

Pause unfinished work to switch branches
  kit stash -u -m "wip: half-done form"
  ... do other work ...
  kit stash pop

Review what changed
  kit diff --staged
  kit log --graph --oneline --all
  kit log --stat -n 5
  kit show HEAD~1
  kit compare v1.0 v1.1 --stat

Release tagging
  kit tag -a v1.0.0 -m "First stable release"
  kit push --tags

Parallel work in a second folder
  kit worktree add ../hotfix
  cd ../hotfix
  kit switch main      # (new worktrees using existing branch: kit worktree add ../x main)

Ignore build output
  kit ignore target/ '*.log'
  kit ignore --check target/debug/app

Scripting
  kit status --json | jq .clean
  kit log --json -n 5
  kit config get workflow.default_pull_strategy

Open the dashboard
  kit
"#;

const PER_CMD_EXAMPLES: &[(&str, &[&str])] = &[
    (
        "stash",
        &[
            "kit stash                          save tracked changes",
            "kit stash -u -m \"wip: login form\"  include untracked files with a note",
            "kit stash list                     show saved stashes",
            "kit stash show 0                    inspect the newest stash",
            "kit stash apply 1                  bring back an older stash, keep it stored",
            "kit stash pop                      restore newest and remove it",
            "kit stash drop 0 --yes             discard the newest stash",
        ],
    ),
    (
        "rebase",
        &[
            "kit fetch && kit rebase origin/main",
            "kit rebase --continue",
            "kit rebase --abort",
        ],
    ),
    (
        "merge",
        &[
            "kit merge feature/login",
            "kit merge --no-ff release",
            "kit merge --continue   # after resolving conflicts and `kit add`",
            "kit merge --abort",
        ],
    ),
    (
        "worktree",
        &[
            "kit worktree add ../hotfix",
            "kit worktree add ../review feature/login",
            "kit worktree list",
            "kit worktree remove ../hotfix --yes",
        ],
    ),
    ("undo", &["kit undo", "kit recover --to 0"]),
    (
        "recover",
        &[
            "kit recover",
            "kit recover --to 2",
            "kit recover --to abc1234 --yes",
        ],
    ),
    (
        "revert",
        &["kit revert HEAD", "kit revert HEAD~2..HEAD --no-commit"],
    ),
    (
        "cherry-pick",
        &["kit cherry-pick abc1234", "kit cherry-pick main..feature"],
    ),
    (
        "config",
        &[
            "kit config list",
            "kit config set user.name \"Maya Chen\"",
            "kit config set user.email maya@example.com --global",
            "kit config set ui.theme light",
            "kit config set workflow.default_pull_strategy rebase",
            "kit config set core.editor \"nano\"",
            "kit config unset ui.theme",
        ],
    ),
    (
        "ignore",
        &[
            "kit ignore target/ '*.log'",
            "kit ignore --check target/debug/app",
            "kit ignore --remove '*.log' --yes",
        ],
    ),
];

pub fn print_examples(topic: Option<&str>) -> Result<()> {
    match topic.map(canonical) {
        None => {
            print!("{GENERAL_EXAMPLES}");
            Ok(())
        }
        Some(c) => {
            if let Some((_, list)) = PER_CMD_EXAMPLES.iter().find(|(n, _)| *n == c) {
                println!("Examples for kit {c}:");
                for l in *list {
                    println!("  {l}");
                }
                Ok(())
            } else if let Some(h) = find(&c) {
                println!("Examples for kit {}:", h.names[0]);
                for l in h.examples {
                    println!("  {l}");
                }
                Ok(())
            } else {
                Err(KitError::not_found(format!("No examples for '{c}'."))
                    .with_hints(["Run `kit examples` for the general recipes."]))
            }
        }
    }
}

const ALL_COMMANDS: &[&str] = &[
    "init",
    "new",
    "clone",
    "ui",
    "status",
    "add",
    "unstage",
    "diff",
    "commit",
    "log",
    "show",
    "branch",
    "switch",
    "merge",
    "rebase",
    "pull",
    "push",
    "fetch",
    "sync",
    "publish",
    "remote",
    "restore",
    "undo",
    "recover",
    "revert",
    "cherry-pick",
    "stash",
    "tag",
    "compare",
    "doctor",
    "ignore",
    "config",
    "worktree",
    "help",
    "explain",
    "examples",
    "completions",
    "version",
];

const GLOBAL_FLAGS: &[&str] = &[
    "--json",
    "--color",
    "--quiet",
    "--verbose",
    "--help",
    "--version",
];

pub fn completions(shell: &str) -> Result<String> {
    let cmds = ALL_COMMANDS.join(" ");
    match shell.to_ascii_lowercase().as_str() {
        "bash" => {
            let flags = GLOBAL_FLAGS.join(" ");
            let arms = ALL_COMMANDS
                .iter()
                .map(|c| {
                    format!(
                        "        {c}) COMPREPLY=($(compgen -W \"${{FLAGS}}\" -- \"${{cur}}\")) ;;"
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(format!(
                r#"_kit() {{
    local cur prev
    COMPREPLY=()
    cur="${{COMP_WORDS[COMP_CWORD]}}"
    prev="${{COMP_WORDS[COMP_CWORD-1]}}"
    local FLAGS="{flags}"
    if [[ $COMP_CWORD -eq 1 ]]; then
        COMPREPLY=( $(compgen -W "{cmds}" -- "${{cur}}") )
        return 0
    fi
    case "${{COMP_WORDS[1]}}" in
{arms}
        *) COMPREPLY=( $(compgen -W "${{FLAGS}}" -- "${{cur}}") ) ;;
    esac
}}
complete -F _kit kit
"#
            ))
        }
        "zsh" => {
            let cmds = ALL_COMMANDS
                .iter()
                .map(|c| format!("        '{c}'"))
                .collect::<Vec<_>>()
                .join("\n");
            let flags = GLOBAL_FLAGS
                .iter()
                .map(|f| format!("'{f}'"))
                .collect::<Vec<_>>()
                .join(" ");
            Ok(format!(
                r#"#compdef kit
# kit zsh completion
_kit() {{
    local -a commands
    commands=(
{cmds}
    )
    if (( CURRENT == 2 )); then
        _describe 'kit command' commands
    else
        _values 'global option' {flags}
    fi
}}
compdef _kit kit
"#
            ))
        }
        "fish" => {
            let mut s = String::from(
                "# kit fish completion\ncomplete -c kit -n '__fish_use_subcommand' -f\n",
            );
            for c in ALL_COMMANDS {
                s.push_str(&format!(
                    "complete -c kit -n '__fish_use_subcommand' -a '{c}'\n"
                ));
            }
            for f in GLOBAL_FLAGS {
                s.push_str(&format!(
                    "complete -c kit -l '{}'\n",
                    f.trim_start_matches('-')
                ));
            }
            Ok(s)
        }
        other => Err(KitError::usage(format!(
            "Unsupported shell '{other}'. Supported: bash, zsh, fish."
        ))),
    }
}
