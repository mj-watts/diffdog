# Contributing to Diffdog

## Develop locally

Use an Apple Silicon Mac with Git, Xcode Command Line Tools, and Rust 1.95 or later. Work on a branch and open a pull request against `main`.

From the project root, build the app once to get the pinned Difftastic binary, then use it for development:

```sh
./scripts/package-macos.sh
export DIFFDOG_DIFFT="$PWD/dist/Diffdog.app/Contents/Resources/difft"
cargo run -- /path/to/a/local/git/repository
```

You can also set `DIFFDOG_DIFFT` to an existing Difftastic **0.72.0** executable. Diffdog checks the version because it depends on Difftastic’s JSON format. If you update that pin, update the runtime check and the packaging script’s version and checksums together.

## Check changes

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Keep `DIFFDOG_DIFFT` set when running tests so the structural diff tests exercise the actual binary. For UI changes, also try the packaged app with a local sample repository and check keyboard navigation where relevant. Re-run `./scripts/package-macos.sh` to produce a fresh `dist/Diffdog.app` and `dist/Diffdog-arm64.zip`; don’t commit those build outputs.

## Keep browsing local and read-only

Opening a repository, refreshing it, and browsing files or diffs must not change the repository or fetch from a remote. Keep tests self-contained with temporary repositories and synthetic data.

Claude summaries are opt-in. Show the exact patch or excerpt before sending it, and require explicit confirmation. Test the workflow without making live Claude requests.
