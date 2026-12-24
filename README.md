<p align="center">
  <img src="assets/kit-banner.svg" alt="kit — human-friendly version control that speaks Git" width="100%">
</p>

<p align="center">
  <a href="https://github.com/MortalSyndrome/kit-vcs/actions/workflows/ci.yml"><img src="https://github.com/MortalSyndrome/kit-vcs/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <img src="https://img.shields.io/badge/version-1.0.0-38bdf8.svg" alt="kit 1.0.0">
  <img src="https://img.shields.io/badge/rust-1.80%2B-f97316.svg" alt="Rust 1.80+">
  <img src="https://img.shields.io/badge/Git-compatible%20on%20disk-22c55e.svg" alt="Git-compatible on disk">
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="MIT OR Apache-2.0"></a>
</p>

<p align="center">
  <strong>A small, fast, human-friendly version control system that speaks Git.</strong><br>
  Calm command line · Ratatui dashboard · safe defaults · real HTTPS and SSH remotes · JSON for scripts.
</p>

<p align="center">
  <a href="#why-kit">Why kit</a> ·
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#interactive-dashboard">Dashboard</a> ·
  <a href="#safety-model">Safety</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="#contributing">Contributing</a>
</p>

---

**kit** stores ordinary Git repositories using **libgit2** (the `git2` Rust crate),
so your history, branches, remotes, hooks, index, and working tree remain readable
and writable by Git tools. It adds a calmer command line, a Ratatui terminal
dashboard, plain-language help, stable exit codes, and safety checks for
destructive operations.

```sh
kit init
kit add .
kit commit -m "Initial commit"
kit log --oneline --graph
```

## Why kit

| | |
| --- | --- |
| **Git-compatible storage** | Standard `.git` objects, refs, index, stash, tags, worktrees, and hook paths. Use `kit` and `git` on the same repository whenever you like. |
| **Human-first CLI** | Friendly aliases such as `kit track`, `kit save`, `kit history`, `kit inspect`, `kit send`, and `kit sync`. Clear errors say what changed and what to try next. |
| **Interactive dashboard** | Run `kit` inside a repository or `kit ui` to open a sky-blue/cyan Ratatui TUI with Changes, Diff, Commit, Branches, History, Remotes, Stash, Recovery, Settings, and Help screens. |
| **Real network support** | HTTPS with certificate verification, Git credential helpers, and `KIT_TOKEN`; SSH with `ssh-agent` or key files and host-key verification against `known_hosts`. |
| **Safe by default** | `kit pull` and `kit sync` default to fast-forward only. Pushes are never forced. Destructive actions require confirmation or an explicit `--yes`. |
| **Scriptable** | Stable exit codes and `--json` output for status, history, branches, remotes, diffs, stash, tags, doctor, and more. |
| **No production `git` shell-outs** | Repository operations go through libgit2. The real `git` binary is used by the test suite as an independent interoperability oracle. |
| **Tested against real tools** | 55 automated tests, including real local HTTPS and SSH servers, plus Ratatui `TestBackend` UI flows. |

## Install

Requirements: **Rust 1.80+** (tested with 1.100), a C toolchain, `pkg-config`,
and system `libgit2`, `libssh2`, and OpenSSL development libraries. kit is
currently tested on **Linux** (x86_64).

```sh
# Arch / Artix
sudo pacman -S --needed base-devel pkgconf libgit2 libssh2 openssl

# Debian / Ubuntu
sudo apt install build-essential pkg-config libgit2-dev libssh2-1-dev libssl-dev

# Fedora
sudo dnf install gcc make pkgconf-pkg-config libgit2-devel libssh2-devel openssl-devel
```

Install the latest release from source:

```sh
cargo install --git https://github.com/MortalSyndrome/kit-vcs.git --locked
```

Or build a checkout and install the binary yourself:

```sh
git clone https://github.com/MortalSyndrome/kit-vcs.git
cd kit-vcs
cargo build --release
install -Dm755 target/release/kit ~/.local/bin/kit
```

Make sure `~/.local/bin` is on your `PATH`, then check the install:

```sh
kit --version      # kit 1.0.0
kit help
kit doctor
```

See [docs/install.md](docs/install.md) for shell completions, editor setup,
signing, remote authentication, troubleshooting, and release-build notes.

## Quick start

### Start or clone a repository

```sh
kit init                         # start a repository here (default branch: main)
kit new my-project               # or create a new folder with a repository inside
kit clone https://github.com/user/project.git
kit clone git@github.com:user/project.git
```

### Everyday loop

```sh
kit status                       # what changed, what is staged
kit add .                        # stage changes
kit diff --staged                # review what will be committed
kit commit -m "Add login form"   # save a snapshot
kit log --oneline --graph        # browse history
```

### Branches, merging, and recovery

```sh
kit switch -c feature/login      # create and switch
kit switch main
kit merge feature/login          # fast-forward or three-way; pauses on conflicts
kit merge --continue             # after resolving conflicts and staging them
kit merge --abort                # or cancel safely

kit undo                         # remove last commit, keep changes staged
kit recover                      # inspect reflog states and restore one safely
```

### Remotes

```sh
kit remote add origin <url>
kit publish                      # first push; sets upstream tracking
kit fetch                        # download updated refs
kit pull                         # ff-only by default
kit push                         # never force-pushes
kit sync                         # fetch + safe integrate + push
```

When branches diverge, `kit pull` stops with a safety refusal (exit code 8)
instead of guessing. Choose explicitly with `--ff-only`, `--merge`, or
`--rebase`.

### Also built in

`kit diff`, `kit show`, `kit compare`, `kit restore`, `kit revert`,
`kit cherry-pick`, `kit rebase`, `kit stash`, `kit tag`, `kit ignore`,
`kit worktree`, `kit config`, `kit doctor`, `kit help`, `kit explain`,
`kit examples`, and `kit completions bash|zsh|fish`.

### Friendly aliases

| Official command | Friendly alias |
| --- | --- |
| `kit add` | `kit track` |
| `kit unstage` | `kit untrack` |
| `kit commit` | `kit save` |
| `kit log` | `kit history` |
| `kit status` | `kit inspect` |
| `kit push` | `kit send` |
| `kit sync` | `kit update` |

Every command supports `kit <command> --help`, and `kit help <command>` /
`kit explain <command>` provide longer plain-language explanations.

## Interactive dashboard

Run `kit` with no arguments inside a repository (or `kit ui`, optionally
`kit ui --screen changes`) to open the terminal dashboard.

<p align="center">
  <img src="assets/kit-dashboard.svg" alt="Preview of the kit dashboard: sidebar with screens and an overview of repository status, changed files, and recent commits" width="100%">
</p>

The dashboard is built with Ratatui and Crossterm, restores your terminal on
exit, and shows a clear message instead of corrupting the screen when the window
is smaller than 30×8.

- **Screens:** Overview, Changes, Diff, Commit, Branches, History, Remotes,
  Stash, Recovery, Settings, Help.
- **Global keys:** `S` stage all, `U` unstage all, `C` commit editor, `D` diff,
  `B` branches, `H` history, `P` push, `F` fetch, `L` pull, `?` help, `Q` quit.
- **Navigation:** `1`–`9` jump to screens, `0` opens Settings, `?` opens Help,
  `Tab` / `Shift+Tab` cycle screens, arrows / `Home` / `End` / `PgUp` / `PgDn` /
  `Enter` / `Esc` navigate.
- **Mouse:** wheel scrolling, sidebar screen switching, and row selection when
  `ui.mouse = true`.
- **Themes:** `dark` (sky blue/cyan on near-black), `light`, and `plain`.
- **Confirmations:** discard, force-delete, stash drop, undo, recover, remote
  removal, and other destructive actions ask first.

Full key reference: [docs/keybindings.md](docs/keybindings.md).

## Safety model

- `kit pull` and `kit sync` default to **ff-only**. Diverged branches stop with
  a safety error (exit 8) and suggest `--merge`, `--rebase`, or inspecting the
  divergence.
- `kit push` never force-pushes; non-fast-forward updates are rejected, and
  force refspecs (`+...`) are refused before any network operation.
- Destructive actions require confirmation. In non-interactive use they fail
  with exit 8 and change nothing unless `--yes` is passed.
- Uncommitted work is not overwritten by switches, merges, rebases, or
  restores. Conflicting operations stop with conflict markers and explicit
  `--continue` / `--abort` instructions.
- `kit undo` soft-resets the branch and keeps the undone commit's changes
  staged. `kit recover` restores a previous reflog state while keeping
  untracked files.
- Credentials are never written to kit configuration or logs. HTTPS uses Git
  credential helpers or `KIT_TOKEN` / `GIT_TOKEN` / `GITHUB_TOKEN`. SSH uses
  `ssh-agent` or key files (`~/.ssh/id_ed25519`, `id_ecdsa`, `id_rsa`, or
  `KIT_SSH_KEY`) with host-key verification against `~/.ssh/known_hosts`.
- Configuration values are validated. A malformed local configuration is
  reported as an error rather than silently replaced with defaults.

## Configuration

kit settings live in TOML and are layered:

```text
defaults  →  global config  →  repository-local config  →  environment
```

- **Global:** `$KIT_CONFIG_FILE`, else `$XDG_CONFIG_HOME/kit/config.toml`,
  else `~/.config/kit/config.toml`.
- **Local:** `<repository>/.kit/config.toml`.

```toml
[core]
editor = "nano"
default_branch = "main"

[ui]
theme = "dark"                       # dark | light | plain
animations = true
mouse = true
dashboard_on_start = true

[workflow]
default_pull_strategy = "ff-only"    # ff-only | merge | rebase
confirm_destructive_actions = true
automatic_recovery = true
run_hooks = true

[performance]
parallel = true
```

Environment overrides: `KIT_EDITOR`, `KIT_DEFAULT_BRANCH`, `KIT_THEME`,
`KIT_PULL_STRATEGY`, `KIT_MOUSE`, and `KIT_CONFIG_FILE`.

Use `kit config get/set/unset/list/edit` to manage values. Common Git settings
(`user.name`, `user.email`, `user.signingkey`, `commit.gpgsign`,
`core.hooksPath`, `init.defaultBranch`, `pull.rebase`, `remote.*`, `branch.*`)
are routed to `.git/config` or `~/.gitconfig`; add `--git` to address a Git
setting explicitly.

Full reference: [docs/configuration.md](docs/configuration.md).

## Scripting and exit codes

Global flags: `--json`, `--color auto|always|never`, `-q/--quiet`,
`-v/--verbose` (repeat for debug detail), `-h/--help`, `-V/--version`.

With `--json`, successful results go to stdout as JSON. Errors go to stderr as
JSON, for example:

```json
{"ok":false,"error":{"kind":"safety","exit_code":8,"message":"..."}}
```

| Code | Meaning |
| ---: | --- |
| 0 | Success |
| 1 | Generic error |
| 2 | Usage error |
| 3 | Not inside a repository |
| 4 | Conflict — operation needs attention |
| 5 | Authentication failed |
| 6 | Network or transport error |
| 7 | Repository integrity error |
| 8 | Safety refusal — unconfirmed destructive action or non-fast-forward push |
| 9 | Not found |
| 10 | Unsupported operation |
| 130 | Cancelled |

Full contract and examples: [docs/commands/exit-codes.md](docs/commands/exit-codes.md).

## Architecture

```mermaid
flowchart TB
    User([Terminal user]) --> CLI["Clap CLI<br/>src/cli.rs"]
    User --> TUI["Ratatui dashboard<br/>src/tui.rs"]

    CLI --> Commands["Command dispatch<br/>src/commands.rs"]
    TUI --> Ops
    Commands --> Ops["Operations<br/>src/ops/*.rs"]

    Ops --> Ctx["Repository context<br/>src/ctx.rs"]
    Ops --> Core["kit-core<br/>config · errors · time · fs"]
    Ctx --> Git2["git2 crate"]
    Git2 --> Libgit2["libgit2"]
    Libgit2 --> Repo[("Standard .git repositories<br/>and HTTPS / SSH remotes")]

    classDef accent fill:#0b2740,stroke:#38bdf8,color:#e2ecf4,stroke-width:1.5px;
    classDef core fill:#102436,stroke:#22d3ee,color:#e2ecf4,stroke-width:1.5px;
    class CLI,TUI,Git2 accent;
    class Commands,Ops,Ctx,Core,Libgit2 core;
```

### Project layout

```text
src/
  main.rs, lib.rs        binary entry point and library root
  cli.rs                 Clap command definitions
  commands.rs            dispatch and top-level workflows
  ctx.rs                 repository discovery, config, identity, credentials
  help.rs                built-in help, explanations, examples, completions
  tui.rs                 Ratatui dashboard
  ops/                   repository, remote, recovery, config and TUI operations
crates/kit-core/         shared config, error, time, and filesystem helpers
tests/                   integration tests against real repositories and servers
docs/                    user guide, references, compatibility, install notes
assets/                  banner, icon, and dashboard preview
```

## Compatibility and limitations

kit is honest about what 1.0.0 does and does not do. The normal workflow —
init, clone, add, commit, status, diff, log, branches, merge, rebase,
cherry-pick, revert, tags, stash, worktrees, remotes, fetch, pull, push, sync,
hooks, ignore, config, and recovery — is implemented and tested. Not every
corner of Git is covered.

Notable 1.0.0 limitations:

- No interactive rebase, submodule management, shallow/partial clone, Git LFS,
  `blame`, `bisect`, `archive`, `bundle`, `notes`, `gc`, or `fsck`.
- `--depth` is accepted for compatibility but shallow history is not
  implemented.
- Merge commit signing is not supported (ordinary commit signing is).
- GPG signing is implemented but not covered by automated tests.
- `ui.animations` and `workflow.automatic_recovery` are stored configuration
  values but currently have no runtime effect.
- Credential and host-key prompts are non-interactive: missing credentials or
  unknown host keys produce actionable errors instead of prompting.
- Tested on Linux x86_64; other platforms have not been verified.

See [docs/compatibility.md](docs/compatibility.md) for the complete, test-backed
compatibility matrix.

## Testing and verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --locked
```

The test suite contains **55 tests**: 47 integration tests and 8 `kit-core`
unit tests. It uses real repositories and the real `git` binary as an oracle,
covering:

- init, add, commit, status, diff, show, log, branches, merge, conflicts,
  rebase, cherry-pick, revert, stash, tags, worktrees, hooks, config, ignore,
  undo, and recovery;
- bare local remotes, push/pull/sync safety, ahead/behind status, and upstream
  tracking;
- a real local HTTPS smart-HTTP server with a verified TLS certificate;
- a real local OpenSSH `sshd` for clone/push/pull with an explicit key;
- Ratatui `TestBackend` flows through the dashboard, prompts, confirmations,
  themes, mouse handling, and small-terminal behavior.

The HTTPS test requires `python3`, `openssl`, and `git-http-backend`; the SSH
test requires `sshd`, `ssh-keygen`, and `ssh-keyscan`. If a required tool is
missing, that test prints a skip notice instead of claiming success. Tests
isolate `HOME` and XDG directories, so they never touch your real Git
configuration or repositories.

## Roadmap

These are areas worth exploring next, in no particular order:

- interactive rebase and richer history editing,
- submodule support,
- shallow/partial clone support,
- automated coverage for GPG signing and verification,
- broader platform testing and packaged binaries,
- more dashboard workflows built on the same safe operations as the CLI.

Have an idea or found a compatibility gap? Open an issue using the templates in
[.github/ISSUE_TEMPLATE](.github/ISSUE_TEMPLATE).

## Documentation

- [Install and build](docs/install.md)
- [User guide](docs/user-guide.md)
- [Command reference](docs/command-reference.md)
- [Configuration](docs/configuration.md)
- [Dashboard keybindings](docs/keybindings.md)
- [Compatibility and limitations](docs/compatibility.md)
- [Exit codes and scripting](docs/commands/exit-codes.md)
- [Changelog](CHANGELOG.md)

## Contributing

Contributions of all sizes are welcome: bug reports, compatibility findings,
documentation fixes, tests, and focused features.

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Follow the [Code of Conduct](CODE_OF_CONDUCT.md).
- Report security issues privately through
  [SECURITY.md](SECURITY.md) — never in a public issue.
- Never include real credentials, tokens, private keys, or personal repository
  contents in issues, tests, or commits.

If kit is useful to you, starring the repository helps other people find it.

## License

Licensed under either of

- [Apache License, Version 2.0](LICENSE-APACHE)
- [MIT License](LICENSE-MIT)

at your option. By contributing, you agree that your contributions are licensed
under these terms.
