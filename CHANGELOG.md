# Changelog

All notable changes to kit are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/) and kit uses semantic versioning.

## [1.0.0] — 2026-12-23

First stable release.

### Added

- **Repository basics**: `init` (including `--bare`, `-b`), `new`, `clone`
  (HTTPS/SSH, `-b`, `--bare`), `status`/`inspect`, `add`/`track`,
  `unstage`/`untrack`, `diff` (`--staged`/`--cached`, `--stat`), `commit`/`save`
  (`-m` repeatable, `-a`, `--amend`, `--allow-empty`, `--sign`/`--no-sign`,
  `--no-verify`, `--author`), configurable editor with safe fallback, and
  commit hooks.
- **History and inspection**: `log`/`history` (`-n`, `--all`, `--graph`,
  `--oneline`, `-p`, `--stat`, `--no-merges`, `--author`, `--file`, revision,
  JSON), `show`, `compare`.
- **Branches and integration**: `branch` list/create/`-a`/`-d`/`-D`/`-m`,
  `switch` (`-c`, `-b`, `--detach`, auto-tracking of remote branches), `merge`
  (fast-forward, three-way, conflicts, `--no-ff`, `--ff-only`, `--continue`,
  `--abort`), `rebase` (`--continue`, `--abort`), `revert` and `cherry-pick`
  (single commits, ranges, `--mainline`, `-n/--no-commit`, conflict
  continue/abort).
- **Remotes**: `remote` list/add/remove/rename/set-url/show, `fetch`
  (`--all`, `--prune`, `--tags`), `pull` (ff-only by default, `--merge`,
  `--rebase`, `--ff-only`, `--prune`), `push` (`-u`, `--tags`, never forces),
  `sync` (`--merge`/`--rebase`/`--ff-only`/`--prune`), `publish`, upstream
  tracking, and ahead/behind reporting.
- **Real transports**: HTTPS with certificate verification, Git credential
  helpers and `KIT_TOKEN`/`GIT_TOKEN`/`GITHUB_TOKEN`; SSH with `ssh-agent`,
  `~/.ssh` keys or `KIT_SSH_KEY`, optional `KIT_SSH_KEY_PASSPHRASE`, and
  host-key verification via `known_hosts`, including pushing over SSH.
- **Recovery**: `restore` (`--staged`, `--worktree`, `--source`), `undo`
  (soft reset keeping changes staged, including root-commit undo), `recover`
  (reflog listing and restore by index or commit id), plus stash push/list/show/
  apply/pop/drop (with `-u`, `-m`, `--stat`, conflict-safe apply).
- **Tags, worktrees, misc**: lightweight and annotated tags (`tag`, `-a`,
  `-m`, `-l`, `-d`, `--show`), `worktree add/list/lock/unlock/remove`,
  `ignore` add/check/remove, `doctor` (local checks, `--network`, JSON).
- **Configuration**: layered TOML settings (global/local/environment) with
  `kit config list/get/set/unset/edit`, common Git setting routing,
  validation, `--global`, `--git`, and `KIT_CONFIG_FILE`.
- **Terminal dashboard**: Ratatui/Crossterm UI with Overview, Changes, Diff,
  Commit editor, Branches, History, Remotes, Stash, Recovery, Settings and Help
  screens; sky-blue/cyan dark theme plus light and plain palettes; keyboard
  shortcuts, number-key screen jumps, mouse wheel/click navigation, in-app
  confirmations, and graceful tiny-terminal rendering.
- **Help and scripting**: `kit help [command]`, `kit explain`, `kit examples`,
  `kit completions bash|zsh|fish`, global `--json`, `--color`, `-q`, `-v`,
  structured JSON errors on stderr and documented stable exit codes.
- **Quality**: integration tests against real Git repositories with `git` as
  the oracle, local bare remotes, a real local HTTPS server with verified TLS
  and a real local OpenSSH server, TUI tests via `TestBackend`, and
  `kit-core` unit tests.

### Fixed during development

- Commit `--amend` now updates the current branch ref correctly.
- Diff patch rendering includes the correct `+`/`-`/space origin marker.
- `restore --source` passes the commit object to the reset helper.
- Commit editor launches even when stdin is not a terminal if an editor is
  explicitly configured.
- Unknown help topics return exit code 9 (not found).
- `kit merge` on an already up-to-date branch prints the expected message.
- Cloning an empty remote uses the remote's HEAD branch or configured default.
- Remote subcommands no longer misparse global `-v`/`--yes`.
- Worktree list labels and removal by branch name behave consistently.
- Switching to a detached commit / branch behaves consistently with Git.
- Stash references use the correct `stash@{n}` prefix.
- Cherry-pick/revert sequence state is cleaned up on completion and abort;
  multi-commit `--no-commit` ranges keep all changes staged.
- `undo` skips reflog entries from previous branch checkouts instead of
  jumping to an unrelated commit.
- Boolean kit settings written for the first time (e.g. `ui.mouse false`) are
  stored as TOML booleans, and an invalid local config is reported as an error
  instead of silently falling back to defaults.
- Credential callbacks no longer retry the same refused SSH key forever: each
  method is attempted once in order (explicit `KIT_SSH_KEY`, agent, default key
  files), and rejection returns an authentication error (exit 5) promptly.

### Known limitations in 1.0.0

See [docs/compatibility.md](docs/compatibility.md) for the full honest list.
Highlights:

- Interactive rebase, `--squash`, submodule commands, `blame`, `bisect`,
  `format-patch`/`am`, and partial/shallow clone are not implemented.
  `clone --depth` is accepted for flag compatibility but fetches full history.
- `ui.animations` and `workflow.automatic_recovery` are stored and validated,
  but 1.0.0 has no animation loop and always keeps Git reflog/ORIG_HEAD data.
- Merge commits cannot be GPG-signed (`--sign` returns unsupported); normal
  commits are signed via the `gpg` binary.
- SSH host keys must already be present in `known_hosts`; there is no
  interactive trust-on-first-use prompt (the auth error explains this).
- Only bash, zsh and fish completion scripts are generated.
- Primary target is Linux; other Unix systems and Windows are not tested.
