# Diffdog

Diffdog is a read-only macOS app for understanding committed Git changes. Open a local repository, pick a commit, and inspect what changed side by side. No account or network connection is needed to use the app.

- Start at the current checkout, or select a local branch or tag. **Refresh** reloads local refs and commits without fetching. Merge commits let you switch between parents, and changed files appear in a directory tree with color-coded Git status badges.
- [Difftastic](https://difftastic.wilfred.me.uk/) aligns source and identifies syntax changes. Diffdog colors only the changed text, without a background fill. The gutters show real line numbers, with red for changes on the before side and green for changes on the after side. A muted dot marks an alignment gap when there is no corresponding line. **Previous** and **Next** jump between changes; **Full file** expands unchanged context.
- Hover over a commit to see its message and metadata above a scrollable, color-coded file tree. Drag the preview’s right or bottom edge to resize it; Diffdog remembers the size. **View commit** selects that commit in the main diff viewer.
- Right-click a changed file and choose **Open Full File** to see both complete text revisions in a separate window. The full-file view uses syntax coloring and faint change backgrounds without changing the main diff’s colors.
- Navigate with the keyboard once a repository is open. **↑/↓** move between **Open Repository…**, the branch/tag picker, and commits. **→** moves to **Changed files** and then the diff, and **←** moves back. In the diff, **↑/↓** jump to the previous or next change. **Space** or **Return** activates the highlighted item. **Previous** and **Next** are disabled when there is no change in that direction.
- **No syntax changes detected** means the structural comparison reported none, not that the change is necessarily behavior-preserving. Files remain in the list, and **Git patch** shows the line-oriented patch. Unsupported syntax and parser fallbacks are labeled; binary and non-regular entries go to Git patch details.

The initial release supports committed changes only. Local AI explanations are planned for a later release.

## Install on an Apple Silicon Mac

Once the release files are published at `diffdog.michaelwatts.me`:

```sh
curl -fsSL --proto '=https' --proto-redir '=https' https://diffdog.michaelwatts.me/install.sh | sh
```

Only pipe a script into `sh` if you trust its source. To review it first, download it without the pipe and run `sh install.sh` after inspecting it:

```sh
curl -fsSL --proto '=https' --proto-redir '=https' https://diffdog.michaelwatts.me/install.sh -o install.sh
```

The installer checks the ZIP against the published SHA-256 checksum, verifies the app’s signature, and installs to `~/Applications/Diffdog.app` without `sudo` or overwriting an existing copy. You can also download `Diffdog-arm64.zip` and install it manually. The current build is not notarized, so macOS may block first launch; the installer does not change Gatekeeper settings.

## Build the Apple Silicon app

On an Apple Silicon Mac with Git, the Apple Command Line Tools and Rust 1.95 or later:

```sh
./scripts/package-macos.sh
open dist/Diffdog.app
```

The script downloads and verifies the pinned Difftastic release and bundles it with Diffdog. The app is ad hoc signed for personal use, not notarized for public distribution. It uses `/usr/bin/git` at runtime.

To enable remote installation, publish `dist/install.sh`, `dist/Diffdog-arm64.zip`, and `dist/Diffdog-arm64.zip.sha256` together at the site root over HTTPS. If using a different hostname, update the base URL in `scripts/install.sh` before packaging.

For development, set `DIFFDOG_DIFFT` to a local Difftastic 0.72.0 executable. Run `cargo run -- /path/to/repo` to open a checkout directly, or `cargo test --locked` to run the tests. With `DIFFDOG_DIFFT` set, the structural tests also exercise the actual engine.
