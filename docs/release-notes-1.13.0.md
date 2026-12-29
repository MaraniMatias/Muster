Mark a file as **Viewed** in All changes to fold its diff. Opening it again keeps the check. Unchecking it expands the file. Muster remembers marks by worktree and comparison and clears them when the diff changes. This does not stage files or change review notes.

**Upgrade:** Back up `~/.muster/native-workspace.json` before upgrading. The workspace now requires `viewedDiffs`. Muster refuses earlier workspace files without overwriting or migrating them. Move the old file aside to start with an empty workspace.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.13.0/Muster_1.13.0_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.13.0/Muster_1.13.0_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.13.0/muster_1.13.0_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.13.0/muster_1.13.0_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.13.0_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.13.0/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.13.0/SOURCE_SHA) identifies the source commit.
