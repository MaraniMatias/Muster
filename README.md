# Muster

Muster is a native desktop app for working across Git worktrees and regular folders. Run a coding agent in one terminal, start the project in another, and review the changes beside the files.

![Muster reviewing a Rust diff in a worktree, with a saved note, a suggested replacement and the review notes panel](docs/images/review.png)

## Install

The current release is **v1.12.3**:

- [macOS, Apple Silicon](https://github.com/MaraniMatias/Muster/releases/download/v1.12.3/Muster_1.12.3_macOS_arm64.dmg)
- [Ubuntu, x86_64](https://github.com/MaraniMatias/Muster/releases/download/v1.12.3/muster_1.12.3_amd64.deb)
- [Ubuntu, arm64](https://github.com/MaraniMatias/Muster/releases/download/v1.12.3/muster_1.12.3_arm64.deb)

[Latest release and checksums](https://github.com/MaraniMatias/Muster/releases/latest) · [All releases](https://github.com/MaraniMatias/Muster/releases)

The screenshots and instructions below follow `main`. Some features may not be in the published build yet. The screenshots show a sample workspace in Graphite mode, without the system window frame.

### macOS

Muster requires macOS 15 or later on Apple Silicon. Open the DMG and drag **Muster.app** to **Applications**, or run **Install Muster.command**. The installer asks for confirmation, copies the app to `/Applications` and removes quarantine from that copy only. It won't overwrite an existing app. Quit Muster and move the old app aside before upgrading. Your data stays in `~/.muster`.

The app and installer are not notarized by Apple. If macOS blocks the installer, open Terminal and run `/bin/bash "/Volumes/Muster/Install Muster.command"` (adjust the volume name if Finder changed it). Only do this if you trust the source. For manual installation, see [the Gatekeeper instructions](#why-does-macos-say-the-app-is-damaged-or-cant-be-opened).

### Ubuntu

Choose the Ubuntu 24.04 package for your processor. In the download folder, replace the filename below with the one you downloaded:

```sh
sudo apt install ./muster_<version>_<architecture>.deb
```

Muster needs a working Vulkan driver. Other Linux distributions and AppImage packages are not supported.

## Get started

1. Click **+** beside **Workspaces** to open a repository or regular folder.
2. Choose a worktree, or stay in the folder you opened.
3. Click **New terminal** below the sessions to start a shell. Add another for a build or coding agent.
4. Open **Files** to edit a file. In a Git checkout, open **Changes** to review a diff.
5. Select a line or range to leave a note or suggest a replacement. Copy the review or export it as Markdown.

A worktree is a separate directory connected to a Git repository. It lets you work on another branch without changing the files in your main checkout.

## What you can do

### Organize your work

The sidebar groups terminals under their repository or worktree. Muster detects worktrees created outside the app too. Create new ones, drag workdirs to reorder them, and move terminal rows between worktrees. You can also search for a worktree from the title bar.

Open multiple terminals in each worktree, search their output, and use the CLI tools you already have installed. With the modifier held, click a supported link in terminal output to open a web page or a file in the current checkout: Command-click on macOS, Control-click on Linux.

![A terminal running the test suite in a worktree, with the workspace sidebar on the left and the file tree on the right](docs/images/terminals.png)

### Browse files and review changes

Preview a file, then double-click it or start editing to keep it open. Switch between files without losing unsaved edits. Markdown and SVG previews have a **Source** view.

![Markdown preview of a review checklist, with the workspace sidebar on the left and the file tree on the right](docs/images/markdown.png)

In **Changes**, check the diff header to see whether you're reviewing uncommitted changes or commits since the merge base. The sidebar marks files with edits or review notes. If the lines you commented on change, Muster marks the note as outdated.

### Work with agents

- **Pi:** Install [Pi](https://github.com/earendil-works/pi) v1.1.0. Muster shows its activity in the terminal's row and keeps a worktree it is working in from being removed.
- **Other CLI agents:** Run them in Muster's terminals and export your review notes as Markdown to share with them.

Muster is a workspace and review companion, not a full IDE or a GitHub or GitLab review client.

### Make the workspace yours

In **Settings → Interface**, choose Automatic, Glass or Graphite. Automatic uses Glass on eligible Macs. Change the opacity of terminals, editors and diffs separately. Appearance changes apply immediately; restart to pick up new font sizes.

### Keyboard shortcuts

Use **Cmd+Shift** on macOS or **Ctrl+Shift** on Linux with these keys:

- **P** opens the command palette. Search for an action and press Enter.
- **O** opens the directory picker.
- **G** shows all changes in the active Git checkout.
- **T** opens the new worktree dialog for the active repository.

The palette also lets you close the visible terminal or export a review as Markdown. Only available commands appear.

## Your work and local data

The workspace and preferences live locally under `~/.muster`, and review notes live only in the window, so copy or export the ones you want to keep. Shells open fresh after a restart, and repository files stay on disk. There is no telemetry, and an unreadable workspace is refused rather than overwritten.

## FAQ

### What is the difference between Archive and Delete?

**Archive** removes a worktree from the sidebar while keeping its files. You can restore it from the repository row. **Delete** removes the worktree directory from disk, along with its notes and associated UI state. Export anything you need first.

### What happens if a folder is missing or moved?

A missing folder stays registered. Its notes remain available if the path returns. Muster does not automatically reconnect a moved folder: opening it at the new path creates a separate registration.

Closing a missing checkout removes its registration and associated notes and UI state, but does not delete files on disk. Removing a repository from the sidebar does the same for its checkouts.

### Can the terminal display images?

Yes. Muster supports Kitty graphics used by terminal applications, including Pi. Images are held in memory and may need to be redrawn when the terminal is resized. Sixel, iTerm2 images, animation, and tmux passthrough are not supported. Restart an existing Pi session after upgrading to use the image protocol.

### Why does macOS say the app is damaged or can't be opened?

The download is not notarized by Apple, so Gatekeeper may block it. Only bypass this protection if you trust the source and build. After moving the app to Applications, you can remove its quarantine attribute with:

```sh
xattr -dr com.apple.quarantine /Applications/Muster.app
```

If it still does not start, check the [startup log](#muster-wont-start).

### Muster won't start

If Muster cannot acquire its workspace lock, it reports the error on stderr and tries to show a dialog (on Linux this requires Zenity or KDialog). Quit any running instance, then start Muster from a terminal to see its log:

```sh
# Linux
MUSTER_LOG=debug Muster
# macOS, when installed in Applications
MUSTER_LOG=debug /Applications/Muster.app/Contents/MacOS/Muster
```

After acquiring the lock, Muster also writes diagnostics and Rust panic reports to `~/.muster/logs/muster.log`. It keeps one previous file (`muster.log.1`), rotating at 1 MiB. Check for private paths and other sensitive details before sharing a log. Set `MUSTER_LOG=off` to disable file logging.

If the error says other users have access to `~/.muster`, check that it is your own directory and not a symbolic link. Run `chmod 700 "$HOME/.muster"` and reopen Muster. This changes only the directory permissions, not the files inside.

If Muster can’t load the workspace, choose **Open folder** to inspect the file or **Don’t save** to continue without saving workspace changes. **Start fresh…** is available only for a regular file without symbolic or hard links. It asks for confirmation before moving the unreadable file into a new `workspace-backup-N` folder beside it and saving the current session. This does not reset reviews or remove project files.

If Settings reports an unsupported `terminal.followWorktree` value after upgrading, [back up and repair the settings file](docs/product.md#recovering-an-unsupported-follow-mode).

## Development

- [Project guide](AGENTS.md) and [build and test instructions](docs/rules.md)
- [Product behavior](docs/product.md) and [design decisions](docs/decisions.md)
- [Native validation](docs/native-validation.md) and [release checklist](docs/release-safety.md)

The screenshots in this file come from `capture_readme_surfaces`, an ignored test that needs a Metal device. `rustup run 1.100.1 cargo test --locked -p muster --lib -- --ignored capture_readme_surfaces` writes them to `target/readme`.

## License

[MIT](LICENSE)
