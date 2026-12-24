# Command reference

```
kit [GLOBAL OPTIONS] [COMMAND] [OPTIONS]
```

Running `kit` with no command opens the interactive dashboard inside a
repository (when `ui.dashboard_on_start = true`; otherwise prints a status and
recent history summary). Outside a terminal or without a repository it prints
help or exits with the appropriate error code.

For every command:

- `kit help <command>` shows friendly detailed help.
- `kit explain <command>` explains it in plain language.
- `kit examples [command]` prints recipes.
- `kit <command> --help` shows clap-generated option help.

## Global options

| Option | Description |
| --- | --- |
| `--json` | Machine-readable JSON output. Normal results go to stdout; errors go to stderr as `{"ok":false,"error":{...}}`. |
| `--color <auto|always|never>` | Colorize output. Default `auto` (only on terminals, respecting `NO_COLOR` and `TERM=dumb`). |
| `-q`, `--quiet` | Suppress normal output; errors still print. |
| `-v`, `--verbose` | Show more detail. Repeat (`-vv`) to include technical error detail. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show version. |

Global options can be placed before or after the subcommand.

## Exit codes

| Code | Kind | Meaning |
| --- | --- | --- |
| 0 | — | Success |
| 1 | `generic` | Generic error |
| 2 | `usage` | Bad arguments, flags or setting values |
| 3 | `not_repository` | Not inside a repository (where one is required) |
| 4 | `conflict` | Operation paused on unresolved conflicts |
| 5 | `auth` | Authentication or certificate verification failed |
| 6 | `network` | Network or remote transport failure |
| 7 | `integrity` | Repository integrity failure |
| 8 | `safety` | Refused to protect data: unconfirmed destructive action, non-fast-forward push, diverged ff-only pull, dirty overwrite |
| 9 | `not_found` | Missing path, branch, tag, revision, stash, setting or help topic |
| 10 | `unsupported` | Request understood but unsupported in 1.0.0 (e.g. signing a merge commit) |
| 130 | `cancelled` | User cancelled/declined confirmation |

More detail: [commands/exit-codes.md](commands/exit-codes.md).

## Friendly aliases

Both spellings work everywhere (including help topics):

| Primary | Alias |
| --- | --- |
| `add` | `track` |
| `unstage` | `untrack` |
| `commit` | `save` |
| `log` | `history` |
| `status` | `inspect` |
| `push` | `send` |
| `sync` | `update` |
| `help checkout` | resolves to `switch` |
| `diff --cached` | alias of `diff --staged` |
| `log --limit` | alias of `log --max-count` |

## Repository setup

### `kit init [path] [--bare] [-b|--branch <name>]`

Create a Git-compatible repository in the current directory or `<path>`.
Uses `core.default_branch` (default `main`) unless `-b` is given. `--bare` creates
a repository with no working tree. Reinitializing an existing repository is
safe (does not discard commits or files).

### `kit new <folder> [-b|--branch <name>]`

Create a new folder and initialize a repository inside it. Refuses to
overwrite a non-empty folder. Prints next steps; creates no commit.

### `kit clone <url> [folder] [-b|--branch <branch>] [--bare]`

Clone over HTTPS, SSH, `file://`, local path or HTTP. Saves the remote as
`origin` and checks out the default branch or `-b <branch>`. For an empty remote
the initial branch is the remote's HEAD branch if discoverable, otherwise
`core.default_branch`. `--bare` clones without a working tree.
`--depth <n>` is accepted for Git familiarity but ignored (full history is
fetched).

### `kit ui [--screen <name>]`

Open the interactive dashboard. Screen names: `overview`, `changes`, `diff`,
`commit`, `branches`, `history`, `remotes`, `stash`, `recovery`, `settings`,
`help` (also `keys`). An unknown screen is a usage error (exit 2). See
[keybindings.md](keybindings.md).

## Inspecting changes

### `kit status` / `kit inspect` `[-s|--short] [--json]`

Show branch, HEAD, upstream ahead/behind, conflicts, staged, unstaged and
untracked paths. `--short` prints compact changed paths. JSON includes counts,
per-file codes, branch/upstream data.

### `kit add` / `kit track` `<paths...> | -A|--all`

Stage new files, modifications and deletions under the given paths (relative to
the current directory) or `--all` for the whole repository. `.` stages
everything in the current directory and below. Paths outside the repository are
rejected; ignored files are skipped.

### `kit unstage` / `kit untrack` `<paths...> | -A|--all`

Remove staged changes for paths (or everything) back to HEAD, keeping working
tree edits. Works on unborn branches. New files become untracked again.

### `kit diff [--staged|--cached] [--stat] [-- <paths...>]`

- No `--staged`: working tree vs index (unstaged changes).
- `--staged` / `--cached`: index vs HEAD (what the next commit contains).
- `--stat`: per-file summary.
- `--json`: per-file counts and patch text.
Rename detection is enabled. Lightweight text files are rendered as patches.

### `kit show [rev] [--stat] [-p|--patch]`

Show commit metadata, refs, message, and diff vs first parent (or empty tree for
the root commit). Defaults to `HEAD`. `--stat` shows only diffstat; `-p` adds
patch with `--stat` (or is accepted alongside). `--json` includes metadata and
diff data.

### `kit log` / `kit history` `[-n|--max-count <N>] [--all] [--graph] [--oneline] [-p|--patch] [--stat] [--no-merges] [--author <text>] [--file <path>] [rev]`

List commits newest first. `--all` includes every branch, remote-tracking ref
and tag. `--graph` draws ASCII lanes; `--oneline` one line per commit. `-p` shows
patches, `--stat` diffstats, `--file` limits to commits touching a path,
`--author` matches name/email substring, `--no-merges` hides merges. `--json`
returns structured commits including parents, timestamps, refs and optional
diffs.

### `kit compare [base] [target] [--stat]`

- No args: working tree + staged changes vs HEAD.
- One arg: working tree vs `<base>`.
- Two args: `<base>` vs `<target>`.
Shows patch or `--stat`; JSON structured. Path filters are not supported for
`compare` (a non-empty path list is a usage error).

## Saving changes

### `kit commit` / `kit save` `[-m <message>]... [-a|--all] [--amend] [--allow-empty] [-S|--sign] [--no-sign] [--no-verify] [--author "Name <email>"]`

Create a commit from staged changes.

- `-m` may be repeated; each is a paragraph. Without `-m`, opens the configured
  editor (comments stripped; empty messages refused).
- `-a`: automatically stage modifications/deletions of already-tracked files
  (not untracked files) before committing.
- `--amend`: replace HEAD with a new commit (uses HEAD's parents; with `-m`
  replaces the message; without `-m` opens the editor pre-filled).
- `--allow-empty`: permit a commit with no changes.
- `--sign` / `--no-sign`: override `commit.gpgsign` using `gpg` (normal commits;
  merge commits cannot be signed in 1.0.0).
- `--no-verify`: skip `pre-commit` and `commit-msg` hooks only
  (`prepare-commit-msg` and `post-commit` still run, matching Git).
- `--author "Name <email>"`: override author identity.
- Conflicted index blocks the commit (exit 4). During an unresolved merge,
  `commit` completes the merge commit; hooks follow merge semantics.
- Requires `user.name` and `user.email` (from Git config); missing identity
  fails safely with exit 8 and no commit or index change.

## Branches and integration

### `kit branch [--all|-a] | kit branch <name> [<start>] | kit branch -d|--delete <name> | kit branch -D|--force-delete <name> [--yes] | kit branch -m|--move <old> <new>`

List branches (current marked, commit id, tracking ahead/behind) or create a
branch at `<start>` (default HEAD) without switching. `-a/--all` includes
remote-tracking branches. `-d` refuses unmerged branches (exit 8); `-D` force
deletes and requires confirmation unless `--yes`. `-m` renames. `--json`
supported.

### `kit switch [target] [-c|--create] [-b <start>] [--detach]`

Switch to a local branch, a uniquely available remote branch (creates local
tracking branch, preferring `origin` on ambiguity), or with `--detach` a commit.
`kit switch -c <new> [-b <start>]` creates the branch at `<start>` (default
HEAD) and switches to it. Refuses to overwrite uncommitted changes (exit 8) and
records reflog entries.

### `kit merge <branch> [--no-ff|--ff-only] [--no-verify] | kit merge --continue | kit merge --abort`

Join `<branch>` into the current branch.

- Fast-forward when possible unless `--no-ff`.
- Three-way merge with rename detection otherwise, creating a merge commit when
  clean (runs `pre-merge-commit` and `post-merge` hooks unless disabled;
  `--no-verify` skips `pre-merge-commit`, `post-merge` still runs after
  success).
- Conflicts write conflict markers and unmerged index entries, print guidance,
  and exit 4 without committing. Resolve, `kit add`, then `kit merge --continue`.
- `--abort` returns the branch and tracked files to the pre-merge commit
  (`merge --abort` has no `--yes` flag; it does not prompt).
- `--ff-only` refuses to create a merge commit (exit 8).
- Already up to date prints a friendly message and exits 0.
- Signing merge commits is unsupported (exit 10).

### `kit rebase <upstream> | kit rebase --continue | kit rebase --abort`

Replay commits unique to the current branch on top of `<upstream>`, preserving
author/message. On conflicts, pause (exit 4), leaving conflict markers and
rebase state; resolve, `kit add`, `kit rebase --continue`. `--abort` restores
the branch and original commit. Non-interactive rebase only (no reorder/squash).
Original ref state is saved for recovery/abort.

### `kit revert <commit|range>... [--mainline <n>] [-n|--no-commit] [--continue] [--abort] [--yes]`

Create new commits that apply the inverse of each given commit or `a..b` range
(reverted newest first). Original history is untouched. Reverting a merge
requires `--mainline <parent-number>`. Conflicts pause (exit 4); resolve,
`kit add`, `kit revert --continue`; or `--abort` (confirmed unless `--yes`) to
return to the starting state. `--no-commit` leaves inverse changes staged
(single commit applies to index/worktree without committing; multi-commit
ranges use a temporary sequence and finalize all changes staged). Sequence state
is cleaned up on completion/abort.

### `kit cherry-pick <commit|range>... [--mainline <n>] [-n|--no-commit] [--continue] [--abort] [--yes]`

Copy the changes of each commit or `a..b` range (oldest first) onto the current
branch as new commits preserving original author/message. Merges need
`--mainline`. Conflicts pause and support `--continue`/`--abort` like revert.
`--no-commit` applies changes to index/worktree without committing (multi-commit
ranges finalize all staged). Sequence state is cleaned up on completion/abort.

## Remotes

### `kit remote [-v] | kit remote add <name> <url> | kit remote remove <name> [--yes] | kit remote rename <old> <new> | kit remote set-url <name> <url> [--push] | kit remote show <name>`

Manage remotes. `-v` (global verbose) shows URLs. `add` sets fetch refspec. `remove`
asks for confirmation unless `--yes`; local commits are kept. `set-url --push`
changes only the push URL. `remote show <name>` displays details. `--json`
supported.

### `kit fetch [remote] [--all] [--prune] [--tags]`

Download refs and objects; update remote-tracking branches. Never changes local
branches or working tree. Default remote is the current branch's remote or
`origin`. `--all` fetches every configured remote; `--prune` removes stale
remote-tracking refs; `--tags` fetches all tags. Uses credential callbacks
without logging secrets.

### `kit pull [remote] [branch] [--ff-only|--merge|--rebase] [--prune]`

Fetch then integrate the upstream (or specified remote/branch) into the current
branch. Default strategy is `workflow.default_pull_strategy` (`ff-only`).
- Up to date: nothing changes.
- Fast-forward possible: advances branch when allowed.
- Diverged: `ff-only` stops with exit 8 and changes nothing; `--merge` creates a
  merge commit (or pauses on conflict, exit 4); `--rebase` replays local commits
  (or pauses on conflict, exit 4).
If no upstream is configured and the remote has a same-named branch, tracking is
set up. `--ff-only`, `--merge`, `--rebase` override for one run.

### `kit push` / `kit send` `[remote] [branch] [-u|--set-upstream] [--tags] [--no-verify]`

Push current (or specified) branch to the remote. Never force-pushes:
non-fast-forward is rejected (exit 8) with guidance. `-u/--set-upstream` records
upstream tracking. `--tags` also pushes tags. Runs `pre-push` hook unless
`--no-verify` or hooks disabled.

### `kit sync` / `kit update` `[remote] [branch] [--ff-only|--merge|--rebase] [--prune] [--no-verify]`

Safe two-way update: fetch → integrate remote work if behind (configured
strategy, overridable with `--merge`/`--rebase`/`--ff-only`) → push. Stops before
pushing if integration conflicts. Sets upstream tracking. Never forces.
`--no-verify` skips pre-push hook.

### `kit publish [remote] [--no-verify]`

Push the current branch for the first time and set upstream tracking. Equivalent
to first push with `-u`; if no remote exists, prints setup steps.

## Restore, undo and recovery

### `kit restore [--source <rev>] [--staged|-S] [--worktree|-W] [--yes] <paths...>`

- Default (or `--worktree`): restore working tree paths from the index (or from
  `--source`), discarding working tree edits. Requires confirmation unless
  `--yes` (with `confirm_destructive_actions` enabled). Refuses when unresolved
  conflicts exist.
- `--staged`: reset index entries to HEAD (or `--source`), keeping working tree
  edits; behaves like unstage.
- `--worktree` with `--source <rev>`: restore working tree paths from that
  revision's tree.
- `--source <rev>` with neither `--staged` nor `--worktree`: restores both index
  and working tree from that revision.
- Never resurrects unresolved conflicts.

### `kit undo [--yes]`

Undo the last real commit on the current branch with a soft reset: index and
working tree stay as they are, so the undone commit's changes appear staged.
Skips no-op reflog entries and prior branch-checkout entries. Root-commit undo
removes the branch ref while keeping files staged (unborn branch). Writes
`ORIG_HEAD` and reflog so `kit recover` can return. Requires confirmation unless
`--yes`.

### `kit recover [--to <history-index|commit-id>] [--yes]`

Without `--to`: list HEAD reflog entries newest-first with indexes. With
`--to <index>`: restore current branch and tracked files to the commit recorded
as the result of that reflog entry. `--to <rev>` accepts any commit/revision.
This is a hard reset: uncommitted tracked changes are discarded (prompt warns);
untracked files are kept; leftover merge/rebase/cherry-pick/revert sequence state
is cleared. Requires confirmation unless `--yes`. `--json` lists/labels entries.

## Stash, tags, ignore, worktrees

### `kit stash [push] [-u|--include-untracked] [-m|--message <msg>]`

Save tracked modifications (and with `-u`, untracked files) as a Git-compatible
stash entry, resetting them to HEAD. Actions:

```
kit stash [push] [-u] [-m <msg>]
kit stash list
kit stash show [index] [--stat]
kit stash apply [index]
kit stash pop [index]
kit stash drop [index] [--yes]
```

Entries are `stash@{0}` newest first; default index 0. `apply` keeps the entry;
`pop` removes it after successful apply; conflicts are reported and the entry is
kept. `drop` requires confirmation unless `--yes`. An empty stash list with a
selected action is `not_found` (exit 9). `--json` supported.

### `kit tag [-l|--list] | kit tag <name> [rev] | kit tag -a|--annotate <name> [-m <message>] | kit tag -d|--delete <name> [--yes] | kit tag --show <name>`

Create lightweight tags by default; annotated tags with author/tagger/date/
message when `-a` or `-m` is given. `-a` without `-m` opens the editor in a
terminal; non-interactively it is a usage error. Tags are standard Git refs;
push with `kit push --tags`. Deletion requires confirmation unless `--yes`.
`--show` displays tag details. `--json` supported.

### `kit ignore [patterns...] | kit ignore <pattern> --remove [--yes] | kit ignore --check <path...>`

No args list `.gitignore` and `.git/info/exclude` rules. Patterns append to
`.gitignore` (skipping duplicates). `--check` reports whether each path is
ignored and which rule matches. `--remove` deletes an exact line with
confirmation unless `--yes`. Already-tracked files remain tracked. `--json`
supported.

### `kit worktree | kit worktree list | kit worktree add <path> [<branch>] | kit worktree add -b <new-branch> <path> [<start>] | kit worktree remove|rm <name|path> [--force] [--yes] | kit worktree lock <name> [--reason <text>] | kit worktree unlock <name>`

List, add, remove, lock and unlock linked worktrees. `add <path>` creates a new
branch named after the folder; `add <path> <branch>` checks out an existing
branch (or commit/remote-tracking name to create a local branch); `-b` names a
new branch from optional `<start>` (default HEAD). Same branch cannot be checked
out in two worktrees. Remove refuses locked/dirty worktrees without `--force`
and requires confirmation unless `--yes`. Missing removal target exits 9.
`--json` supported.

## Configuration, diagnostics and help

### `kit config [list] | get <key> | set <key> <value> | unset <key> | edit [-g|--global] [--git]`

List, get, set, unset or edit settings. Without `--global`, writes go to the
repository (`.kit/config.toml` for kit keys, `.git/config` for Git keys);
`--global` targets user-wide files (`$KIT_CONFIG_FILE`/`~/.config/kit/config.toml`
for kit, global Git config for Git). `--git` forces Git config routing for a
key. Supports `--json`. See [configuration.md](configuration.md).

### `kit doctor [--network] [--json]`

Local health checks: repository readability, HEAD, operation in progress,
identity, refs/objects, index/conflicts, configuration validity, stale lock
files, hooks and worktrees. `--network` opens read-only connections to remotes to
test reachability/auth. Never modifies the repository. Non-zero exit if any check
fails. JSON structured report.

### `kit help [command] | kit explain <command> | kit examples [command] | kit completions <bash|zsh|fish> | kit version`

Built-in documentation and completions. Unknown help topics exit 9. Unknown
completion shells exit 2. `kit version --json` outputs structured version data.

## Hooks and environment summary

- Hooks: `pre-commit`, `prepare-commit-msg`, `commit-msg`, `post-commit`,
  `pre-merge-commit`, `post-merge`, `pre-push` (see user guide for `--no-verify`
  semantics).
- Credentials: HTTPS Git credential helpers, `KIT_TOKEN`/`GIT_TOKEN`/
  `GITHUB_TOKEN`; SSH agent, `KIT_SSH_KEY`, `KIT_SSH_KEY_PASSPHRASE`, default
  `~/.ssh` keys. Secrets are never logged.
- Config env: `KIT_EDITOR`, `KIT_DEFAULT_BRANCH`, `KIT_THEME`,
  `KIT_PULL_STRATEGY`, `KIT_MOUSE`, `KIT_CONFIG_FILE`.
- Safety: confirmations apply unless `--yes` for destructive commands;
  non-interactive confirmations fail with exit 8.
