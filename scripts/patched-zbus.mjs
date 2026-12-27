import { realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { vendoredTreeSha256 } from "./vendor-tree.mjs";

export const PATCHED_ZBUS_DIR = fileURLToPath(new URL("../vendor/zbus-5.19.0", import.meta.url));
export const PATCHED_ZBUS_TREE_SHA256 = "fe5b8056c5ee012d09c5aaf76706f14b4357db0c27dc7f37705a226734433d3a";
const verified = new WeakSet();
const identifiers = new Set(["RUSTSEC-2026-0724", "GHSA-PW6X-MF6V-82H4"]);

export function auditedPatchedZbus(pkg) {
  if (pkg.name !== "zbus" || pkg.version !== "5.19.0" || pkg.source !== null) return null;
  const manifest = join(PATCHED_ZBUS_DIR, "Cargo.toml");
  if (typeof pkg.manifest_path !== "string" || resolve(pkg.manifest_path) !== manifest) return null;
  if (realpathSync(manifest) !== manifest || vendoredTreeSha256(PATCHED_ZBUS_DIR, { skipCargoTarget: true }) !== PATCHED_ZBUS_TREE_SHA256) {
    throw new Error("vendored zbus source does not match its pinned patch");
  }
  const audited = Object.freeze({ name: pkg.name, version: pkg.version, source: null });
  verified.add(audited);
  return audited;
}

// Merged OSV labels omit provenance. Never exempt a registry copy with the same label.
export function coveredByZbusBackport(advisory, packages) {
  if (advisory.packages.length !== 1 || advisory.packages[0] !== "zbus@5.19.0") return false;
  if (!advisory.identifiers.length || !advisory.identifiers.every((id) => identifiers.has(id))) return false;
  const copies = packages.filter((pkg) => pkg.name === "zbus" && pkg.version === "5.19.0");
  return copies.length > 0 && copies.every((pkg) => verified.has(pkg));
}
