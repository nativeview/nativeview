# Canonical `nativeview` / `nv` Rename Specification & `[INV:zero-legacy-prefix]`

This document specifies the deterministic repository-wide migration from the retired three-letter legacy prefix (`n`+`v`+`e` in all casings) to the canonical `nativeview` / `nv` naming scheme, executed by `scripts/rename-to-nativeview.py`, and defines the mechanical invariant `[INV:zero-legacy-prefix]` to enforce zero regressions in `packages/tools/arch-invariants` once flag-day lands.

> Note: This document intentionally avoids spelling the retired three-letter prefix literally so `[INV:zero-legacy-prefix]` scans the entire tree with zero exemptions.

## 1. Canonical Naming Map

### 1.1 Long Prefix (`nativeview` / `NativeView`) — Packages, Crates, Orgs, Config

| Surface | Canonical Form | Examples |
| :--- | :--- | :--- |
| Rust Cargo package names (`Cargo.toml`) | `nativeview-*` | `nativeview-abi`, `nativeview-store`, `nativeview-engine`, `nativeview-dioxus`, `nativeview-ui`, `nativeview-cli`, `nativeview-camera`, `nativeview-backend-skia`, `nativeview-docs-site` |
| Rust crate imports (`use ...`) | `nativeview_*` | `nativeview_abi::...`, `nativeview_store::...`, `nativeview_test_support::...` (exception: `packages/core/runtime` sets `[lib] name = "nv_runtime"` to emit `libnv_runtime.{dylib,so}`) |
| Cargo metadata tables | `[package.metadata.nativeview]` | `[package.metadata.nativeview.direct_host]`, `[package.metadata.nativeview.component]` |
| Workspace config file | `nativeview.toml` | `examples/embed-card/nativeview.toml` |
| npm packages | `@nativeview/*` | `@nativeview/host`, `@nativeview/web`, `@nativeview/react-native`, `@nativeview/nitro-ui`, `@nativeview/camera` |
| React Native Gradle autolink project | `:nativeview_react-native` | `implementation project(":nativeview_react-native")` |
| Java / Kotlin Maven group & package | `io.github.nativeview.*` | `io.github.nativeview.host`, `io.github.nativeview.host.generated`, `io.github.nativeview.android`, `io.github.nativeview.compose` |
| Java / Kotlin source directories & JNI | `io/github/nativeview/...`, `Java_io_github_nativeview_*` | `src/main/java/io/github/nativeview/host/`, `Java_io_github_nativeview_host_NativeRuntime_create` |
| Gradle subproject / artifact names | `nativeview-*` | `io.github.nativeview:nativeview-host-java`, `nativeview-backend-android`, `nativeview-backend-compose` |
| Dart / Flutter packages | `nativeview_*` | `nativeview_host`, `nativeview_flutter`, `nativeview_canvas_flutter`, `nativeview_standard_flutter` |
| SwiftPM packages, products & targets | `NativeView*` | `NativeViewHost`, `NativeViewHostAbi`, `NativeViewAppleCore`, `NativeViewSwiftUI`, `NativeViewCameraApple`, `NativeViewStandardSwift` (C ABI targets use `CNv*`: `CNvAbi`, `CNvHostTestABI`, `CNvWidgetsScene`) |
| CocoaPods podspec | `NativeViewReactNative.podspec` | `hosts/rn-kit/NativeViewReactNative.podspec` |
| Docs & example site | `nativeview-docs-site`, `why-nativeview.mdx` | `examples/nativeview-docs-site/`, `docs/content/getting-started/why-nativeview.mdx` |

### 1.2 Short Prefix (`nv` / `NV` / `Nv`) — CLI, C ABI, Headers, Macros, Env Vars, Types

| Surface | Canonical Form | Examples |
| :--- | :--- | :--- |
| CLI binary | `nv` | `nv build`, `nv dev`, `nv codegen abi`, `nv doctor`, `nv new module <cap>` |
| C ABI functions, structs, enums, macros | `nv_*` / `Nv*` / `NV_*` | `NvSceneView`, `nv_get_interface`, `NV_MOD_OK`, `NvNodeRow`, `NvEvent` |
| C / C++ headers, include root, CMake, runtime lib | `include/nv/...`, `Nv*.cmake`, `libnv_runtime` | `include/nv/generated/nv_abi.generated.h`, `cxx/cmake/NvCodegen.cmake`, `libnv_runtime`, `nv::` namespace, `-DNV_*` flags |
| Environment variables | `NV_*` | `NV_SDK_ROOT`, `NV_UPDATE_GOLDENS`, `NV_DEV_*`, `NV_RUNTIME_LIB` |
| Rust types, derive/attr macros | `Nv*`, `nv_*` | `#[derive(NvAbi)]`, `#[derive(NvTable)]`, `#[nv_hybrid_spec]`, `nv_policy!`, `NvSdkRoot` |
| Codegen spec filenames | `*.nv.rs` | Declarative spec filename convention |
| Swift / Kotlin / Dart / TS runtime types & generated files | `Nv*`, `nv_*.generated.*` | `NvSceneReader`, `NvTables`, `CNvAbi`, `nv_abi.generated.ts`, `nv_abi.generated.dart` |
| Table / resource / fact IDs, CSS, HTML, HTTP | `nv.*`, `data-nv-*`, `.nv-*`, `Nv-Invalidate` | `nv.visual`, `nv.res.draw_list`, `nv.fact.close_target`, `data-nv-id`, `nv-cq` |
| Cache directory | `.nv-cache` | `/.nv-cache` in `.gitignore` |

### 1.3 Fixed-Width Wire Magic Bytes (Exact Byte Length Preserved)

| Legacy Width | Canonical ASCII | Little-Endian `u32` / Note |
| :--- | :--- | :--- |
| 4-byte store wire frame (v2/v3) | `NV02` (`*b"NV02"`) | `0x3230_564E` (replaces legacy v2 magic; file ext `.nv02`) |
| 4-byte event batch / ring v2 | `NV0V` (`*b"NV0V"`) | `0x5630_564E` |
| 4-byte SSR query hydration v2 | `NV0Q` (`*b"NV0Q"`) | 4 bytes |
| 8-byte persistence state file | `NV_STATE` (`*b"NV_STATE"`) | 8 bytes (ext `.nvstate`) |
| 8-byte widget outbox op envelope | `NV_OP001` (`*b"NV_OP001"`) | 8 bytes |
| 8-byte wire/table seed labels | `NV_WIRE2`, `NV_TBLS1` | Numeric XXH64 golden seeds stay bit-identical across all 6 languages |
| Fixed-width `b"..."` file/codec magics | `b"NV_SIG01"`, `b"NV_SGD01"`, `b"NV_CRDT\0"`, `b"NV_NAV\0\0"`, `b"NV_SEARCH_INDEX\0"`, `b"NV_KITCHEN_SINK\0"`, `b"NV_STUDIO_STATE\0"`, `b"NV_HOT_PATCH\0\0\0\0"`, `b"NV_STORAGE_WAL\0\0"`, `b"NV_WAL_COMMIT\0\0\0"`, `b"NV_FORM_DRAFT_V01"`, `b"NV_FORM_DRAFT_TABLE_V01"` | Preserves exact `[u8; 8]` / `[u8; 16]` / `&[u8; 17]` / `&[u8; 23]` widths and wire offsets |

## 2. Boundary Rules & False-Positive Prevention

The migration script (`scripts/rename-to-nativeview.py`) enforces strict case-aware identifier boundaries so ordinary English words and mixed-case compounds are **never** corrupted:

1. **Exact casing only**: Only exact all-lowercase, TitleCase, or ALL-CAPS occurrences of the 3-letter prefix are eligible. Mixed-case boundaries such as `VersionVector`, `SystemEnvEvent`, `ValidationVector`, `TokenVerifier`, `liveEnvEvents`, `kotlinVersion`, `runVerticalAlign`, `MinVersion`, and `kWidgetActionVerb` are structurally impossible to match.
2. **Boundary checks**:
   - **ALL-CAPS**: Never followed by an ASCII letter (except the explicit fixed-width magic tokens and `CameraDemo`), and preceded only by non-alpha, string escape (`\n`/`\r`/`\t`), or CMake `-D`/`D` flag prefix (plus explicit `C...ABI`). Protects `CONVERT`, `CONVERSION`, `ENVELOPE`, `INVERSE`, `INVENTORY`.
   - **TitleCase**: Never followed by a lowercase ASCII letter; preceded by non-alpha, string escape, lowercase (camelCase), or known C/ObjC prefixes (`C`, `RCT`, `Wm`).
   - **Lowercase**: Never followed by a lowercase ASCII letter (except the explicit non-English compound set: `*2`, `*q`, `*v`, `*state`, `*snap`, `*wal`, `*reloc`, `*win`, `*ctx`, `*cam`, `*demo`); preceded by non-alpha (and never bare `\`, protecting `\nversion` / `\nvelope`), string escape (`\n`/`\r`/`\t`), `lib`, `-l`, or Gradle `-P`. Protects `convert`, `conversion`, `convenience`, `convention`, `converge`, `inverse`, `invert`, `invent`, `inventory`, `envelope`, `unverified`, `reinvent`, `canvas`.

## 3. Mechanical Invariant `[INV:zero-legacy-prefix]`

Once flag-day executes `scripts/rename-to-nativeview.py --apply` on `main`, wire `[INV:zero-legacy-prefix]` into `packages/tools/arch-invariants` as a registered `REPO_GUARDS` check:

- **Scope**: Every `git ls-files` tracked path and every non-binary tracked text file (plus `codegen abi` generated outputs when checked). Zero allowlist / baseline exemptions (the guard itself constructs the 3-letter pattern dynamically via `concat!("n", "ve")` or byte array `[b'n', b'v', b'e']` so the guard source also passes with zero hits).
- **Matcher**: Byte-for-byte identical boundary rules to `scripts/rename-to-nativeview.py --verify`:
  1. Path segments checked with the boundary-aware legacy matcher.
  2. File text scanned line-by-line with the exact same case-aware boundary matcher (exact lowercase, TitleCase, ALL-CAPS + explicit fixed-width magic/compound tokens; zero false positives on English words or mixed-case compounds).
- **Failure diagnostic**: Reports `<path>:<line> [<token>]: legacy prefix banned by [INV:zero-legacy-prefix]; use nativeview-* / NativeView* for packages or nv_* / Nv* / NV_* for ABI, CLI, macros, env vars, and types.`
- **Verification**:
  - Unit tests proving both positive detection (crate names, C ABI symbols, Java `dev.<legacy>.*`, `@<legacy>/*`, `-D<LEGACY>_*`, `CN<legacy>Abi`, wire magics) and negative non-detection (`convert`, `inverse`, `envelope`, `convention`, `inventory`, `unverified`, `VersionVector`, `SystemEnvEvent`, `TokenVerifier`, `kotlinVersion`, `"\nversion"`).
  - Runs in `< 150 ms` across the entire repository as part of `cargo test -p nativeview-arch-invariants`.

## 4. Flag-Day Execution Runbook

```bash
# 1. Preview
python3 scripts/rename-to-nativeview.py --dry-run

# 2. Apply atomically on clean main
python3 scripts/rename-to-nativeview.py --apply

# 3. Verify zero legacy tokens + idempotency
python3 scripts/rename-to-nativeview.py --verify
python3 scripts/rename-to-nativeview.py --apply --skip-cargo-lock
git diff --stat   # verify unchanged vs step 2 (or commit before step 3 to assert empty diff)

# 4. Regenerate ABI artifacts & verify parity
cargo run --locked -p nativeview-cli -- codegen abi
cargo run --locked -p nativeview-cli -- codegen abi --check

# 5. Full verification
cargo check --workspace --all-targets
cargo test -p nativeview-arch-invariants -p nativeview-codegen -p nativeview-cli
./scripts/host-runtimes.sh ts
```
