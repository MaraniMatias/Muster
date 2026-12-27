import { realpathSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { vendoredTreeSha256 } from "./vendor-tree.mjs";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const PATCHED_ALACRITTY_DIR = join(ROOT, "vendor/alacritty_terminal-0.26.0");
const PATCHED_ALACRITTY_VERSION = "0.26.0";
// Original crates.io archive checksum for alacritty_terminal 0.26.0, the latest published release.
// `Cargo.lock` cannot supply it: a `[patch.crates-io]` path replacement drops the registry
// `source` and `checksum` lines from the entry. This is the `cksum` field of the 0.26.0 entry in
// the crates.io sparse index, confirmed by hashing the archive downloaded from static.crates.io.
// Upstream has published no advisory for the panic this patch fixes; see
// `vendor/alacritty_terminal-0.26.0/PATCHES.md` for the defect and the one-line fix.
export const PATCHED_ALACRITTY_ARCHIVE_SHA256 = "bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59";
export const PATCHED_ALACRITTY_TREE_SHA256 = "845b19ba05d064dc640dab2261d895fd457da05c141d5a1697bfd8649b9d5bb2";
const VERIFIED_PATCH = Symbol("verified patched alacritty");

export function patchedAlacrittyTreeSha256(root = PATCHED_ALACRITTY_DIR) {
  return vendoredTreeSha256(root);
}

export function isPatchedAlacrittyMetadata(pkg) {
  if (
    !pkg ||
    pkg.name !== "alacritty_terminal" ||
    pkg.version !== PATCHED_ALACRITTY_VERSION ||
    pkg.source !== null ||
    typeof pkg.manifest_path !== "string" ||
    resolve(pkg.manifest_path) !== join(PATCHED_ALACRITTY_DIR, "Cargo.toml")
  ) {
    return false;
  }
  if (realpathSync(pkg.manifest_path) !== realpathSync(join(PATCHED_ALACRITTY_DIR, "Cargo.toml"))) {
    throw new Error("vendored alacritty manifest resolves outside its pinned directory");
  }
  if (patchedAlacrittyTreeSha256() !== PATCHED_ALACRITTY_TREE_SHA256) {
    throw new Error("vendored alacritty source does not match its pinned patch");
  }
  return true;
}

export function auditedPatchedAlacritty(pkg) {
  if (!isPatchedAlacrittyMetadata(pkg)) return null;
  return Object.defineProperty({ name: pkg.name, version: pkg.version, source: null }, VERIFIED_PATCH, { value: true });
}

export function isAuditedAlacritty(pkg) {
  return pkg?.[VERIFIED_PATCH] === true && pkg.name === "alacritty_terminal" && pkg.version === PATCHED_ALACRITTY_VERSION;
}