<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-updater`

[![crates.io](https://img.shields.io/crates/v/nativeview-updater.svg)](https://crates.io/crates/nativeview-updater)
[![docs.rs](https://docs.rs/nativeview-updater/badge.svg)](https://docs.rs/nativeview-updater)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/updater) · [API Reference](https://docs.rs/nativeview-updater) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/updater)

Standalone Direct-FFI self-update and signed WASM/asset OTA capability module (`impl = "rust"`).

Provides:
- Single-source Direct-FFI schema ([`spec`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=spec)) and [`UPDATER_POLICY`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=policy%3A%3AUPDATER_POLICY).
- Embedded production configuration ([`config`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=config)), HTTP/HTTPS transport ([`transport`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=transport)), and
  shared [`build_production_engine`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=build_production_engine) factory.
- Pluggable Provider / Stager / Applier SPI ([`spi`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=spi)) with built-in NativeView signed manifests,
  Tauri `latest.json` (raw Ed25519 + Minisign `Ed`/`ED`), and Sparkle 2 `appcast.xml` providers
  ([`providers`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=providers)).
- Signed WASM + static `NVAM0001` asset OTA engine ([`ota`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=ota)) with Ed25519 verification,
  store-compliance scanning, atomic A/B crash-rollback slots with `BootToken` and `state.lock`,
  transactional live hot-swap coordination, and C boot hooks.
- Desktop native update engine ([`native`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=native)) with deterministic [`InstallOrigin`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=InstallOrigin) detection,
  `.nvdelta` (`NVDELTA1`) zstd binary patching, streaming [`DefaultPayloadStager`](https://docs.rs/nativeview-updater/latest/nativeview_updater/?search=DefaultPayloadStager), and durable
  phase-aware desktop bundle swapping.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
