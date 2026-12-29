Switch from **Workspaces** to **Open** to see only worktrees and folders with open terminals, files or diffs. The count includes items in folded groups. Each view keeps its own scroll position and folds while the window is open.

In **Settings → Appearance → Open items layout**, choose **Tree** (default) or **Compact** to show the repository and worktree on one line. Both layouts keep **New terminal** below each available group. Muster remembers your view and layout between launches.

Workspace storage is unchanged from 1.13.1. If you saved a workspace in 1.13.0, keep a backup and read the [1.13.1 upgrade notes](https://github.com/MaraniMatias/Muster/releases/tag/v1.13.1) before updating.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.14.0/Muster_1.14.0_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.14.0/Muster_1.14.0_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.14.0/muster_1.14.0_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.14.0/muster_1.14.0_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.14.0_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.14.0/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.14.0/SOURCE_SHA) identifies the source commit.
