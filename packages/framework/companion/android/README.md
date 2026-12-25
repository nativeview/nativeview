<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-companion-android`

[![crates.io](https://img.shields.io/crates/v/nativeview-companion-android.svg)](https://crates.io/crates/nativeview-companion-android)
[![docs.rs](https://docs.rs/nativeview-companion-android/badge.svg)](https://docs.rs/nativeview-companion-android)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-companion-android) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/companion/android)

Unified Android Companion `staticlib` / `cdylib` (`libnv_companion_android.a` linked into
`libnv_android_shell.so` via `-DNV_ENABLE_COMPANION=ON`, plus standalone `cdylib` for JVM tests)
combining:
- `nativeview-runtime` (`nv_runtime_get_interface`, `nv_runtime_register_wire_bridge`, box-shape
  and linking helpers so `libnv_android_shell.so` owns one single runtime & `DirectHostRegistry`)
- `nativeview-companion` (`nv_companion_*` C ABI)
- JNI entrypoints for `io.github.nativeview.companion.NvCompanionBridge`
- Pure-Rust `rqrr` QR decode JNI entrypoint for `io.github.nativeview.camera.NativeBarcodeDecoder`
- SSRF-hardened Rust `DirectHttpEngine` (`0x0023`) registration.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
