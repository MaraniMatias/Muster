Muster 1.12.4 fixes the height of the terminal's and the editor's rows. A row now holds the ink of every glyph the grid draws, so a Nerd Font icon no longer reaches into the line above it and the text sits on the row's own baseline.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.12.4/Muster_1.12.4_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.12.4/Muster_1.12.4_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.4/muster_1.12.4_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.4/muster_1.12.4_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.12.4_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.12.4/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.12.4/SOURCE_SHA) identifies the source commit.
