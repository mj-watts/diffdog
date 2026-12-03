# Diffdog

Diffdog is a read-only macOS app for inspecting local Git changes. Open a repository to see uncommitted files or pick a commit to inspect its changes side by side. No account or network connection is needed.

- Open multiple repositories with **+**, **Open Repository…**, or **⌘O**. Double-click unused space in the tab bar to create a tab and open the repository picker. Press **⌘T** for an empty tab without the picker. Use **⌘1–⌘9** to jump to a tab, **Control–Tab** or **Control–Shift–Tab** to cycle, and **⌘W** or **×** to close. Hover over a tab for its full path. The orange number counts uncommitted files, including in background tabs. When Diffdog reopens, it restores the tab order, active tab, and each tab’s selected commit and file.
- Start at the current checkout, or select a local branch or tag. Diffdog checks for local changes in the background every few seconds while the window is focused and checks again when you return to it. **Refresh** is still available; neither check fetches from a remote. Merge commits let you switch between parents, and changed files appear in a directory tree with color-coded Git status badges.
- Select **Working tree** above the commits to see staged, unstaged, and untracked changes in the same file tree and diff panes. It always shows the current checkout, even when you’re browsing another branch or tag. If a file has both kinds of edits, switch between **Staged** (HEAD vs. index) and **Unstaged** (index vs. working tree). Ignored files and edits inside submodule working trees are excluded. Unstaged patches compare on-disk file bytes without applying Git filters.
- [Difftastic](https://difftastic.wilfred.me.uk/) aligns source and identifies syntax changes. Diffdog colors only the changed text, without a background fill. The gutters show real line numbers, with red for changes on the before side and green for changes on the after side. A muted dot marks an alignment gap when there is no corresponding line. **Previous** and **Next** jump between changes; **Full file** expands unchanged context.
- History shows counts of modified, added, and deleted files under **Working tree** and each commit. Untracked files count as added, and renames count as modified. Merge commit counts compare with the first parent.
- Select a commit to see its full message and metadata above the changed-file tree. The details and file tree scroll together.
- Right-click a changed file and choose **Open Full File** to see both complete text revisions in a separate window. The full-file view uses syntax coloring and faint change backgrounds without changing the main diff’s colors.
- Navigate with the keyboard once a repository is open. **↑/↓** move between **Open Repository…**, the branch/tag picker, **Working tree**, and commits. **→** moves to **Changed files** and then the diff, and **←** moves back. In the diff, **↑/↓** jump to the previous or next change. **Space** or **Return** activates the highlighted item. **Previous** and **Next** are disabled when there is no change in that direction.
- **No syntax changes detected** means the structural comparison reported none, not that the change is necessarily behavior-preserving. Files remain in the list, and **Git patch** shows the line-oriented patch. Unsupported syntax and parser fallbacks are labeled; binary and non-regular entries go to Git patch details.

Local AI explanations are planned for a later release.

## Build the Apple Silicon app

On an Apple Silicon Mac with Git, the Apple Command Line Tools and Rust 1.95 or later:

```sh
./scripts/package-macos.sh
open dist/Diffdog.app
```

The script downloads and verifies the pinned Difftastic release, bundles it with Diffdog, and creates `dist/Diffdog-arm64.zip`. The app is ad hoc signed for personal use, not notarized for public distribution. It uses `/usr/bin/git` at runtime.

For development, set `DIFFDOG_DIFFT` to a local Difftastic 0.72.0 executable. Run `cargo run -- /path/to/repo` to open a checkout directly, or `cargo test --locked` to run the tests. With `DIFFDOG_DIFFT` set, the structural tests also exercise the actual engine.
