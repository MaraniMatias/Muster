# Muster Glass · implementation guide

**Active: [compact migration](13-compact-migration.md) in `feat/muster-glass`.** Start with the [current checkpoint and remaining checks](13-compact-migration.md#current-work-and-queued-requests). The baseline is `923e809`. The [first-pass assessment](12-decisions.md#macos-candidate) covers functionality, not visual acceptance. Work on macOS first and leave [Linux desktop checks](11-validation.md#linux-native-checks) for P12.

Optimize the everyday loop: watch Pi in one worktree, edit in Neovim in another, review the changes, then take a Markdown review back to Pi. A person should be able to see who needs attention, where input will go and which checkout a review belongs to without opening a menu. Prioritize macOS. Keep the same actions and information on Linux with opaque Graphite panels.

[![Pi in Muster with navigation, opaque terminal and review inspector](images/01-pi.jpg)](images/01-pi.jpg)

**P11b · Cross-screen review:** [Results and remaining macOS checks](13-compact-migration.md#p11b--cross-screen-review) · [Workspace](evidence/p11b-workspace.jpg) · [Dialogs](evidence/p11b-dialogs.jpg). See also [diff polish and timings](13-compact-migration.md#p07c--diff-polish-and-performance) and [comment ranges](14-diff-ux.md). Linux comes last.

## Start here

1. Read [isolation and baseline](00-isolation.md) before launching **any** binary. Switching Git directories alone does not isolate the user profile.
2. Follow the [screen comparison and technical debt list](13-compact-migration.md). Use the [original roadmap](01-roadmap.md) for context. The gallery illustrates targets, not validation results.
3. Read the relevant rows below, the existing [product contract](../product.md), [engineering rules](../rules.md), [decisions](../decisions.md) and [repository instructions](../../AGENTS.md). Recheck code at the current revision.
4. Resolve that slice's gates and run its [acceptance cases](11-validation.md). Add a short record using [the handoff template](12-decisions.md). Update existing product docs with actual shipped behavior in the implementation change, not before.

| Design question | Specification | Primary slices |
| --- | --- | --- |
| Where does state live? What must stay independent? | [Architecture and event paths](02-architecture.md) | All |
| What is the material? Which platform can use it? | [Native surfaces and fallback](03-materials.md) | G01, G03, G09 |
| What should a component look like and how does it resize? | [Visual system, density and accessibility](04-design.md) | G02 onward |
| How do I see and switch between worktrees and sessions? | [Shell, navigation and switcher](05-navigation.md) | G04, G06 |
| Which keys and pixels belong to the child? | [Pi, Neovim and the PTY](06-terminal.md) | G05 |
| How do I browse files or read a large table? | [Files, documents and data](07-files.md) | G07 |
| How do I review a change and copy it safely? | [Diff, drafts, delivery and recovery](08-review.md) | G08 |
| How do I create worktrees or set appearance? | [Dialogs, preferences and destructive actions](09-dialogs.md) | G04, G09 |
| Which image shows each target? What should I ignore? | [Eleven-screen atlas](10-gallery.md) | All |
| How will we know this works? | [Checks, fixtures and manual paths](11-validation.md) | G00–G10 |
| Which decisions are unresolved? | [Decision register and handoff](12-decisions.md) | Before changing a contract |

## How to read this plan

- **Keep** means existing behavior to preserve and test. **Target** means a proposed branch change. **Gate** means stop the affected change until the stated evidence or approval exists. A target is not proof of toolkit support.
- If an image and a rule disagree, follow the rule. If a target conflicts with a current contract, use the [decision register](12-decisions.md). Keep the existing behavior until the change is approved. No screenshot grants permission to remove a control, change a shortcut, bypass a prompt or change a stored shape.
- “Glass” means a dark, system-blurred surface with independently adjustable terminal, editor and diff backgrounds. It does not promise Apple's Liquid Glass framework. “Graphite” is the complete solid treatment, including on Macs with transparency reduced. Neither requires changing what a terminal program draws.
- “Focus” names the existing panels-hidden arrangement, not a second layout model. “Sessions” searches live terminals, not Pi conversation history. “Review” means pending Muster annotations, not a Pi API integration.
- Out of scope: a new editor, Neovim plugins or RPC, a replacement VT parser, text scraping, agent orchestration, direct send to Pi, background polling, automatic Git changes, a new persistence architecture, Windows redesign and packaging changes.

## Expected end state

Both treatments pass the same workflow suite. Glass is enabled only on a proven platform path with accessibility overrides. Graphite remains independently usable if that path is blocked. No desktop detail should be legible behind a work surface. No command changes ownership merely because an overlay was restyled. Existing worktrees, documents and review snapshots survive every navigation, resize and fallback test according to their current contracts.
