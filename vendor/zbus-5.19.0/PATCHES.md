# zbus 5.19.0 — RUSTSEC-2026-0724

Source: crates.io zbus 5.19.0, archive SHA-256
`5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`.
The archive was checked before extraction. Its MIT license is included.

Linux portals, accessibility and keyring clients require zbus 5. The fixed
6.9.0 release is used wherever compatible. This is a behavioral backport of
[the upstream fix](https://github.com/z-galaxy/zbus/pull/2251), adapted for
the 5.x serde decoder, including the separate pre-6.0 flag issue described
by [RustSec](https://rustsec.org/advisories/RUSTSEC-2026-0724.html).

- `src/message/field_code.rs` and `fields.rs`: consume the variant for an
  unknown field and continue. Code zero remains invalid. Known fields still
  go through their original conversions.
- `src/message/header.rs`: discard unknown flag bits at deserialization;
  preserve known flags. Regression tests cover all 256 flag bytes, fields
  before and after a known field, code zero and an invalid known value.

Run from the repository root, keeping build output outside the pinned tree:

```sh
rustup run 1.100.1 cargo test --locked --manifest-path vendor/zbus-5.19.0/Cargo.toml --target-dir target/zbus-backport --lib message::header::tests
```

Remove the path patch and its audit recognition when the last consumer can
use a fixed registry version. Never exempt the unmodified registry package.
