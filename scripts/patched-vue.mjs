import { createHash } from "node:crypto";
import { lstatSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const PATCHED_VUE_DIR = join(ROOT, "vendor/tree-sitter-vue-updated-0.1.0");
const PATCHED_VUE_VERSION = "0.1.0";
// The upstream archive this grammar was vendored from. The published crate is
// the only release there is, and the bundled copy of the HTML scanner it
// carries is what this tree renames; see PATCHES.md.
export const PATCHED_VUE_ARCHIVE_SHA256 = "78cced828e25f82c788b240454a9def2a29f58f8f78214c20f51032a2b840dde";
export const PATCHED_VUE_TREE_SHA256 = "f5f98ff00ce3b6b9ddc2d2238ceadcba216da685c26be7525997e6f58bad4e32";

export function patchedVueTreeSha256(root = PATCHED_VUE_DIR) {
  const rootInfo = lstatSync(root);
  if (!rootInfo.isDirectory() || rootInfo.isSymbolicLink()) throw new Error("vendored vue root is not a directory");

  const files = [];
  function visit(directory) {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name);
      const info = lstatSync(path);
      if (info.isSymbolicLink()) throw new Error("vendored vue contains a symbolic link");
      if (info.isDirectory()) visit(path);
      else if (info.isFile()) files.push(path);
      else throw new Error("vendored vue contains a non-regular file");
    }
  }
  visit(root);

  const hash = createHash("sha256");
  for (const path of files.sort((a, b) => {
    const left = relative(root, a);
    const right = relative(root, b);
    return left < right ? -1 : left > right ? 1 : 0;
  })) {
    const contents = readFileSync(path);
    hash.update(relative(root, path).split(sep).join("/")).update("\0");
    hash.update(String(contents.length)).update("\0").update(contents).update("\0");
  }
  return hash.digest("hex");
}

export function auditedPatchedVue(pkg) {
  const manifest = join(PATCHED_VUE_DIR, "Cargo.toml");
  if (
    !pkg ||
    pkg.name !== "tree-sitter-vue-updated" ||
    pkg.version !== PATCHED_VUE_VERSION ||
    pkg.source !== null ||
    typeof pkg.manifest_path !== "string" ||
    resolve(pkg.manifest_path) !== manifest
  ) {
    return null;
  }
  if (realpathSync(pkg.manifest_path) !== realpathSync(manifest)) {
    throw new Error("vendored vue manifest resolves outside its pinned directory");
  }
  if (patchedVueTreeSha256() !== PATCHED_VUE_TREE_SHA256) {
    throw new Error("vendored vue source does not match its pinned grammar");
  }
  return { name: pkg.name, version: pkg.version, source: null };
}
