Muster 1.12.0 makes it easier to switch between terminals, edit several files at once and review changes without losing your place.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/Muster_1.12.0_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/Muster_1.12.0_arm64.zip) |
| macOS 15 or later | Intel | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/Muster_1.12.0_macOS_x86_64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/Muster_1.12.0_x86_64.zip) |
| Ubuntu 24.04 | Intel / AMD 64-bit | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/muster_1.12.0_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/muster_1.12.0_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.12.0_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## What's new

- **Workspaces:** A folder outside Git now appears once, with its path and sessions together. Use **+** beside Workspaces to open a directory. **New terminal** stays below the sessions in each folder or worktree. Terminals, files and diffs keep their opening order.
- **Editing:** Browse files in a temporary preview. Double-click or edit to keep one open. Switch between unsaved documents without a prompt. Save All checks each original file before writing.
- **Review:** Select line ranges, collapse drafts and propose replacements. Copy and Markdown export recheck excerpts against the selected Git comparison, even for files you haven't opened.
- **Appearance:** Meet Summit, the new amber M icon. Scrollbars are thinner and less prominent. Glass panels respect reduced transparency and contrast preferences. You can adjust interface text independently of terminal and editor text.
- **Terminal and files:** Improved focus, pasted text handling, image cleanup, link detection, file search, table parsing and Pi status updates.

## Linux security fix

Muster now ignores unknown D-Bus header fields and flag bits instead of losing the connection. This addresses [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html) with zbus 6.9.0 and a verified backport for dependencies that still require zbus 5.

## Before upgrading

Save your edits before quitting: unsaved document drafts live in memory only. The review service integration has been removed. If Settings reports an unsupported `terminal.followWorktree` value, back up the file, choose `"cd"` or `"off"` and restart. Existing files are not migrated. [Manual recovery instructions](https://github.com/MaraniMatias/Muster/blob/v1.12.0/docs/product.md#recovering-an-unsupported-follow-mode)

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.12.0/SOURCE_SHA) identifies the source commit.

[Full changelog: v1.10.1 → v1.12.0](https://github.com/MaraniMatias/Muster/compare/v1.10.1...v1.12.0)
