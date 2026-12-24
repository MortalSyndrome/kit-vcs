# kit user guide

This guide walks through everyday work with kit. Every operation uses standard
Git data through libgit2, so you can switch between kit and Git tools at any
time on the same repository.

## Concepts in plain language

- **Repository** — the hidden `.git` folder holding all history and settings.
- **Working tree** — the files you edit in your folder.
- **Index / staging area** — the list of changes that will go into the next
  snapshot. `kit add` puts changes there; `kit unstage` takes them out.
- **Commit / snapshot** — a saved point in history with an author, message and
  parent commit(s).
- **Branch** — a movable name pointing at a commit.
- **Remote** — a named URL for a copy of the repository somewhere else
  (conventionally `origin`). **Upstream** is the remote branch a local branch
  tracks.
- **HEAD** — the commit or branch you currently have checked out.
- **Reflog** — Git's local history of where HEAD and branches have pointed;
  `kit recover` reads it.

## Starting a repository

```sh
kit init                    # here, default branch main (or core.default_branch)
kit init my-project         # initialize a folder
kit init --bare server.git  # bare repository (no working tree)
kit init -b trunk           # choose initial branch
kit new my-app              # create a new folder and initialize it
kit clone <url> [folder]    # download over HTTPS or SSH (remote saved as origin)
kit clone <url> -b develop  # check out a non-default branch
kit clone <url> --bare      # bare clone
```

`kit new` never overwrites a non-empty folder. `kit clone` derives the folder
name from the URL when omitted and prints the branch/commit and remote.
`clone --depth N` is accepted for Git-flag familiarity but full history is
always fetched in 1.0.0.

## The everyday loop

```sh
# 1. Inspect
kit status                  # branch, upstream ahead/behind, staged/unstaged/untracked, conflicts
kit status -s               # compact list
kit status --json           # scriptable report

# 2. Stage
kit add README.md src/      # paths relative to current folder
kit add .                   # everything here and below
kit add --all               # every change in the repository, including deletions elsewhere
kit unstage secret.txt      # take back out of the staging area (edits preserved)
kit unstage --all

# 3. Review
kit diff                    # working tree vs index (not yet staged)
kit diff --staged           # index vs HEAD (what the next commit contains)
kit diff --staged --stat
kit diff -- src/            # restrict to paths

# 4. Save
kit commit -m "Fix login redirect"
kit commit -m "Title" -m "Longer explanation"
kit commit -am "Update docs"          # auto-stage modified/deleted tracked files (not new files)
kit commit --amend -m "Better message"
kit commit --allow-empty -m "Trigger CI"
kit commit --author "Maya Chen <maya@example.com>" -m "Pair work"
kit commit --sign -m "Signed release"
kit commit --no-verify -m "WIP"       # skip pre-commit and commit-msg hooks
```

Aliases: `kit inspect` = status, `kit track` = add, `kit untrack` = unstage,
`kit save` = commit, `kit history` = log.

### Messages and the editor

Without `-m`, kit opens your configured editor (`kit config set core.editor …`,
Git `core.editor`, `$VISUAL`, `$EDITOR`, else `nano`/`vim`/`vi`). Commit message
files include Git-style comment lines (starting with `#`) which are stripped;
an empty message after stripping is refused. `--amend` without `-m` opens the
editor pre-filled with the previous message. `kit tag -a <name>` behaves the
same way for annotated tag messages.

### Identity and signing

Commits need `user.name` and `user.email` in Git config. Missing identity fails
before changing anything and prints the exact `kit config set` commands.

`--sign` / `commit.gpgsign=true` signs through `gpg`. `--no-sign` disables it
for one commit. Signing merge commits is not supported (returns exit 10).

## Browsing history

```sh
kit log                              # newest first
kit log --oneline -n 10
kit log --graph --oneline --all      # graph across branches/remotes/tags
kit log --stat -n 5
kit log -p -- src/main.rs            # patches; --file <path> also filters
kit log --no-merges --author maya
kit log v1.0 --json
kit show HEAD~1                      # metadata + diff vs first parent
kit show v1.0 --stat -p
kit compare HEAD~2                   # revision vs working tree
kit compare main feature --stat      # revision vs revision
```

`kit compare` does not accept path filters (passing paths after `--` is a usage
error); use `kit diff -- <paths>` or `kit show --stat`. `kit log --file <path>`
limits history to commits touching a path.

## Branches

```sh
kit branch                     # local branches; current marked, shows commit and tracking
kit branch --all               # include remote-tracking branches
kit branch feature/login       # create at HEAD without switching
kit branch feature/login main  # create at a starting revision
kit switch feature/login
kit switch -c feature/search   # create and switch
kit switch -c hotfix -b v1.0   # create from a revision
kit switch --detach HEAD~2     # detach HEAD at a commit
kit switch main
kit branch -m old-name new-name
kit branch -d merged-branch    # refuses unmerged branches
kit branch -D experiment --yes # force delete (confirmation required unless --yes)
```

`kit switch` automatically creates a local tracking branch when the target
exists on exactly one remote (preferring `origin` if several do). A switch that
would overwrite uncommitted changes is refused with exit 8 and leaves your files
untouched. Every switch is recorded in the reflog.

## Merging

```sh
kit merge feature/login          # fast-forward when possible, otherwise 3-way merge commit
kit merge --no-ff release        # always create a merge commit
kit merge --ff-only main         # refuse a merge commit
```

If both branches changed the same lines, kit writes conflict markers, records
unmerged index entries, and stops without committing (exit 4). Then:

```sh
kit status                         # see conflicted paths
# edit files, remove markers
kit add <resolved files>
kit merge --continue               # requires no unresolved conflicts
# or:
kit merge --abort                  # return to pre-merge state
```

If a fast-forward merge is possible and the target is already an ancestor, kit
prints that it is already up to date and changes nothing. Pre-merge-commit and
post-merge hooks run when enabled and not skipped with `--no-verify` (which
skips pre-merge-commit; post-merge runs after success).

## Rebasing, cherry-picking and reverting

```sh
kit rebase origin/main              # replay local commits onto origin/main
kit rebase --continue               # after resolving conflicts and kit add
kit rebase --abort                  # restore the branch to where it started

kit cherry-pick abc1234             # copy one commit (author/message preserved)
kit cherry-pick main..feature       # range, oldest first
kit cherry-pick -n abc1234          # apply changes but leave them staged (not committed)
kit cherry-pick --mainline 1 <merge-commit>
kit cherry-pick --continue | --abort

kit revert HEAD                     # new commit that undoes HEAD
kit revert HEAD~3..HEAD --no-commit # ranges are reverted newest first
kit revert --mainline 1 <merge-commit>
kit revert --continue | --abort
```

Conflict handling is the same pattern for all three: resolve, `kit add`, then
`--continue`; or `--abort` to return to the starting commit. Multi-commit
`--no-commit` cherry-pick/revert ranges leave all changes staged. Sequence state
is stored under `.git/` and cleared on completion or abort.

Rebasing is non-interactive: no squash/reword/drop editing and rewrite commit
ids. Do not rebase commits other people have already pulled.

## Remotes, fetching, pulling, pushing and syncing

```sh
kit remote                                   # list remotes
kit remote -v                                # with URLs if verbose flag global
kit remote add origin https://github.com/you/app.git
kit remote add origin git@github.com:you/app.git
kit remote set-url origin <url>
kit remote set-url --push origin <push-url>
kit remote rename old new
kit remote show origin
kit remote remove origin --yes

kit fetch                     # fetch tracked remote (or origin)
kit fetch origin
kit fetch --all --prune --tags
kit publish                   # first push of current branch, sets upstream tracking
kit push                      # current branch to upstream (never forces)
kit push -u origin feature/login
kit push origin main --tags

kit pull                      # ff-only default
kit pull --ff-only
kit pull --merge
kit pull --rebase
kit pull --prune origin main

kit sync                      # fetch, integrate safely, then push
kit sync --rebase
kit sync origin main --merge
```

### Safety behavior

- `push` pushes the current branch to the same-named remote branch (or the
  branch argument). It never force-pushes. A non-fast-forward update is rejected
  with exit 8 and advice to sync/fetch first. `-u/--set-upstream` records the
  tracking branch so later push/pull/status work without arguments.
- `pull` fetches first. If the remote branch is ahead and your branch has no
  diverging commits, it fast-forwards. If histories diverge, the strategy from
  `workflow.default_pull_strategy` (default `ff-only`) is used:
  - `ff-only`: stop with safety error (exit 8), changing nothing.
  - `merge`: three-way merge; conflicts pause for resolution.
  - `rebase`: replay local commits; conflicts pause.
  `--ff-only`, `--merge`, `--rebase` override for one command. If no upstream is
  set and the remote has a same-named branch, tracking is configured.
- `sync` = fetch → integrate remote work if behind (using the same strategy) →
  push. If integration conflicts, sync stops before pushing and never touches
  the server's branch.
- `fetch` never modifies local branches or files.
- Writing conflict-free updates over SSH/HTTPS uses libgit2's smart transports;
  local path, `file://`, HTTP(S) and SSH URLs work.

### Authentication

- **HTTPS**: Git credential helpers configured in Git config are asked first;
  then `KIT_TOKEN`, `GIT_TOKEN`, `GITHUB_TOKEN` are used as bearer/basic tokens.
  TLS certificates are verified. Custom CAs can be configured with
  `SSL_CERT_FILE`/`SSL_CERT_DIR` or Git `http.sslCAInfo`.
- **SSH**: host keys must exist in `~/.ssh/known_hosts`. Credentials are tried
  once each in order: `KIT_SSH_KEY` (if set), `ssh-agent` (if `SSH_AUTH_SOCK` is
  set), then `~/.ssh/id_ed25519`, `id_ecdsa`, `id_rsa`. Key passphrase can be
  supplied with `KIT_SSH_KEY_PASSPHRASE`. There is no interactive password or
  host-key prompt. Failure returns exit 5.

## Stash

```sh
kit stash                          # stash tracked modifications, reset them to HEAD
kit stash -u                       # include untracked files
kit stash -m "wip: login form"
kit stash push -u -m "wip"
kit stash list                     # stash@{0}, stash@{1}, … newest first
kit stash show [n] [--stat]        # diff of a stash
kit stash apply [n]                # restore changes, keep the stash entry
kit stash pop [n]                  # restore and remove the entry
kit stash drop [n] --yes           # discard an entry (asks first)
```

Stashes are standard Git stash commits, readable by Git. If `apply`/`pop`
conflicts, kit reports it and keeps the stash entry so nothing is lost. Apply
requires a clean-enough working tree for overlapping files; conflicts stop
rather than overwrite silently.

## Tags

```sh
kit tag                            # list tags
kit tag -l
kit tag v1.0.0                     # lightweight tag at HEAD
kit tag v1.0.0 abc1234             # lightweight tag at a commit
kit tag -a v1.0.0 -m "Release 1.0" # annotated tag with tagger/date/message
kit tag --show v1.0.0
kit tag -d v1.0.0 --yes            # delete (asks first)
kit push --tags                    # push tags with the branch
```

`-a` without `-m` opens the editor unless non-interactive, where it is a usage
error telling you to add `-m`.

## Undo and recover

```sh
kit undo                           # undo last commit, keep changes staged (asks first)
kit undo --yes
kit recover                        # list HEAD reflog entries, newest first
kit recover --to 2                 # hard-restore branch/files to reflog entry result
kit recover --to abc1234 --yes
```

- `kit undo` moves the current branch back one **real** commit using a soft
  reset; the index and working tree are unchanged, so the undone commit's changes
  remain staged. It records `ORIG_HEAD` and a reflog entry so you can return with
  `kit recover`. It skips no-op resets and prior `checkout: moving from …`
  reflog entries, so undo operates on the commit made on the current branch.
  Undoing the first commit removes the branch ref while keeping its files in
  place and staged, leaving an unborn branch you can commit to again.
- `kit recover` shows recorded HEAD states with index numbers. `--to <index>`
  restores the result commit of that reflog entry; `--to <commit>` accepts any
  revision. This is a hard reset of tracked files and discards uncommitted
  tracked changes (confirmed first, or `--yes`); untracked files are kept.

## Restoring files

```sh
kit restore --staged src/main.rs     # unstage (index back to HEAD), keep working edits
kit restore --staged .               # unstage everything
kit restore src/main.rs              # discard working tree changes to a file (asks first)
kit restore --source HEAD~1 config.toml  # restore index + working tree from a revision
kit restore --staged --source HEAD~1 a.txt
kit restore src/main.rs --yes
```

Working-tree restore without `--staged` requires confirmation (or `--yes`).
With `--staged` only it is equivalent to `unstage`. With `--source` and no
`--staged`, both index and working tree are restored from that revision. Use
`kit restore` carefully: it is for discarding edits, unlike `kit undo` which
keeps them.

## Worktrees

```sh
kit worktree                                   # same as: kit worktree list
kit worktree add ../hotfix                     # new branch named "hotfix" here
kit worktree add ../review feature/login       # check out existing branch (or commit)
kit worktree add -b review ../review main      # new branch from a start point
kit worktree lock ../review --reason "testing"
kit worktree unlock ../review
kit worktree remove ../review --yes
kit worktree remove ../review --force --yes    # force dirty/locked removal
```

Linked worktrees share the repository and history but have their own working
tree and index. The same branch cannot be checked out in two worktrees. Removal
refuses dirty or locked worktrees without `--force` and requires confirmation
unless `--yes`.

## Ignored files

```sh
kit ignore                              # list .gitignore and .git/info/exclude rules
kit ignore target/ '*.log'              # append patterns (duplicates skipped)
kit ignore --check target/debug/app     # is it ignored? which rule matches?
kit ignore --remove '*.log' --yes       # remove an exact line (asks first)
```

Rules are written to the repository's `.gitignore`. Already-tracked files stay
tracked after adding a rule (matching Git's behavior).

## Hooks

kit runs repository hooks from the standard hooks directory (or Git
`core.hooksPath`) using the normal Git hook contract and arguments:

| Hook | Runs on | `--no-verify` skips? |
| --- | --- | --- |
| `pre-commit` | before commit | yes |
| `prepare-commit-msg` | after message prepared, before editor | no |
| `commit-msg` | after message finalized | yes |
| `post-commit` | after commit succeeds | no |
| `pre-merge-commit` | before creating a merge commit | yes (`merge --no-verify`) |
| `post-merge` | after merge succeeds | no |
| `pre-push` | before push | yes (`push/sync/publish --no-verify`) |

A failing pre-commit/commit-msg/pre-merge-commit/pre-push hook aborts the
operation safely. Set `workflow.run_hooks false` to disable hooks globally for
kit operations. Hooks are ordinary executables; kit itself never shells out to
`git`, but your hook scripts may use whatever tools you choose.

## Workflow settings in action

```sh
kit config set workflow.default_pull_strategy rebase
kit config set ui.theme light
kit config set ui.mouse false
kit config set core.default_branch trunk
kit config set workflow.confirm_destructive_actions false   # be careful in scripts
kit config set workflow.run_hooks false
kit config set performance.parallel false
```

`--global` applies to every repository. Environment variables override TOML.
See [configuration.md](configuration.md) for the complete reference.

## Interactive dashboard

Run `kit` (inside a repository) or `kit ui`, optionally `kit ui --screen
changes` / `history` / `branches` / `remotes` / `stash` / `recovery` /
`settings` / `diff` / `commit` / `overview`.

Highlights:

- **Overview** shows branch, upstream ahead/behind, working tree summary,
  recent commits and quick screen links; `Enter` opens Changes when dirty or
  Commit when clean.
- **Changes** lists staged/unstaged/untracked/conflicted files. `s` stage, `u`
  unstage, `x` discard (confirm), `a` stage all, `S`/`U` global, `d`/`Enter` diff.
- **Diff** viewer with `t` toggling staged vs working tree; arrow/page scrolling.
- **Commit** editor: type the message, `Ctrl+S` commits, `Ctrl+C` clears, `Esc`
  cancels, `Tab` inserts two spaces, `Enter` newline. It returns to your previous
  screen after success.
- **Branches**: switch (`Enter`), create (`n`), rename (`r`), delete (`d`),
  force-delete (`x`, confirm), merge (`M`), rebase (`R`), toggle remotes (`a`).
- **History**: browse commits, `a` toggles current branch/all refs, `Enter`
  shows the commit diff, `t` creates lightweight (empty message) or annotated
  tags through prompts.
- **Remotes**: add (`a` name then URL), fetch (`Enter`/`f`), push (`p`), pull
  (`l`), sync (`s`), rename (`n`), edit URL (`e`), remove (`r`, confirm).
- **Stash**: `s` stash, `m` stash with message, `v` view, `Enter`/`a` apply,
  `p` pop, `d` drop (confirm).
- **Recovery**: list HEAD reflog; `u` undo last commit (confirm); `Enter`
  restore selected state (confirm).
- **Settings**: edit `ui.theme`, `ui.mouse`, `ui.animations`,
  `ui.dashboard_on_start`, `workflow.default_pull_strategy`,
  `workflow.confirm_destructive_actions`, `workflow.automatic_recovery`,
  `workflow.run_hooks`, `core.default_branch`, `core.editor`, `user.name`,
  `user.email`, `commit.gpgsign`. `Enter` toggles/cycles or opens a prompt;
  writes go to the repository's `.kit/config.toml` or `.git/config`.
- **Help** (`?`): full key reference, `Esc` returns.

Full key table: [keybindings.md](keybindings.md).

## Scripting and automation

```sh
kit status --json
kit log --json -n 20
kit branch --json
kit remote --json
kit diff --staged --json
kit stash list --json
kit tag --json
kit recover --json
kit doctor --json
kit worktree list --json
```

- JSON results go to stdout. With `--json`, errors are emitted to stderr as
  `{"ok":false,"error":{"kind":"…","exit_code":N,"message":"…","changed":…,"hints":[…]}}`
  and the process exits with the documented code.
- `--quiet` suppresses normal human output; errors still go to stderr.
- Destructive commands in scripts need `--yes` if confirmations are enabled
  (otherwise exit 8 with "Nothing was changed").
- Exit codes: see [commands/exit-codes.md](commands/exit-codes.md).

## Getting help

```sh
kit help                       # overview, shortcuts, exit codes
kit help commit                # detailed command reference
kit explain merge              # plain-language explanation
kit examples                   # recipes
kit examples rebase            # recipes for one command
kit completions bash|zsh|fish  # shell completion scripts
kit <command> --help           # clap-generated option help
```
