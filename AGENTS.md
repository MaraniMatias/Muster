# Muster · agent guide

Muster is a native Rust desktop app. Start here, then read only the guides
for the areas you touch. Paths and commands are relative to the workspace root.

| Task | Read before editing |
| --- | --- |
| GPUI, keyboard, window lifecycle, VT parser and grid | [app/AGENTS.md](app/AGENTS.md) |
| PTY, Git, persistence, services that need no window | [core/AGENTS.md](core/AGENTS.md) |
| Scripts, CI, packaging or any release | [scripts/AGENTS.md](scripts/AGENTS.md) |
| Vendored patches, path dependencies or audit pins | [vendor/AGENTS.md](vendor/AGENTS.md) |

Read [coding rules](docs/rules.md) before writing code, the relevant
[product contract](docs/product.md) before changing visible behavior and
[decisions](docs/decisions.md) before reversing a design choice. Use their indexes.
Keep code, comments and technical artifacts in English.

## Scope and handoff

- Check branch, worktree and local changes first. Preserve unrelated work.
  Investigations and proposals are read-only unless implementation is requested.
- Identify what changes and what must stay intact. Resolve routine details;
  ask only when ambiguity affects scope, behavior or permissions.
- Handle narrow tasks directly. For independent work, give each agent a bounded
  question or file set, applicable guides, write permissions and a stop condition.
  Do not repeat its investigation. Verify the result against the request and diff.
- Reuse checks for unchanged inputs. When budget runs low, finish the smallest
  verifiable step and record what passed, what remains and the next action.
- Review the full diff and untracked files. Report outcomes, checks and gaps.
  A headless test cannot establish native interaction parity.

## Boundaries

- No stash or force-push. Get explicit approval for destructive operations,
  file deletions, public symbol renames, staging, commits and pushes.
- Version changes, release preparation, tags and publication require an explicit
  request. A feature or storage change does not authorize a version bump.
  A GitHub publication request covers staging, committing and pushing only the
  reviewed release changes. Verify remote and branch first.
- Keep the workspace store strict and unversioned. Refuse unreadable files by
  name; never overwrite them or add migrations or compatibility readers.
- The audit rejects unpinned non-workspace path packages. Editing a pinned
  crate invalidates its hash.

## Rust verification

Use the toolchain in `rust-toolchain.toml` explicitly, never a PATH override.
Confirm both versions report 1.100.1. Start with a focused regression test,
then run the workspace checks for Rust changes:

```sh
rustup run 1.100.1 rustc --version
rustup run 1.100.1 cargo --version
rustup run 1.100.1 cargo fmt --all --check
rustup run 1.100.1 cargo clippy --locked --workspace --all-targets -- -D warnings
rustup run 1.100.1 cargo test --locked --workspace
```
