Muster 1.12.5 restores compact rows in the terminal and editor. At the default 13 px font size, terminal rows are 16 px tall instead of 17 px.

Vertical guides and change markers in terminal apps such as Neovim now meet at the edges of each row. Powerline separators follow the cell boundaries, and oversized Nerd Font icons fit inside their own cells without changing the spacing of nearby text. Diff view spacing is unchanged.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.12.5/Muster_1.12.5_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.12.5/Muster_1.12.5_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.5/muster_1.12.5_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.12.5/muster_1.12.5_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.12.5_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.12.5/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.12.5/SOURCE_SHA) identifies the source commit.
