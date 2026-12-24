# Install and build kit

kit 1.0.0 is a Rust binary. The primary supported platform is **Linux**
(tested on Artix Linux x86_64, kernel 7.x, rustc 1.100.1), linking against
system libgit2/libssh2/OpenSSL.

## Prerequisites

### Build requirements

- Rust **1.80 or newer** (`Cargo.toml` sets `rust-version = "1.80"`; testing used 1.100.1).
- A C compiler and `pkg-config`.
- `libgit2` development files (tested with **1.9.8**; `git2 = "0.20"`).
- `libssh2` development files (tested with **1.11.1**).
- OpenSSL development files (tested with **4.1.1**).

Package names vary by distribution:

```sh
# Arch / Artix
sudo pacman -S --needed base-devel pkgconf libgit2 libssh2 openssl

# Debian / Ubuntu
sudo apt install build-essential pkg-config libgit2-dev libssh2-1-dev libssl-dev

# Fedora / RHEL-like
sudo dnf install gcc make pkgconf-pkg-config libgit2-devel libssh2-devel openssl-devel
```

The system `git` binary is **not** a runtime dependency of kit itself: kit
performs repository operations through libgit2 and never shells out to `git` in
production code. You will still want `git` installed for:

- Git hooks you write yourself, and interoperability checks.
- Running the test-suite (`git` is the test oracle, and the HTTPS test starts a
  local `git http-backend`).

Optional runtime helpers used only when you choose those features:

- SSH remotes talk to the server through libssh2; the **server** must provide
  `git-upload-pack` / `git-receive-pack` (normally via `git`).
- `gpg` on `PATH` for `kit commit --sign` / `commit.gpgsign`.
- Your editor of choice for commit messages (`nano`, `vim`, `vi`, or
  `core.editor`).
- `ssh-keyscan` (or manual editing) to add a host key to `~/.ssh/known_hosts`
  before using SSH remotes.

## Build from source

```sh
git clone https://github.com/MortalSyndrome/kit-vcs.git
cd kit-vcs
cargo check --workspace --all-targets
cargo test --workspace
cargo build --release
```

Alternatively, install directly with Cargo:

```sh
cargo install --git https://github.com/MortalSyndrome/kit-vcs.git --locked
```

The release binary from a checkout is `target/release/kit`. Install it
somewhere on `PATH`:

```sh
install -Dm755 target/release/kit ~/.local/bin/kit
# or
cargo install --path . --locked
```

Verify the installation:

```sh
kit --version                 # kit 1.0.0
kit help | head -20
kit completions bash >/dev/null
```

## Shell completions

kit prints completion scripts for bash, zsh and fish:

```sh
# bash
mkdir -p ~/.local/share/bash-completion/completions
kit completions bash > ~/.local/share/bash-completion/completions/kit

# zsh
mkdir -p ~/.zfunc
kit completions zsh > ~/.zfunc/_kit
# add ~/.zfunc to fpath and run compinit in ~/.zshrc

# fish
mkdir -p ~/.config/fish/completions
kit completions fish > ~/.config/fish/completions/kit.fish
```

The completion scripts complete command names and global flags. They are
intentionally small; per-command option completion is not generated.

## Editor setup

When you run `kit commit` or an annotated `kit tag -a` without `-m`, kit opens
an editor. It chooses the first available command from:

1. `core.editor` in kit config / `KIT_EDITOR`
2. Git's `core.editor`
3. `$VISUAL`
4. `$EDITOR`
5. `nano`, `vim`, `vi`, `notepad`

Set one explicitly if needed:

```sh
kit config set --global core.editor "nano"
# or for one repository:
kit config set core.editor "code --wait"
```

If no editor can be started, kit fails safely without committing and tells you
how to set one or pass `-m`.

## Identities and signing

Commit author identity comes from Git configuration, which kit reads and writes
through libgit2:

```sh
kit config set user.name "Your Name"
kit config set user.email "you@example.com"
# global:
kit config set --global user.name "Your Name"
kit config set --global user.email "you@example.com"
```

For signed commits, configure a signing key and either pass `--sign` or set
`commit.gpgsign true`:

```sh
kit config set --global user.signingkey <KEY-ID>
kit config set --global commit.gpgsign true
kit commit --sign -m "Signed commit"     # per-commit override
kit commit --no-sign -m "Unsigned"       # disable for one commit
```

Signing runs `gpg`, so it requires a working GPG setup outside kit.

## Remote authentication setup

### HTTPS

kit uses Git credential helpers, then environment tokens:

```sh
git config --global credential.helper manager   # or osxkeychain / libsecret / store
gh auth login                                   # configures a helper for GitHub
# or for one command/CI:
KIT_TOKEN=<token> kit clone https://github.com/you/private.git
```

Recognized token variables: `KIT_TOKEN`, `GIT_TOKEN`, `GITHUB_TOKEN`. Tokens are
sent through libgit2's credential callback and are never written to kit config
or logs. Certificate verification is always on; trust a private CA through the
normal OpenSSL trust store (`SSL_CERT_FILE` / `SSL_CERT_DIR`) or Git's
`http.sslCAInfo`.

### SSH

Host keys are verified against `~/.ssh/known_hosts`. Add a new host first using
your normal SSH tooling, for example:

```sh
ssh-keyscan github.com >> ~/.ssh/known_hosts
```

kit tries, once each per connection:

1. `KIT_SSH_KEY` if set (path to a private key; optional passphrase from
   `KIT_SSH_KEY_PASSPHRASE`).
2. The SSH agent when `SSH_AUTH_SOCK` is set (`ssh-add ~/.ssh/id_ed25519`).
3. `~/.ssh/id_ed25519`, `~/.ssh/id_ecdsa`, `~/.ssh/id_rsa`.

If the server rejects every key, kit exits with code **5** (authentication
failed) and an explanation. It does not loop on a rejected credential, and it
does not accept unknown host keys silently.

## Tests

```sh
cargo test --workspace
```

The suite uses temporary repositories with an isolated `HOME`; it never touches
your real `~/.gitconfig` or your repositories.

- 47 integration tests plus 8 `kit-core` unit tests (55 total).
- Real `git` is used as an independent oracle for round-trip and `git fsck`
  checks.
- `tests/real_network.rs` starts a local HTTPS smart-HTTP server (requires
  `python3`, `openssl`, `git-http-backend`) and a local OpenSSH `sshd`
  (requires `sshd`, `ssh-keygen`, `ssh-keyscan`). If a tool is unavailable,
  the test prints a skip notice and passes without claiming the check ran.
- `tests/tui.rs` drives the dashboard through `ratatui::backend::TestBackend`.
- No test sends credentials or pushes to external repositories.

## Release build

```sh
cargo build --release
./target/release/kit --version
```

The release profile uses `opt-level = 3`, thin LTO, 4 codegen units and symbol
stripping. See [compatibility.md](compatibility.md) for the verification
record.

## Troubleshooting

- **`pkg-config` cannot find libgit2/libssh2**: install the `-dev`/`-devel`
  packages listed above and confirm `pkg-config --modversion libgit2`.
- **`No usable SSH key accepted`**: load a key into `ssh-agent` or set
  `KIT_SSH_KEY`; check the key is authorized on the server.
- **`invalid or unknown remote ssh hostkey` / certificate error**: add the host
  key to `~/.ssh/known_hosts`, or trust your CA for HTTPS.
- **Dashboard looks wrong**: check `kit config get ui.theme` (`dark`, `light`,
  `plain`) and ensure the terminal is at least 30 columns × 8 rows. kit restores
  the terminal on normal exit.
