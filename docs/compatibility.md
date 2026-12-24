# Compatibility and limitations

kit 1.0.0 stores and manipulates ordinary Git repositories through
**libgit2 1.9.x** (via `git2 = "0.20"`). Production code never invokes the
`git` executable; `git` is used only by the test-suite as an independent
interoperability oracle. Because the on-disk format is Git's, repositories can
be used interchangeably with Git tools (subject to the limitations below).

Tested environment: Linux (Artix Linux, kernel 7.x, x86_64), rustc 1.100.1,
system libgit2 1.9.8, libssh2 1.11.1, OpenSSL 4.1.1, and Git 2.56.1 as the
interop oracle.

## What "Git-compatible" means here

kit reads and writes the standard repository layout:

- `.git/objects` (loose and packed objects), `info/alternates` as supported by libgit2
- `refs/heads/*`, `refs/tags/*`, `refs/remotes/*`, symbolic `HEAD`
- `.git/index` (v2-style index written by libgit2)
- `.git/config` for Git settings, remotes and branch tracking
- `.gitignore` and `.git/info/exclude`
- `.git/hooks/*` and `core.hooksPath`
- `.git/worktrees/*` linked worktrees
- standard stash refs, reflogs, `ORIG_HEAD`, and merge/rebase/cherry-pick/revert state

Interoperability is verified by the integration suite, which creates
repositories both ways and checks objects with `git fsck`, `git log`,
`git status`, `git diff`, `git branch`, `git show`, and friends. Covered
round-trips include init/add/commit/log/status/diff/show, branches and
switching, fast-forward and three-way merges (including conflicts), rebase,
cherry-pick, revert, stash (with untracked files), lightweight and annotated
tags, ignore rules, hooks, worktrees, and reading a repository created by Git.
Local bare repositories act as remotes for clone/fetch/pull/push/sync.

## Supported in 1.0.0

| Area | Support |
| --- | --- |
| Repository | `init` (incl. `--bare`, `-b`), `new`, `clone` (working tree or `--bare`, `-b`), `status`/`inspect` (incl. `-s`, `--json`), `doctor` (local checks and `--network` read-only remote checks) |
| Changes | `add`/`track` (paths or `-A`), `unstage`/`untrack`, `diff` (`--staged`/`--cached`, `--stat`, pathspecs, JSON), `restore` (working tree, `--staged`, `--worktree`, `--source`), `ignore` (list, add, `--check`, remove) |
| Commits | `commit`/`save` with repeatable `-m`, editor, `-a`, `--amend`, `--allow-empty`, `--author`, `--sign`/`--no-sign` (GPG), `--no-verify`; hooks `pre-commit`, `prepare-commit-msg`, `commit-msg`, `post-commit` |
| History | `log`/`history` (`-n`/`--max-count`/`--limit`, `--all`, `--graph`, `--oneline`, `-p`, `--stat`, `--no-merges`, `--author`, `--file`, revision), `show`, `compare` (whole revisions or working tree; no path restriction) |
| Branches and integration | `branch` create/list/`-a`/`-d`/`-D`/`-m`, `switch` (`-c`, `-b`, `--detach`), `merge` (ff, 3-way, `--no-ff`, `--ff-only`, conflicts, `--continue`, `--abort`), `rebase` (non-interactive; `--continue`, `--abort`), `revert` and `cherry-pick` (commits and `a..b` ranges, `--mainline`, `-n`/`--no-commit`, conflicts, `--continue`, `--abort`) |
| Remotes | `remote` list/add/remove/rename/set-url/show, `fetch` (`--all`, `--prune`, `--tags`), `pull` (ff-only default; `--merge`, `--rebase`, `--ff-only`, `--prune`), `push`/`send` (`-u`, `--tags`, never force), `sync`/`update`, `publish`, upstream tracking, ahead/behind, `pre-push` hook |
| Recovery | `undo` (soft reset, keeps changes staged, handles root commit), `recover` (HEAD reflog list and restore), `stash` push/list/show/apply/pop/drop (`-u`, `-m`, `--stat`) |
| Extras | `tag` lightweight/annotated/list/show/delete, `worktree` add/list/lock/unlock/remove, `config` kit TOML + common Git settings, `help`/`explain`/`examples`, `completions bash|zsh|fish`, `version` |
| Interactive UI | Ratatui/Crossterm dashboard (`kit` in a repo or `kit ui --screen <name>`) with Overview, Changes, Diff, Commit, Branches, History, Remotes, Stash, Recovery, Settings, Help; dark/light/plain palettes; keyboard and optional mouse navigation |
| Scripting | Global `--json`, `--color auto|always|never`, `-q`, `-v`; structured JSON errors on stderr; stable exit codes (see [commands/exit-codes.md](commands/exit-codes.md)) |

## Network transports and credentials

### HTTPS

- Smart HTTP/HTTPS through libgit2, including streaming pushes.
- TLS certificate verification is always enabled. System trust stores and
  standard OpenSSL overrides (`SSL_CERT_FILE`, `SSL_CERT_DIR`) and Git's
  `http.sslCAInfo` apply; an untrusted certificate fails with exit code 5.
- Credential resolution order: configured Git credential helper(s), then
  `KIT_TOKEN` / `GIT_TOKEN` / `GITHUB_TOKEN` (sent as basic credentials with
  username taken from the URL or `x-access-token`), then libgit2's default
  credential. Failed attempts are tried at most once each.
- No passwords or tokens are written to kit configuration or logs.

### SSH

- SSH URLs (`ssh://…` and `git@host:path`) through libgit2/libssh2.
- Credential order, each tried at most once: `KIT_SSH_KEY` (with optional
  `KIT_SSH_KEY_PASSPHRASE`), `ssh-agent` when `SSH_AUTH_SOCK` is non-empty, then
  `~/.ssh/id_ed25519`, `~/.ssh/id_ecdsa`, `~/.ssh/id_rsa` (public key file with
  matching `.pub` name is passed when present).
- Host keys are verified with `~/.ssh/known_hosts` by libgit2; there is no
  interactive trust-on-first-use prompt or password prompt. Unknown hosts fail.
- Not supported by this build: SSH certificate authentication, keyboard-interactive
  password prompts, custom `~/.ssh/config` aliases/ProxyJump options, and
  libgit2's unsupported `ssh-memory`/custom credential types. Use a literal
  hostname/path, `ssh-agent`, or key files.
- A rejected key produces an authentication error (exit 5) promptly instead of
  retrying forever.

### What was actually exercised

- **Automated, real local servers** (`tests/real_network.rs`):
  - HTTPS: Python TLS smart-HTTP server fronting `git http-backend` with a
    generated self-signed CA trusted via `SSL_CERT_FILE` and SAN
    `IP:127.0.0.1`; tests untrusted-certificate rejection (exit 5), clone,
    commit, push, second clone, pull and fetch.
  - SSH: local OpenSSH `sshd` on an ephemeral port with a generated host key,
    generated client key and `known_hosts` prepared with `ssh-keyscan`; tests
    `KIT_SSH_KEY` clone, commit, push, pull, fetch, and a rejected key mapping
    to exit 5.
  - Both tests skip with a printed notice if required tools (`python3`,
    `openssl`, `git-http-backend`, `sshd`, `ssh-keygen`, `ssh-keyscan`) are
    missing; they do not claim success when skipped.
- **Manual checks performed during development**:
  - Public `https://github.com/octocat/Hello-World.git` clone/fetch worked
    against a live host.
  - GitHub SSH clone with an available but unauthorized key failed quickly
    with exit 5.
- **Not exercised against a live service**:
  - No authenticated push to GitHub/GitLab or other third-party hosting was
    performed; pushes were verified against the local HTTPS and SSH servers.
  - Provider-specific token formats were not exhaustively tested beyond the
    local server accepting basic credentials; some hosts expect a particular
    username (for example `x-access-token`) or a Git credential helper.
  - Unknown SSH host-key rejection was not independently negative-tested in the
    suite (tests pre-populate `known_hosts`); TLS certificate rejection is
    negative-tested.

## Implemented but limited or untested

- **GPG commit signing**: implemented by building the commit buffer with
  libgit2 and calling `gpg --armor --detach-sign --batch`, then storing a
  signed commit. It is **not covered by automated tests** in 1.0.0 and
  requires a working `gpg` and secret key. Signing merge commits is not
  supported and returns exit 10. Signature verification UI (`--show-signature`)
  is not implemented.
- **Editor flow**: unit/integration tests cover editor selection using a
  scripted editor; interactive editing in a real terminal was only checked
  manually. `kit tag -a` without `-m` and `kit commit` without `-m` in a
  non-interactive environment fail cleanly rather than hanging if no editor can
  run.
- **TUI**: exercised through Ratatui's `TestBackend` and manual terminal runs.
  Real mouse clicks were implemented and unit-tested at event level; terminal
  emulators vary in the mouse events they report. Rendering under 30×8 shows a
  "Terminal too small" message instead of the layout.
- **Hooks**: implemented for `pre-commit`, `prepare-commit-msg`, `commit-msg`,
  `post-commit`, `pre-merge-commit`, `post-merge`, `pre-push`, and tested for
  ordering, blocking commits/pushes, and `--no-verify` behavior. Hook output is
  inherited by the terminal. `core.hooksPath` is honored; Git's full suite of
  environment variables for every hook is only partially reproduced (`GIT_DIR`,
  `GIT_WORK_TREE`, `GIT_INDEX_FILE`, plus standard hook arguments).
- **Merge conflict resolution / abort**: `merge --abort` hard-resets tracked
  files and index to the pre-merge commit without prompting (matching Git's
  emergency behavior); it is not confirmation-gated. `rebase --abort` uses
  libgit2's rebase abort. `revert`/`cherry-pick --abort` are confirmation-gated
  unless `--yes` or confirmations are disabled.
- **Stash**: created and applied through Git stash commits; `stash` default
  action saves tracked modifications and resets them; `-u` includes untracked
  files. Partial stash (`stash -p`), `stash branch`, and `stash --keep-index`
  are not implemented.
- **Line endings / filters / attributes**: standard libgit2 checkout and
  blob handling applies. A complete Git `gitattributes`/filter-driver/LFS
  workflow is not implemented or claimed; Git LFS pointer files are treated as
  ordinary text unless external tooling is used.
- **Index**: uses libgit2's index handling. Sparse index, split index, and
  untracked cache extensions are not produced. Git repos with split-index
  extensions may be rewritten in a simpler form when kit updates the index.
- **Worktrees**: add/list/lock/unlock/remove are supported and tested for the
  normal cases. Submodules inside worktrees and `worktree repair`/`move` are
  not available.
- **TUI settings `ui.animations` and `workflow.automatic_recovery`**: accepted,
  validated, stored and editable, but **have no behavioral effect in 1.0.0**.
  There is no animation loop, and reflog/`ORIG_HEAD` data is always recorded.
- **`ui.dashboard_on_start = false`**: only affects bare `kit`; `kit ui` still
  opens the dashboard.
- **`clone --depth N`**: accepted for flag familiarity but ignored; the full
  history is always fetched. There is no shallow or partial clone support.

## Not implemented in 1.0.0

- Interactive rebase (squash, fixup, reword, edit, drop, reorder); plain
  non-interactive `rebase <upstream>` with continue/abort is supported.
- `blame`, `bisect`, `archive`, `bundle`, `notes`, `replace`, `filter-branch`,
  `format-patch`, `am`, `apply`, `gc`, `repack`, `fsck` (use `kit doctor` for
  health checks), `clean`, `rm`, `mv` commands.
- Submodules (`submodule` commands, recursive clone/update).
- Sparse checkout.
- Git LFS integration.
- Credential-manager UI for storing secrets; kit relies on existing Git
  credential helpers, tokens in the environment, and SSH keys/agent.
- Email-style patch workflows and signed tag verification.
- Windows and macOS-specific testing. The primary target is Linux; other Unix
  systems may build but are not verified in 1.0.0.
- Shell completions beyond bash, zsh and fish.
- `push --force`, `push --force-with-lease`, ref deletion via push, and any
  operation that rewrites published history. These are intentionally absent or
  refused for safety.

## Safety behavior summary

- `pull`/`sync` default to fast-forward only. Diverged histories stop with exit
  8 without changing anything unless `--merge` or `--rebase` is chosen (or the
  configured default strategy says so).
- `push` never forces; non-fast-forward updates are rejected.
- Destructive commands (`restore` of working tree, `branch -D`, `stash drop`,
  `undo`, `recover --to`, `revert`/`cherry-pick --abort`, `tag -d`,
  `ignore --remove`, `remote remove`, `worktree remove`) require interactive
  confirmation or `--yes` when `workflow.confirm_destructive_actions = true`
  (the default). Non-interactive runs without `--yes` fail with exit 8 and
  change nothing.
- Switching branches, merging, rebasing, cherry-picking and reverting refuse
  to overwrite uncommitted work; conflicts leave standard conflict markers and
  unmerged index entries and pause with exit 4.

## Test suite notes

The workspace test suite contains 55 tests: 47 integration tests across
`tests/cli_core.rs`, `tests/branches_merge.rs`, `tests/remotes.rs`,
`tests/recovery.rs`, `tests/misc.rs`, `tests/tui.rs`, `tests/real_network.rs`,
plus 8 `kit-core` unit tests. Tests use isolated temporary `HOME`/XDG
directories and never touch the user's real Git configuration or repositories.
The network tests skip (with a printed notice) when their required system tools
are unavailable.

## Reporting compatibility problems

If Git and kit disagree about a repository, keep a copy of the repository
before running further write operations and run:

```sh
kit doctor
kit status --json
kit log --json -n 20
```

`kit doctor` reports repository readability, in-progress state, identity,
configuration validity, index/conflict problems, stale lock files, hooks, and
worktree state, and can check remote reachability with `--network`.
