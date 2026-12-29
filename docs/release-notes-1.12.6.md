Muster 1.12.6 adds visual image review to the diff view. Added and deleted images open in place; modified images appear side by side with their previous and current versions, format, dimensions and file size. Transparent pixels sit on the same checkerboard used by the document reader.

Zoom both versions together, switch to Fit or 100%, drag to pan, or open the comparison in full screen. Escape closes the full-screen view and returns to the diff. Inactive workdirs and worktrees are dimmed in the sidebar until the pointer reaches them, and panel row highlights are square.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.12.6/Muster_1.12.6_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.12.6/Muster_1.12.6_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.6/muster_1.12.6_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.6/muster_1.12.6_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.12.6_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.12.6/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.12.6/SOURCE_SHA) identifies the source commit.
