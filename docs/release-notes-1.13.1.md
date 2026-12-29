Muster 1.13.1 restores the 1.12.6 workspace format. **Viewed** marks now live in `~/.muster/viewed-diffs.json`. If your workspace is still in the 1.12.6 format, you can update directly.

**If you saved a workspace in 1.13.0:** Keep a backup. This release refuses workspace files containing `viewedDiffs` without modifying them. There is no automatic migration. If you have a pre-1.13.0 backup, you can use that copy with Muster closed; it will not contain changes made since the backup.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.13.1/Muster_1.13.1_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.13.1/Muster_1.13.1_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.13.1/muster_1.13.1_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.13.1/muster_1.13.1_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.13.1_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.13.1/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.13.1/SOURCE_SHA) identifies the source commit.
