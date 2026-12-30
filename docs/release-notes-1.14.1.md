In **Settings → Interface → Appearance**, select **Automatic**, **Glass** or **Graphite** directly on the preview cards with the mouse or keyboard. The duplicate mode picker is gone.

Updated `zbus` and `zvariant` to fix D-Bus denial-of-service vulnerabilities (RUSTSEC-2026-0740 and RUSTSEC-2026-0741).

Workspace storage is unchanged from 1.13.1. If you saved a workspace in 1.13.0, keep a backup and read the [1.13.1 upgrade notes](https://github.com/MaraniMatias/Muster/releases/tag/v1.13.1) before updating.

## Downloads

| System | Processor | Installer | Archive |
| --- | --- | --- | --- |
| macOS 15 or later | Apple Silicon | [DMG](https://github.com/MaraniMatias/Muster/releases/download/v1.14.1/Muster_1.14.1_macOS_arm64.dmg) | [ZIP](https://github.com/MaraniMatias/Muster/releases/download/v1.14.1/Muster_1.14.1_arm64.zip) |
| Ubuntu 24.04 | x86_64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.14.1/muster_1.14.1_amd64.deb) | — |
| Ubuntu 24.04 | ARM64 | [DEB](https://github.com/MaraniMatias/Muster/releases/download/v1.14.1/muster_1.14.1_arm64.deb) | — |

**macOS:** Open the DMG and follow the included instructions. The app is ad-hoc signed, not notarized.

**Ubuntu:** From your download directory, run `sudo apt install ./muster_1.14.1_amd64.deb` or use the ARM64 filename. A working Vulkan driver is required.

## Verify your download

Download [SHA256SUMS](https://github.com/MaraniMatias/Muster/releases/download/v1.14.1/SHA256SUMS) and compare the entry for your installer with `shasum -a 256 <filename>` on macOS or `sha256sum <filename>` on Ubuntu. [SOURCE_SHA](https://github.com/MaraniMatias/Muster/releases/download/v1.14.1/SOURCE_SHA) identifies the source commit.