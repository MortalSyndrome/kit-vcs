# Configuration

kit has two kinds of settings:

1. **kit settings** stored in TOML (editor, default branch, UI, workflow and
   performance preferences).
2. **Common Git settings** (`user.name`, `user.email`, remotes, branch
   tracking, signing, hooks path, …) stored in the standard Git configuration
   (`.git/config` or `~/.gitconfig`) and read/written through libgit2.

`kit config` exposes both.

## Precedence for kit settings

Lowest to highest:

1. Built-in defaults.
2. Global TOML file.
3. Repository-local `.kit/config.toml`.
4. Environment variables (`KIT_*`).

### File locations

| Scope | Path |
| --- | --- |
| Global | `$KIT_CONFIG_FILE` if set (also overrides the global file for `--global` writes), otherwise `$XDG_CONFIG_HOME/kit/config.toml` (default `~/.config/kit/config.toml`) |
| Local | `<repo-root>/.kit/config.toml` |

`KIT_CONFIG_FILE` redirects only kit's TOML config; it does not redirect Git
config.

## Settings reference

| Key | Type | Default | Allowed values | Effect in 1.0.0 |
| --- | --- | --- | --- | --- |
| `core.editor` | string / unset | auto-detect | any command string | Editor for commit messages and annotated tag messages. Supports simple quoting for arguments (e.g. `code --wait`). Empty/whitespace means fall back to Git `core.editor`, `$VISUAL`, `$EDITOR`, then `nano`, `vim`, `vi`, `notepad`. |
| `core.default_branch` | string | `main` | valid branch name | Branch created by `kit init` / `kit new`. |
| `ui.theme` | string | `dark` | `dark`, `light`, `plain` | Dashboard palette: `dark` (sky blue/cyan on near-black), `light` (light background with cyan/blue accents), `plain` (terminal default colors). |
| `ui.animations` | bool | `true` | `true`/`false` | Stored, validated and editable in Settings. 1.0.0 has no animation loop, so it has no visible effect. |
| `ui.mouse` | bool | `true` | `true`/`false` | Enables mouse capture in the dashboard: wheel scrolling, sidebar screen clicks, list-row clicks. |
| `ui.dashboard_on_start` | bool | `true` | `true`/`false` | When true, bare `kit` in a repository opens the dashboard. When false, bare `kit` prints a short status/history summary instead; `kit ui` still opens the dashboard. |
| `workflow.default_pull_strategy` | string | `ff-only` | `ff-only`, `merge`, `rebase` | Integration strategy used by `kit pull` and `kit sync` when branches diverge. `--ff-only`, `--merge` and `--rebase` override per command. |
| `workflow.confirm_destructive_actions` | bool | `true` | `true`/`false` | When true, destructive CLI commands ask for confirmation and refuse non-interactive runs without `--yes` (exit 8). The dashboard always uses its own confirmation overlay and passes `yes=true` for confirmed actions. When false, CLI destructive commands proceed without asking. |
| `workflow.automatic_recovery` | bool | `true` | `true`/`false` | Stored, validated and editable in Settings. kit always relies on Git's reflog and writes `ORIG_HEAD` before recovery-relevant operations, so recovery data is kept regardless in 1.0.0. |
| `workflow.run_hooks` | bool | `true` | `true`/`false` | When false, kit does not run repository hooks (pre-commit, prepare-commit-msg, commit-msg, post-commit, pre-merge-commit, post-merge, pre-push). `--no-verify` selectively skips pre-commit/commit-msg/pre-push/pre-merge-commit as documented per command. |
| `performance.parallel` | bool | `true` | `true`/`false` | Enables libgit2 packbuilder parallelism (0 threads = auto) for operations that build packs; false uses one thread. |

### Environment overrides

| Variable | Overrides | Notes |
| --- | --- | --- |
| `KIT_EDITOR` | `core.editor` | Non-empty values only. |
| `KIT_DEFAULT_BRANCH` | `core.default_branch` | Non-empty values only. |
| `KIT_THEME` | `ui.theme` | Must be `dark`, `light` or `plain`. |
| `KIT_PULL_STRATEGY` | `workflow.default_pull_strategy` | Must be `ff-only`, `merge` or `rebase`. |
| `KIT_MOUSE` | `ui.mouse` | `0`, `false`, `no`, `off` disable; any other non-empty value enables. |
| `KIT_CONFIG_FILE` | Global kit TOML path | Read and written by `--global` kit config operations. |

Validation happens after environment overrides. Invalid values produce a usage
error (exit 2) and do not modify anything. A malformed local config is reported,
not silently replaced by defaults.

### Other environment variables used by kit

| Variable | Purpose |
| --- | --- |
| `KIT_TOKEN`, `GIT_TOKEN`, `GITHUB_TOKEN` | HTTPS token fallback when no credential helper supplies credentials. Checked in that order. |
| `KIT_SSH_KEY` | Explicit SSH private key path, tried before the agent and default keys. |
| `KIT_SSH_KEY_PASSPHRASE` | Optional passphrase passed to libssh2 for the key file. |
| `NO_COLOR` | Disables color when `--color auto` and output is a terminal. |
| `SSL_CERT_FILE`, `SSL_CERT_DIR` | Standard OpenSSL trust store overrides used for HTTPS certificate verification. |

Credentials are never stored in kit's TOML files or printed in normal output.

## Example configuration

```toml
[core]
editor = "nano"
default_branch = "main"

[ui]
theme = "dark"
animations = true
mouse = true
dashboard_on_start = true

[workflow]
default_pull_strategy = "ff-only"
confirm_destructive_actions = true
automatic_recovery = true
run_hooks = true

[performance]
parallel = true
```

Write the same values with:

```sh
kit config set --global ui.theme light
kit config set workflow.default_pull_strategy merge
kit config set core.editor "nano"
kit config set ui.mouse false
```

Or edit the file directly with `kit config edit [--global]`.

## Using `kit config`

```sh
kit config                         # same as: kit config list
kit config list [--json]
kit config get <key> [--json]
kit config set <key> <value> [--global] [--git]
kit config unset <key> [--global] [--git]
kit config edit [--global]
```

- Without `--global`, settings apply to the current repository. Changing a kit
  setting outside a repository is a usage/not-repository error; `--global` works
  outside a repository.
- `--json` returns structured `{key, value, source}` objects (and metadata for
  `list`).
- Boolean values accept `true/false`, `yes/no`, `on/off`, `1/0` and are written
  as real TOML booleans.
- Unknown kit keys are rejected with exit 2. `list` shows the supported kit keys
  and common Git keys.

## Git settings

These keys are routed to Git config automatically (use `--git` to force Git
routing for any key, including `core.editor`):

- `user.name`
- `user.email`
- `user.signingkey`
- `commit.gpgsign`
- `core.editor`
- `core.hooksPath`
- `init.defaultBranch`
- `pull.rebase`
- anything starting with `remote.`, `branch.` or `alias.`

```sh
kit config set user.name "Maya Chen"
kit config set --global user.email maya@example.com
kit config set commit.gpgsign true
kit config set branch.main.remote origin
kit config set --git core.editor vim   # Git's core.editor, not kit's
```

Scope behavior: without `--global`, Git keys are written to the repository's
`.git/config`; with `--global`, to the user's global Git config (via libgit2).
`remote.*` entries created by `kit remote` and upstream settings created by
`kit push -u` / `kit pull` are standard Git config entries, readable by Git.

## Output and color

`--color auto` (default) colors only when stdout is a terminal, `NO_COLOR` is
unset, and `TERM` is not `dumb`. `--color always` and `--color never` override.
`--quiet` suppresses normal output (errors still print); `--verbose` shows
diagnostic detail and `-vv` adds technical detail from errors.
