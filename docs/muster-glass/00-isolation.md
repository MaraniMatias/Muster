# 00 · Worktree and test-data isolation

[Guide](README.md) · [Next: roadmap](01-roadmap.md)

## Verify the checkout before each change

The implementation checkout has already been created. Local paths below describe the originating machine. On another machine locate the matching branch with `git worktree list` rather than assuming this directory exists.

```sh
git -C /Users/matiasmarani/Trabajo/Marvis worktree list
cd /Users/matiasmarani/Trabajo/Marvis/.worktrees/feat-muster-glass
git rev-parse --show-toplevel
git branch --show-current
git rev-parse HEAD
git status --short --branch --untracked-files=all
```

Expect the top level to end in `/.worktrees/feat-muster-glass` and the branch to be `feat/muster-glass`. The initial HEAD is `87c881e`; record subsequent revisions. The guide and images start as **uncommitted files** here. A new checkout of the branch cannot see them until a human authorizes a commit. Do not remove this worktree, clean it, stash or switch branches to get a clean status. Preserve unrelated changes; keep edits, builds and review inside this worktree. Check the main tree's status separately. Parent ignores for `.worktrees/` are intentional.

## What a Git worktree does not isolate

| Resource | Hazard | Operational boundary |
| --- | --- | --- |
| Git common directory | Refs, object store, configuration and local excludes are shared. The app can discover sibling worktrees. | Never exercise worktree creation, archiving or removal on the product repository. A second worktree of the same test source is not a substitute for an independent test repo. |
| Profile | [Workspace](../../core/src/navigation/persistence.rs), [window](../../core/src/window.rs), [settings](../../core/src/settings.rs) and [review rounds](../../core/src/opencode/rounds.rs) can all survive a restart. | Use a dedicated OS account or disposable VM with a separate home and no mounted user profile. Never point an experimental binary at real state. |
| Checkout files | Editor save and review export can write files; workdir-local reviews can live under `.muster/reviews/`. | Use invented fixtures in an independent repository, including a nested checkout and a second root. No linked or symlinked personal folders. |
| Shell and integrations | Shell startup, credentials, agent sessions, service files, Git hooks, clipboard and an existing instance can escape a superficial test boundary. | No synced clipboard, personal tokens, SSH agent, remote repositories or live endpoints. Use benign fixtures. Real Pi or OpenCode requires a separately authorized test account; otherwise mark that case unrun. |
| Binary identity | Bundle ID and executable name match the installed app. A launcher can select an existing instance. | Use the exact binary by path inside the isolated environment. Record PID/path and revision. Never install over the original, change the login environment, or run a release script. |

Do not assume a `MUSTER_HOME` flag or a different current directory redirects state. The directory argument selects the working folder. It does not replace directory discovery, shell behavior or OS identity. A temporary `HOME` alone is insufficient evidence of isolation.

### Running next to the installed application

For interactive UI testing use `target/glass-lab/release/Muster --dev /absolute/path/to/fixture`.
Look for **DEV** before making changes. The Dev lock, workspace, sessions,
settings, window geometry, logs, cached exports and delivery records use
`~/.muster-dev`; checkout exports use `.muster-dev/reviews/`. Reopening
with the flag restores this profile. No production profile is imported.
This isolates Muster state, not the working files, processes, credentials
or external services. The G00 runbook still applies to tests requiring
full account isolation.

## G00 runbook

1. Prepare the separate account/VM. Confirm its effective home, Git roots, shell startup files, services and profile paths. Check the OS user can access only fixture data. If that cannot be guaranteed, stop at source review and isolated headless tests.
2. In that environment provide the exact source revision plus the intended changes, without user data. When a second checkout cannot see uncommitted work, explicitly verify the file list/diff rather than assuming the branch name includes it. Use distinct build directories for baseline and candidate. Record any Cargo target override, OS, display scale, active backend, theme and font sizes.
3. Use the same pinned compiler and dependency lock for both builds. In a shell rooted at the intended source, after checking tool versions:

```sh
rustup run 1.100.1 cargo --version
rustup run 1.100.1 rustc --version
rustup run 1.100.1 cargo build --locked -p muster --bin Muster --target-dir target/glass-lab
```

4. Both version commands must identify 1.100.1. After verifying the output path, launch `target/glass-lab/debug/Muster` with the **absolute fixture directory** as its argument from the isolated account. Check the binary path of the new process. Do not launch by app name. The debug binary does not establish bundle behavior. If bundle testing is authorized later, use an unused output directory in the lab and the intended bundle entry point. Do not use the installer.
5. Before and after each run inventory only the lab profile and fixture status. Verify the opened checkout and stored window are the intended ones. Close the lab app normally, relaunch that exact binary and confirm only fixture data returns. Capture [baseline cases](11-validation.md) before changing UI code.
6. Use a fresh independent fixture/profile for runs that intentionally change data. Never seed it with the user's settings, sessions, reviews or real diffs. A bad-file test means a synthetic bad file created in a disposable fixture, never corruption of an existing file.

## Stop and recovery

If the wrong workspace opens, do not edit, send, save, confirm an operation or accept a reset. Identify the running process; report the environment and any observed writes. Do not delete state to recover. If a candidate regresses, keep its worktree and evidence. Close that candidate safely and use the unchanged build **with its own profile**. A Graphite fallback addresses rendering only, not data damage. No reset, branch deletion, install, merge or publication is part of this plan.
