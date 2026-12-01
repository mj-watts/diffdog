# Diffdog

Diffdog is a read-only macOS app for understanding committed Git changes. Open a local repository, pick a commit, and inspect what changed side by side. No account or network connection is needed to use the app.

- Start at the current checkout, or select a local branch or tag. Merge commits let you switch between parents.
- [Difftastic](https://difftastic.wilfred.me.uk/) aligns source and highlights syntax changes. The gutters show line numbers from each revision, including when a line wraps onscreen. **Previous** and **Next** jump between changes; **Full file** expands unchanged context.
- **No syntax changes detected** means the structural comparison reported none, not that the change is necessarily behavior-preserving. Files remain in the list, and **Git patch** shows the line-oriented patch. Unsupported syntax and parser fallbacks are labeled; binary and non-regular entries go to Git patch details.

The initial release supports committed changes only. Local AI explanations are planned for a later release.

## Build the Apple Silicon app

On an Apple Silicon Mac with Git, the Apple Command Line Tools and Rust 1.95 or later:

```sh
./scripts/package-macos.sh
open dist/Diffdog.app
```

The script downloads and verifies the pinned Difftastic release, bundles the executable, and creates `dist/Diffdog-arm64.zip`. The app is ad hoc signed for personal use, not notarized for public distribution. It uses `/usr/bin/git` at runtime.

For development, set `DIFFDOG_DIFFT` to a local Difftastic 0.72.0 executable. Run `cargo run -- /path/to/repo` to open a checkout directly, or `cargo test --locked` to run the tests. With `DIFFDOG_DIFFT` set, the structural tests also exercise the actual engine.
