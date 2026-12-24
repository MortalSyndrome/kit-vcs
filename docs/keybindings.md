# Dashboard keybindings

Open the dashboard with `kit` (in a repository, when
`ui.dashboard_on_start = true`) or `kit ui`. Start on a particular screen with
`kit ui --screen <overview|changes|diff|commit|branches|history|remotes|stash|recovery|settings|help>`.

The dashboard is built with Ratatui and Crossterm. It uses the alternate screen,
enables raw mode (and mouse capture when `ui.mouse = true`), and restores the
terminal on normal exit. On terminals smaller than 30 × 8 it prints "Terminal
too small / need 30 × 8" instead of drawing the layout.

## Screens and sidebar

| Key | Screen |
| --- | --- |
| `1` | Overview |
| `2` | Changes |
| `3` | Diff |
| `4` | Commit |
| `5` | Branches |
| `6` | History |
| `7` | Remotes |
| `8` | Stash |
| `9` | Recovery |
| `0` | Settings |
| `?` | Help |

The sidebar labels each screen with the same number/character, and clicking a
sidebar row switches to that screen when `ui.mouse = true`.

## Global shortcuts

These work from any normal screen (outside a text prompt, confirmation overlay
or commit editor). Prompts and confirmations intercept keys first.

| Key | Action |
| --- | --- |
| `S` | Stage all changes in the repository (including deletions) |
| `U` | Unstage everything (edits are kept) |
| `C` | Open the commit editor |
| `D` | Open the diff viewer for working tree changes |
| `B` | Branches screen |
| `H` | History screen |
| `P` | Push current branch (never forces; sets upstream) |
| `F` | Fetch from the default remote |
| `L` | Pull safely with the configured strategy |
| `?` | Open Help; `Esc` returns to the previous screen |
| `Tab` / `Shift+Tab` (`BackTab`) | Next / previous screen |
| `1`–`9`, `0` | Jump to screen (see table above) |
| `Q` | Quit the dashboard (outside the commit editor; lowercase `q` also quits outside the editor) |

**Important:** inside the **Commit** editor and text prompts, printable
characters—including `q`, `Q`, `s`, `d`, numbers and `?`—are typed as text, not
treated as shortcuts. Use `Esc` to cancel the editor/prompt and return to
shortcuts.

## Navigation

| Key | Action |
| --- | --- |
| `↑` / `↓` | Move list selection, or scroll a diff/help view |
| `PgUp` / `PgDn` | Move selection or scroll by a page (10 lines) |
| `Home` / `End` | First / last item, or top/bottom of a scrollable view |
| `Enter` | Open/activate the selected item |
| `Esc` | Go back to the previous screen / close prompt or overlay |
| `Tab` / `Shift+Tab` | Next / previous screen in normal mode |

## Mouse (`ui.mouse = true`)

| Event | Action |
| --- | --- |
| Wheel up / down | Move selection or scroll view by 3 lines/rows |
| Left click on sidebar row | Switch to that screen |
| Left click on a list row | Select that row (Changes, Branches, History, Remotes, Stash, Recovery, Settings) |

Mouse events are ignored entirely when `ui.mouse = false` (toggle in Settings
or `kit config set ui.mouse false`).

## Screen-specific keys

### Overview

- Shows branch/HEAD, upstream ahead/behind, working tree summary (staged,
  unstaged, untracked, conflicts), recent commits, and screen shortcuts.
- `Enter` opens **Changes** when the working tree has any changes, otherwise
  opens **Commit**.

### Changes

| Key | Action |
| --- | --- |
| `s` | Stage selected file |
| `u` | Unstage selected file |
| `a` | Stage all changes |
| `x` | Discard working tree changes to selected file (asks `y`/`n`) |
| `d` or `Enter` | Open diff for selected file |
| `S` / `U` | Global stage all / unstage all |
| `D` | Open working-tree diff viewer |

For conflicted files, staging marks the resolved file; review conflicts in the
diff view or your editor.

### Diff

| Key | Action |
| --- | --- |
| `t` | Toggle staged vs working-tree diff |
| `↑`/`↓`, `PgUp`/`PgDn`, `Home`/`End` | Scroll lines |
| Mouse wheel | Scroll |
| `Esc` | Back to previous screen |

### Commit editor

| Key | Action |
| --- | --- |
| Printable characters | Type into the message (including spaces, `q`, symbols) |
| `Enter` | New line |
| `Tab` | Insert two spaces |
| `Backspace` | Delete previous character |
| `Ctrl+C` | Clear the whole message (status: "Cleared the commit message.") |
| `Ctrl+S` | Save commit (refuses an empty message: "Write a commit message first") |
| `Esc` | Cancel without committing |

After success the dashboard returns to the screen you came from. With an empty
commit message `Ctrl+S` leaves the editor open and shows the message in the
footer.

### Branches

| Key | Action |
| --- | --- |
| `Enter` | Switch to selected local branch, or create/switch a local tracking branch from a selected remote branch |
| `n` | Prompt: new branch name (created at HEAD; does not switch) |
| `r` | Prompt: rename selected local branch |
| `d` | Delete selected local branch (only if merged; error footer otherwise) |
| `x` | Force-delete selected local branch (asks `y`/`n`) |
| `M` | Merge selected branch into the current branch |
| `R` | Rebase the current branch onto the selected branch |
| `a` | Toggle showing remote-tracking branches |

Prompts: `Enter` submits, `Esc` cancels, `Ctrl+U` clears input, Backspace
deletes. After operations the selection returns to the current branch (move with
arrows to pick another branch again).

### History

| Key | Action |
| --- | --- |
| `Enter` | View selected commit's changes in the Diff screen |
| `t` | Tag selected commit: first prompt asks for tag name; second asks for message. Leave the message empty for a lightweight tag; type a message for an annotated tag |
| `a` | Toggle between all branches/refs and current branch only |
| `↑`/`↓`, `Home`/`End`, `PgUp`/`PgDn` | Move selection |

### Remotes

| Key | Action |
| --- | --- |
| `Enter` or `f` | Fetch from selected remote |
| `p` | Push current branch to selected remote (sets upstream) |
| `l` | Pull from selected remote |
| `s` | Sync with selected remote (fetch → integrate → push) |
| `a` | Add remote: prompt for name, then URL |
| `e` | Prompt: new fetch URL for selected remote; submit with `Enter` |
| `n` | Prompt: rename selected remote |
| `r` | Remove selected remote (asks `y`/`n`; local commits are kept) |

Pushing with no remotes shows an error footer. Errors from network/auth appear
in the footer with `✗`; successes show `✓`.

### Stash

| Key | Action |
| --- | --- |
| `s` | Stash tracked changes with default message |
| `m` | Prompt: stash message, then stash tracked changes |
| `v` | View selected stash diff in Diff screen (`Esc` returns) |
| `Enter` or `a` | Apply selected stash (keeps the stash entry) |
| `p` | Pop selected stash (apply and remove) |
| `d` | Drop selected stash (asks `y`/`n`) |

The list is newest-first (`stash@{0}`, …). An empty stash list shows "Stash · 0
saved".

### Recovery

| Key | Action |
| --- | --- |
| `u` | Undo the last commit (asks `y`/`n`), keeping changes staged |
| `Enter` | Restore branch and tracked files to selected reflog entry (asks `y`/`n`; hard reset of tracked files, untracked files kept) |
| `↑`/`↓`, `Home`/`End`, `PgUp`/`PgDn` | Select a reflog entry |

After an undo, the newest reflog entry is the undo itself; the pre-undo commit
is the next entry. Restoring a prior state is confirmed before anything
changes.

### Settings

| Key | Action |
| --- | --- |
| `Enter` | Toggle a boolean, cycle `ui.theme` (`dark → light → plain → dark`) or `workflow.default_pull_strategy` (`ff-only → merge → rebase → ff-only`), or open a text prompt for string settings |
| `↑`/`↓` | Choose a setting |

Editable settings shown: `ui.theme`, `ui.mouse`, `ui.animations`,
`ui.dashboard_on_start`, `workflow.default_pull_strategy`,
`workflow.confirm_destructive_actions`, `workflow.automatic_recovery`,
`workflow.run_hooks`, `core.default_branch`, `core.editor`, `user.name`,
`user.email`, `commit.gpgsign`.

kit settings are written to the repository's `.kit/config.toml`; Git settings
(`user.name`, `user.email`, `commit.gpgsign`) are written to `.git/config`.
Prompts validate: an empty `core.default_branch` (or invalid branch name) shows
"This setting cannot be empty." / validation error and leaves the value
unchanged. `Esc` cancels a prompt.

### Help

- Scrollable key and concept reference, opened with `?`.
- `Esc` returns to the screen you were on before opening Help.
- Lists all global shortcuts, navigation, per-screen keys, safety rules, and
  where to find command-line help.
