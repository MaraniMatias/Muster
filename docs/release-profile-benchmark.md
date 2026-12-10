# Release profile benchmark

On 2026-12-10, both release profiles were built from `d94e2d1` on an Apple
M1 Pro (32 GiB, Darwin 27.2.0 arm64), with Rust and Cargo 1.100.1. The only
differences were the two profile settings introduced by `8dd047b`. The baseline
uses Cargo's release defaults for those settings (`lto = false`, which permits
local Thin LTO, and `codegen-units = 16`); the current profile uses `lto = "thin"`
and `codegen-units = 1`. Both retain the same optimization level and strip policy.

| Production executable (`Muster`, before packaging) | Baseline | Current | Change |
| --- | ---: | ---: | ---: |
| Size | 95,877,448 bytes | 86,133,000 bytes | −10.2% |
| Fresh-target build, wall time (one build each) | 85.4 s | 114.5 s | +34% |

The five ignored `app/src/perf.rs` benchmarks used release test executables.
After one warm-up per profile, seven runs per profile were recorded, alternating
which profile went first. Each run passed all five cases. Latencies below are
medians per operation in microseconds; brackets show the range across runs.

| Operation | Baseline, µs | Current, µs | Median change |
| --- | ---: | ---: | ---: |
| Terminal painting snapshot, 300×100 | 216.78 [216.48–221.31] | 171.16 [170.28–172.90] | −21.0% |
| Idle terminal snapshot, 300×100 | 218.25 [217.70–220.03] | 171.29 [169.93–173.19] | −21.5% |
| Diff preparation and headless render, 48 files × 40 rows | 3,456.32 [3,444.33–3,469.56] | 3,195.79 [3,187.58–3,266.67] | −7.5% |
| Files tree preparation, 908 rows, warm widths | 106.72 [106.24–108.07] | 102.29 [101.07–104.24] | −4.1% |
| Document open, highlighting and headless render, 3,000 lines | 16,877.23 [16,862.03–16,914.71] | 16,891.44 [16,880.82–16,930.68] | +0.1% |

Keep the current profile: the smaller macOS binary and faster terminal and diff
operations justify the longer release build on this machine. The document result
is within measured variation. This measures the two settings together, not their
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
