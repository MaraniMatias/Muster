# Native release safety

## Supported targets

Ship only these three targets. Replace `<version>` with the version without
the leading `v`. The workflow builds each target on its native architecture.

| Platform | GitHub runner | Public downloads |
| --- | --- | --- |
| macOS 15+, Apple Silicon | `macos-15` | `Muster_<version>_macOS_arm64.dmg`, `Muster_<version>_arm64.zip` |
| Ubuntu 24.04, x86_64 | `ubuntu-24.04` | `muster_<version>_amd64.deb` |
| Ubuntu 24.04, arm64 | `ubuntu-24.04-arm` | `muster_<version>_arm64.deb` |

The Mac app is ad-hoc signed, not notarized. Do not ship Intel Mac or universal
binaries. Ubuntu x86_64 remains supported. Keep the negative tests that reject
an Intel executable in an arm64 bundle. Do not change historical releases.

The macOS floor is one decision in three places: `LSMinimumSystemVersion 15.0`
in the bundle's `Info.plist`, `MACOSX_DEPLOYMENT_TARGET` forced to 15.0 in
`.cargo/config.toml`, and the minimum macOS version the packaged binary states
in its own Mach-O load commands. All three are the same version rather than a
range: the floor is what this build claims to need, so a binary stating an
older one is refused as much as one stating a newer one.

## Prepare the release commit

1. Confirm user authorization, GitHub remote, branch, current release and unused
   tag. Review the diff and exclude unrelated changes. Never force-push.
2. Match the version in `app/Cargo.toml`, `core/Cargo.toml` and both workspace
   entries in `Cargo.lock`. Update `CHANGELOG.md` and
   `docs/release-notes-<version>.md`. Include upgrade and security notes as needed.
   Keep the README's public download links on the last published stable build
   during validation. Review any links rewritten by the candidate helper.
3. Run the local checks below. Push the reviewed commit to `main` and verify its
   full SHA on GitHub. If the SHA changes, repeat validation for the new SHA.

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
assembles `dist/Muster.app` and `dist/Muster_<version>_macOS_arm64.dmg`;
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

### Check Linux from macOS

Use Docker with an isolated copy of the release commit (`git archive <sha>`),
not the Mac's `target/`, Cargo cache or an uncommitted working tree. Use a
Linux image with Rust 1.100.1, rustfmt, clippy, Node 22 and the packages above.
Check `dpkg --print-architecture`, run the build and packaging commands above
and verify `dpkg-deb -f <package> Package Version Architecture`. Record the
base image and whether the run was emulated. A local arm64 build does not
validate amd64, and a Debian build does not replace the Ubuntu runtime check.

If a vendor pin differs, compare a clean archive with the verified upstream
source and reviewed patch before changing any digest. For zbus, see
[`docs/rules.md` → Security](rules.md#security). Never skip OSV on a network error.

## Validate without publishing

`.github/workflows/linux-release.yml` is named **Native release**. After the new
workflow has been merged to the default branch, it can also be dispatched using
an implementation branch as `--ref` for validation. All jobs build the exact
40-character commit SHA requested, not a moving branch tip. Set `SHA` to the
verified commit and `VERSION` to its version without the leading `v`.

```sh
gh workflow run linux-release.yml --ref main \
  -f sha="$SHA" -f mode=validate
```

All three targets run the checks and create their bundles. Linux installs and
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
packages, one ZIP, one DMG, `SHA256SUMS` and `SOURCE_SHA`. Both macOS formats
have their checksums and source SHA checked at finalization; bundle metadata is
read from the ZIP, while the DMG's mounted contents were checked on its macOS
runner. Validation never creates a tag or release.

Check the run's SHA and conclusion. Download the retained artifact into a new
directory and verify its six files: the four downloads above, `SHA256SUMS` and
`SOURCE_SHA`. From inside the artifact directory:

```sh
test "$(cat SOURCE_SHA)" = "$SHA" && shasum -a 256 -c SHA256SUMS
```

Before publishing, inspect that artifact and manually verify real desktop
rendering, terminal input/process shutdown, clipboard and links. Follow the
[native validation checklist](native-validation.md) in an isolated environment. Real GPU/IME,
Wayland and broader distribution acceptance are not implied by the Xvfb check.

## Publish

Record the run URL, SHA, OS, architecture, tested package and manual results.
If any required result is missing or failed, stop before publishing. With a
validated commit on `main`, dispatch **one** publication:

```sh
gh workflow run linux-release.yml --ref main \
  -f sha="$SHA" -f mode=publish -f tag="v$VERSION"
```

### Release helper

`scripts/release.sh candidate <version> --dry-run` prepares files in the working
tree without committing or publishing. Review them and add the release notes
before committing. Without `--dry-run`, `candidate` commits, pushes and requests
publication immediately. Do not use it to skip validation of the prepared SHA.
`scripts/release.sh publish <version>` dispatches publication for an already
prepared tree; it is an alternative to the command above, not another step.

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

### Verify the public release

After the workflow succeeds, verify the annotated tag resolves to `$SHA` and
the public release is not a draft. The workflow supplies a short description.
Apply the reviewed notes from the published commit to the new release and
read them back. Check all six assets, the four download links, the published
checksums and `SOURCE_SHA` against the **publish** run.

```sh
gh release edit "v$VERSION" --notes-file "docs/release-notes-$VERSION.md"
gh release view "v$VERSION" --json tagName,isDraft,isPrerelease,assets,body,url
gh release view --json tagName,url
git status --short --branch
```

Confirm the requested stable release is **Latest**. Only then update the README
version and three installer links on `main` using the verified asset URLs.
A candidate must leave the previous stable release as Latest. Report the public URL. Preserve unrelated
local changes and obtain separate approval for any destructive cleanup.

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
