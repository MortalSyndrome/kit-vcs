# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| 1.x | Yes |
| < 1.0 | No |

## Reporting a vulnerability

Please **do not open a public issue** for security problems.

Report vulnerabilities privately through
[GitHub Security Advisories](https://github.com/MortalSyndrome/kit-vcs/security/advisories/new).
Include:

- a description of the issue and its impact,
- steps to reproduce or a proof of concept,
- affected version and platform,
- any suggested mitigation.

You can expect an initial acknowledgement within a few days. Please give us a
reasonable amount of time to investigate and release a fix before public
disclosure.

## Scope and security model

kit stores ordinary Git repositories and uses **libgit2** for repository and
transport operations. Areas of particular interest include:

- unsafe use of paths, symlinks, or worktree paths,
- command or argument injection through configured editors, hooks, remotes,
  URLs, or filenames,
- credential or token disclosure in output, configuration, or logs,
- certificate or SSH host-key verification bypasses,
- destructive operations that proceed without the required confirmation,
- corruption or data loss during interrupted operations.

Credentials are read from existing Git credential helpers, `KIT_TOKEN` /
`GIT_TOKEN` / `GITHUB_TOKEN`, SSH agents, and key files. kit never writes
passwords or tokens to its own configuration. Never include real credentials
or private keys in a report; use redacted examples.
