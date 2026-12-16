# Using Diffdog

## Repositories and tabs

Use **Open Repository…** or **+** to open a local Git repository. Double-click unused space in the tab bar to open the repository picker in a new tab. Hover over a tab to see its full path. The orange badge counts uncommitted files, including in background tabs. When Diffdog detects a repository change, the tab briefly flashes white and shows a bell. The bell stays on a background tab until you select it; on the active tab it fades after about five seconds. When Diffdog reopens, it restores your tabs, active tab, and each tab’s selected commit and file. It also reopens on the last display if it’s still connected.

Diffdog starts at the current checkout. Use the history dropdown to browse another local branch or tag. Diffdog checks for local changes while it’s running, including when the window is unfocused or minimized. It checks less often in the background and checks again when you return. Use **Refresh** to check immediately. Neither action fetches from a remote.

## Current files and search

- Select **Current files** to browse tracked and non-ignored untracked files as they are on disk, regardless of the selected branch or tag.
- Type a filename or part of a path into **Search files** to filter the file list. Click **×** to clear the search. Commits that did not change a matching path are dimmed but still selectable. Merge commits are checked against their first parent.
- Open a file to read syntax-coloured source or preview a supported image. Markdown (`.md` and `.markdown`) opens rendered, with syntax-coloured fenced code and a **Copy** button. Choose **Source** to read the original text. Markdown previews do not load linked images or open external links.
- Choose **File history** to see commits affecting the open file from the current checkout’s `HEAD`. Diffdog follows renames where Git detects them. Use **Refresh** to reload the current file list and preview after editing on disk.
- Right-click a file row for **Show in Finder**, **Open in Editor**, or **Open in Editor (Choose…)**. The last option lets you pick an installed app, opens the file in it, and remembers it for next time. The menu then shows the app’s name, such as **Open in Visual Studio Code**. Until you choose an app, **Open in Editor** uses the system default text editor. These actions use the file on disk, not a historical copy, and are unavailable when that path no longer exists.

## Working tree and commit history

**Working tree** shows staged, unstaged, and untracked changes in the current checkout. If a file has staged and unstaged edits, choose **Staged** to compare HEAD with the index, or **Unstaged** to compare the index with the file on disk. Unstaged patches use on-disk bytes without Git filters. Ignored files and edits inside submodule working trees are excluded.

Select a commit to see its message, metadata, and changed files. Drag the divider up to give the independently scrollable file tree more room. The description scrolls when it no longer fits; the title and metadata stay put. For merge commits, use the parent picker to change the comparison.

The history lists counts of modified, added, and deleted files. Untracked files count as added, renames count as modified, and merge commit counts use the first parent. The file tree uses colour-coded Git status badges.

## Reading diffs

[Difftastic](https://difftastic.wilfred.me.uk/) aligns source and highlights syntax changes. The gutters show real line numbers, with red before and green after. A muted dot marks a missing line on that side.

- Use **Previous** and **Next** to jump between changes, or **Full file** to expand all unchanged context. Diffdog disables a jump button when there’s no change in that direction.
- Turn on **Colour syntax** for syntax colours and subtle red and green change backgrounds. Diffdog remembers the setting.
- Drag across text in either **Before** or **After** and press **⌘C** to copy it. The selection stays on the side where you started and skips folded rows. You can also select text in **Git patch** or use **Copy patch** for the whole patch.
- Use **Git patch** to see the exact line-oriented change. **No syntax changes detected** doesn’t necessarily mean behaviour is unchanged. Diffdog labels unsupported syntax and parser fallbacks; other binary and non-regular files go to Git patch details.

### Image previews

Changed PNG, JPEG, GIF, WebP, BMP, TIFF, and ICO files can be previewed side by side. For an added or deleted file, only the existing version appears. Previews are static, with limits of 8 MiB per file with a recognised extension and 4096 pixels per side. **Git patch** remains available.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| **⌘O** | Open a repository. |
| **⌘T** | Create an empty tab without opening the picker. |
| **⌘1–⌘9** | Jump to a repository tab. |
| **Control–Tab** / **Control–Shift–Tab** | Cycle through repository tabs. |
| **⌘W** | Close the active tab. |
| **⌘F** | Focus file search. |
| **Return** in file search | Open the first result. |
| **Escape** in file search | Return focus to the previous pane without clearing the query. |
| **⌘A**, then **Delete** or **Backspace** in file search | Clear the query. |
| **↑ / ↓** | Move through history or file rows. In the readable diff, jump between changes or scroll half a page if there’s no further change in that direction. |
| **→ / ←** | Move between panes. Moving right into the file pane focuses the selected file or the first visible file. |
| **Space** or **Return** | Activate the focused item. |
| **/** | Review a Claude summary request for the displayed file or selected diff chunk. |

## Summarizing with Claude

### Set up Claude Code

Install [Claude Code](https://code.claude.com/docs/en/quickstart) and run `claude auth login` in Terminal with a Claude subscription (Pro, Max, Team, or Enterprise). Diffdog looks for `claude` on `PATH` and in common install locations, including `~/.local/bin`. It uses your existing sign-in, not an API key.

### Review and send

- Choose **Summarize change…** in the diff pane or press **/** in the file pane to review a summary request for the displayed file.
- In the readable diff, select a chunk using **↑ / ↓**. Then press **/** or choose **Summarize selected chunk…** to review just those changed rows.
- Once the preview is ready, **Send to Claude** receives focus. Check the preview for sensitive content, then press **Return** to send, or choose **Cancel**. Nothing is sent automatically.

Only the previewed content is sent to Anthropic. It can include filenames and nearby unchanged lines. Diffdog runs Claude Code outside the repository with tools and session saving disabled. Summaries use the selected comparison, including the staged or unstaged side. Binary patches and excerpts over 48 KiB aren’t supported.

### View and regenerate

The summary appears above the diff and stays in that repository tab while Diffdog is open. If the working comparison changes, Diffdog keeps the old summary and marks it as potentially out of date. Choose **Regenerate summary…** to review and send the new patch. Summaries aren’t written to disk.

## Building and development

On an Apple Silicon Mac with Git, the Xcode Command Line Tools, and Rust 1.95 or later, run `./scripts/package-macos.sh` from the project root. The script downloads and verifies the pinned Difftastic release, bundles it with Diffdog, and creates `dist/Diffdog.app` and `dist/Diffdog-arm64.zip`. The app is ad hoc signed for personal use, not notarized for public distribution. It uses `/usr/bin/git` at runtime.

For local development, tests, and pull requests, see [Contributing](CONTRIBUTING.md).
