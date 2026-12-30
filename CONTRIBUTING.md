# Contributing to Rota

Report a bug or suggest a change in
[GitHub issues](https://github.com/wiltodelta/rota/issues). For a bug, include the
Rota version, the agent and its CLI version, and what the session showed. Remove
private prompts, paths and logs first: the repository is public.

## Build and test

Requires Xcode 26 or later and the Rust stable toolchain (`rustup`, target
`aarch64-apple-darwin`).

```bash
./create-app.sh
open Rota.app
```

The script compiles the Rust engine (`rota-ffi` and `rota-cli`) and the SwiftUI
app (`Rota`), and signs a development app with its own bundle identity and data
folder, separate from the installed release. It uses Developer ID when available,
with ad hoc signing as a fallback.

Run `bash maintain.sh` before a pull request. It needs `cargo`, `swiftlint` and
`osv-scanner`, and it reformats the sources. It always runs `swiftlint` and the
Swift and Python tests, adds `rustfmt`, `clippy` and the Rust tests when `crates/`
or `Cargo.*` changed, and `osv-scanner` when `Cargo.lock` changed. Pass
`--release` to run all of them and build the signed bundle.

`scripts/ui-check.sh` checks the interface in both appearances at the minimum
window width; its optional `--live` mode uses a real Codex session.
`scripts/capture-screenshots.sh` regenerates the README images from disabled
synthetic routines. See the [capture recipe](docs/screenshots/README.md) for
permissions and setup. UI scripts require a separate macOS VM by default.
Use `--host` as the first shell argument, or `--host` on `scripts/ui-suite.py`,
only for explicitly agreed host diagnostics. Guest runs do not display a
keyboard and mouse warning.

Implementation details: [architecture](docs/architecture.md),
[transcript format](docs/transcript-format.md), and
[build and release](docs/build-and-release.md).
