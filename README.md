# Diffdog

Diffdog is a read-only macOS app for inspecting local Git changes. Open a repository to see uncommitted files or pick a commit to inspect its changes side by side. Browsing diffs requires no account or network connection.

- Open multiple repositories with **+**, **Open Repository…**, or **⌘O**. Double-click unused space in the tab bar to create a tab and open the repository picker. Press **⌘T** for an empty tab without the picker. Use **⌘1–⌘9** to jump to a tab, **Control–Tab** or **Control–Shift–Tab** to cycle, and **⌘W** or **×** to close. Hover over a tab for its full path. The orange number counts uncommitted files, including in background tabs. When Diffdog reopens, it restores the tab order, active tab, and each tab’s selected commit and file.
- Start at the current checkout, or select a local branch or tag. Diffdog checks for local changes in the background every few seconds while the window is focused and checks again when you return to it. **Refresh** is still available; neither check fetches from a remote. Merge commits let you switch between parents, and changed files appear in a directory tree with color-coded Git status badges.
- Select **Current files** above **Working tree** to browse tracked and non-ignored untracked files as they are on disk, independent of the selected branch or tag.
- Press **⌘F** to focus **Search files** at the top of the file pane. Enter a filename or part of a path, and press **Return** to open the first result. **Escape** returns arrow-key focus to the previous pane without clearing the query. While searching, commits that did not change a matching path are dimmed but still selectable. Merge commits are checked against their first parent.
- Open a current file to read syntax-coloured source or preview a supported image. Markdown (`.md` and `.markdown`) opens rendered by default, with syntax-coloured fenced code and a **Copy** button; choose **Source** for the original text. Markdown previews do not load linked images or open external links. **File history** lists changes from the current checkout’s `HEAD`, following renames where Git detects them. Use **Refresh** to reload the current file list and preview after editing on disk.
- Select **Working tree** above the commits to see staged, unstaged, and untracked changes in the same file tree and diff panes. It always shows the current checkout, even when you’re browsing another branch or tag. If a file has both kinds of edits, switch between **Staged** (HEAD vs. index) and **Unstaged** (index vs. working tree). Ignored files and edits inside submodule working trees are excluded. Unstaged patches compare on-disk file bytes without applying Git filters.
- [Difftastic](https://difftastic.wilfred.me.uk/) aligns source and identifies syntax changes. Diffdog colors only the changed text, without a background fill. The gutters show real line numbers, with red for changes on the before side and green for changes on the after side. A muted dot marks an alignment gap when there is no corresponding line. **Previous** and **Next** jump between changes; **Full file** expands unchanged context.
- History shows counts of modified, added, and deleted files under **Working tree** and each commit. Untracked files count as added, and renames count as modified. Merge commit counts compare with the first parent.
- Select a commit to see its message and metadata above the independently scrollable file tree. Drag the divider up to give the tree more room; the description scrolls when it no longer fits. The commit title and metadata stay in place.
- Enable **Colour syntax** in the readable diff to show syntax colors and very faint red and green change backgrounds. Diffdog remembers this setting. Use **Full file** to show both complete revisions in the same pane.
- Navigate with the keyboard once a repository is open. **↑/↓** move between **Open Repository…**, the branch/tag picker, **Current files**, **Working tree**, and commits. **→** moves directly to the selected file row (or the first visible file) and then the diff, and **←** moves back. In the diff, **↑/↓** jump to the previous or next change. **Space** or **Return** activates the highlighted item. **Previous** and **Next** are disabled when there is no change in that direction.
- Select a changed PNG, JPEG, GIF, WebP, BMP, TIFF, or ICO to preview its Before and After images side by side. Added or deleted files show only the revision that exists. Previews are static and limited to 8 MiB per file with a recognized extension and 4096 pixels per side. **Git patch** is still available.
- **No syntax changes detected** means the structural comparison reported none, not that the change is necessarily behavior-preserving. Files remain in the list, and **Git patch** shows the line-oriented patch. Unsupported syntax and parser fallbacks are labeled; other binary files and non-regular entries go to Git patch details.

## Summarize a change with Claude

Install [Claude Code](https://code.claude.com/docs/en/quickstart) and run `claude auth login` in Terminal to sign in with a Claude subscription (Pro, Max, Team, or Enterprise). Diffdog looks for `claude` on `PATH` and in common install locations, including `~/.local/bin`. It uses your existing sign-in, not an API key.

In the diff pane, choose **Summarize change…**, review the patch, then choose **Send to Claude**. Only the previewed patch is submitted to Anthropic; it can include filenames and nearby unchanged lines. Nothing is sent automatically. Diffdog runs Claude Code outside the repository, with model tools disabled and session saving turned off. The summary appears above the diff and stays available in that repository tab while Diffdog is open. If the working comparison changes, Diffdog keeps the old summary and marks it as potentially out of date. Use **Regenerate summary…** to review and send the new patch. Summaries aren't written to disk.

Press **/** in the file pane to review a summary request for the displayed file. In the readable diff, use **↑/↓** to select a change chunk, then press **/** (or choose **Summarize selected chunk…**) to review just those changed rows. When the preview is ready, **Send to Claude** receives focus: press **Return** to send, or choose **Cancel** to discard it.

Summaries use the selected comparison, including the staged or unstaged side. Binary patches and excerpts larger than 48 KiB aren't supported.

## Build the Apple Silicon app

On an Apple Silicon Mac with Git, the Apple Command Line Tools and Rust 1.95 or later:

```sh
./scripts/package-macos.sh
open dist/Diffdog.app
```

The script downloads and verifies the pinned Difftastic release, bundles it with Diffdog, and creates `dist/Diffdog-arm64.zip`. The app is ad hoc signed for personal use, not notarized for public distribution. It uses `/usr/bin/git` at runtime.

For development, set `DIFFDOG_DIFFT` to a local Difftastic 0.72.0 executable. Run `cargo run -- /path/to/repo` to open a checkout directly, or `cargo test --locked` to run the tests. With `DIFFDOG_DIFFT` set, the structural tests also exercise the actual engine.
