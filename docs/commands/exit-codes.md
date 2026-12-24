# Exit codes and scripting contract

kit uses stable exit codes so scripts can distinguish user errors, conflicts,
authentication failures, and safety refusals without parsing prose.

## Exit codes

| Code | `kind` in JSON | Meaning | Typical cause |
| --- | --- | --- | --- |
| 0 | — | Success | Command completed (including "nothing to do" cases such as already up to date) |
| 1 | `generic` | Generic error | Unexpected I/O or internal failure not covered below |
| 2 | `usage` | Usage error | Unknown flag/argument, missing required argument, invalid setting value, conflicting options (`--continue` with `--abort`), invalid `--color`, unknown completion shell |
| 3 | `not_repository` | Not inside a repository | Running a repository command outside a Git repository or bare repo when a worktree is required |
| 4 | `conflict` | Conflict / unfinished operation | Merge, rebase, cherry-pick or revert paused on conflicts; committing with unresolved conflicts; continuing when nothing is in progress may also be a usage or not-found error depending on the command |
| 5 | `auth` | Authentication failed | Rejected credentials/token, missing credential helper/token, untrusted TLS certificate, all SSH keys rejected |
| 6 | `network` | Network or transport error | DNS/connect/timeout failures, remote hung up, malformed remote response, missing local remote |
| 7 | `integrity` | Repository integrity error | Corrupt objects/refs or repository state that cannot be read safely |
| 8 | `safety` | Safety refusal | Unconfirmed destructive action without a terminal or `--yes`, non-fast-forward push, `pull`/`sync` of diverged history under `ff-only`, dirty worktree would be overwritten, failing pre-commit/pre-merge-commit/pre-push hook, missing commit identity |
| 9 | `not_found` | Not found | Unknown path, branch, tag, commit/revision, remote, stash, worktree, config key, or help topic |
| 10 | `unsupported` | Unsupported operation | Request understood but not implemented in 1.0.0 (for example signing a merge commit); see [compatibility.md](../compatibility.md) |
| 130 | `cancelled` | Cancelled by user | Interactive confirmation answered `n`/empty, or an operation reported as cancelled |

Notes:

- An interactive `y` proceeds; anything else declines with exit 130 and no
  changes. In non-interactive contexts (stdin or stderr not a terminal),
  confirmation-required commands without `--yes` fail with exit 8 and a
  "Nothing was changed" message.
- "Already up to date" and "Nothing to restore" are success (0), not errors.
- Some commands may use exit 2 where an operation is not in progress and some
  validation paths may use exit 8 for identity/configuration issues; rely on
  the combination of code and JSON `kind`/`message` when exact classification
  matters.
- `--yes` skips confirmation for commands that accept it. It never makes
  `push` force or `pull` rewrite history.

## JSON output

`--json` is a global flag. Normal results are printed to **stdout** as valid
JSON. Errors under `--json` are printed to **stderr** as a single JSON object,
leaving stdout empty:

```json
{
  "ok": false,
  "error": {
    "kind": "safety",
    "exit_code": 8,
    "message": "This action needs confirmation: ...",
    "changed": "Nothing was changed.",
    "hints": ["Re-run the command with --yes if you are sure."],
    "detail": "optional technical detail shown with --verbose"
  }
}
```

Fields such as `changed`, `hints`, and `detail` are omitted or empty when not
applicable. Under `--quiet`, normal output is suppressed; errors are still
reported on stderr.

Commands with documented `--json` support include:

- `status` / `inspect`
- `log` / `history`
- `branch` (list/create/delete/rename paths)
- `remote` (list/show/add/set-url/rename/remove)
- `diff` (including `--staged`)
- `show`
- `compare`
- `stash` (push/list/show/apply/pop/drop)
- `tag` (list/create/show/delete)
- `recover`
- `worktree`
- `ignore`
- `config`
- `doctor`
- `version`

Other commands accept `--json` too where implemented (for example `init`,
`add`, `unstage`, `commit`, `fetch`, `pull`, `push`, `sync`, `merge`,
`switch`, `restore`, `undo`, `revert`, `cherry-pick`, `rebase`), but their JSON
shapes are command-specific and not guaranteed as a long-term stable external
schema beyond 1.x additive changes. The exit-code and error-envelope contract
above is the stable scripting interface.

## Exit-code example

```sh
if kit status --json >status.json 2>error.json; then
  jq . status.json
else
  code=$?
  case $code in
    3) echo "Run this inside a repository" ;;
    5) echo "Check credentials or host keys" ;;
    8) echo "Safety refusal: review the message before retrying" ;;
    *) jq . error.json ;;
  esac
fi
```

## Color and verbosity

- `--color auto` (default): color only when stdout is a terminal, `NO_COLOR`
  is unset, and `TERM` is not `dumb`.
- `--color always` / `--color never` force or disable styling.
- `-q`/`--quiet`: suppress normal output.
- `-v`/`--verbose`: show additional detail; `-vv` includes technical error
  detail where available.
