#!/usr/bin/env bash
# Checked build, local packaging and candidate release entry point.
#
# `check`, `build` and `release` are local: they never tag and never publish.
# `candidate` is the one command that publishes, and it publishes through the
# Native release workflow: this script prepares the tree, pushes it to `main`
# and asks the workflow to build, validate and publish it. The workflow is
# what creates the tag and the GitHub release.
set -euo pipefail

usage() {
  cat <<'HELP'
Usage: scripts/release.sh <command>

Commands:
  check      Run formatting, clippy, workspace tests, and RustSec audit
  build      Run check, then build the optimized native app
  release    Run check/build and package the macOS app (macOS only)
  candidate  Prepare, push and publish a release candidate (version argument)
  publish    Publish the version this tree already carries (version argument)
  help       Show this help

Requires Rust/rustup 1.100.1 and Node.js. Linux build prerequisites are listed
in .github/workflows/ci.yml. `release` creates dist/Muster.app and a macOS DMG; it does
not publish, sign for distribution, notarize, or create a git tag.

`candidate <version> [--dry-run]` takes 0.<minor>.<patch> or 1.<minor>.<patch>,
the second with an optional -rc.<n>.
It writes the version into the manifest and the lock file, renames the
changelog's `Unreleased` heading, points the README at the new release,
commits that on `main`, pushes it, and publishes it. `publish <version>` is the
last half on its own: it publishes the version the tree already carries, which
is what a retry after a failed build does. The Native release workflow is what
creates the tag and the release, so this script never creates either, and it
refuses a version whose tag already exists. `--dry-run` stops after the
preparation: the tree is left as it would be, and nothing is committed,
pushed or published.
HELP
}

command="${1:-help}"
case "$command" in
  -h|--help|help) usage; exit 0 ;;
  check|build|release) ;;
  candidate|publish) ;;
  *) echo "release: unknown command: $command" >&2; usage >&2; exit 2 ;;
esac

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

require_toolchain() {
  local rustup_path
  rustup_path="$(rustup which --toolchain 1.100.1 rustc)" || {
    echo 'release: Rust toolchain 1.100.1 is required (install with rustup)' >&2
    exit 1
  }
  export PATH="$(dirname "$rustup_path"):$PATH"
  [[ "$(rustc --version)" == rustc\ 1.100.1* ]] || { echo 'release: rustc must be 1.100.1' >&2; exit 1; }
  [[ "$(cargo --version)" == cargo\ 1.100.1* ]] || { echo 'release: cargo must be 1.100.1' >&2; exit 1; }
}

# A file is rewritten through a temporary file and copied back over itself, so
# the file keeps its own mode: `sed -i` takes an argument on macOS and none on
# Linux, and this script runs on both.
rewrite() {
  local file="$1" tmp
  tmp="$(mktemp)"
  cat > "$tmp"
  cat "$tmp" > "$file"
  rm -f "$tmp"
}

# The version the manifest carries, and the one the lock file carries for it.
# The workflow refuses a release whose two disagree, so they are read the same
# way here.
manifest_version() {
  awk -F'"' '/^version = "/{print $2; exit}' "${1:-app}/Cargo.toml"
}

lock_version() {
  awk -v package="\"${1:-muster}\"" '$1 == "name" {found = ($3 == package)} found && /^version = /{gsub(/"/, "", $3); print $3; exit}' Cargo.lock
}

# Both workspace crates move together in their manifests and lock entries.
prepare_version() {
  local version="$1"
  local manifest
  for manifest in app/Cargo.toml core/Cargo.toml; do
    sed "s|^version = \".*\"|version = \"$version\"|" "$manifest" | rewrite "$manifest"
  done
  awk -v version="$version" '
    /^name = / { found = /^name = "muster(-core)?"$/ }
    found && /^version = / { print "version = \"" version "\""; found = 0; next }
    { print }
  ' Cargo.lock | rewrite Cargo.lock
}

# The changelog keeps the newest work under `Unreleased` and renames that
# heading to the version when it is tagged. A changelog with no such section
# still gets the notes GitHub generates from the commits.
prepare_changelog() {
  local version="$1"
  sed "s|^## Unreleased\$|## $version|" CHANGELOG.md | rewrite CHANGELOG.md
}

# The README names the release people download. Only the download block is
# rewritten: the sentence that says which candidates carry all four builds is
# about the past and keeps the version it was written for. The name and the
# line under it follow the version's own shape, so the final release is not
# described as the next candidate.
prepare_readme() {
  local version="$1" previous bare escaped kind note
  previous="$(sed -n -e 's|^The current candidate is \*\*\(v[^*]*\)\*\*:$|\1|p' \
                  -e 's|^The current release is \*\*\(v[^*]*\)\*\*:$|\1|p' README.md | head -1)"
  if [[ -z "$previous" ]]; then
    echo 'release: candidate: the README names no current release' >&2
    exit 1
  fi
  bare="${previous#v}"
  escaped="${bare//./\\.}"
  if [[ "$version" == *-* ]]; then
    kind=candidate
    note="This is a pre-release. GitHub's **Latest** badge still points to the older Legacy app; find other candidates on the [Releases page](https://github.com/MaraniMatias/Muster/releases)."
  else
    kind=release
    note="This is a stable release. Earlier candidates are on the [Releases page](https://github.com/MaraniMatias/Muster/releases)."
  fi
  sed -e "s|releases/download/v${escaped}/|releases/download/v${version}/|g" \
      -e "s|Muster_${escaped}_|Muster_${version}_|g" \
      -e "s|Muster_${version}_arm64\.zip|Muster_${version}_macOS_arm64.dmg|g" \
      -e "s|Muster_${version}_x86_64\.zip|Muster_${version}_macOS_x86_64.dmg|g" \
      -e "s|muster_${escaped}_|muster_${version}_|g" \
      -e "s|^The current candidate is \*\*v${escaped}\*\*:\$|The current ${kind} is **v${version}**:|" \
      -e "s|^The current release is \*\*v${escaped}\*\*:\$|The current ${kind} is **v${version}**:|" \
      -e "s|^This is a pre-release\..*\$|${note}|" \
      -e "s|^This is a stable release\..*\$|${note}|" \
      README.md | rewrite README.md
}

# The repository the release is published in, read from the remote.
repository() {
  local remote
  remote="$(git remote get-url origin)"
  remote="${remote##*:}"
  printf '%s' "${remote%.git}"
}

# The run that publishes this commit. It is looked up by the commit it builds
# and by when it was created, so a run of an earlier attempt against the same
# commit is never mistaken for this one.
publish_run() {
  local sha="$1" since="$2" run_id="" attempt
  for attempt in $(seq 1 30); do
    run_id="$(gh run list --workflow linux-release.yml --branch main --event workflow_dispatch --limit 20 \
      --json databaseId,headSha,createdAt --jq "[.[] | select(.headSha == \"$sha\") | select(.createdAt >= \"$since\")] | first | .databaseId")"
    if [[ -n "$run_id" && "$run_id" != "null" ]]; then
      printf '%s' "$run_id"
      return 0
    fi
    sleep 2
  done
  echo 'release: publish: the run did not start' >&2
  exit 1
}

# A version is one of the shapes a release is published in. After the first
# major release the shape is `1.<minor>.<patch>`, with `-rc.<n>` for the
# release that is a candidate rather than the act itself; the `0.x` shapes
# are the ones from before that, and they are still read.
require_version() {
  local version="${1:-}"
  if [[ ! "$version" =~ ^(0\.[0-9]+\.[0-9]+|1\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?)$ ]]; then
    echo "release: unsupported version: ${version:-<none>}" >&2
    echo 'release: a version is 0.<minor>.<patch> or 1.<minor>.<patch>, the second with an optional -rc.<n>' >&2
    exit 2
  fi
}

# The state a publication needs: a clean tree on `main`, at the commit
# `origin/main` points at, with a tag that does not exist yet.
require_publishable() {
  local tag="$1"
  [[ -z "$(git status --porcelain)" ]] || { echo 'release: the working tree is not clean' >&2; exit 1; }
  [[ "$(git rev-parse --abbrev-ref HEAD)" == main ]] || { echo 'release: run this on main' >&2; exit 1; }
  git fetch --quiet origin main
  [[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] || {
    echo 'release: main is not the commit origin/main points at; push or pull first' >&2
    exit 1
  }
  if git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null 2>&1; then
    echo "release: the tag $tag already exists" >&2
    exit 1
  fi
}

# Publish the version this tree already carries. The workflow builds every
# target, validates them and creates the tag and the release; this asks it to.
publish() {
  local version="${1:-}" repo sha run_id url since
  local tag="v$version"
  require_version "$version"
  if [[ "$(manifest_version)" != "$version" || "$(lock_version)" != "$version" ||
        "$(manifest_version core)" != "$version" || "$(lock_version muster-core)" != "$version" ]]; then
    echo "release: publish: the tree does not carry $version" >&2
    exit 1
  fi
  require_publishable "$tag"
  command -v gh >/dev/null || { echo 'release: publish: the GitHub CLI (gh) is required' >&2; exit 1; }
  sha="$(git rev-parse HEAD)"
  repo="$(repository)"
  since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  gh workflow run linux-release.yml --ref main -f sha="$sha" -f mode=publish -f tag="$tag"
  run_id="$(publish_run "$sha" "$since")"
  url="https://github.com/$repo/actions/runs/$run_id"
  echo "release: publish: the run is $url"
  if ! gh run watch "$run_id" --exit-status; then
    echo "release: publish: the run failed; the tag is $tag and the draft is at $url" >&2
    exit 1
  fi
  gh release view "$tag" --repo "$repo" --json url --jq '"release: publish: published at " + .url'
}

# One candidate, from this tree to the release page.
#
# Everything the workflow refuses is refused here first: the version is one of
# the two shapes it publishes, the tag does not exist yet, the commit is on
# `main`, and the tree is clean. A mistake is a failed dispatch rather than a
# published release.
candidate() {
  local version="${1:-}" dry_run=false
  if [[ "${2:-}" == "--dry-run" ]]; then dry_run=true; fi
  require_version "$version"
  local tag="v$version"
  if [[ "$dry_run" != true ]]; then
    command -v gh >/dev/null || { echo 'release: candidate: the GitHub CLI (gh) is required' >&2; exit 1; }
  fi
  require_publishable "$tag"
  [[ "$(manifest_version)" != "$version" ]] || { echo "release: candidate: the tree is already $version" >&2; exit 1; }

  prepare_version "$version"
  prepare_changelog "$version"
  prepare_readme "$version"
  if [[ "$(manifest_version)" != "$version" || "$(lock_version)" != "$version" ||
        "$(manifest_version core)" != "$version" || "$(lock_version muster-core)" != "$version" ]]; then
    echo 'release: candidate: the manifest and the lock file do not carry the same version' >&2
    exit 1
  fi

  if [[ "$dry_run" == true ]]; then
    echo "release: candidate: $tag is prepared; nothing was committed, pushed or published"
    git diff --stat
    exit 0
  fi

  git add app/Cargo.toml core/Cargo.toml Cargo.lock CHANGELOG.md README.md
  git commit -q -m "release: prepare $tag" \
    -m "The Native release workflow builds and validates every target, and it is what creates the tag and the release."
  git push origin main

  publish "$version"
}

if [[ "$command" == candidate ]]; then
  candidate "${2:-}" "${3:-}"
  exit 0
fi
if [[ "$command" == publish ]]; then
  publish "${2:-}"
  exit 0
fi

require_toolchain

check() {
  cargo fmt --all --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo test --locked --workspace
  node --test scripts/audit-rust.test.mjs scripts/release.test.mjs scripts/linux-release.test.mjs scripts/perf-native.test.mjs
  node scripts/audit-rust.mjs
}

check
if [[ "$command" == check ]]; then exit 0; fi
cargo build --locked --release -p muster
if [[ "$command" == release ]]; then
  [[ "$(uname -s)" == Darwin ]] || { echo 'release: packaging requires macOS' >&2; exit 1; }
  scripts/bundle-macos.sh
  scripts/package-macos-dmg.sh
fi
