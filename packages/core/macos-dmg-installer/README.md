<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-macos-dmg-installer`

[![crates.io](https://img.shields.io/crates/v/nativeview-macos-dmg-installer.svg)](https://crates.io/crates/nativeview-macos-dmg-installer)
[![docs.rs](https://docs.rs/nativeview-macos-dmg-installer/badge.svg)](https://docs.rs/nativeview-macos-dmg-installer)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-macos-dmg-installer) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/macos-dmg-installer)

Single-sourced macOS double-click `.dmg` self-installer.

Opt-in via `NvAutoInstallFromDMG = true` in `Contents/Info.plist` (emitted by
`nv build --target macos --dmg`) and disabled whenever `NV_DISABLE_DMG_INSTALL=1` is set.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
