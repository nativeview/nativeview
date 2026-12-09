# `nativeview-blur`

Pure-spec capability crate defining the `BlurSurface` (`nv.blur_surface`) word table and `BlurMaterial` enum.

## Role & API

- Exposes `BlurSurface` (`#[derive(NvTable)]`) with `material`, `intensity`, and optional `tint`.
- Platform leaf adapters live in sibling subdirectories (`cxx/`, `skia/`, `web/`, `apple/`, `swiftui/`, `gtk/`, `qt/`, `windows/`, `android/`, `compose/`, `dart/`, `flutter/`).

## Invariants

- Pure specification crate with zero backend or platform crate dependencies (`web-sys`, `skia-safe`, etc.).
- Optional module: core crates and backends never depend on `nativeview-blur`.

## Verification

```bash
cargo test -p nativeview-blur
```
