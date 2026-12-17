# 04 · Visual system and responsive behavior

[Guide](README.md) · [Material constraints](03-materials.md) · [Gallery](10-gallery.md)

The [compact migration](13-compact-migration.md#p02--shared-compact-geometry)
records the implemented panel geometry. It supersedes larger illustrative
rows below; other dimensions remain proposals until tested.

## Visual hierarchy

The terminal, code and document are the work. The title bar identifies context. The left column organizes sessions; the inspector explains the active checkout. Apply depth to those boundaries and to real overlays. A terminal line, tree row or diff hunk is not a floating card. Preserve compact density and the existing motion-off decision. No animated blur, pulsing badges, selection slides or new scrolling physics.

**Keep:** [theme](../../app/src/theme.rs) owns color roles and the existing [native design rules](../product.md) specify compact 4-unit controls and 8-unit large overlays. **Target:** local shell radii and a quieter palette. The proposals below are reference values at the default scale, not a request to change every control or the global rem. Validate D04 before changing existing geometry.

### Token starting points

| Semantic surface | Graphite reference | Glass reference | Use |
| --- | --- | --- | --- |
| Work area | Opaque content | Terminal, source and patch backgrounds: 85–100%, default 90% | Preserve explicit ANSI and OSC backgrounds. |
| Shell | `#1E2229` | Dark navy tint near `#090F1F` at 74% over system blur as a trial | Sidebars and title region only; tune against final composites. |
| Raised / input | `#292E37` / `#151921` | Predominantly opaque; stronger border when needed | Overlay, field and picker isolation. |
| Primary / secondary | `#F4F6FC` / `#CBD2DE` | Same or higher contrast | Names, body and controls. |
| Muted | `#A3AEBE` | Start with `#BFCBDF` | Paths and hints that still need reading. Never reuse disabled ink. |
| Selected / hover | `#334258` / faint neutral overlay | Light tinted fill over the dark base | Separate selected-hover role. Selection remains visible on window blur. |
| Focus / action | `#9BC6FF` / `#B1D3FF` | Same intent | Thin focus ring; dark label on a light primary action. |
| Working / blocked / failed | `#83DCAE` / `#FFCF85` / `#FF969C` | Adjust for measured contrast | Always pair with a word or accessible status and a distinct glyph. |
| Divider | Existing border role | Low-alpha light separator | Only where grouping needs it; never double an active resize handle. |

These are design samples, not a second palette for every file. Promote only necessary changes to semantic roles. Do not replace file icon colors, syntax mappings or Git line semantics to match a mock. Keep the toolkit theme and app controls consistent. Use existing control variants, accessible names, focus-visible behavior and test IDs. Keep the normal arrow for in-app actions and the pointing hand for actual external links.

### Layout budget

- Reference viewport: 1440×884 logical units inside the illustrated Mac frame. Ignore the wallpaper margin, PNG scale and simulated outer shadow. The 268/294 example columns are **not** new defaults. Keep 240/280 defaults and the restored sizes. Minimum window stays 900×600.
- Sidebar width 240–500; side inspector 200–480; stacked share 0.1–0.9, default 0.6. The live stacked group also bounds each section to 120–2000 logical units before layout constraints. Existing split and clamping logic wins. At 900 with both panels at minimum, about 460 units remain before handles/insets. At the same width with default columns about 380 remain. Test both. Do not add a wide toolbar that presumes an 800-unit body.
- Keep the native title bar's measured height initially. The mock's 56-unit band is an illustration. Start with current 26-unit navigation rows, 4/8/12 spacing rhythm, a single 16-unit glyph slot and 20–24-unit action affordances. Trial a 4–6 selection radius in Graphite and a 6–8 radius in Glass. Try a 10–14 shell corner only outside the usable grid; zero interior corners at tight widths if necessary. Never shrink the PTY so a decorative gutter can fit without explicit review.
- Keep the platform UI face and existing bundled mono face. Use the existing UI scale, labels and baseline measurement; default UI size 14, supported 11–20. Terminal and editor independently support 9–32. Do not globally change toolkit base font size, terminal line-height math or the toolkit Diff's line box. Read [typography decisions](../decisions.md).
- Use scalable toolkit spacing/type tokens for new UI. Raw pixels belong to measured runtime bounds, native frame constraints and existing persisted dimensions. Include current scale/rem in measurements and cache invalidation. Check that large text neither collides with a trailing action nor disappears below a row.

### Shrink order and interaction states

| Region | Keep visible | Collapse first | Escape route |
| --- | --- | --- | --- |
| Title bar | Native controls, current context, menu affordances, panel toggle, preferences | Shortcut legend, then Commands label, then secondary breadcrumb text | Named icon buttons and full crumb menus |
| Repository | Identifiable name, disclosure, available row action | Path prefix, then optional hints | Full path in existing tooltip/accessibility label; preserve disambiguating suffix for duplicates |
| Session | Name and urgent status, focused close target | Nonurgent text, then overflow length of name | Status glyph and full accessible phrase; reserve trailing action space |
| Changes | Filename, Git marker, active item | Directory prefix and decorative totals | Full path and existing diff entry |
| Review | Draft input and Save/Cancel | Redundant labels and optional action copy | Existing header/menu actions remain reachable |
| Dialog | Title, focused field, Cancel/confirm | Descriptive preview and optional metadata | Scroll content; no footer outside viewport |

**State priority:** disabled controls cannot activate; busy blocks duplicate submission; selected-hover keeps selection; keyboard focus overlays both without moving layout; pointer hover must not steal focus. Render one focus owner at a time. Status and selection remain distinguishable on a hovered row. Honor current tooltip timing and suppression during drag or overlay.

### How to validate

Use existing `theme::contrast` tests on opaque pairs. On Glass evaluate **composited** colors, not raw alpha tokens. Test against white, black, saturated magenta, detailed text and a high-contrast checkerboard. Use at least 4.5:1 for readable normal text and 3:1 for focus and meaningful non-text boundaries; retain stricter existing checks. Sample the worst area behind label positions, including hover and selection. Increase the tint or switch to Graphite on failure. Verify keyboard access, screen-reader label/state and tab order independently of color. The screenshots are not contrast evidence.
