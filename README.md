<p align="center">
  <img src="macos/Diffdog.png" alt="Diffdog app icon" width="128">
</p>

<h1 align="center">Diffdog</h1>

Diffdog is a read-only Git viewer for macOS. Open a local repository to browse files, review uncommitted changes, or compare a commit side by side. No account or internet connection is needed to browse.

![Diffdog showing a commit’s TypeScript changes side by side](docs/diffdog.png)

## Install

On an Apple Silicon Mac with Git, Xcode Command Line Tools, and Rust 1.95 or later, run this from the project folder:

```sh
./scripts/package-macos.sh
open dist/Diffdog.app
```

To keep Diffdog in Applications, drag `dist/Diffdog.app` there in Finder. The build script bundles Difftastic, so there’s nothing else to install at runtime.

[Read the instructions](INSTRUCTIONS.md) for browsing, keyboard shortcuts, and optional summaries with Claude. See [Contributing](CONTRIBUTING.md) for local development and tests.
