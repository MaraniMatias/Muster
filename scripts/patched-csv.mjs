import { createHash } from "node:crypto";
import { lstatSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const PATCHED_CSV_DIR = join(ROOT, "vendor/tree-sitter-csv-1.2.0");
const PATCHED_CSV_VERSION = "1.2.0";
// The published crate this grammar was vendored from: crates.io `tree-sitter-csv`
// 1.2.0, whose binding asks for a parser runtime this workspace does not link.
// The archive is what proves which release the tree came from; the tree hash is
// what proves the tree is still that release with the binding PATCHES.md names.
export const PATCHED_CSV_ARCHIVE_SHA256 = "222944783106cce2b3913f8683eb5ec097008058e05612f7f2d931d87a69260d";
export const PATCHED_CSV_TREE_SHA256 = "8ea144d1dd85c75b6653acb288341d98a5aca991b5e66efb1f7543efa4c5f56e";

export function patchedCsvTreeSha256(root = PATCHED_CSV_DIR) {
  const rootInfo = lstatSync(root);
  if (!rootInfo.isDirectory() || rootInfo.isSymbolicLink()) throw new Error("vendored csv root is not a directory");

  const files = [];
  function visit(directory) {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name);
      const info = lstatSync(path);
      if (info.isSymbolicLink()) throw new Error("vendored csv contains a symbolic link");
      if (info.isDirectory()) visit(path);
      else if (info.isFile()) files.push(path);
      else throw new Error("vendored csv contains a non-regular file");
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

export function auditedPatchedCsv(pkg) {
  const manifest = join(PATCHED_CSV_DIR, "Cargo.toml");
  if (
    !pkg ||
    pkg.name !== "tree-sitter-csv" ||
    pkg.version !== PATCHED_CSV_VERSION ||
    pkg.source !== null ||
    typeof pkg.manifest_path !== "string" ||
    resolve(pkg.manifest_path) !== manifest
  ) {
    return null;
  }
  if (realpathSync(pkg.manifest_path) !== realpathSync(manifest)) {
    throw new Error("vendored csv manifest resolves outside its pinned directory");
  }
  if (patchedCsvTreeSha256() !== PATCHED_CSV_TREE_SHA256) {
    throw new Error("vendored csv source does not match its pinned grammar");
  }
  return { name: pkg.name, version: pkg.version, source: null };
}
