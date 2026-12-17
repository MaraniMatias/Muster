//! Muster's backend: processes, Git, checkout files, persistence and agent integrations.
//!
//! This crate has no GUI dependency, so backend checks can run without compiling
//! the toolkit. The application crate owns windows, widgets and the VT parser.

/// Per-process namespace for Muster-owned files and locks.
pub mod profile;

/// PTY process lifetime, bounded writes, group-safe shutdown and process introspection.
pub mod pty;

/// Repository, checkout and terminal status types.
pub mod workspace;

/// Checkout and worktree discovery, the Git diffs they answer with, the worktree
/// mutations, and the application's persisted navigation state.
pub mod navigation;

/// A delimited text file read as the table it is, and the comparison of two
/// readings of one file, so a window can draw a `.csv` as a grid and say which
/// of its cells a change touched.
pub mod csv;

/// Safe, bounded checkout file listing and previews, and the writes a document
/// save and a review export go through. Reading a file and replacing one are the
/// same path policy on purpose, so there is one of them.
pub mod files;

/// Hands a file or a link to the application this machine has for it.
pub mod opener;

/// The preferences a person sets once and forgets they made, in `~/.muster/settings.json`.
///
/// Preferences are stored separately from the workspace managed by [`navigation`].
pub mod settings;

/// Review notes anchored to source lines in diffs.
pub mod review;

/// A client for the OpenCode service a person started, and the durable rounds that
/// make sending a review to it safe to retry.
pub mod opencode;

/// Pi process identity and the worktrees its live work protects.
pub mod pi;

/// The window's own size, as it is left and found again, in its own file
/// beside the workspace file.
///
/// It is the application's state and not the workspace's: the window's frame is
/// the window's, and the workdirs on the panel are the workspace's.
pub mod window;
