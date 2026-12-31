# Build and release

## Building

`./create-app.sh` compiles the Rust static library and CLI (`rota-ffi` ->
`target/swift-ffi/librota_ffi.a` and `rota-cli` -> `Contents/Helpers/rota`) in
`--release` mode for `aarch64-apple-darwin`, builds the SwiftUI app (`Rota` ->
`Contents/MacOS/Rota`), and assembles `Rota.app`: the version from the latest
`vX.Y.Z` tag (`0.0.0` before the first one; CI refuses a build without a tag), a
check that the binary carries the macOS 26 SDK stamp from `Package.swift`,
bundled `IBM Plex Sans` and `JetBrains Mono` fonts (`Contents/Resources/Rota_Rota.bundle`),
`Sparkle.framework` 2.11.1, the `Info.plist`, and one
`Assets.car` compiled by `actool` from the Icon Composer icon (`App Icon.icon`),
the menu bar template images (`MenuIcons.xcassets`), and `HarnessLogos.xcassets`.
`scripts/draw-icon.py` writes the icon and menu bar template assets from one
geometry, `icon.json` included; change the script and rerun it rather than
editing its output.

## Signing and notarization

`create-app.sh` signs with the team's Developer ID Application identity when
the keychain has it (hardened runtime, and with `RELEASE=1` a secure
timestamp); without it the bundle is signed ad hoc and macOS treats every
build as a new app. `RELEASE=1 ./create-app.sh && ./notarize.sh` notarizes,
staples, and writes `Rota-vX.Y.Z-macOS.zip`.

Rota is not sandboxed and ships no entitlements file. The hardened runtime
does not restrict spawning child processes, so the harness CLIs and `zsh` run
as they do from a terminal. TCC charges a child's privacy requests to Rota as
the responsible process, so a routine that drives another app through
`osascript` would need `com.apple.security.automation.apple-events` (and an
`NSAppleEventsUsageDescription`); add both only when such a routine is
supported.

## Release process

A pushed annotated `vX.Y.Z` tag runs `.github/workflows/build.yml`: `rustfmt`,
500-line file check, `clippy -D warnings`, a fix-aware `osv-scanner` audit of
`Cargo.lock` (it fails only when a fixed version exists), `swiftlint --strict`,
`cargo test --workspace`, `swift test`, Python script tests, a temporary keychain with the
Developer ID identity and the notarytool profile, `RELEASE=1 ./create-app.sh`,
`./notarize.sh`, then the Sparkle `appcast.xml` (this release only, EdDSA-signed,
with the tag body embedded as Markdown release notes), the GitHub Release with
the zip, the appcast, the tag's first line as its title and its body as the
notes, and a `homebrew` job that bumps `Casks/rota.rb` in
[wiltodelta/homebrew-tap](https://github.com/wiltodelta/homebrew-tap) with the
new `version` and `sha256`. The cask sets `auto_updates true`, so Homebrew
leaves installed copies to Sparkle and only keeps fresh installs current. CI
refuses a lightweight tag, one without a body, and one that is not `vX.Y.Z` or
not above every earlier tag: Sparkle offers only a higher version. Branch and
pull request builds are signed ad hoc and uploaded as a workflow artifact.

The repository secrets it reads are `DEVELOPER_ID_P12_BASE64`,
`DEVELOPER_ID_P12_PASSWORD`, `NOTARY_KEY_P8_BASE64`, `NOTARY_KEY_ID`,
`NOTARY_ISSUER_ID`, `SPARKLE_PRIVATE_KEY` (the same set every app of the
team uses), and `HOMEBREW_TAP_DEPLOY_KEY` (the private half of the write deploy
key "rota release" on `wiltodelta/homebrew-tap`, created 2026-11-21 with no
expiry and no other copy: to rotate, generate a new pair and replace the deploy
key and the secret). Only tag builds read them; GitHub never passes them to pull requests
from forks. Their source is the 1Password item "Apple Developer ID: Victor
Kuznetsov (K2GT9Q4S6U)" (Private vault), which also holds the restore commands
and the Sparkle key.

## Sparkle

`Updater.swift` (in `Sources/Rota/Updater.swift`) drives
`SPUStandardUpdaterController` from `Contents/Frameworks/Sparkle.framework`.
`create-app.sh` copies `Sparkle.framework` from SwiftPM's verified build artifacts into `Contents/Frameworks`, adds the
`@executable_path/../Frameworks` rpath, removes its XPC services (they exist
for sandboxed apps), ships its MIT license, and signs `Autoupdate`,
`Updater.app`, the framework, `Contents/Helpers/rota`, and the app in that order.
One EdDSA key serves every app of the team; `SUPublicEDKey` in `create-app.sh` is
its public half, and `SURequireSignedFeed` makes the app reject a feed that is
not signed with it. `SUFeedURL` points at the latest release's `appcast.xml`.

## Bundle identifier

`com.wiltodelta.rota`. Keep it: the settings, notification permission and login
item are keyed to it. Only `RELEASE=1 ./create-app.sh` uses it; a development
build is `com.wiltodelta.rota.dev` with update checks off, keeps its data in
`~/Library/Application Support/Rota Dev` (or `ROTA_DATA_DIR`, which its `rota`
command passes on when it starts the app), and so runs beside the installed
Rota without reading or quitting it.

## Verify a release

Check an extracted release's launch outside the checkout as well as its signature.
Font registration resolves `Contents/Resources/Rota_Rota.bundle` inside the packaged `.app`
bundle explicitly.

```bash
gh release download vX.Y.Z -R wiltodelta/rota -p "*.zip" -D /tmp/asset-check && \
  ditto -x -k /tmp/asset-check/*.zip /tmp/asset-check/app && \
  spctl -a -vv /tmp/asset-check/app/Rota.app && \
  xcrun stapler validate /tmp/asset-check/app/Rota.app
```

Unregister the extracted copy before deleting it
(`/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u /tmp/asset-check/app/Rota.app`):
LaunchServices keeps a deleted copy registered under the bundle id otherwise.
