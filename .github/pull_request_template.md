## Summary

<!-- What does this pull request change and why? -->

## Related issues

<!-- Closes #... or relates to #... -->

## Type of change

- [ ] Bug fix
- [ ] New feature
- [ ] Documentation
- [ ] Tests / CI / maintenance
- [ ] Breaking change (explain below)

## How was it verified?

- [ ] `cargo check --workspace --all-targets`
- [ ] `cargo test --workspace`
- [ ] `cargo build --release`
- [ ] Manual check (describe commands)

## Checklist

- [ ] I added or updated tests for behavior changes.
- [ ] I updated user-facing docs/help and `docs/compatibility.md` where needed.
- [ ] I did not weaken safety defaults (force-push, silent data loss, or unconfirmed destructive actions).
- [ ] Production code does not shell out to `git`; repository operations use libgit2.
- [ ] No credentials, tokens, private keys, or sensitive repository data are included.
- [ ] I agree my contribution is licensed under MIT OR Apache-2.0.
