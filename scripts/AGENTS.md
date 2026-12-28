# Automation and releases

Run the affected Node suite first, e.g. `node --test scripts/release.test.mjs`.
`scripts/release.sh check` runs formatting, Clippy, workspace tests, Node
suites and the Rust audit. It does not publish. For audit changes also read
[vendor/AGENTS.md](../vendor/AGENTS.md).

## Release work

1. Read [release safety](../docs/release-safety.md) before preparation.
   Distinguish a local build, validation and an explicit publication request.
   Check the workflow, finalizer, tests, README and release notes together.
2. Validate the exact release commit on all three targets. Inspect the retained
   artifact. From macOS use Docker for Linux checks and record architecture.
   - macOS 15+ Apple Silicon only: arm64 DMG and ZIP. Keep tests rejecting
     Intel Mach-O binaries.
   - Ubuntu 24.04: amd64 and arm64 DEBs. Neither replaces the other.
3. For releases after v1.12.3, [manual desktop checks](../docs/native-validation.md)
   are optional. Report whether they ran. Stop on failed required checks.
4. When publication was requested and required checks pass, proceed without
   asking again. Verify the GitHub tag, downloads, notes and Latest status.
   A stable release must be Latest; a candidate must leave the previous stable
   release as Latest. Return the public URL. Green CI alone is not publication.
