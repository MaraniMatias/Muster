# Core · muster-core

Keep PTY, Git discovery, stored shapes and window-independent services free
of GUI dependencies. Share types with the app instead of copying them.

## Persistence

- The workspace in `~/.muster` has one shape: required fields,
  `deny_unknown_fields`, no version. Reject `schemaVersion` like any unknown key.
- Change the shape in place. Remove obsolete read paths with the change.
  No `ALTER TABLE`, migrations, compatibility fields or serde defaults for
  fields nothing writes. Refuse incompatible files by name without overwriting.
- Test round trips and rejection of malformed input in temporary stores.
  Never reset a user's store to make a test pass.

## Verification

Trace affected app callers. For PTY or concurrency fixes, cover failure and
cleanup paths; synchronize on observable events instead of arbitrary sleeps.
For Git discovery, distinguish the checkout from linked worktrees.

Focus by module, for example:
`rustup run 1.100.1 cargo test --locked -p muster-core pty::`.
