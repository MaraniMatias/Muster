# Release profile benchmark

On 2026-12-10, both release profiles were built from `de7c659` on an Apple
M1 Pro (32 GiB, Darwin 27.2.0 arm64), with Rust and Cargo 1.100.1. The only
differences were the two profile settings introduced by `8dd047b`. The baseline
uses Cargo's release defaults for those settings (`lto = false`, which permits
local Thin LTO, and `codegen-units = 16`); the current profile uses `lto = "thin"`
and `codegen-units = 1`. Both retain the same optimization level and strip policy.

| Production executable (`Muster`, before packaging) | Baseline | Current | Change |
| --- | ---: | ---: | ---: |
| Size | 100,632,056 bytes | 89,487,224 bytes | −11.1% |
| Fresh-target build, wall time (one build each) | 104.7 s | 128.7 s | +23% |

The current profile measured 86,133,000 bytes at `d94e2d1`, with toolkit 0.8; at
`de7c659`, with toolkit 0.13.0, it measures 89,487,224 bytes, 3,354,224 bytes
more.

The document-open case is the one that changed between toolkits: it measured
16,891.44 µs at `d94e2d1` with toolkit 0.8 and measures 29,246.85 µs here. A
separate experiment measured the same case in one session: 17.5 ms on toolkit
0.8, 29.8 ms on 0.13.0 with Muster's patches, and 29.8 ms on 0.13.0 with the
local highlighter patch reverted to upstream. The regression comes from the
toolkit's document path and not from Muster's patch. The lock file moves
`tree-sitter` from 0.26.13 to 0.27.2; that is a correlation, not a proven
cause.

The five ignored `app/src/perf.rs` benchmarks used release test executables.
After one warm-up per profile, seven runs per profile were recorded, alternating
which profile went first. Each run passed all five cases. Latencies below are
medians per operation in microseconds; brackets show the range across runs.

| Operation | Baseline, µs | Current, µs | Median change |
| --- | ---: | ---: | ---: |
| Terminal painting snapshot, 300×100 | 219.92 [217.53–232.43] | 175.13 [170.60–177.29] | −20.4% |
| Idle terminal snapshot, 300×100 | 222.38 [219.31–233.02] | 172.56 [171.09–177.70] | −22.4% |
| Diff preparation and headless render, 48 files × 40 rows | 2,604.69 [2,363.18–2,745.87] | 2,217.66 [2,185.05–2,389.13] | −14.9% |
| Files tree preparation, 908 rows, warm widths | 109.75 [106.93–112.98] | 103.30 [101.15–106.56] | −5.9% |
| Document open, highlighting and headless render, 3,000 lines | 29,647.48 [28,555.95–30,141.39] | 29,246.85 [28,868.97–29,904.68] | −1.4% |

Keep the current profile: the smaller macOS binary and faster terminal, tree and
diff operations justify the longer release build on this machine. The document
result is within measured variation between the two profiles; the difference
between toolkits is not. This measures the two settings together, not their
individual effects. It does not establish native frame latency, startup time,
packaged size, or results on Linux or Intel macOS. The single build timings are
indicative, not a build-time regression threshold.

## Reproduce

Use two fresh target directories. Build once per profile for a size and timing
comparison. The first `cargo test` for each profile builds and warms up the
benchmark executable. Discard those results, then run subsequent pairs serially,
alternating which profile goes first.

```sh
time rustup run 1.100.1 cargo build --locked --offline --release --bin Muster \
  --target-dir target/profile-baseline --config profile.release.lto=false \
  --config profile.release.codegen-units=16
time rustup run 1.100.1 cargo build --locked --offline --release --bin Muster \
  --target-dir target/profile-current
wc -c target/profile-{baseline,current}/release/Muster

rustup run 1.100.1 cargo test --locked --offline --release -p muster --lib \
  --target-dir target/profile-baseline --config profile.release.lto=false \
  --config profile.release.codegen-units=16 perf:: -- --ignored --nocapture --test-threads=1
rustup run 1.100.1 cargo test --locked --offline --release -p muster --lib \
  --target-dir target/profile-current perf:: -- --ignored --nocapture --test-threads=1
```
