# Vendored dependencies

- Treat each patched crate as a reviewed dependency. Read
  [vendor/README.md](README.md), its `PATCHES.md` and the corresponding pin
  before editing. Keep unrelated formatting and cleanup out of these trees.
- `scripts/audit-rust.mjs` checks the locked graphs for both workspace crates,
  rejects unrecognized path packages and queries OSV. Review root
  `[patch.crates-io]`, manifests and lockfile together.
- `vendor/alacritty_terminal-0.26.0` carries a security backport.
  `scripts/patched-alacritty.mjs` hashes the entire crate tree.
  Never bypass a mismatch or refresh a pin just to make the audit pass.
- For an intentional patch, verify provenance and the exact diff, document
  the patch and review its pin. Run `node --test scripts/audit-rust.test.mjs`
  and `node scripts/audit-rust.mjs`. Report an unavailable OSV check as
  incomplete, not clean.
