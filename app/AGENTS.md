# App · muster

- Keep rendering, widget state, key handling, the VT parser and grid in
  `app/src/`. Window-independent services belong in `core/`.
- Use the GPUI Kit coding guides for GPUI work and the design guides for UI
  changes. Check the relevant section of [product.md](../docs/product.md).
- For screenshots, identify the control by location and action. Trace its
  handler before editing. Preserve neighboring controls, shortcuts and other
  uses of shared components unless requested. If two controls fit, ask which.
- Reproduce the reported state. For layout bugs, compare sparse and crowded
  views at the affected window sizes. For focus bugs, check the actual key
  sequence and which control receives it.

Run `rustup run 1.100.1 cargo test --locked -p muster` with a relevant test
filter first. For native interaction or Native/Legacy parity, use the intended
build and record platform, revision and observation. If not exercised, report
the interaction as unverified even when the build and headless tests pass.
See [native validation](../docs/native-validation.md).
