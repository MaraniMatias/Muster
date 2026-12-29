**Viewed** now marks the revision you saw, even when Git is refreshing the diff. If the incoming revision differs, Muster clears the mark. Files stay open if their revision cannot be identified.

Background checks keep their place across refreshes. For folded files, Muster checks the revision without building the displayed patch or decoding images.

Workspace storage is unchanged from 1.13.1. If you saved a workspace in 1.13.0, keep a backup and read the [1.13.1 upgrade notes](https://github.com/MaraniMatias/Muster/releases/tag/v1.13.1) before updating.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.13.2/Muster_1.13.2_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.13.2/Muster_1.13.2_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.13.2/muster_1.13.2_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.13.2/muster_1.13.2_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.13.2_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.13.2/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.13.2/SOURCE_SHA) identifies the source commit.
