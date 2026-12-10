# Native release safety

## Supported targets

- macOS 15+, Apple Silicon: ad-hoc signed `.app` in a versioned DMG and ZIP, not notarized.
- macOS 15+, Intel: the same formats, built on an Intel runner.
- Ubuntu 24.04, x86_64 and arm64: `.deb`. No AppImage promise yet.

Every target is built on a runner of its own architecture, so the binary inside
a package is the one that runner's toolchain made. A package that names one
architecture and carries the other's installs and then refuses to start, so the
finalization step refuses to publish one.

The macOS floor is one decision in three places: `LSMinimumSystemVersion 15.0`
in the bundle's `Info.plist`, `MACOSX_DEPLOYMENT_TARGET` forced to 15.0 in
`.cargo/config.toml`, and the minimum macOS version the packaged binary states
in its own Mach-O load commands. All three are the same version rather than a
range: the floor is what this build claims to need, so a binary stating an
older one is refused as much as one stating a newer one.

Existing native candidates may contain only macOS; this workflow adds the Linux
package to future releases. It never changes an existing release or version.

## Local checks

Use Rust/rustup 1.100.1 and Node 22. On Ubuntu install:

```sh
sudo apt-get update
sudo apt-get install -y libvulkan-dev libx11-dev libxcb1-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libfreetype6-dev libfontconfig1-dev dpkg-dev zip unzip \
  build-essential
scripts/release.sh build
scripts/package-linux-deb.sh
```

`build-essential` is the C compiler: the tree-sitter grammars are C sources,
and the crate that builds them says so with `cc`.

`release.sh check` runs fmt, clippy, workspace tests, release-script tests and the
RustSec audit. `build` adds the locked release build. On macOS, `release` also
assembles `dist/Muster.app` and `dist/Muster_<version>_macOS_<arch>.dmg`;
these local commands never tag or publish. To package an existing bundle, run
`scripts/package-macos-dmg.sh`. The DMG contains the app, an Applications link,
installation instructions and `Install Muster.command`. The installer asks for
trust before copying to `/Applications` and removing quarantine from that copy;
it refuses to overwrite an existing app and never disables Gatekeeper globally.
The script itself can be blocked by Gatekeeper: the included instructions also
show how to invoke it explicitly through Bash or install manually.

DMG packaging uses native `hdiutil` with HFS+ and verifies, mounts read-only,
compares the shipped app and installer against staging, and verifies the app's
signature before accepting the image. The macOS release-script test exercises
real image creation/mounting and installation in an isolated temporary folder.

The package derives shared-library dependencies from the ELF with
`dpkg-shlibdeps`. Git, `xdg-utils` and the dynamically loaded Vulkan loader are
explicit runtime dependencies. An appropriate Vulkan driver must be available on
the desktop. A Cargo version such as `1.0.0-rc.3` becomes Debian `1.0.0~rc.3`,
which upgrades correctly to `1.0.0` without implying that final release is approved.
Finalization keeps `-rc.3` in the public download filename because GitHub rewrites
`~` in asset names; checksums refer to the public filenames, not the intermediate
Debian package filename. The package bytes and internal version are unchanged.

## Validate without publishing

`.github/workflows/linux-release.yml` is named **Native release**. After the new
workflow has been merged to the default branch, it can also be dispatched using
an implementation branch as `--ref` for validation. All jobs build the exact
40-character commit SHA requested, not a moving branch tip.

```sh
gh workflow run linux-release.yml --ref main \
  -f sha=<full-commit-sha> -f mode=validate
```

All four targets run the checks and create their bundles. Linux installs and
launches the `.deb` in a fresh Ubuntu 24.04 container of its own architecture,
with no development libraries, as an
unprivileged user with an isolated HOME. Xvfb and Mesa lavapipe provide the test
display and software Vulkan driver. The bounded check requires an application
window and a process that remains alive; it is **not** a pixel-render or full
interaction test. The ordinary pull-request CI exercises Linux packaging and
this runtime check too, before this manual workflow is available on `main`.

A read-only finalization job checks source SHA, exact file lists, checksums,
Debian version/architecture/payload and macOS bundle version/architecture, for
each target in its own directory: a `.deb` that names an architecture its ELF
does not have is refused, and a bundle whose Mach-O is the other architecture
is refused. It also reads the minimum macOS version out of each packaged
binary's own
Mach-O load commands and refuses a bundle that declares a floor other than
15.0, a binary that states no floor, a binary that states a floor other than
15.0 -- older or newer -- and a binary whose own load commands disagree about
it. It retains one `native-release-<sha>` artifact with the two `.deb`
packages, two ZIPs, two DMGs, `SHA256SUMS` and `SOURCE_SHA`. Both macOS formats
have their checksums and source SHA checked at finalization; bundle metadata is
read from the ZIP, while the DMG's mounted contents were checked on its macOS
runner. Validation never creates
a tag or release.

Before publishing, inspect that artifact and manually verify real desktop
rendering, terminal input/process shutdown, clipboard and links. Real GPU/IME,
Wayland and broader distribution acceptance are not implied by the Xvfb check.

## Publish

Prepare a new version in `app/Cargo.toml` and `Cargo.lock`, update the changelog,
and merge it to `main`. Do not reuse `v1.0.0-rc.2` or move an existing tag.

```sh
gh workflow run linux-release.yml --ref main \
  -f sha=<full-commit-sha> -f mode=publish -f tag=v1.0.0-rc.3
```

### Cutting the candidate

`scripts/release.sh candidate <version>` is that procedure as one command. It
writes the version into the manifest and the lock file, renames the changelog's
`Unreleased` heading to it, points the README's download block at the new
release, commits that on `main`, pushes it, and dispatches the workflow above
in publish mode with the new commit and the tag. The workflow is what creates
the tag and the GitHub release, so the script never creates either.

```sh
scripts/release.sh candidate 1.0.0-rc.12
scripts/release.sh candidate 1.0.0-rc.12 --dry-run   # prepare, publish nothing
scripts/release.sh publish 1.0.0-rc.12                # publish a prepared tree
```

The command refuses what the workflow refuses, before it touches the tree: a
version that is not `v0.<minor>.<patch>` or `v1.<minor>.<patch>`, the second
with an optional `-rc.<n>`, a dirty tree, a branch that is not `main`, a `main`
that is not the commit `origin/main` points at, a tag that already exists, and
a version the tree already carries. A dry run leaves the tree as the release
would leave it and commits nothing.

`publish` is the last half on its own, for the retry after a build that
failed: it publishes the version the tree already carries, so the tree is left
as the release left it and the run is dispatched again against the same
commit. It refuses a version the manifest and the lock file do not carry, and
a tag that already exists.

After the workflow succeeds, verify the published GitHub release and its assets.
Then remove the local build artifacts and confirm the checkout is clean:

```sh
rm -rf target
git status --short --branch
```

`target/` is generated build output; remove it only after publication is verified.

Publication must be dispatched from `main`, for a commit on `main`, and the new
tag must equal the manifest/lock version. Supported policy is `v0.minor.patch`
or `v1.minor.patch`, the second with an optional `-rc.N`. The final `v1.0.0`
was a deliberate decision of its own, taken when the schema rule was already
in place: neither stored file carries a version, and a file that carries one
is refused by name rather than read through. It was published as an ordinary
release, so GitHub filed it as **Latest**.

Publish mode builds and validates every target in the same run, then downloads
the final artifact without rebuilding it. Only this last job has write permission;
it never checks out or executes source. It rechecks checksums and the source SHA,
refuses existing tags (including a concurrent creation), creates an annotated tag,
uploads a draft release and exposes it only after the uploads succeed. RCs are
prereleases and never replace Latest. Network errors fail closed.

If upload/publication fails after tag creation, stop: do not delete/move the tag
or rebuild under it. Recover the exact retained final artifact from that run,
verify its checksums/source and finish the draft/upload manually. Expired or
missing artifacts require investigation, not an automatic tagged-version rebuild.
