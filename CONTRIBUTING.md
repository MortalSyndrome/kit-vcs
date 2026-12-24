# Contributing to kit

Thanks for helping make kit better! Contributions of all sizes are welcome:
bug reports, documentation fixes, tests, and focused features.

## Ground rules

- Be kind and follow our [Code of Conduct](CODE_OF_CONDUCT.md).
- Search existing issues and pull requests before opening a new one.
- Keep changes focused. One logical change per pull request is easiest to
  review.
- Never include real credentials, tokens, private keys, or personal repository
  contents in issues, tests, or commits.
- Security issues must be reported privately as described in
  [SECURITY.md](SECURITY.md).

## Development setup

Requirements are listed in [docs/install.md](docs/install.md). In short, on
Linux you need Rust 1.80+, a C toolchain, `pkg-config`, and the system
`libgit2`, `libssh2`, and OpenSSL development packages. `git` is required only
for the test-suite (as an interoperability oracle and for `git http-backend`).

```sh
git clone https://github.com/MortalSyndrome/kit-vcs.git
cd kit-vcs
cargo check --workspace
cargo test --workspace
cargo build --release
```

The first build may compile a vendored libgit2 if your system library is not
in the supported range. On Arch/Artix the packages are typically:

```sh
sudo pacman -S --needed base-devel pkgconf libgit2 libssh2 openssl
```

## Testing

Run the complete suite before opening a pull request:

```sh
cargo test --workspace
```

The suite contains 55 tests as of 1.0.0:

- CLI and interoperability tests with real Git repositories,
- branch, merge, rebase, cherry-pick, revert, stash, tag, worktree, hook,
  ignore, config, and recovery tests,
- Ratatui `TestBackend` dashboard tests,
- real local network tests for HTTPS (TLS smart-HTTP) and SSH (`sshd`), which
  print a skip notice instead of failing if their external tools are missing,
- `kit-core` unit tests.

Tests isolate `HOME` and XDG directories and never modify your real Git
configuration or repositories. When adding a test:

- Prefer real repositories and assert observable behavior and exit codes.
- Use the real `git` binary as an oracle rather than reimplementing Git logic
  in tests.
- Keep network tests local and self-contained; do not contact external hosts.
- Add regression coverage together with each bug fix.

## Coding guidelines

- Use repository operations through **libgit2** (`git2`). Production code must
  not shell out to `git`; external programs such as `gpg`, editors, and user
  hooks are the documented exceptions.
- Match the surrounding style, naming, and error handling. Use `KitError` with
  friendly `message`, `changed`, `detail`, and `hints` where appropriate.
- Return the documented exit codes in `docs/commands/exit-codes.md`.
- Do not weaken safety defaults: never force-push, never silently discard
  uncommitted work, and require confirmation for destructive actions.
- Update `docs/`, `README.md`, and `CHANGELOG.md` when user-facing behavior or
  flags change.
- Keep `docs/compatibility.md` honest: document limitations and untested
  behavior rather than implying full Git parity.

## Submitting changes

1. Fork the repository or create a topic branch.
2. Make your change with tests and documentation.
3. Run `cargo check --workspace` and `cargo test --workspace`.
4. Open a pull request using the template and describe what changed and how it
   was verified.

By contributing, you agree that your contributions are licensed under the
repository's dual **MIT OR Apache-2.0** license.
