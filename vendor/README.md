# Maintaining Muster’s vendored dependencies

The root [patch table](../Cargo.toml) overrides three crates. The other three are path dependencies in [app/Cargo.toml](../app/Cargo.toml). Each linked `PATCHES.md` records provenance and local changes. A newer release alone is not a reason to drop a patch.

| Dependency | What to preserve or verify before switching back to upstream | Hash check |
| --- | --- | --- |
| [alacritty_terminal 0.26.0](alacritty_terminal-0.26.0/PATCHES.md) | Keep the `push_keyboard_mode` security fix: evict from the keyboard mode stack, not the title stack. Verify the fix in the published source and run the terminal tests. | [Alacritty](../scripts/patched-alacritty.mjs) |
| [gpui-component 0.13.0](gpui-component-0.13.0/PATCHES.md) | Upgrade with GPUI Kit. Check full-source syntax and injections, reader position across file changes, separate pinned-header content and gutter-only annotation hit targets. Run the linked inspector tests and check selection and scrolling interactively. | [GPUI Component](../scripts/patched-gpui-component.mjs) |
| [tree-sitter-vue-updated 0.1.0](tree-sitter-vue-updated-0.1.0/PATCHES.md) | Keep the embedded HTML scanner’s five exports distinct from the standalone HTML scanner. Check highlighting beyond the first lines in both HTML and Vue. | [Vue](../scripts/patched-vue.mjs) |
| [tree-sitter-csv 1.2.0](tree-sitter-csv-1.2.0/PATCHES.md) | Keep the upstream CSV, PSV and TSV parsers with a `LanguageFn` binding. Verify that all three load without linking a second Tree-sitter runtime. | [CSV](../scripts/patched-csv.mjs) |
| [tree-sitter-gherkin at ceeb7c8](tree-sitter-gherkin-ceeb7c8/PATCHES.md) | Keep the generated parser paired with its grammar. Retain the local Rust binding and `cc` build script until the upstream source supplies compatible ones. | [Gherkin](../scripts/patched-gherkin.mjs) |
| [konomanoasa-tree-sitter-gitignore 0.3.1](konomanoasa-tree-sitter-gitignore-0.3.1/PATCHES.md) | Keep parser, scanner and highlight query together. Check build dependency constraints against the locked `cc` and Tree-sitter versions before removing the manifest patch. | [Gitignore](../scripts/patched-gitignore.mjs) |

## Update checklist

1. Compare the current tree with the exact upstream archive or revision recorded in its patch notes. Verify the candidate’s provenance, license and checksum. Review the source diff before updating any pins.
2. Reapply only missing changes. Record what remains in `PATCHES.md`. Update the manifest path and `Cargo.lock` together; inspect unrelated lockfile changes. Check `cargo tree` against the current lockfile rather than relying on historical version numbers in patch notes.
3. Use the corresponding script’s exported `patched…TreeSha256` function on the reviewed tree, including the final patch notes. The tree hash and upstream archive checksum are different. Keep the path, package identity and checks in [audit-rust.mjs](../scripts/audit-rust.mjs) and its tests consistent. Never relax the audit to accept an unknown path package.
4. Run the following from the repository root, plus the focused checks above. When returning to a registry crate, verify Cargo actually resolved the published source before retiring the local override and its audit entry.

```sh
rustup run 1.100.1 cargo tree --locked -p muster --edges normal
rustup run 1.100.1 cargo tree --locked -i tree-sitter
node --test scripts/audit-rust.test.mjs
node scripts/audit-rust.mjs
rustup run 1.100.1 cargo fmt --all --check
rustup run 1.100.1 cargo clippy --locked --workspace --all-targets -- -D warnings
rustup run 1.100.1 cargo test --locked --workspace
```
