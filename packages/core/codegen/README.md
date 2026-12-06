# `nativeview-codegen` (`packages/core/codegen`)

Binary, compile-time-verified multi-target code generator for `native-view-engine` (NV).

## Compiler Architecture (`src/`)

`packages/core/codegen/src/` is structured as a three-stage compiler pipeline: **Schemas (`schema/`)** + **Frontends (`frontend/`)** -> **Target Emitters (`targets/<lang>/`)**, backed by shared crate-root utilities (`lib.rs`, `error.rs`, `naming.rs`). Host ABI data (`abi/`) is rendered from Askama 0.16 templates (`templates/`).

| Layer / Module | Purpose |
| :--- | :--- |
| `lib.rs`, `error.rs`, `naming.rs` | Crate root public re-exports (`nativeview_codegen::*`), unified `import_rn_*` / `export_*` entrypoints, structured `CodegenError`, and cross-language identifier/casing helpers. |
| `abi/` | Askama view-models over the borrowed `nativeview-abi` descriptors and any `&[&TableDesc]`: merged Core + Scene ABI, word-table field specs, golden XXH64 vectors (`mod.rs` templates + output paths, `layout.rs` C layouts for LP64 / ILP32 / i386 System V checked against `rustc`, `model.rs` view-models, `spell.rs` per-language spellings). Output lands next to the static runtimes in `packages/core/host-{cxx,swift,java,dart,ts}`. |
| `templates/` | One template per generated host file (C, Swift, Java, Dart const + `dart:ffi`, TypeScript). Every `#[template]` sets `escape = "none"`; Askama runs without its `config` feature (no `askama.toml`: its TOML parser, `basic-toml`, is unmaintained). |
| `schema/` | All IRs, `#[repr(C)]` layout computation, semantic validation, deterministic XXH64 schema hashing, and colocated `AbiFileDescriptor` bridges: |
| `schema/export.rs` | Shared export & RN import IR (`GeneratedFile`, `ParsedRnSpec`, `RnComponentSpec`, `TurboModuleSpec`, `ExportTarget`, output bundles). |
| `schema/hybrid/` | Hybrid FFI IR (`mod.rs`, `file_spec.rs`, `validate.rs`). |
| `frontend/` | All input specification parsers: |
| `frontend/rn_spec/` | React Native Fabric `*NativeComponent.{ts,js}` & TurboModule `Native*.{ts,js}` lexer and parser (`mod.rs`, `lexer.rs`, `syntax.rs`, `calls.rs`, `lowering.rs`). |
| `frontend/hybrid_spec/` | The sanctioned file frontend of `nv codegen hybrid`: declarative Hybrid FFI `.rs` specs parsed with `syn` 2 (`mod.rs` dispatch & namespace, `items.rs` enums / records / traits / C functions, `attrs.rs` attributes parsed once against key allow-lists, `types.rs` types & literals, `stack.rs` runs `syn` on a worker thread whose stack is sized from an iterative, grammar-free bound on its recursion). Every Rust form the IR cannot represent (generics, `async`, variadics, bodies, non-unit variants, `packed`, raw identifiers, `cfg`, ...) is a located parse error; `tests/golden/hybrid_spec_every_form.txt` pins the accepted output. |
| `targets/` | One cohesive directory per output language, plus unified multi-target dispatchers in `targets/mod.rs` (`generate_all_abi_files`, `generate_hybrid_target`/`generate_hybrid_all`, `generate_import_rn`, `generate_export_rn`, `generate_export_nitro_ui`): |
| `targets/c_cpp/` | C11 / C++20 / ObjC++ emitters: `import_rn` TurboModule host interface (`import_rn.rs`, std-only C++), RN iOS `.mm` / Windows RNW `.hpp` exports (`export_rn_ios.rs`, `export_rn_windows.rs`), and Hybrid FFI (`hybrid/`). |
| `targets/nitro_ui/` | `margelo/nitro-ui` 0.3.0 bare view module exporter (`Native<Name>.nitro.ts`, `<Name>.ts`, `HybridNative<Name>.swift`, `HybridNative<Name>.kt`, `nitro.json`). |
| `targets/rust/` | Rust emitters: RN import `nativeview-abi` props/event bindings (`import_rn/`), and Hybrid FFI types/vtables/codecs (`hybrid/`). |
| `targets/swift/` | Swift emitters: SwiftUI `View` export (`swiftui.rs`), and Hybrid FFI C-interop (`hybrid/`). |
| `targets/kotlin_java/` | Kotlin & Java emitters: Jetpack Compose export (`compose.rs`), pure-`NvAndroidViewSurface` Android RN Fabric `ViewManager` + `ReactPackage` export (`export_rn_android.rs`), and Kotlin/JNI Hybrid FFI (`kotlin_hybrid/`). |
| `targets/dart/` | Dart / Flutter emitters: Flutter `StatefulWidget` export (`flutter.rs`), and Hybrid FFI (`hybrid/`). |
| `targets/typescript/` | TypeScript / Web emitters: Light-DOM Web Custom Element + `.d.ts` + React `.tsx` export (`web_component.rs`), RN Fabric TS spec export (`export_rn_ts.rs`), and Hybrid FFI WASM client (`hybrid/`). |

## Generated-File Naming Invariant

Every generated file emitted by `nativeview-codegen` MUST obey one of two strict naming conventions:

- **Non-Java targets**: filename MUST include `.generated.` — `*.generated.{h,hpp,dart,ts,rs,swift,kt,cpp}` (e.g. `greeter_hybrid.generated.rs`, `GreeterHybridSpec.generated.hpp`, `nv_abi.generated.h`).
- **Java targets**: MUST live in a `generated/` package (`package io.github.nativeview.host.generated;`, e.g. `generated/NvAbi.java`, `generated/NvTables.java`).

Never add un-suffixed shim headers or symlinks alongside generated artifacts.

All generated host ABI / table / XXH64-vector files (`*.generated.*` and `packages/core/host-java/src/*/java/io/github/nativeview/host/generated/`) are **gitignored** and materialized automatically by host build hooks (CMake `cxx/cmake/NvCodegen.cmake`, Gradle `generateNvAbi`, `scripts/host-runtimes.sh`, `scripts/check-all.sh`, and CI) or on demand via `cargo run --locked -p nativeview-cli -- codegen abi`. `nativeview-codegen`'s own tests render everything in memory, so they need no generated files on disk.

## Defining Schemas (Colocated `#[derive(NvAbi)]` in Owning Packages)

Centralized `.nv.rs` spec files (`packages/core/codegen/specs/`) have been **eliminated**. Every owning crate derives `#[derive(nativeview_abi::NvAbi)]` (implemented with zero external dependencies in `packages/core/abi-macros`) directly on its real compiled `#[repr(C)]` structs, unions, and `#[repr(u8|u16|u32|i32)]` enums:

- **Compile-time single source of truth (`packages/core/abi-macros` + `packages/core/abi/src/schema.rs`)**:
  - `#[derive(NvAbi)]` emits `impl NvStructSchema` / `NvUnionSchema` / `NvEnumSchema` + `NvSchema` with `const SCHEMA` carrying `rustc`-computed `core::mem::size_of::<Self>()`, `core::mem::align_of::<Self>()`, `core::mem::offset_of!(Self, field)`, and enum discriminants.
  - Optional layout contracts (`#[nativeview_abi(size = N, size_64 = N, align = N)]` and field `#[nativeview_abi(offset = N, offset64 = N, c_type = "...")]`) emit compile-time `const` assertions automatically.
  - `nativeview-codegen`'s `abi` module renders the colocated `nativeview_abi::schema::AbiFileDescriptor` values (`core_abi_descriptor()`) straight into the host ABI templates: zero duplicated spec files and zero `wasm32` runtime bloat (dead-code-eliminated `const` metadata).
- **Direct in-process FFI (static `extern "C"` by default; optional vtables for `dlopen`/`cdylib`)**: derive `#[derive(NvAbi)]` on real `#[repr(C)]` types or construct a `nativeview_codegen::HybridFileSpec` (`HybridStructSpec`, `HybridEnumSpec`, `c_functions`, and optionally `HybridModuleSpec`/`HybridViewSpec`) directly in Rust and call `generate_hybrid_target(&spec, HybridTarget::Cpp)` (or `generate_hybrid_all`).
  - **Default for statically linked builds**: emit **direct static `extern "C"` C functions** via `HybridFileSpec::c_functions` (zero vtable, zero indirect call overhead, LTO-inlinable — e.g. `nv_clipboard_write_text(NvStrSlice text) -> int32_t`, `nv_system_env_get_theme(NvHybridNvThemeSnapshot* out_theme) -> int32_t`).
  - **Strictly optional for dynamic plugins**: emit `#[repr(C)]` function-pointer vtable structs (`HybridModuleSpec`) **only** for `dlopen` / `LoadLibrary` `cdylib` hot-reload boundaries where symbols cannot be statically linked.

## Verification & ABI Drift Check

```bash
# Run all unit, validation, adversarial security, and real-compiler execution tests
cargo test --locked -p nativeview-codegen

# Enforce zero Clippy warnings across library and tests
cargo clippy --locked -p nativeview-codegen --all-targets -- -D warnings

# Generate the 29 host files (ABI, tables, XXH64 vectors, flat-op codecs) into packages/core/host-* and verify parity
cargo run --locked -p nativeview-cli -- codegen abi && cargo run --locked -p nativeview-cli -- codegen abi --check
```
