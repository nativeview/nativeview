# NativeView `v0.1.0` Unified Multi-Registry Release Pipeline Specification

- **Status:** Shipped (`v0.1.0` and `v0.2.0` full-catalog release launched; rate-limited `crates.io` / `pub.dev` batches & OIDC cleanup tracked in `docs/BACKLOG.md`)
- **Target Release:** `v0.1.0` baseline spec (expanded in `v0.2.0` to full 265 crates / 118 SwiftPM / 97 Maven / 61 npm / 100 pub.dev / 63 CMake SDK catalog)
- **Repository:** `https://github.com/nativeview/nativeview`
- **License:** MIT
- **Architecture Alignment:** `docs/architecture.md`, `docs/design/archive/backend-slimming.md`, `docs/progress.json`

---

## 1. Executive Summary & Locked Contracts

This specification defines the complete, single-phase `v0.1.0` release architecture for `nativeview` across **all 7 distribution channels**:

| # | Channel | Namespace / Coordinates | Wave 1 Count | Auth / Trust Model |
|---|---|---|---|---|
| 1 | **GitHub Releases** + **Homebrew Tap** | `github.com/nativeview/nativeview` + `nativeview/homebrew-tap` | 20 archives + 2 installers + `SHA256SUMS.txt` + formula | `GITHUB_TOKEN` + GitHub App + SLSA L3 (`actions/attest-build-provenance@v2`) |
| 2 | **crates.io** | `nativeview`, `nativeview-*`, `nativeview-cli` (`nv`) | **125 crates** (14 topological layers) | OIDC Trusted Publishing (`rust-lang/crates-io-auth-action@v1`) |
| 3 | **npm** | `@nativeview/*` | **17 packages** (4 kits/host + 6 CLI + 6 Web/WASM modules + `@nativeview/canvas`) | OIDC Trusted Publishing (npm CLI `>= 11.5.1`) + Sigstore Provenance |
| 4 | **SwiftPM** | `github.com/nativeview/nativeview-swift` (tag `0.1.0`) | **33 library products** + 1 `.binaryTarget` (`NvRuntime`) | GitHub App push + SHA-256 pinned `.xcframework.zip` |
| 5 | **Maven Central** | `io.github.nativeview:*` | **33 artifacts** (1 JAR + 32 AARs incl. runtime) | Sonatype Central Portal (`com.vanniktech.maven.publish`) + GPG signing |
| 6 | **pub.dev** | `nativeview_*` | **29 packages** (5 topological layers) | Tag-triggered OIDC Automated Publishing (`nativeview.org` publisher) |
| 7 | **C / C++** | `FetchContent` (`nativeview-sdk-vX.Y.Z.tar.{gz,zst}`) + `nativeviewConfig.cmake` | Dual SDK archives + 16 `nativeview::*` targets | SHA-256 + SLSA provenance on GitHub Release |

### 1.1 Canonical Naming Contract

Every public identifier, package coordinate, binary, environment variable, header, and configuration file follows one consistent naming convention:

- **Full name / package namespace:** `nativeview` (umbrella Rust crate), `nativeview-*` (modular Rust crates & Maven artifacts), `nativeview-cli` (CLI crate), `@nativeview/*` (npm scope), `io.github.nativeview:*` (Maven Central `groupId`), `nativeview_*` (pub.dev packages), `NativeView*` (SwiftPM products & Apple frameworks), `nativeview.toml` (app manifest).
- **Short prefix:** `nv` — CLI binary (`nv build`, `nv dev`, `nv run`, `nv pair`, `nv sdk`, `nv docs`, `nv doctor`, `nv xcframework`, `nv init`), C symbols (`nv_*`), C/CMake/env macros (`NV_*`, `NV_SDK_ROOT`), C/ObjC/Swift/Java ABI types (`Nv*`, `NvRuntime.xcframework`, `CNvAbi`).
- **Explicit cross-ecosystem mappings:**
  - **Java / Kotlin namespaces & Maven `groupId`:** Both Java/Kotlin source package namespaces and Maven Central `groupId` are unified under `io.github.nativeview` (e.g., `io.github.nativeview.host`, `io.github.nativeview.host.generated`, `io.github.nativeview.android`, `io.github.nativeview.compose`, `io.github.nativeview.modules.widgets`, matching `docs/design/archive/rename-spec.md`).
  - **Crate name vs executable binary name:** Rust executable crates use the full `nativeview-*` crate name and the short `nv*` binary name — `nativeview-cli` → binary `nv`, and `nativeview-skia-shell` → binary `nv-skia-shell`.
  - **Nitro UI kit metadata (`hosts/nitro-ui-kit/nitro.json`):** `environment: "bare"`, `cxxNamespace: ["nv", "kit"]`, `apple.moduleName: "NativeViewHost"`, `android.namespace: ["nv", "kit"]`, `android.cxxLibName: "NativeViewHost"`.

### 1.2 Explicit Non-Goals & Architectural Guardrails

1. **Zero GitHub Packages for public consumers.** Public consumers pull from native ecosystem registries (crates.io, npm, SwiftPM, Maven Central, pub.dev) and unauthenticated GitHub Release assets.
2. **Zero CocoaPods Trunk uploads.** CocoaPods Trunk became **read-only on December 2, 2026**. Local path `.podspec` files inside `@nativeview/rn` and `nativeview_camera_flutter` exist strictly for React Native and Flutter CocoaPods autolinking.
3. **Zero committed generated artifacts in the main monorepo (`[INV:no-committed-generated-files]`).** All `*.generated.*` and `io.github.nativeview.host.generated` files stay gitignored in `nativeview/nativeview` and are materialized strictly during CI packaging into release tarballs, npm/pub.dev/Maven packages, and the `nativeview/nativeview-swift` mirror repo tags.
4. **Zero hand-written FFI mirrors (`[INV:single-source-generated-abi]`).** Every cross-language struct, constant table, policy (`nv_policy!`), and Direct-FFI client/host binding published to npm, SwiftPM, Maven, pub.dev, and C/C++ is generated by `packages/core/codegen` from `packages/core/abi` and `packages/modules/*/src/spec.rs`.
5. **Placement discipline (`docs/design/archive/backend-slimming.md`).** Thin host kits stay in `hosts/{web-kit,rn-kit,nitro-ui-kit}` consuming published `@nativeview/host` and `io.github.nativeview:*` artifacts; capability logic stays in `packages/modules/<cap>/`; shared policy stays in `packages/core`.
6. **Zero transitive dependency from any published crate onto `publish = false` (`[INV:publish-closure-clean]`).** Enforced mechanically across normal, build, and optional Cargo dependencies in `packages/tools/arch-invariants`.

---

## 2. Unified Release Pipeline Architecture

A single annotated tag push matching GitHub Actions glob `'v[0-9]*.[0-9]*.[0-9]*'` (validated by a strict semver regex in Stage 1) drives `.github/workflows/release.yml` through six deterministic stages:

```mermaid
flowchart TD
    TAG["Tag push 'v[0-9]*.[0-9]*.[0-9]*'"] --> GATE["Stage 1: Preflight Gate\nStrict semver regex + arch-invariants + codegen abi --check\ngenerated-abi.tar.gz + Layer-0 cargo package"]
    GATE --> MAT["Stage 2: Consolidated Native Matrix (5 build runners)\nbuild-apple (1 macOS runner: XCFramework + CLI + runtimes)\nbuild-runtimes (Linux x64/arm64, Windows x64, Android 4-ABI)\n+ build-sdk & build-npm-stage (Rust-free, consume generated-abi)"]
    MAT --> GH["Stage 3: GitHub Release + SLSA Provenance\nCLI binaries, SDK .tar.{gz,zst}, NvRuntime.xcframework.zip,\nlibnv_runtime, nv-skia-shell, nv_accessibility_windows, installers, SHA256SUMS.txt"]
    GH --> CRATES["Stage 4a: crates.io\n125 crates across 14 layers\n(OIDC Trusted Publishing)"]
    GH --> MAVEN["Stage 4b: Maven Central\n33 io.github.nativeview:* artifacts\n+ repo1.maven.org 200 OK poll"]
    GH --> SWIFT["Stage 4c: SwiftPM Mirror\nnativeview/nativeview-swift tag X.Y.Z\n(.binaryTarget URL + SHA256)"]
    GH --> PUB["Stage 4d: pub.dev\n29 nativeview_* packages\n(Tag-triggered OIDC)"]
    MAVEN --> NPM["Stage 4f: npm (@nativeview/*)\n16 packages (kits depend on Maven AARs)\n(OIDC + Sigstore Provenance)"]
    CRATES --> BREW["Stage 4e: Homebrew Tap\nnativeview/homebrew-tap Formula/nativeview.rb\n(runs ONLY after 4a–4f succeed)"]
    MAVEN --> BREW
    SWIFT --> BREW
    PUB --> BREW
    NPM --> BREW
    BREW --> SMOKE["Stage 5: Clean-Room Consumer Verification\nFresh cargo, npm, SwiftPM, Gradle, dart/flutter, CMake, brew builds"]
```

### 2.1 Workflow Trigger, Permissions, Idempotency & Ordering Rules

1. **Valid GitHub Actions tag glob + strict regex gate:**
   - Workflow trigger uses valid `fnmatch` glob syntax: `on: push: tags: ['v[0-9]*.[0-9]*.[0-9]*']` (never PCRE `+` syntax).
   - Stage 1 validates `${GITHUB_REF_NAME}` against `^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$` and asserts every workspace manifest (`Cargo.toml`, `package.json`, Gradle version, `pubspec.yaml`) matches the stripped version `X.Y.Z` (or `X.Y.Z-rc.N`).
2. **Least-privilege permissions (`permissions: {}` at workflow root):**
   - Workflow root sets `permissions: {}` (deny-all).
   - Per-job permissions are strictly scoped:
     - Stage 1 / Stage 2 / Stage 5: `contents: read`
     - Stage 3 (GitHub Release + SLSA attestation): `contents: write`, `id-token: write`, `attestations: write`
     - Stage 4a (crates.io), Stage 4d (pub.dev), Stage 4f (npm): `contents: read`, `id-token: write`
     - Stage 4b (Maven Central): `contents: read` (uses `release` environment secrets via `ORG_GRADLE_PROJECT_*`)
     - Stage 4c (SwiftPM mirror) & Stage 4e (Homebrew tap): `contents: read` (mints short-lived GitHub App installation token scoped only to the target mirror/tap repo)
3. **Strict check-before-publish idempotency across every Stage 3/4 job:**
   Re-running failed jobs in GitHub Actions on the same tag MUST be 100% safe and never fail on already-published artifacts:
   - **GitHub Release (Stage 3):** check `gh release view "$TAG"`; create only if absent, upload assets only when missing or SHA-256 differs (`--clobber` on draft/incomplete uploads only).
   - **crates.io (Stage 4a):** query `https://crates.io/api/v1/crates/<name>/<ver>`; HTTP `200` → skip.
   - **Maven Central (Stage 4b):** check `https://repo1.maven.org/maven2/io/github/nativeview/<artifact>/<ver>/<artifact>-<ver>.pom`; HTTP `200` → skip publishing that artifact/bundle.
   - **SwiftPM Mirror (Stage 4c):** check `git ls-remote --tags origin "refs/tags/${VER}"`; if present, verify staged tree hash matches and skip push.
   - **pub.dev (Stage 4d):** query `https://pub.dev/api/packages/<pkg>/versions/<ver>`; HTTP `200` → skip.
   - **npm (Stage 4f):** run `npm view "<pkg>@<ver>" version`; exit `0` → skip.
   - **Homebrew Tap (Stage 4e):** runs **only after Stages 4a, 4b, 4c, 4d, and 4f all succeed** (skipped on pre-releases); checks if `Formula/nativeview.rb` already matches `version` and checksums before committing.
4. **Maven Central propagation wait:** Stage 4b polls all 6 critical coordinates (`nativeview-host-java`, `nativeview-android-runtime`, `nativeview-backend-android`, `nativeview-backend-compose`, `nativeview-widgets-android`, `nativeview-standard-android`) on `repo1.maven.org` (exponential backoff up to 35 minutes) until HTTP `200` before Stage 4f (`@nativeview/rn`, `@nativeview/nitro-ui`) and Stage 5 execute. Stage 3 (`github-release`) and Stage 4 jobs are all gated on `environment: release`, and `workflow_dispatch` with `dry_run: false` is rejected unless `github.ref_type == 'tag'`.
5. **Pre-release semantics (`v0.1.0-rc.1`):** GitHub Release is marked `prerelease: true`, npm publishes under `--tag next` (never `latest`), Homebrew tap update is skipped, and crates.io/Maven/SwiftPM/pub.dev publish `0.1.0-rc.1` for full cross-registry dry-run verification.

### 2.2 Stage 1/2 Runner Consolidation, ABI Reuse & Cache Strategy

1. **Single-source `generated-abi` artifact from Stage 1:** Immediately after `cargo xtask codegen abi --check` passes in `verify-and-codegen`, Stage 1 runs `cargo xtask codegen abi --out dist/generated-abi-stage`, archives every emitted file deterministically into `dist/generated-abi/generated-abi.tar.gz` (verifying `nv_abi.generated.h`, `nv_runtime_abi.generated.h`, `NvRuntimeAbi.java`, and `nv_wire_c11.generated.h`), and uploads it as artifact `generated-abi` (`overwrite: true`, intentionally outside the `release-*` glob). Every Stage 2–4 consumer (`build-apple`, `build-runtimes`, `build-sdk`, `build-npm-stage`, `publish-maven`, `publish-swift-mirror`, `publish-pub`, `publish-npm`) unpacks `generated-abi.tar.gz` instead of compiling `nativeview-xtask`, completely removing Rust toolchain and Cargo cache setup from the 6 non-Cargo packaging/publishing jobs (`build-sdk --skip-codegen`, `build-npm-stage`, `publish-maven`, `publish-swift-mirror`, `publish-pub --skip-codegen`, `publish-npm`).
2. **Stage 2 drops from 12 native build runners to 5:**
   - **`build-apple` (1 `macos-15` runner, replacing 5 separate macOS jobs):** Installs all 5 Apple Rust targets under one shared `Swatinem/rust-cache@v2` (`key: apple-all`), runs `scripts/build-xcframework.sh --out dist/xcframework` once, reuses `target/{aarch64,x86_64}-apple-darwin/release/libnv_runtime.a` without recompiling the staticlib, builds `nativeview-cli`, `nativeview-runtime`, and `nativeview-skia-shell --features skia-metal` for both macOS architectures, and uploads the exact per-target `release-xcframework`, `release-cli-*`, `cli-bin-*`, and `release-runtimes-*` artifacts.
   - **`build-runtimes` (4 runners: `ubuntu-22.04`, `ubuntu-22.04-arm`, `windows-latest`, and `ubuntu-22.04` for `android-all`):** Merges Linux and Windows CLI builds into the desktop runtime jobs (sharing one warm Cargo cache per target and uploading both `release-runtimes-*` and `cli-bin-*`), removing the separate `build-cli` job while keeping native `windows-latest` (`$PSNativeCommandUseErrorActionPreference = $true`) and the 4-ABI Android (`libnv_runtime.a`, `libnativeview_image.so`, `libnv_android_shell.so`) build intact.
3. **Cache & action hygiene:** Every remaining `Swatinem/rust-cache@v2` step (`verify-and-codegen`, `build-apple`, `build-runtimes`, `publish-crates`) sets `cache-on-failure: true` and restricts `save-if` to `refs/heads/main`, `refs/tags/v*`, and `refs/heads/ci/*`. All JDK setup steps use `actions/setup-java@v5`.

---

## 3. Upstream Frontend Compatibility

None needed: Dioxus (and its `[patch.crates-io]` fork) was removed from the repository in M5, and `[INV:zero-dioxus]` keeps every manifest, lockfile, and source free of it. Published crates resolve entirely from crates.io with no patch section, so Stage 1 has no upstream-compatibility job.

---

## 4. Channel 1 — GitHub Releases, SDK Tarball, Prebuilt Binaries & Homebrew

### 4.1 Complete GitHub Release Asset Manifest (`vX.Y.Z`)

| Category | Asset Filename | Contents & Build Flags |
|---|---|---|
| **CLI Binaries (5)** | `nv-vX.Y.Z-aarch64-apple-darwin.tar.xz` | Pure-Rust `nv` (`nativeview-cli`), `--release`, stripped |
| | `nv-vX.Y.Z-x86_64-apple-darwin.tar.xz` | Pure-Rust `nv`, `--release`, stripped |
| | `nv-vX.Y.Z-x86_64-unknown-linux-gnu.tar.xz` | Pure-Rust `nv`, glibc 2.31+ baseline (`ubuntu-22.04`) |
| | `nv-vX.Y.Z-aarch64-unknown-linux-gnu.tar.xz` | Pure-Rust `nv`, glibc 2.31+ baseline (`ubuntu-22.04-arm`) |
| | `nv-vX.Y.Z-x86_64-pc-windows-msvc.zip` | Pure-Rust `nv.exe`, MSVC static CRT |
| **Installers (2)** | `nativeview-installer.sh` | POSIX `sh` installer for macOS/Linux verifying `SHA256SUMS.txt` |
| | `nativeview-installer.ps1` | PowerShell installer for Windows verifying `SHA256SUMS.txt` |
| **Unified SDK (2)** | `nativeview-sdk-vX.Y.Z.tar.zst` | Fast-download zstd archive: pre-materialized `*.generated.*`, `sdk-manifest.json` (`prebuilt_codegen: true`), `CMakeLists.txt`, `cxx/`, `packages/core/host-cxx`, `packages/backends/{apple,gtk,qt,windows}`, Wave 1 module native leaves, and thin host build glue (`hosts/{android,gtk,ios,macos,qt,windows}-shell/`) |
| | `nativeview-sdk-vX.Y.Z.tar.gz` | Identical contents in gzip format for older distro CMake `FetchContent` builds whose `libarchive` lacks `zstd` |
| **Apple XCFramework (1)** | `NvRuntime.xcframework.zip` | Static `libnv_runtime.a` slices only (`ios-arm64`, `ios-arm64_x86_64-simulator`, `macos-arm64_x86_64`); zero `CNvAbi` modulemap inside slices so SwiftPM never hits duplicate-module collisions (see §7.1) |
| **Runtime Libraries (6)** | `libnv_runtime-vX.Y.Z-aarch64-apple-darwin.tar.zst` | `libnv_runtime.{a,dylib}` + `include/nv_abi.generated.h` |
| | `libnv_runtime-vX.Y.Z-x86_64-apple-darwin.tar.zst` | `libnv_runtime.{a,dylib}` + `include/nv_abi.generated.h` |
| | `libnv_runtime-vX.Y.Z-x86_64-unknown-linux-gnu.tar.zst` | `libnv_runtime.{a,so}` + `include/nv_abi.generated.h` |
| | `libnv_runtime-vX.Y.Z-aarch64-unknown-linux-gnu.tar.zst` | `libnv_runtime.{a,so}` + `include/nv_abi.generated.h` |
| | `libnv_runtime-vX.Y.Z-x86_64-pc-windows-msvc.zip` | `nv_runtime.{lib,dll,dll.lib}` + `include/nv_abi.generated.h` |
| | `libnv_runtime-vX.Y.Z-android-all.tar.zst` | `jniLibs/{arm64-v8a,x86_64,armeabi-v7a,x86}/libnv_android_shell.so` + `libnv_runtime.a` |
| **Windows UIA Bridge (1)** | `nv_accessibility_windows-vX.Y.Z-x86_64-pc-windows-msvc.zip` | Prebuilt `nv_accessibility_windows.{dll,dll.lib}` consumed by `host_cache.rs` (`prebuild_win_a11y_spec`) on Windows; optional fallback (skip with warning) when absent from a custom SDK |
| **Desktop Skia Runner (5)** | `nv-skia-shell-vX.Y.Z-aarch64-apple-darwin.tar.zst` | Prebuilt `nv-skia-shell` (Metal + CPU fallback) |
| | `nv-skia-shell-vX.Y.Z-x86_64-apple-darwin.tar.zst` | Prebuilt `nv-skia-shell` (Metal + CPU fallback) |
| | `nv-skia-shell-vX.Y.Z-x86_64-unknown-linux-gnu.tar.zst` | Prebuilt `nv-skia-shell` (Vulkan + CPU fallback) |
| | `nv-skia-shell-vX.Y.Z-aarch64-unknown-linux-gnu.tar.zst` | Prebuilt `nv-skia-shell` (Vulkan + CPU fallback) |
| | `nv-skia-shell-vX.Y.Z-x86_64-pc-windows-msvc.zip` | Prebuilt `nv-skia-shell.exe` (Direct3D 12 + CPU fallback) |
| **Integrity (1)** | `SHA256SUMS.txt` | Sorted SHA-256 checksums for every asset above |

> **Total:** 20 archives (5 CLI + 2 SDK + 1 XCFramework + 6 Runtime + 1 Win UIA + 5 Skia Shell) + 2 installers + `SHA256SUMS.txt`. Every archive is attested via `actions/attest-build-provenance@v2` (SLSA Level 3), verifiable via `gh attestation verify <file> --repo nativeview/nativeview`.

### 4.2 `nativeview-sdk` Contents, `sdk-manifest.json` & Read-Only `NV_SDK_ROOT`

**Exact `hosts/*-shell` trees packed into `nativeview-sdk-vX.Y.Z.tar.{gz,zst}`:**
- Included (6 thin native host build trees): `hosts/android-shell/`, `hosts/gtk-shell/`, `hosts/ios-shell/`, `hosts/macos-shell/`, `hosts/qt-shell/`, `hosts/windows-shell/`.
- Excluded: `hosts/skia-shell/` (distributed as prebuilt `nv-skia-shell` binaries), `hosts/web-shell/` (monorepo demo harness), `hosts/*-kit/` (distributed via npm), and all L1 modules (including `packages/modules/canvas/cxx/include/`, which W2 removes from `packages/tools/cli/src/build/export_pkg/kit_runtime.rs`).

**`sdk-manifest.json` schema (at the root of `nativeview-sdk-vX.Y.Z.tar.{gz,zst}`):**

```json
{
  "schema_version": 1,
  "version": "0.1.0",
  "abi_version": 15,
  "git_sha": "4254a8eb4...",
  "prebuilt_codegen": true,
  "generated_files_manifest": "generated-files.sha256",
  "cmake_config": "CMakeLists.txt",
  "artifacts": {
    "xcframework": {
      "url": "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip",
      "sha256": "<hex>"
    },
    "runtime": {
      "aarch64-apple-darwin": { "url": "...", "sha256": "<hex>" },
      "x86_64-apple-darwin": { "url": "...", "sha256": "<hex>" },
      "x86_64-unknown-linux-gnu": { "url": "...", "sha256": "<hex>" },
      "aarch64-unknown-linux-gnu": { "url": "...", "sha256": "<hex>" },
      "x86_64-pc-windows-msvc": { "url": "...", "sha256": "<hex>" },
      "android-all": { "url": "...", "sha256": "<hex>" }
    },
    "win_a11y": {
      "x86_64-pc-windows-msvc": { "url": "...", "sha256": "<hex>" }
    },
    "skia_shell": {
      "aarch64-apple-darwin": { "url": "...", "sha256": "<hex>" },
      "x86_64-apple-darwin": { "url": "...", "sha256": "<hex>" },
      "x86_64-unknown-linux-gnu": { "url": "...", "sha256": "<hex>" },
      "aarch64-unknown-linux-gnu": { "url": "...", "sha256": "<hex>" },
      "x86_64-pc-windows-msvc": { "url": "...", "sha256": "<hex>" }
    }
  }
}
```

**Updated `NV_SDK_ROOT` resolution & strict read-only contract in `nativeview-cli`:**
1. Explicit `--sdk-root <DIR>` CLI flag
2. `$NV_SDK_ROOT` environment variable
3. Local monorepo checkout detection (ancestor containing `hosts/` + `packages/core/abi`, no `sdk-manifest.json`)
4. Version-pinned cache `$XDG_CACHE_HOME/nativeview/sdk/vX.Y.Z/` (macOS: `~/Library/Caches/nativeview/sdk/vX.Y.Z/`, Windows: `%LOCALAPPDATA%\nativeview\sdk\vX.Y.Z\`), auto-populated on first `nv build` / `nv dev` / `nv sdk install` from GitHub Releases with SHA-256 verification.
5. **Read-only invariant:** Whenever `NV_SDK_ROOT` resolves to a packaged SDK (detected by `sdk-manifest.json`), `nv` treats `NV_SDK_ROOT` as **strictly read-only** — it NEVER creates `target/`, CMake build trees, generated headers, or temporary staging directories inside `NV_SDK_ROOT`. All build intermediates live under the consumer app's `target/nv-build/` (or `--out-dir`), and downloaded prebuilt archives unpack into the sibling read-only cache `$XDG_CACHE_HOME/nativeview/prebuilt/vX.Y.Z/`.

### 4.3 Homebrew Tap (`github.com/nativeview/homebrew-tap`)

Stage 4e runs **after Stages 4a–4f all pass** (and is skipped on pre-releases), updating `Formula/nativeview.rb` idempotently with all four macOS/Linux CLI bottle URLs and SHA-256 hashes from `SHA256SUMS.txt` (`brew install nativeview/tap/nativeview` → installs `nv`).

---

## 5. Channel 2 — crates.io Wave 1 Specification

### 5.1 Workspace Audit & Tightened Curation Rationale

A mechanical audit of all **215 Cargo workspace members** against `[INV:publish-closure-clean]` and `cargo metadata --no-deps` (`publish != false`) established the live publishable closure:

1. **Wave 1 production closure: 125 crates across 14 topological layers:** Dynamically computed by `scripts/publish-crates.sh` from `cargo metadata` (every workspace crate with `publish != false`, zero normal/build/optional dependencies on any `publish = false` crate):
   - **30 core crates** (`packages/core/*`: `abi`, `abi-macros`, `app`, `codec`, `codegen`, `compositor`, `crdt`, `engine`, `hash`, `host-services`, `hybrid-macros`, `hybrid-spec`, `interop`, `layout`, `macos-dmg-installer`, `physics`, `reactive`, `resources`, `runtime`, `store`, `style`, `style-live`, `style-lower`, `style-macros`, `style-syntax`, `tables`, `text`, `view`, `view-macros`, `view-syntax`, `wire`, `wire-core`).
   - **5 Rust backends** (`packages/backends/*`: `headless`, `skia`, `skia-desktop`, `web`, `web-runtime`).
   - **20 framework crates** (`packages/framework/*`: full UI, routing, RPC, server, SSR, Hyper/Web/WASI-P2 HTTP, Query, Sync, i18n, Icons, Math, Timer, MDX, Docs).
   - **69 capability module & renderer-leaf crates** (`packages/modules/*`: core controls, specs, and verified Skia/Web/WGPU leaves with `publish != false`).
   - **2 publishable tool crates** (`nativeview-cli` binary `nv`, `nativeview-module-build`) + **1 umbrella facade crate** (`nativeview`).
2. **`cargo package` blockers caught by the audit (all fixed in W1):**
   - **Dev-dependency version trap:** Root `[workspace.dependencies]` sets `version = "0.1.0"` on `publish = false` dev-only crates (`nativeview-test-support`, `nativeview-golden`, `nativeview-bench-schema`, `nativeview-progress-schema`, `nativeview-scaffold`). Because `version` is set, `cargo package` retains them as crates.io dev-deps instead of stripping path-only dev-deps. **Fix:** remove `version` from those 5 entries in root `[workspace.dependencies]`.
   - **`[[bench]]` packaging conflict with `nativeview-test-support` (8 relocated bench targets):** Move `CountingAlloc`-backed Criterion benchmark targets from Wave 1 crates (`cli`, `http-wasip2`, `layout`, `runtime`) into `packages/tools/bench` (`publish = false`, updating `packages/tools/arch-invariants/src/hygiene/bench.rs` to recognize workspace-centralized benchmarks) so `nativeview-test-support` remains strictly `publish = false` and every Wave 1 crate passes `cargo package --locked` **without `--no-verify`**.
   - **Path dependency missing `version`:** `packages/framework/sync/Cargo.toml` (`nativeview-interop`) and `packages/modules/storage/Cargo.toml` (`nativeview-abi`) omit `version = "0.1.0"`. **Fix:** add `version = "0.1.0"`.
   - **Missing `description` & bloated module tarballs:** Populate `description`, `readme = "README.md"`, `homepage.workspace = true`, `repository.workspace = true`, `keywords`, and `categories` on all 125 Wave 1 crates; add tight `include = [...]` arrays on `clipboard`, `linking`, and `system-env` (whose `build.rs` scripts already have zero `..` parent-dir reads) so `android/`, `apple/` SwiftPM wrappers, `dart/`, and `example/` subtrees are excluded from Rust tarballs.
   - **Out-of-crate `include_str!` test fixtures:** Self-contain external fixture files inside `packages/core/hybrid-spec`, `packages/core/hybrid-macros`, and `packages/core/codegen`.
   - **Explicit `publish = false`:** Set `publish = false` on all 91 non-Wave-1 crates (examples, both Rust host shells, internal tools, cdylib/internal helpers, and non-Wave-1 modules).

### 5.2 `nativeview-cli` vs `nativeview-xtask` Split & Standalone Coupling Points

W1 splits `packages/tools/cli` into a slim, pure-Rust, zero-`skia-safe` user CLI (`nativeview-cli`) and a monorepo-only contributor tool (`nativeview-xtask`, `publish = false`):

| Crate | Path | Binary | `publish` | Workspace Dependencies | Commands Owned |
|---|---|---|---|---|---|
| **`nativeview-cli`** | `packages/tools/cli` | `nv` | **Wave 1** (Layer 6) | `nativeview-abi`, `nativeview-store`, `nativeview-tables`, `nativeview-engine`, `nativeview-codegen`, `nativeview-wire-core`, `nativeview-wire`, `nativeview-mdx` (8 pure-Rust crates; **zero `skia-safe`**, **zero `dioxus-core`**, **zero `build.rs` scanning `../../modules/*`**) | `nv init` / `nv new` (external app templates), `nv dev` (desktop hot-reload via prebuilt `nv-skia-shell` + `--web` standalone `[features] web` PWA mode), `nv build` (`desktop`, `ios-sim`, `android`, `web`, `web-pkg`, `rn-pkg`, `nitro-ui-pkg`, `--kit rn\|nitro-ui`), `nv run`, `nv pair`, `nv xcframework`, `nv sdk` (`install`, `path`, `verify`), `nv docs` (`validate`, `build`, `serve` taking `--site-package <crate>` or `[docs]` in `nativeview.toml`), `nv doctor` |
| **`nativeview-xtask`** | `packages/tools/xtask` | `xtask` (`cargo xtask ...`) | `false` | Full workspace (`codegen`, all modules via `build.rs`, `bench-schema`, `progress-schema`, `scaffold`, `backend-headless`, `backend-skia`, `backend-web`, `runtime`) | `cargo xtask codegen abi [--check]`, `cargo xtask inspect` *(moved here to keep `nv` zero-`dioxus-core`)*, `cargo xtask progress ...`, `cargo xtask bench ...`, `cargo xtask new module\|scene-fact`, `cargo xtask prerender` (workspace examples), `cargo xtask docs-site` (repo `nativeview-docs-site` build & `--with-examples` brotli/wasm-opt bundle automation), `cargo xtask release-stage` |

**6 live CLI monorepo-coupling points decoupled in W1/W2 (so `nv` works standalone against read-only `NV_SDK_ROOT`):**
1. `packages/tools/cli/src/build/host_cache.rs` (`prebuild_runtime_spec`, `prebuild_win_a11y_spec`, `build_skia_shell`): resolve prebuilt `libnv_runtime`, `nv_accessibility_windows.{dll,dll.lib}` (optional on Windows if absent), and `nv-skia-shell` from `sdk-manifest.json` cache; fall back to `cargo build --manifest-path <sdk_root>/Cargo.toml` **only** when running inside a monorepo checkout.
2. `packages/tools/cli/src/build/apple/ios_bundle.rs`: link prebuilt `NvRuntime.xcframework` / `libnv_runtime.a` from `sdk-manifest.json` cache.
3. `packages/tools/cli/src/build/android/bundle.rs`: stage prebuilt Android `jniLibs/` from `sdk-manifest.json` (or resolve `io.github.nativeview:nativeview-android-runtime:X.Y.Z` via Gradle).
4. `packages/tools/cli/src/build/export_pkg/native_libs.rs`: pull `NvRuntime.xcframework` and Android `.so`s from `sdk-manifest.json` cache; remove L1 `canvas/cxx/include` from `packages/tools/cli/src/build/export_pkg/kit_runtime.rs`.
5. `packages/tools/cli/src/dev/` (`skia.rs`, `web.rs`, `session.rs`): spawn prebuilt `nv-skia-shell` for desktop; for `nv dev --web`, compile and serve the consumer app's standalone `[features] web` target (`nativeview-backend-web-runtime`) in PWA/WASM mode with zero dependency on `hosts/web-shell`.
6. `packages/tools/cli/src/build/apple/xcframework.rs`: migrate from `find_workspace_root()` to `resolve_sdk_root`.

### 5.3 Exact Wave 1 Publishable Crate Graph (125 Crates, 14 Topological Layers)

Verified mechanically via `cargo metadata --no-deps` and `[INV:publish-closure-clean]`: **0 normal, build, or optional dependencies** from any crate below onto any `publish = false` crate.

| Layer | Count | Crates (`nativeview-*`) |
|---|---|---|
| **Layer 0** | 5 | `nativeview-abi-macros`, `nativeview-hash`, `nativeview-i18n`, `nativeview-physics`, `nativeview-timer` |
| **Layer 1** | 3 | `nativeview-codec`, `nativeview-hybrid-spec`, `nativeview-view-syntax` |
| **Layer 2** | 6 | `nativeview-abi`, `nativeview-crdt`, `nativeview-graph-layout`, `nativeview-hybrid-macros`, `nativeview-rpc`, `nativeview-view-macros` |
| **Layer 3** | 5 | `nativeview-codegen`, `nativeview-query`, `nativeview-server`, `nativeview-store`, `nativeview-wire-core` |
| **Layer 4** | 14 | `nativeview-canvas`, `nativeview-charts`, `nativeview-gauge`, `nativeview-http-hyper`, `nativeview-http-wasip2`, `nativeview-http-web`, `nativeview-island`, `nativeview-media-fit`, `nativeview-module-build`, `nativeview-resources`, `nativeview-sync`, `nativeview-tables`, `nativeview-text-input`, `nativeview-wire` |
| **Layer 5** | 5 | `nativeview-engine`, `nativeview-mdx`, `nativeview-rpc-wire`, `nativeview-style`, `nativeview-sync-web` |
| **Layer 6** | 6 | `nativeview-accessibility`, `nativeview-date-text`, `nativeview-layout`, `nativeview-motion`, `nativeview-reactive` |
| **Layer 7** | 17 | `nativeview-backend-headless`, `nativeview-button`, `nativeview-checkbox`, `nativeview-color-picker`, `nativeview-compositor`, `nativeview-date-picker`, `nativeview-image`, `nativeview-interop`, `nativeview-progress`, `nativeview-scroll-physics`, `nativeview-segmented-control`, `nativeview-select`, `nativeview-slider`, `nativeview-stepper`, `nativeview-svg`, `nativeview-time-picker`, `nativeview-toggle` |
| **Layer 8** | 4 | `nativeview-backend-skia`, `nativeview-host-services`, `nativeview-icons`, `nativeview-view` |
| **Layer 9** | 30 | `nativeview-adaptive-paint`, `nativeview-app`, `nativeview-backend-web`, `nativeview-button-skia`, `nativeview-canvas-skia`, `nativeview-checkbox-skia`, `nativeview-clipboard`, `nativeview-color-picker-skia`, `nativeview-date-picker-skia`, `nativeview-gpu-canvas`, `nativeview-icons-macros`, `nativeview-image-skia`, `nativeview-linking`, `nativeview-math`, `nativeview-native-component`, `nativeview-notifications`, `nativeview-progress-skia`, `nativeview-runtime`, `nativeview-segmented-control-skia`, `nativeview-select-skia`, `nativeview-shader`, `nativeview-share`, `nativeview-slider-skia`, `nativeview-stepper-skia`, `nativeview-system-env`, `nativeview-text-input-skia`, `nativeview-time-picker-skia`, `nativeview-toggle-skia`, `nativeview-web-auth`, `nativeview-web-html` |
| **Layer 10** | 25 | `nativeview-backend-skia-desktop`, `nativeview-backend-web-runtime`, `nativeview-button-web`, `nativeview-checkbox-web`, `nativeview-cli`, `nativeview-color-picker-web`, `nativeview-date-picker-web`, `nativeview-gpu-canvas-skia`, `nativeview-gpu-canvas-wgpu`, `nativeview-haptics`, `nativeview-native-component-skia`, `nativeview-native-component-web`, `nativeview-progress-web`, `nativeview-query-view`, `nativeview-router`, `nativeview-segmented-control-web`, `nativeview-select-web`, `nativeview-shortcuts`, `nativeview-slider-web`, `nativeview-stepper-web`, `nativeview-sync-view`, `nativeview-time-picker-web`, `nativeview-toggle-web`, `nativeview-tv`, `nativeview-web-html-web` |
| **Layer 11** | 3 | `nativeview-ssr`, `nativeview-sync-server`, `nativeview-ui` |
| **Layer 12** | 1 | `nativeview-docs` |
| **Layer 13** | 1 | `nativeview` *(umbrella facade crate at `packages/nativeview/`)* |
| **Total** | **125** | **27 core + 5 backends + 20 framework + 70 modules + 2 tools (`nativeview-cli`, `nativeview-module-build`) + 1 umbrella** |

### 5.4 Exact `nativeview` Umbrella Facade Feature Table (`packages/nativeview/Cargo.toml`)

Every feature in `packages/nativeview/Cargo.toml` activates **only** crates inside the 125-crate Wave 1 closure:

| Feature | Default | Enables | Target Use Case |
|---|---|---|---|
| `core` | Yes | `nativeview-abi`, `nativeview-codec`, `nativeview-hash`, `nativeview-store`, `nativeview-tables`, `nativeview-engine`, `nativeview-host-services`, `nativeview-interop` | Minimal Dioxus + NodeStore app (`export_nv_app!`) |
| `ui` | Yes | `core`, `nativeview-ui`, `nativeview-charts`, `nativeview-date-text`, `nativeview-gauge`, `nativeview-motion`, `nativeview-progress`, `nativeview-toggle`, `nativeview-web-html`, `nativeview-i18n`, `nativeview-timer` | Full OKLCH themed accessible UI kit + animations |
| `router` | Yes | `core`, `nativeview-router` | Typed stack/tab routing + deep links + Web History API |
| `headless` | No | `core`, `nativeview-layout`, `nativeview-backend-headless` | Headless semantic/layout testing & Frame-0 prerender |
| `desktop` | No | `core`, `nativeview-layout`, `nativeview-resources`, `nativeview-runtime`, `nativeview-backend-skia`, `nativeview-backend-skia-desktop` | Embedded winit + Skia desktop runner |
| `web` | No | `core`, `nativeview-layout`, `nativeview-backend-web`, `nativeview-backend-web-runtime`, `nativeview-island`, `nativeview-web-html` | Browser WASM DOM + hydration runtime |
| `ssr` | No | `web`, `nativeview-ssr`, `nativeview-http-hyper`, `nativeview-server`, `nativeview-query`, `nativeview-query-view` | Streaming Declarative Shadow DOM SSR over Hyper |
| `rpc` | No | `nativeview-rpc`, `nativeview-server`, `nativeview-http-hyper` | Typed integer-keyed CBOR RPC + Tag64 invalidation |
| `rpc-web` | No | `nativeview-rpc`, `nativeview-query`, `nativeview-http-web` | Browser `fetch` RPC + query client |
| `rpc-wasip2` | No | `nativeview-rpc`, `nativeview-server`, `nativeview-http-wasip2` | WASI Preview 2 (`wasi:http`) edge handler |
| `rpc-wire` | No | `rpc`, `nativeview-wire-core`, `nativeview-wire`, `nativeview-rpc-wire` | QUIC / WebTransport / WSS multiplexed RPC + push |
| `query` | No | `core`, `nativeview-query`, `nativeview-query-view`, `nativeview-timer` | Reactive flat-SoA query cache & optimistic mutations |
| `sync` | No | `core`, `nativeview-sync`, `nativeview-sync-view`, `nativeview-wire-core` | Multiplayer CRDT + presence client primitives |
| `sync-web` | No | `sync`, `nativeview-sync-web` | Browser WebTransport / WSS binary sync driver |
| `sync-server` | No | `sync`, `nativeview-sync-server`, `nativeview-wire`, `nativeview-http-hyper`, `nativeview-server` | Unified SDUI + multiplayer sync server |
| `fullstack` | No | `ui`, `router`, `rpc`, `query`, `ssr`, `sync` | Complete fullstack Rust app preset |
| `docs` | No | `ui`, `router`, `nativeview-mdx`, `nativeview-docs`, `nativeview-island`, `nativeview-clipboard`, `nativeview-system-env` | Fumadocs-inspired documentation shell |
| `tv` | No | `core`, `nativeview-tv` | Spatial D-Pad / Gamepad focus engine (`ui/spatial-focus`) |
| `codegen` | No | `nativeview-codegen`, `nativeview-hybrid-spec`, `nativeview-hybrid-macros`, `nativeview-module-build` | Third-party capability module authoring kit |
| `full` | No | `fullstack`, `desktop`, `docs`, `tv`, `rpc-wire`, `rpc-web`, `rpc-wasip2`, `sync-web`, `sync-server` | All Wave 1 library capabilities (CI / docs.rs full check) |

### 5.5 Exact Crates Staying `publish = false` (90 Crates)

| Category | Count | Crates (`publish = false`) | Reason / Wave 2 Promotion Criteria |
|---|---|---|---|
| **Examples** | 12 | `nativeview-docs-site`, `nativeview-docs-site-cdylib`, `nativeview-embed-card`, `nativeview-example-issues-api`, `nativeview-example-issues-client`, `nativeview-example-issues-server`, `nativeview-example-issues-wasip2`, `nativeview-example-kitchen-sink`, `nativeview-example-kitchen-sink-app`, `nativeview-studio-sync-server`, `nativeview-studio-workspace`, `nativeview-studio-workspace-app` | Workspace demo & dogfood applications; never published to crates.io. |
| **Rust Host Shells** | 2 | `nativeview-skia-shell`, `nativeview-web-shell` | `nv-skia-shell` ships as a prebuilt GitHub Release binary; `hosts/web-shell` hardcodes workspace demos. |
| **Internal Core / Framework** | 2 | `nativeview-runtime-cdylib`, `nativeview-hybrid-web` | Internal `cdylib` packaging target and internal WASM host binding helper. |
| **Internal & Dev Tools** | 15 | `nativeview-abi-codegen`, `nativeview-arch-invariants`, `nativeview-bench`, `nativeview-bench-schema`, `nativeview-golden`, `nativeview-host-conformance`, `nativeview-host-fixtures`, `nativeview-import-rn-tests`, `nativeview-progress-schema`, `nativeview-repo-tools`, `nativeview-scaffold`, `nativeview-test-support`, `nativeview-web-dom-bench`, `nativeview-workspace-hack`, `nativeview-xtask` | Monorepo CI guards, benchmarks, golden diffing, fixture generators, contributor scaffolding, workspace-hack, and test allocator. |
| **Deferred & Non-Wave-1 Modules / Leaves** | 58 | `nativeview-accessibility-web`, `nativeview-accessibility-windows`, `nativeview-app-scene`, `nativeview-app-scene-web`, `nativeview-assets`, `nativeview-blur`, `nativeview-blur-skia`, `nativeview-blur-web`, `nativeview-camera`, `nativeview-camera-skia`, `nativeview-camera-web`, `nativeview-canvas-web`, `nativeview-charts-skia`, `nativeview-charts-web`, `nativeview-clipboard-web`, `nativeview-date-text-skia`, `nativeview-date-text-web`, `nativeview-desktop-menu`, `nativeview-desktop-menu-web`, `nativeview-filesystem`, `nativeview-gauge-skia`, `nativeview-gauge-web`, `nativeview-haptics-web`, `nativeview-image-web`, `nativeview-inspector`, `nativeview-inspector-skia`, `nativeview-inspector-web`, `nativeview-island-web`, `nativeview-layout-yoga`, `nativeview-linking-web`, `nativeview-motion-skia`, `nativeview-motion-web`, `nativeview-notifications-web`, `nativeview-secure-store`, `nativeview-shader-skia`, `nativeview-shader-web`, `nativeview-share-web`, `nativeview-shortcuts-web`, `nativeview-storage`, `nativeview-storage-web`, `nativeview-svg-macros`, `nativeview-svg-skia`, `nativeview-svg-web`, `nativeview-system-env-web`, `nativeview-text-input-web`, `nativeview-tv-web`, `nativeview-video`, `nativeview-video-skia`, `nativeview-video-web`, `nativeview-web-auth-web`, `nativeview-web-element`, `nativeview-web-element-web`, `nativeview-webview`, `nativeview-webview-web`, `nativeview-widgets`, `nativeview-widgets-macros`, `nativeview-widgets-view`, `nativeview-widgets-web` | Deferred to Wave 2 crates.io release or distributed via prebuilt host/SDK packages (`accessibility-windows` DLL, etc.). |

### 5.6 Mechanical Invariant `[INV:publish-closure-clean]`

Add a workspace invariant in `packages/tools/arch-invariants` asserting:
1. Every crate explicitly sets either `publish = false` OR satisfies every crates.io metadata check (`description`, `license`, `repository`, `readme`, `version`).
2. Zero crates with `publish != false` have any normal, build, or optional dependency (direct or transitive) on any crate with `publish = false`.
3. Zero crates with `publish != false` have a `dev-dependency` on a `publish = false` crate that carries a `version` requirement.
4. Zero crates with `publish != false` have `build.rs`, `[[bench]]`, or `include_str!`/`include_bytes!` references escaping their own crate directory or importing `publish = false` dev-deps.

### 5.7 crates.io OIDC Publishing & Rate-Limit Strategy

- **Rate limits:** crates.io enforces **5 burst + 1 every 10 minutes** for brand-new crate names (`v0.1.0` launch of 125 new crates = ~20 hours without a burst grant) and **30 burst + 1/minute** for subsequent versions (`v0.1.1+` = ~94 minutes).
- **Mandatory pre-tag gate (§12.6):** Obtain written confirmation of a temporary new-crate burst grant from `help@crates.io` at least 7 days before `v0.1.0`.
- **Resumable layer publisher (`scripts/publish-crates.sh`):** Checks `https://crates.io/api/v1/crates/<name>/<ver>` (HTTP 200 → skip), publishes Layer 0 → Layer 13, polls the crates.io sparse index between layers, honors HTTP `429 Retry-After`, and supports proactive `--pace-seconds <N>` / `NV_CRATES_PACE_SECONDS` throttling with post-sleep OIDC token refresh.
- **OIDC transition:** `v0.1.0-rc.1` creates all 125 crate names using a temporary 24-hour `publish-new`-scoped token in the `release` GitHub Environment, immediately followed by configuring Trusted Publishing (`rust-lang/crates-io-auth-action@v1`) on all 125 crates and revoking the bootstrap token before tagging `v0.1.0`.

---

## 6. Channel 3 — npm (`@nativeview/*`, OIDC Trusted Publishing)

**Module packages (Web/WASM modules, ADR-017 / ADR-018):** an `impl = "host"` module's package
(`@nativeview/clipboard`, …) ships the generated host-implementer types (`Hybrid<Cap>Host`,
`Hybrid<Cap>Events`, `Create<Cap>Host`) plus the module's checked browser host
`web/js/host.js` (`create<Cap>Host`, export `./host`), the same file the Rust web leaf ships as a
`wasm-bindgen` snippet, so JS embedders can install it. An `impl = "rust"` module's package ships
`<Pascal>Client` (with `.fromWasm(...)` over `@nativeview/host`'s `DirectWasmHost` and
`.fromTransport(...)` over `NvServiceTransport`).

### 6.1 Live Repository Audit Findings (Fixed in W3)

1. **Monorepo-relative import & TS compilation (`dist/`):**
   - `hosts/web-kit/src/index.ts` currently does `export * from '../../../packages/core/host-ts/src/codecs.ts';`, and `packages/core/host-ts` has `private: true`.
   - **Fix:** Flip `@nativeview/host` to public, replace the relative import in `@nativeview/web` with `"dependencies": { "@nativeview/host": "0.1.0" }`, and add `tsconfig.build.json` with **`"rewriteRelativeImportExtensions": true`** to emit clean ESM `.js` + `.d.ts` into `dist/` for **all 4 core/kit packages** (`@nativeview/host`, `@nativeview/web`, `@nativeview/rn`, `@nativeview/nitro-ui`).
2. **React Native kit (`@nativeview/rn`) autolinking, podspec & iOS min version:**
   - **CocoaPods skips `prepare_command` on `:path` pods** (such as `node_modules/@nativeview/rn`). Never rely on `prepare_command`! Instead, `NativeViewReactNative.podspec` invokes a lightweight Ruby helper during podspec evaluation that checks `$NV_SDK_ROOT` / `~/.cache/nativeview/sdk/v0.1.0/` first and downloads + SHA-256-verifies `NvRuntime.xcframework.zip` on cache miss (plus an optional `postinstall` prefetch script).
   - Rewrite `HEADER_SEARCH_PATHS` from `../../hosts/rn-kit/ios/...` to `$(PODS_TARGET_SRCROOT)/ios/...`, bump `s.platforms = { :ios => "16.0" }` (aligned with `NvRuntime.xcframework` and `NativeViewApple`), add `hosts/rn-kit/react-native.config.js` for RN CLI autolinking, and replace `../../..` in `hosts/rn-kit/android/build.gradle` with Maven Central dependencies (`io.github.nativeview:nativeview-{host-java,backend-android,android-runtime}:0.1.0`).
3. **Nitro UI kit (`@nativeview/nitro-ui`) SwiftPM & Gradle script plugin:**
   - Downgrade `hosts/nitro-ui-kit/Package.swift` from `// swift-tools-version: 6.4` to **`// swift-tools-version: 6.0`**, stamping `.binaryTarget(name: "NvRuntime", url: ".../NvRuntime.xcframework.zip", checksum: "<sha256>")` at pack time and staging `ios/nv-host/` inside the published tarball.
   - `hosts/nitro-ui-kit/android/build.gradle` is applied via `apply from:` onto Nitro UI's `:runtime` library project (not a standalone Gradle subproject). Replace unconditional `../../..` `java.srcDir` reaches with:
     ```groovy
     if (findProperty("nativeviewLocalDev")?.toString()?.toBoolean()) {
       def nvRepoRoot = new File(buildscript.sourceFile.parentFile, "../../..").canonicalFile
       android.sourceSets.main.java.srcDirs(
         new File(nvRepoRoot, "packages/core/host-java/src/main/java"),
         new File(nvRepoRoot, "packages/backends/android/src/main/java")
       )
       android.sourceSets.main.jniLibs.srcDir(new File(buildscript.sourceFile.parentFile, "src/main/jniLibs"))
     } else {
       dependencies {
         api("io.github.nativeview:nativeview-host-java:0.1.0")
         api("io.github.nativeview:nativeview-backend-android:0.1.0")
         api("io.github.nativeview:nativeview-android-runtime:0.1.0")
       }
     }
     ```
4. **Honest `@nativeview/<module>` Wave 1 scope:**
   - Live TypeScript codegen (`packages/core/codegen/src/hybrid/typescript/`) emits **browser/WASM linear-memory TS (`<stem>_hybrid.generated.ts`) only** — zero Node-API `.node` prebuilds and zero JSI-Nitro module codegen exist today.
   - Wave 1 therefore publishes **only the 6 Direct-FFI modules with verified browser/WASM TS bindings**, exporting `"."` and `"./web"` over `@nativeview/host`. Node-API (`./node`), JSI-Nitro module bindings (`./nitro`), and web-less desktop/OS modules (`@nativeview/filesystem`, `@nativeview/secure-store`, `@nativeview/desktop-menu`) are explicitly deferred to Wave 2.

### 6.2 Exact `v0.1.0` `@nativeview/*` Package Graph (17 Packages)

| Group | Package | Source Path | Exports / Runtime Targets | Dependencies |
|---|---|---|---|---|
| **Core & Kits (4)** | `@nativeview/host` | `packages/core/host-ts` | `.`, `./codecs` (`dist/` ESM `.js` + `.d.ts` + materialized core `dist/generated/`) | *(zero deps)* |
| | `@nativeview/web` | `hosts/web-kit` | `.` (`dist/` ESM `.js` + `.d.ts`; browser runtime helpers + codecs) | `@nativeview/host` |
| | `@nativeview/rn` | `hosts/rn-kit` | `.` (`dist/`) + `react-native.config.js` + `NativeViewReactNative.podspec` (iOS 16+, Ruby cache/fetch helper) + `android/build.gradle` (Maven AARs) | `@nativeview/host`; peers: `react >= 19`, `react-native >= 0.87` |
| | `@nativeview/nitro-ui` | `hosts/nitro-ui-kit` | `.` (`dist/`) + `nitro.json` (`environment: "bare"`, `cxxNamespace: ["nv", "kit"]`, `NativeViewHost`) + `Package.swift` (Swift 6.0, `.binaryTarget` URL+SHA256) + `android/build.gradle` (`apply from:` Maven injection) | `@nativeview/host`; peers: `nitro-core >= 1.0.0-alpha.0`, `nitro-ui-renderer >= 0.3.0` |
| **CLI Binaries (6)** | `@nativeview/cli` | `packages/tools/cli-npm` *(new)* | `bin: { "nv": "./bin/nv.js" }` thin launcher dispatching to platform binary | `optionalDependencies`: 5 platform packages below |
| | `@nativeview/cli-darwin-arm64` | staged in CI | `bin/nv` (`os: ["darwin"]`, `cpu: ["arm64"]`) | *(none)* |
| | `@nativeview/cli-darwin-x64` | staged in CI | `bin/nv` (`os: ["darwin"]`, `cpu: ["x64"]`) | *(none)* |
| | `@nativeview/cli-linux-x64` | staged in CI | `bin/nv` (`os: ["linux"]`, `cpu: ["x64"]`) | *(none)* |
| | `@nativeview/cli-linux-arm64` | staged in CI | `bin/nv` (`os: ["linux"]`, `cpu: ["arm64"]`) | *(none)* |
| | `@nativeview/cli-win32-x64` | staged in CI | `bin/nv.exe` (`os: ["win32"]`, `cpu: ["x64"]`) | *(none)* |
| **Wave 1 Browser/WASM Modules (6)** | `@nativeview/app-scene` | `packages/modules/app-scene/js` *(new)* | `.`, `./web` (codegen `<stem>_hybrid.generated.ts` — Direct-FFI `0x001A`) | `@nativeview/host` |
| | `@nativeview/camera` | `packages/modules/camera/js` *(new)* | `.`, `./web` (Direct-FFI `0x0019`) | `@nativeview/host` |
| | `@nativeview/clipboard` | `packages/modules/clipboard/js` *(new)* | `.`, `./web` (Direct-FFI `0x0010`) | `@nativeview/host` |
| | `@nativeview/haptics` | `packages/modules/haptics/js` *(new)* | `.`, `./web` (Direct-FFI `0x0016`) | `@nativeview/host` |
| | `@nativeview/linking` | `packages/modules/linking/js` *(new)* | `.`, `./web` (Direct-FFI `0x0013`) | `@nativeview/host` |
| | `@nativeview/system-env` | `packages/modules/system-env/js` *(new)* | `.`, `./web` (Direct-FFI `0x0014`) | `@nativeview/host` |
| **Generated Module Decoders (1)** | `@nativeview/canvas` | `packages/modules/canvas/js` | `.` (codegen `nv_canvas_tables` + `nv_draw_list` flat-op validator / decoder, materialized `dist/ts/`) | `@nativeview/host` |

### 6.3 npm OIDC Trusted Publishing Workflow

- Uses Node 22 + **npm CLI `>= 11.5.1`** with job-scoped `permissions: { contents: read, id-token: write }` — **zero `NPM_TOKEN` secrets** after initial bootstrap.
- Publish order: (1) `@nativeview/host`, (2) 5 `@nativeview/cli-*` platform binaries + `@nativeview/web` + 6 `@nativeview/<module>` packages, (3) `@nativeview/cli`, `@nativeview/rn`, `@nativeview/nitro-ui` (after Stage 4b Maven Central readiness poll).
- Each package checks `npm view "<pkg>@<ver>" version` before running `npm publish --access public` (automatic OIDC + Sigstore provenance). Enforce **"Require two-factor authentication and disallow tokens"** on all 17 packages post-bootstrap.

---

## 7. Channel 4 — SwiftPM (`nativeview/nativeview-swift` Mirror) & Apple Distribution

### 7.1 Mirror Architecture & Collision-Free `CNvAbi`

Because SwiftPM resolves one root `Package.swift` per Git repository tag (while the monorepo holds 22 per-module `Package.swift` files with relative `.package(path: "../../...")` references), Stage 4c materializes a clean release tree into `github.com/nativeview/nativeview-swift` and tags it `0.1.0`:

- **Single `module CNvAbi` ownership (zero duplicate-module collision):**
  - `Sources/CNvAbi/include/` in the SwiftPM mirror is the **sole** definition of `module CNvAbi`, exporting **all 4** materialized ABI headers via one `module.modulemap`:
    1. `nv_abi.generated.h`
    2. `nv_tables.generated.h`
    3. `nv_runtime_abi.generated.h`
    4. `nv_wire_c11.generated.h`
  - `NvRuntime.xcframework.zip` ships **only the static `libnv_runtime.a` slices** (zero embedded `CNvAbi` `module.modulemap` inside `.xcframework` slices), guaranteeing SwiftPM never hits a `redefinition of module 'CNvAbi'` compiler error.
- **Root `Package.swift` (`// swift-tools-version: 6.0`):**
  - **`platforms: [.iOS(.v16), .macOS(.v13)]`** — strictly matching the exact slices built into `NvRuntime.xcframework.zip` (`ios-arm64`, `ios-arm64_x86_64-simulator`, `macos-arm64_x86_64`). Tier-3 platforms (tvOS, watchOS, visionOS) remain available via `nv xcframework` and defer to Wave 2 once Tier-3 slices are added to the release matrix.
  - Single `.binaryTarget`:
    ```swift
    .binaryTarget(
        name: "NvRuntime",
        url: "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip",
        checksum: "<sha256-from-SHA256SUMS.txt>"
    )
    ```
  - Materialized `*.generated.swift` / `*.generated.h` committed **only** inside the mirror repository tag; zero relative `../../` paths.

### 7.2 Exact Wave 1 SwiftPM Products (33 Library Products + 1 Binary Target)

**Audit fixes in W4:**
- `packages/packs/standard-swift/Package.swift` currently path-depends on three L1 modules (`webview`, `video`, `canvas`). W4 removes those 3 L1 modules from `NativeViewStandardSwift` for Wave 1 while keeping M5/M6 extracted `media-fit`, `image`, and `text-input` products.
- `packages/modules/camera/apple/Sources/NativeViewCameraAppleCore/internal.h` currently falls back to `#include "../../../..."` when `<nv/camera/nv_camera_policy.generated.h>` is not on the include path. `cargo repo release swift-mirror` stages `nv/camera/nv_camera_policy.generated.h` inside `CameraHybridAbi`, and W4 removes the relative fallback include in `internal.h`.
- `NativeViewWidgetsProviderApple` uses iOS 17 / macOS 14 WidgetKit APIs; W4 adds `@available(iOS 17, macOS 14, *)` guards so the unified mirror's `platforms: [.iOS(.v16), .macOS(.v13)]` compiles cleanly without raising the package floor.

| Layer | Product Name | Monorepo Source | Notes |
|---|---|---|---|
| **Binary (1)** | `NvRuntime` | GitHub Release `NvRuntime.xcframework.zip` | Static `libnv_runtime.a` slices (`ios-arm64`, `ios-sim` universal, `macos` universal; zero conflicting modulemap) |
| **Core & Backends (5)** | `CNvAbi` | `packages/core/host-swift` + all 4 materialized ABI headers | Sole `module CNvAbi` definition |
| | `NativeViewHost` | `packages/core/host-swift` | Pure Swift `SceneReader`, `XXH64`, `NvBinValue`, `WireCodec` |
| | `NativeViewHostAbi` | `packages/core/host-swift` | `NvRuntime` FFI wrappers, `WindowManagerHost`, `DirectHybridHost` (depends on `CNvAbi` + `NvRuntime`) |
| | `NativeViewAppleCore` | `packages/backends/apple` | ARC ObjC CoreText, Frame-0, shared Apple surface core |
| | `NativeViewApple` | `packages/backends/apple` | SwiftUI `NvAppleSurfaceRepresentable` wrapper over UIKit / AppKit (`iOS`/`macOS`/`tvOS`/`visionOS`) |
| | `NativeViewWatchOS` | `packages/backends/watchos` | Pure SwiftUI `NvSurfaceRepresentable` backend (`watchOS`) |
| **Wave 1 Modules (27)** | `NativeViewAppSceneApple` | `packages/modules/app-scene` | Direct-FFI `0x001A` (macOS/iOS/SwiftUI) |
| | `NativeViewAppleImageCore` | `packages/modules/image/apple` | ARC ObjC ImageIO decoder & cache core (M6) |
| | `NativeViewCameraApple` | `packages/modules/camera` | Direct-FFI `0x0019` Swift surface |
| | `NativeViewCameraAppleCore` | `packages/modules/camera/apple` | ObjC AVFoundation / Metal texture core (`nv_camera_policy.generated.h` staged in `CameraHybridAbi`) |
| | `NativeViewChartsApple` | `packages/modules/charts` | Native Swift Charts renderer |
| | `NativeViewClipboardApple` | `packages/modules/clipboard` | NSPasteboard / UIPasteboard |
| | `NativeViewDateTextApple` | `packages/modules/date-text` | SwiftUI / WidgetKit date/timer leaf |
| | `NativeViewDesktopMenuApple` | `packages/modules/desktop-menu` | AppKit menu bar & status item (`NSStatusItem`) |
| | `NativeViewFilesystemApple` | `packages/modules/filesystem` | `NSOpenPanel` / `UIDocumentPickerViewController` |
| | `NativeViewGaugeApple` | `packages/modules/gauge` | Native SwiftUI `Gauge` leaf |
| | `NativeViewHapticsApple` | `packages/modules/haptics` | CoreHaptics / `UIImpactFeedbackGenerator` + batching |
| | `NativeViewImageApple` | `packages/modules/image/apple` | Swift image table mirror & placement helpers (M6) |
| | `NativeViewImageWatchOS` | `packages/modules/image/watchos` | SwiftUI image component leaf (M6) |
| | `NativeViewLinkingApple` | `packages/modules/linking` | URL open & deep-link queue |
| | `NativeViewLinkingTables` | `packages/modules/linking` | Runtime-free linking table constants shared with WidgetKit `.appex` |
| | `NativeViewMediaFit` | `packages/modules/media-fit/apple` | Shared aspect-ratio & sampling placement math (M5/M6) |
| | `NativeViewProgressApple` | `packages/modules/progress` | Native SwiftUI `ProgressView` leaf |
| | `NativeViewSecureStoreApple` | `packages/modules/secure-store` | Apple Keychain (`SecItem*`) |
| | `NativeViewSvgApple` | `packages/modules/svg` | Swift SVG picture helpers |
| | `NativeViewSvgAppleCore` | `packages/modules/svg/apple` | CoreGraphics SVG path renderer |
| | `NativeViewSvgWatchOS` | `packages/modules/svg/watchos` | Slot-indexed `NvSvgPaintComponent` |
| | `NativeViewSystemEnvApple` | `packages/modules/system-env` | Theme, Dynamic Type, locale, reduced motion |
| | `NativeViewTextInputApple` | `packages/modules/text-input/apple` | Swift text-input table mirror & hints (M6) |
| | `NativeViewTextInputWatchOS` | `packages/modules/text-input/watchos` | SwiftUI text-input component leaf (M6) |
| | `NativeViewToggleApple` | `packages/modules/toggle` | Native SwiftUI `Toggle` leaf |
| | `NativeViewWidgetsHostApple` | `packages/modules/widgets` | Host app WidgetKit/ActivityKit bridge (`0x001D`) |
| | `NativeViewWidgetsProviderApple` | `packages/modules/widgets` | `.appex` TimelineProvider + SwiftUI widget renderer |
| **Standard Pack (1)** | `NativeViewStandardSwift` | `packages/packs/standard-swift` | Umbrella re-exporting Core + SwiftUI + Wave 1 Apple OS, SVG, M5/M6 visual (`media-fit`, `image`, `text-input`), and SwiftUI leaf modules (L1 `webview`, `video`, `canvas` deferred to Wave 2) |

**Excluded from Wave 1 SwiftPM mirror (L1):** `blur`, `canvas`, `video`, `webview`.

**CocoaPods Policy:** CocoaPods Trunk is read-only since December 2, 2026. Zero specs are published to Trunk. `NativeViewReactNative.podspec` (inside `@nativeview/rn`) and `nativeview_camera_flutter.podspec` (inside `nativeview_camera_flutter`) remain local path podspecs exclusively for React Native and Flutter CocoaPods autolinking.

---

## 8. Channel 5 — Maven Central (`io.github.nativeview:*`)

### 8.1 Live Gradle Audit Findings (Fixed in W4)

1. **`hosts/compose-kit` does not exist:** Its code was consolidated into `packages/backends/compose` and `packages/packs/standard-android` during backend slimming.
2. **Coordinate normalization required:**
   - Unify both Maven `groupId` and Java/Kotlin source package namespaces under **`io.github.nativeview`** across all Gradle modules (per §1.1 and `docs/design/archive/rename-spec.md`).
   - Standardize `packages/modules/camera/android` artifact to **`nativeview-camera-android`** (removing the inconsistent `-module-` infix).
   - Add missing `group = "io.github.nativeview"` to `packages/modules/tv/android/build.gradle.kts`.
3. **Unified multi-project Gradle publish build (`com.vanniktech.maven.publish` 0.35.0):**
   - Add `gradle/publish-settings.gradle.kts` + `build-logic/` convention plugin using the current non-deprecated Vanniktech 0.35.0 Central Portal DSL (pinned at 0.35.0 for Gradle 8.13 `-c` compatibility):
     ```kotlin
     mavenPublishing {
         publishToMavenCentral(automaticRelease = true)
         signAllPublications()
         coordinates("io.github.nativeview", project.name, version.toString())
         pom { /* MIT license, nativeview/nativeview SCM & developer metadata */ }
     }
     ```
   - CI publishes with:
     ```bash
     ./gradlew -c gradle/publish-settings.gradle.kts publishAndReleaseToMavenCentral --no-daemon
     ```
   - Followed immediately by polling `https://repo1.maven.org/maven2/io/github/nativeview/nativeview-standard-android/${VER}/nativeview-standard-android-${VER}.pom` until HTTP `200` before Stage 4f (npm kits) and Stage 5 execute.
4. **Native JNI distribution (module-free runtime AAR + self-contained widgets JNI AAR):**
   - `io.github.nativeview:nativeview-android-runtime` packages 4-ABI `jniLibs/{arm64-v8a,x86_64,armeabi-v7a,x86}/libnv_android_shell.so` (pure core/runtime JNI, zero module coupling per `docs/design/archive/backend-slimming.md`), consumed by `nativeview-backend-android`, `nativeview-backend-compose`, `@nativeview/rn`, and `@nativeview/nitro-ui`.
   - `packages/modules/widgets/android/jni/CMakeLists.txt` (`WidgetsJni.cpp`) is **not** linked into `libnv_android_shell.so`. Therefore, `io.github.nativeview:nativeview-widgets-android` compiles and bundles its own 4-ABI `libnv_widgets_jni.so` inside its AAR via AGP `externalNativeBuild { cmake { path = file("jni/CMakeLists.txt") } }`, keeping `nativeview-android-runtime` module-free.

### 8.2 Exact Wave 1 Maven Central Artifacts (33 Artifacts)

All artifacts publish under `groupId = "io.github.nativeview"`, `version = "0.1.0"`, Java 11/17 bytecode compatibility, with `-sources.jar` / `-javadoc.jar` and `.asc` GPG signatures (matching post-M6 `packages/packs/standard-android/build.gradle.kts` after W4 trims L1 `canvas-{android,compose}`):

| # | Maven Coordinate (`io.github.nativeview:*`) | Packaging | Monorepo Source | Transitive Internal Deps |
|---|---|---|---|---|
| 1 | `io.github.nativeview:nativeview-host-java` | JAR (JVM) | `packages/core/host-java` | *(none)* |
| 2 | `io.github.nativeview:nativeview-android-runtime` | AAR (4-ABI `libnv_android_shell.so`) | `hosts/android-shell` + `libnv_runtime` | *(none)* |
| 3 | `io.github.nativeview:nativeview-backend-android` | AAR | `packages/backends/android` | `nativeview-host-java`, `nativeview-android-runtime` |
| 4 | `io.github.nativeview:nativeview-backend-compose` | AAR | `packages/backends/compose` | `nativeview-host-java`, `nativeview-backend-android` |
| 5 | `io.github.nativeview:nativeview-adaptive-paint-android` | AAR | `packages/modules/adaptive-paint/android` | `nativeview-host-java` |
| 6 | `io.github.nativeview:nativeview-app-scene-android` | AAR | `packages/modules/app-scene/android` | `nativeview-host-java` |
| 7 | `io.github.nativeview:nativeview-camera-android` | AAR | `packages/modules/camera/android` | `nativeview-host-java` |
| 8 | `io.github.nativeview:nativeview-charts-android` | AAR | `packages/modules/charts/android` | `nativeview-host-java` |
| 9 | `io.github.nativeview:nativeview-charts-compose` | AAR | `packages/modules/charts/compose` | `nativeview-charts-android`, `nativeview-backend-compose` |
| 10 | `io.github.nativeview:nativeview-clipboard-android` | AAR | `packages/modules/clipboard/android` | `nativeview-host-java` |
| 11 | `io.github.nativeview:nativeview-date-text-android` | AAR | `packages/modules/date-text/android` | `nativeview-host-java` |
| 12 | `io.github.nativeview:nativeview-date-text-compose` | AAR | `packages/modules/date-text/compose` | `nativeview-date-text-android`, `nativeview-backend-compose` |
| 13 | `io.github.nativeview:nativeview-filesystem-android` | AAR | `packages/modules/filesystem/android` | `nativeview-host-java` |
| 14 | `io.github.nativeview:nativeview-gauge-android` | AAR | `packages/modules/gauge/android` | `nativeview-host-java` |
| 15 | `io.github.nativeview:nativeview-gauge-compose` | AAR | `packages/modules/gauge/compose` | `nativeview-gauge-android`, `nativeview-backend-compose` |
| 16 | `io.github.nativeview:nativeview-haptics-android` | AAR | `packages/modules/haptics/android` | `nativeview-host-java` |
| 17 | `io.github.nativeview:nativeview-image-android` | AAR | `packages/modules/image/android` | `nativeview-host-java`, `nativeview-media-fit-android` |
| 18 | `io.github.nativeview:nativeview-image-compose` | AAR | `packages/modules/image/compose` | `nativeview-image-android`, `nativeview-media-fit-android`, `nativeview-backend-compose` |
| 19 | `io.github.nativeview:nativeview-linking-android` | AAR | `packages/modules/linking/android` | `nativeview-host-java` |
| 20 | `io.github.nativeview:nativeview-media-fit-android` | AAR | `packages/modules/media-fit/android` | *(none)* |
| 21 | `io.github.nativeview:nativeview-progress-android` | AAR | `packages/modules/progress/android` | `nativeview-host-java` |
| 22 | `io.github.nativeview:nativeview-progress-compose` | AAR | `packages/modules/progress/compose` | `nativeview-progress-android`, `nativeview-backend-compose` |
| 23 | `io.github.nativeview:nativeview-secure-store-android` | AAR | `packages/modules/secure-store/android` | `nativeview-host-java` |
| 24 | `io.github.nativeview:nativeview-svg-android` | AAR | `packages/modules/svg/android` | `nativeview-host-java` |
| 25 | `io.github.nativeview:nativeview-svg-compose` | AAR | `packages/modules/svg/compose` | `nativeview-svg-android`, `nativeview-backend-compose` |
| 26 | `io.github.nativeview:nativeview-system-env-android` | AAR | `packages/modules/system-env/android` | `nativeview-host-java` |
| 27 | `io.github.nativeview:nativeview-text-input-android` | AAR | `packages/modules/text-input/android` | `nativeview-host-java` |
| 28 | `io.github.nativeview:nativeview-text-input-compose` | AAR | `packages/modules/text-input/compose` | `nativeview-text-input-android`, `nativeview-backend-compose` |
| 29 | `io.github.nativeview:nativeview-toggle-android` | AAR | `packages/modules/toggle/android` | `nativeview-host-java` |
| 30 | `io.github.nativeview:nativeview-toggle-compose` | AAR | `packages/modules/toggle/compose` | `nativeview-toggle-android`, `nativeview-backend-compose` |
| 31 | `io.github.nativeview:nativeview-tv-android` | AAR | `packages/modules/tv/android` | *(none)* |
| 32 | `io.github.nativeview:nativeview-widgets-android` | AAR (bundles 4-ABI `libnv_widgets_jni.so`) | `packages/modules/widgets/android` | `nativeview-host-java`, `adaptive-paint`, `media-fit`, `image`, `svg`, `gauge`, `progress`, `date-text`, `toggle` |
| 33 | `io.github.nativeview:nativeview-standard-android` | AAR | `packages/packs/standard-android` | `host-java`, `backend-{android,compose}`, `app-scene`, `clipboard`, `filesystem`, `haptics`, `linking`, `secure-store`, `system-env`, `media-fit`, and Wave 1 `{charts,date-text,gauge,image,progress,svg,text-input,toggle}-{android,compose}` |

**Unpublished Gradle projects (4):** `packages/modules/canvas/{android,compose}`, `packages/modules/camera/flutter/android` (embedded inside `nativeview_camera_flutter` pub.dev plugin), and `packages/modules/widgets/example/android` (example app).

---

## 9. Channel 6 — pub.dev (`nativeview_*`, OIDC Automated Publishing)

### 9.1 Live `pubspec.yaml` Audit Findings (Fixed in W5)

1. **All 31 Dart/Flutter packages currently set `publish_to: none` and use relative `path:` dependencies.**
2. **SDK constraint bump for Dart Pub Workspaces:** Existing `pubspec.yaml` files declare `sdk: ">=3.3.0"`, `">=3.4.0"`, or `">=3.5.0"`. Dart Pub Workspaces (`resolution: workspace`) require **`sdk: ^3.6.0`** (Flutter `>= 3.27.0`). Adding a root `pubspec.yaml` with `workspace:` lets every package declare versioned pub.dev dependencies (`nativeview_host: ^0.1.0`) while resolving locally in development.
3. **`.pubignore` semantics for all 3 generated Dart locations:** When a package contains `.pubignore`, `dart`/`flutter pub publish` uses `.pubignore` **instead of** `.gitignore`. Therefore, **omitting `*.generated.*` from `.pubignore`** automatically ships all 3 generated Dart locations (`lib/src/generated/`, `lib/nv_*.generated.dart`, and `lib/src/*_{hybrid,tables,policy}.generated.dart`), while `.pubignore` explicitly excludes:
   ```gitignore
   build/
   .dart_tool/
   test/**/*.generated.dart
   test/goldens/
   ```
4. **Naming normalization & Flutter iOS camera manifest:**
   - Standardize `packages/modules/camera/dart` → `nativeview_camera_dart`, `packages/modules/media-fit/dart` → `nativeview_media_fit_dart`, and `packages/modules/blur/flutter` → `nativeview_blur_flutter`.
   - `packages/modules/camera/flutter/` currently has `darwin/` and `android/` with **no `ios/` directory**. W5 creates `packages/modules/camera/flutter/ios/` (or wires `sharedDarwinSource: true` with the required Flutter iOS plugin podspec manifest in `ios/`) so `flutter pub publish --dry-run` and iOS plugin registration pass cleanly.
5. **Audit fix in `packages/packs/standard-flutter/pubspec.yaml`:** Remove L1 `blur_flutter` and `canvas_flutter` from `nativeview_standard_flutter` for Wave 1 while keeping the 15 M5/M6 Wave 1 Dart/Flutter packages (`media-fit` + `{charts,date-text,gauge,image,progress,text-input,toggle}` `{dart,flutter}`).

### 9.2 Exact Wave 1 pub.dev Packages (29 Packages, 5 Topological Layers)

| Layer | Package Name | Tool | Source Path | Internal Deps (`^0.1.0`) |
|---|---|---|---|---|
| **Layer 0 (2)** | `nativeview_host` | `dart` | `packages/core/host-dart` | *(none)* |
| | `nativeview_media_fit_dart` | `dart` | `packages/modules/media-fit/dart` | *(none)* |
| **Layer 1 (16)** | `nativeview_flutter` | `flutter` | `packages/backends/flutter` | `nativeview_host` |
| | `nativeview_camera_dart` | `dart` | `packages/modules/camera/dart` | `nativeview_host` |
| | `nativeview_charts_dart` | `dart` | `packages/modules/charts/dart` | `nativeview_host` |
| | `nativeview_clipboard_dart` | `dart` | `packages/modules/clipboard/dart` | `nativeview_host` |
| | `nativeview_date_text_dart` | `dart` | `packages/modules/date-text/dart` | `nativeview_host` |
| | `nativeview_filesystem_dart` | `dart` | `packages/modules/filesystem/dart` | `nativeview_host` |
| | `nativeview_gauge_dart` | `dart` | `packages/modules/gauge/dart` | `nativeview_host` |
| | `nativeview_haptics_dart` | `dart` | `packages/modules/haptics/dart` | `nativeview_host` |
| | `nativeview_image_dart` | `dart` | `packages/modules/image/dart` | `nativeview_host`, `nativeview_media_fit_dart` |
| | `nativeview_linking_dart` | `dart` | `packages/modules/linking/dart` | `nativeview_host` |
| | `nativeview_progress_dart` | `dart` | `packages/modules/progress/dart` | `nativeview_host` |
| | `nativeview_secure_store_dart` | `dart` | `packages/modules/secure-store/dart` | `nativeview_host` |
| | `nativeview_svg_dart` | `dart` | `packages/modules/svg/dart` | `nativeview_host` |
| | `nativeview_system_env_dart` | `dart` | `packages/modules/system-env/dart` | `nativeview_host` |
| | `nativeview_text_input_dart` | `dart` | `packages/modules/text-input/dart` | `nativeview_host` |
| | `nativeview_toggle_dart` | `dart` | `packages/modules/toggle/dart` | `nativeview_host` |
| **Layer 2 (1)** | `nativeview_flutter_test_support` | `flutter` | `packages/tools/test-support/flutter` | `nativeview_host`, `nativeview_flutter` |
| **Layer 3 (9)** | `nativeview_camera_flutter` | `flutter` | `packages/modules/camera/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_camera_dart` |
| | `nativeview_charts_flutter` | `flutter` | `packages/modules/charts/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_charts_dart` |
| | `nativeview_date_text_flutter` | `flutter` | `packages/modules/date-text/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_date_text_dart` |
| | `nativeview_gauge_flutter` | `flutter` | `packages/modules/gauge/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_gauge_dart` |
| | `nativeview_image_flutter` | `flutter` | `packages/modules/image/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_image_dart`, `nativeview_media_fit_dart` |
| | `nativeview_progress_flutter` | `flutter` | `packages/modules/progress/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_progress_dart` |
| | `nativeview_svg_flutter` | `flutter` | `packages/modules/svg/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_svg_dart` |
| | `nativeview_text_input_flutter` | `flutter` | `packages/modules/text-input/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_text_input_dart` |
| | `nativeview_toggle_flutter` | `flutter` | `packages/modules/toggle/flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_toggle_dart` |
| **Layer 4 (1)** | `nativeview_standard_flutter` | `flutter` | `packages/packs/standard-flutter` | `nativeview_host`, `nativeview_flutter`, `nativeview_{charts,date_text,gauge,image,progress,svg,text_input,toggle}_flutter`, `nativeview_{clipboard,filesystem,haptics,linking,secure_store,system_env}_dart` |

**Staying `publish_to: none` (3 L1 packages, Wave 2):** `nativeview_blur_flutter` (`packages/modules/blur/flutter`), `nativeview_canvas_dart` (`packages/modules/canvas/dart`), `nativeview_canvas_flutter` (`packages/modules/canvas/flutter`).

### 9.3 pub.dev Tag-Triggered OIDC Constraints

- pub.dev OIDC automated publishing **strictly requires** a Git tag ref (`refType: tag`) and job-scoped `permissions: { contents: read, id-token: write }`.
- CI installs the Flutter SDK (`subosito/flutter-action@v2`, stable channel, providing both `flutter` and `dart`), unpacks the Stage 1 `generated-abi` archive (no Rust toolchain needed), runs `flutter pub get` at workspace root, and publishes Layer 0 → Layer 4 sequentially via `scripts/publish-pub.sh --skip-codegen` (invoking `flutter pub publish` for `sdk: flutter` packages and `dart pub publish` for pure-Dart packages, checking `https://pub.dev/api/packages/<pkg>` before uploading).

---

## 10. Channel 7 — C / C++ (`FetchContent` + `install()` / `nativeviewConfig.cmake`)

### 10.1 Zero-Rust Consumer Flow (`FetchContent`)

C and C++20 applications consume `nativeview-sdk-vX.Y.Z.tar.gz` (universal compatibility with all distro CMake `libarchive` builds) or `.tar.zst` (faster download on CMake with zstd) directly from GitHub Releases with zero Rust toolchain required:

```cmake
include(FetchContent)
FetchContent_Declare(
  nativeview
  URL https://github.com/nativeview/nativeview/releases/download/v0.1.0/nativeview-sdk-v0.1.0.tar.gz
  URL_HASH SHA256=<sha256-from-SHA256SUMS.txt>
)
# Supply prebuilt libnv_runtime from GitHub Releases (zero Rust required):
set(NV_RUNTIME_PREBUILT_LIB "${CMAKE_BINARY_DIR}/deps/libnv_runtime.a" CACHE FILEPATH "")
FetchContent_MakeAvailable(nativeview)

target_link_libraries(my_app PRIVATE
  nativeview::host_cxx
  nativeview::runtime
  nativeview::backend_qt          # or backend_gtk / backend_apple
  nativeview::os_modules
)
```

### 10.2 `sdk-manifest.json` Prebuilt Codegen & `install()` Support

1. **Prebuilt codegen auto-detection (`cxx/cmake/NativeViewCodegen.cmake`):** When `${NV_SDK_ROOT}/sdk-manifest.json` exists with `"prebuilt_codegen": true`, CMake automatically sets `NV_SKIP_CODEGEN=ON` and validates the presence of the pre-materialized `packages/core/host-cxx/include/nv/generated/*.generated.h` headers instead of invoking `cargo` or `nv`.
2. **Prebuilt runtime auto-detection (`cxx/cmake/NativeViewRuntime.cmake`):** When `NV_RUNTIME_PREBUILT_LIB` is set OR `${NV_SDK_ROOT}/lib/<target-triple>/libnv_runtime.{a,lib}` exists, CMake creates an `IMPORTED` `nativeview::runtime` target directly and sets `NV_RUNTIME_SKIP_CARGO=ON`.
3. **Standard `install()` & `find_package(nativeview 0.1.0 REQUIRED)`:** A new top-level `CMakeLists.txt` (at the root of `nativeview-sdk-vX.Y.Z.tar.{gz,zst}`, matching `sdk-manifest.json`'s `"cmake_config": "CMakeLists.txt"`) uses `GNUInstallDirs` + `CMakePackageConfigHelpers` to configure `cxx/cmake/nativeviewConfig.cmake.in` and install `nativeviewConfig.cmake`, `nativeviewConfigVersion.cmake` (`SameMinorVersion` for `0.x`), and `nativeviewTargets.cmake` into `${CMAKE_INSTALL_LIBDIR}/cmake/nativeview/`.

**Exported Wave 1 CMake Targets (16 real targets + 1 opt-in experimental):**
- **Core (2):** `nativeview::host_cxx` (C11/C++20 `INTERFACE`), `nativeview::runtime` (`STATIC`/`SHARED` imported `libnv_runtime`)
- **Backends (4 + 1 opt-in):** `nativeview::backend_apple`, `nativeview::backend_gtk`, `nativeview::backend_qt`, `nativeview::backend_qt_quick` *(plus opt-in experimental `-DNV_ENABLE_EXPERIMENTAL_WINDOWS_BACKEND=ON` for `nativeview::backend_windows` while L1 MSVC QA completes)*
- **OS & Direct-FFI Modules (10):** `nativeview::os_modules` (aggregate from `cxx/os-modules/CMakeLists.txt`) plus the 9 Direct-FFI C++ module targets generated via `nv_define_os_module` (`nativeview::app_scene_cxx`, `nativeview::camera_cxx`, `nativeview::clipboard_cxx`, `nativeview::desktop_menu_cxx`, `nativeview::filesystem_cxx`, `nativeview::haptics_cxx`, `nativeview::linking_cxx`, `nativeview::secure_store_cxx`, `nativeview::system_env_cxx`).

---

## 11. Parallel Implementation Plan (Workstreams W1–W6)

Once the atomic `nativeview` / `nv` rename lands on `main`, **W1 through W5 execute in parallel** in isolated worktrees (`isolation: "worktree"`), and **W6** integrates all five into `.github/workflows/release.yml` and executes the `v0.1.0-rc.1` staging dry run.

```mermaid
flowchart LR
    REN["Atomic Rename on main"] --> W1["W1: Cargo Wave 1 (125),\nUmbrella, CLI/xtask,\nDioxus & Bench Cleanup"]
    REN --> W2["W2: GitHub Releases,\nSDK .tar.{gz,zst}, CMake,\nInstallers & Homebrew"]
    REN --> W3["W3: npm @nativeview/* (16)\nKits, CLI Wrappers &\n6 Browser/WASM Modules"]
    REN --> W4["W4: SwiftPM Mirror,\nXCFramework &\nMaven Central Gradle"]
    REN --> W5["W5: Dart Pub Workspace,\n.pubignore &\npub.dev OIDC"]
    W1 --> W6["W6: Unified release.yml,\nv0.1.0-rc.1 Dry Run &\nClean-Room Smoke Suite"]
    W2 --> W6
    W3 --> W6
    W4 --> W6
    W5 --> W6
```

> **Historical (W1–W6 plan):** Dioxus steps below (fork cleanup, `check-upstream-dioxus.sh`, `ci-upstream-dioxus`) are obsolete since Dioxus was removed in M5 ([INV:zero-dioxus]).

### Workstream W1 — Cargo Wave 1 (125 Crates), `nativeview` Umbrella, `nativeview-cli` / `nativeview-xtask` Split & Dioxus Fork Cleanup

- **Scope & Files:**
  - `Cargo.toml`: remove `version = "0.1.0"` from the 5 `publish = false` dev-only entries in `[workspace.dependencies]`; add `packages/nativeview` and `packages/tools/xtask` to `members`.
  - `packages/core/dioxus/Cargo.toml` & `packages/framework/ui/Cargo.toml`: drop the 2 `dioxus-core/subsecond` feature forwards; update `docs/UPSTREAM.md` with opt-in `[patch.crates-io]` instructions.
  - `packages/framework/sync/Cargo.toml` & `packages/modules/storage/Cargo.toml`: add missing `version = "0.1.0"` on path deps.
  - All 125 Wave 1 `Cargo.toml` files: populate `description`, `readme`, `homepage.workspace`, `repository.workspace`, `keywords`, `categories`, and tight `include = [...]` arrays on `clipboard`, `linking`, and `system-env`.
  - All 91 non-Wave-1 `Cargo.toml` files: set `publish = false`.
  - Move the 8 `nativeview-test-support`-dependent `[[bench]]` targets (`cli`, `http-wasip2`, `layout`, `runtime`) into `packages/tools/bench` (`publish = false`) and update `packages/tools/arch-invariants/src/hygiene/bench.rs`.
  - `packages/core/{hybrid-spec,hybrid-macros,codegen}`: self-contain out-of-crate `include_str!` test fixtures.
  - `packages/nativeview/{Cargo.toml,src/lib.rs,README.md}`: create umbrella facade crate implementing the §5.4 feature table.
  - `packages/tools/cli/` & `packages/tools/xtask/`: split repo-internal subcommands (`codegen`, `inspect`, `progress`, `bench`, `new module`, `new scene-fact`, `prerender`, `docs-site`) and `build.rs` module scanner into `nativeview-xtask`; slim `nativeview-cli` (`nv`) to pure-Rust workspace deps; add `nv sdk install|path|verify`, `nv docs --site-package`, standalone `nv dev --web`, and decouple the 6 CLI coupling points (`host_cache.rs`, `ios_bundle.rs`, `android/bundle.rs`, `native_libs.rs`, `dev/`, `xcframework.rs`) with strict read-only `NV_SDK_ROOT` enforcement; remove L1 `canvas/cxx/include` from `kit_runtime.rs`.
  - `packages/tools/arch-invariants/`: add `[INV:publish-closure-clean]` (§5.6).
  - `scripts/publish-crates.sh`: idempotent, sparse-index-polling, rate-limit-aware 14-layer publisher.
- **Verification:**
  ```bash
  cargo test --locked -p nativeview-arch-invariants
  cargo check --workspace --all-targets
  cargo check -p nativeview --all-features
  # Prove upstream dioxus-core 0.7.10 compiles without [patch.crates-io]:
  scripts/check-upstream-dioxus.sh
  # Full tarball verification (NO --no-verify) on all Layer-0 crates:
  for c in nativeview-abi-macros nativeview-hash nativeview-i18n nativeview-physics nativeview-timer; do
    cargo package --locked -p "$c"
  done
  cargo package --locked -p nativeview-cli --no-verify
  ```

### Workstream W2 — GitHub Releases, Dual SDK Tarballs (`.tar.{gz,zst}`), Prebuilt Binaries, Installers, Homebrew & C/C++ CMake

- **Scope & Files:**
  - `CMakeLists.txt` (top-level SDK CMake entry), `cxx/cmake/nativeviewConfig.cmake.in`, `cxx/cmake/NativeViewCodegen.cmake`, `cxx/cmake/NativeViewRuntime.cmake`: add `sdk-manifest.json` (`prebuilt_codegen: true`, `"cmake_config": "CMakeLists.txt"`) auto-detection, prebuilt `libnv_runtime` imported target path, and standard `install()` / `CMakePackageConfigHelpers` exporting the 16 real Wave 1 targets (§10.2).
  - `scripts/package-sdk.sh`: runs `cargo xtask codegen abi`, builds `generated-files.sha256`, writes `sdk-manifest.json`, packs `hosts/{android,gtk,ios,macos,qt,windows}-shell/` + `cxx/` + `packages/core/host-cxx/` + backends + Wave 1 module leaves into both `nativeview-sdk-vX.Y.Z.tar.gz` and `nativeview-sdk-vX.Y.Z.tar.zst` deterministically.
  - `scripts/installers/install.sh` & `scripts/installers/install.ps1` (published as `nativeview-installer.{sh,ps1}`): checksum-verified CLI installers.
  - `cargo repo release homebrew` (`packages/tools/repo-tools/src/release/homebrew.rs`): idempotent `Formula/nativeview.rb` renderer from `SHA256SUMS.txt`.
  - `packages/tools/cli/src/cargo_env/app_context.rs`: recognize `sdk-manifest.json` + read-only `$XDG_CACHE_HOME/nativeview/sdk/vX.Y.Z/` cache.
- **Verification:**
  ```bash
  scripts/package-sdk.sh --version 0.1.0 --out /tmp/nv-sdk-test
  # Clean-room FetchContent + install() test WITHOUT Rust in PATH against read-only SDK:
  PATH="/usr/bin:/bin:/opt/homebrew/bin" cmake -S scripts/tests/cmake_consumer -B /tmp/nv-cmake-build \
    -DNV_SDK_ARCHIVE=/tmp/nv-sdk-test/nativeview-sdk-v0.1.0.tar.gz \
    -DNV_RUNTIME_PREBUILT_LIB=/tmp/nv-sdk-test/libnv_runtime.a
  cmake --build /tmp/nv-cmake-build && ctest --test-dir /tmp/nv-cmake-build --output-on-failure
  ```

### Workstream W3 — npm `@nativeview/*` (16 Packages), Kit Decoupling, CLI Binary Packages & 6 Browser/WASM Modules

- **Scope & Files:**
  - `packages/core/host-ts/{package.json,tsconfig.build.json}`: remove `private: true`, enable `"rewriteRelativeImportExtensions": true`, emit ESM `.js` + `.d.ts` + materialized `dist/generated/` into `dist/`.
  - `hosts/web-kit/{package.json,src/index.ts,tsconfig.build.json}`: rename to `@nativeview/web`, depend on `"@nativeview/host": "0.1.0"`, emit `dist/`.
  - `hosts/rn-kit/{package.json,tsconfig.build.json,react-native.config.js,NativeViewReactNative.podspec,android/build.gradle}`: rename to `@nativeview/rn`, emit `dist/`, bump iOS min version to `16.0`, rewrite `HEADER_SEARCH_PATHS` to `$(PODS_TARGET_SRCROOT)/ios/...`, fetch/verify `NvRuntime.xcframework.zip` via Ruby helper during podspec evaluation (checking `$NV_SDK_ROOT` cache first — never `prepare_command`), and depend on `io.github.nativeview:nativeview-{host-java,backend-android,android-runtime}:0.1.0` in Gradle.
  - `hosts/nitro-ui-kit/{package.json,tsconfig.build.json,Package.swift,nitro.json,android/build.gradle}`: rename to `@nativeview/nitro-ui`, emit `dist/`, downgrade `Package.swift` from `6.4` → `6.0` with pack-time `.binaryTarget(url:checksum:)` stamping, align `nitro.json` (`environment: "bare"`, `cxxNamespace: ["nv", "kit"]`, `NativeViewHost`), and update `apply from:` `android/build.gradle` to inject Maven Central coordinates by default (§6.1).
  - `packages/tools/cli-npm/` *(new)*: `@nativeview/cli` launcher (`bin/nv.js`) + CI staging script generating the 5 `@nativeview/cli-<os>-<arch>` packages.
  - `packages/modules/{app-scene,camera,clipboard,haptics,linking,system-env}/js/` *(new)*: 6 Wave 1 browser/WASM `@nativeview/<module>` packages wrapping codegen-emitted `<stem>_hybrid.generated.ts` (`[INV:single-source-generated-abi]`, `.` and `./web` exports only).
  - `scripts/publish-npm.sh`: stages builds, verifies zero `../../` imports inside packed tarballs, checks `npm view <pkg>@<ver>` before publishing via OIDC.
- **Verification:**
  ```bash
  cargo xtask codegen abi
  scripts/publish-npm.sh --dry-run
  ```

### Workstream W4 — SwiftPM Mirror (`nativeview/nativeview-swift`), `NvRuntime.xcframework` & Maven Central Gradle Publishing

- **Scope & Files:**
  - `scripts/build-xcframework.sh`: compiles `libnv_runtime.a` via `cargo rustc --locked --release -p nativeview-runtime --target <triple> --crate-type staticlib` for `aarch64-apple-ios`, `aarch64-apple-ios-sim` + `x86_64-apple-ios` (lipo universal), and `aarch64-apple-darwin` + `x86_64-apple-darwin` (lipo universal), packages static slices only (zero conflicting `CNvAbi` modulemap inside `.xcframework`), zips `NvRuntime.xcframework.zip`, and outputs SHA-256.
  - `packages/packs/standard-swift/Package.swift` & `Sources/`: trim L1 `webview`, `video`, `canvas` from Wave 1 `NativeViewStandardSwift` while retaining M5/M6 `media-fit`, `image`, and `text-input`.
  - **Source-side Apple fixes required right after flag-day:**
    1. `packages/modules/camera/apple/Sources/NativeViewCameraAppleCore/internal.h`: remove the `#include "../../../..."` relative fallback and include `<nv/camera/nv_camera_policy.generated.h>` unconditionally (staged by `CameraHybridAbi` in `cargo repo release swift-mirror`).
    2. `packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple/*.swift`: add `@available(iOS 17, macOS 14, *)` guards on iOS 17 / macOS 14 WidgetKit APIs so the unified SwiftPM mirror builds cleanly under `platforms: [.iOS(.v16), .macOS(.v13)]`.
  - `cargo repo release swift-mirror` (`packages/tools/repo-tools/src/release/swift_mirror/`): generates the unified root `Package.swift` (`// swift-tools-version: 6.0`, `platforms: [.iOS(.v16), .macOS(.v13)]`, 33 library products + 1 `.binaryTarget`), places all 4 materialized ABI headers + single `module.modulemap` in `Sources/CNvAbi/include/`, fails loudly if any required Wave 1 target or dependency is missing, and copies Wave 1 Apple/SwiftUI/module sources + materialized `*.generated.{swift,h}` into a clean staging directory.
  - `build-logic/` *(new)* & `gradle/publish-settings.gradle.kts` *(new)*: unified Gradle multi-project publish root applying `com.vanniktech.maven.publish` (`0.35.0`, Gradle 8.13 `-c` compatible) with `publishToMavenCentral(automaticRelease = true)` and `signAllPublications()`.
  - All 33 publishable `build.gradle.kts` files (including `packages/packs/standard-android/build.gradle.kts` trimming L1 `canvas-{android,compose}` while retaining M5/M6 `media-fit`, `image`, `text-input`, and Compose leaves): migrate `group = "io.github.nativeview"`, rename `camera` artifact to `nativeview-camera-android`, add `group` to `tv`, add `nativeview-android-runtime` AAR packaging 4-ABI `libnv_android_shell.so`, and configure `nativeview-widgets-android` to build/bundle its own 4-ABI `libnv_widgets_jni.so` via `externalNativeBuild`.
- **Verification:**
  ```bash
  scripts/build-xcframework.sh --out /tmp/nv-xcf
  cargo repo release swift-mirror --version 0.1.0 --xcframework-zip /tmp/nv-xcf/NvRuntime.xcframework.zip --out /tmp/nv-swift-mirror
  (cd /tmp/nv-swift-mirror && swift package dump-package && swift build --target NativeViewStandardSwift)
  ./gradlew -c gradle/publish-settings.gradle.kts publishToMavenLocal --no-daemon
  ```

### Workstream W5 — Dart/Flutter Pub Workspace, `.pubignore` & pub.dev OIDC Publishing

- **Scope & Files:**
  - Root `pubspec.yaml` *(new)*: `environment: sdk: ^3.6.0`, `workspace:` listing all 31 Dart/Flutter package paths (28 Wave 1 + 3 L1).
  - All 31 `pubspec.yaml` files: bump `sdk: ^3.6.0`, add `resolution: workspace`, standardize names (`nativeview_camera_dart`, `nativeview_media_fit_dart`, `nativeview_blur_flutter`).
  - 29 Wave 1 `pubspec.yaml` files (including `nativeview_flutter_test_support`): remove `publish_to: none`, replace relative `path:` deps with `^0.1.0` constraints, add `repository`, `homepage`, `issue_tracker`, `topics`, `LICENSE`, `CHANGELOG.md`.
  - `packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec`: self-contained Darwin podspec (`sharedDarwinSource: true`) with vendored `NativeViewCameraAppleCore` sources + materialized camera headers staged at publish time by `scripts/publish-pub.sh`.
  - `packages/packs/standard-flutter/pubspec.yaml` & `lib/`: remove L1 `blur_flutter` and `canvas_flutter` from Wave 1 `nativeview_standard_flutter`.
  - 29 `.pubignore` files: omit `*.generated.*` (so all 3 generated Dart locations ship automatically) while excluding `test/**/*.generated.dart`, `build/`, `.dart_tool/`, `test/goldens/`.
  - `scripts/publish-pub.sh`: runs `cargo xtask codegen abi`, validates `flutter pub publish --dry-run` / `dart pub publish --dry-run` on all 29 packages, checks pub.dev API for idempotency, and publishes Layers 0 → 4 via tag-triggered OIDC.
- **Verification:**
  ```bash
  cargo xtask codegen abi
  flutter pub get
  scripts/publish-pub.sh --dry-run
  ```

### Workstream W6 — Unified `.github/workflows/release.yml`, `v0.1.0-rc.1` Staging Dry Run & Clean-Room Verification

- **Scope & Files:**
  - `.github/workflows/release.yml`: implements §2 with `on: push: tags: ['v[0-9]*.[0-9]*.[0-9]*']`, workflow-level `permissions: {}` + minimal per-job permissions, strict Stage 1 semver check, full check-before-publish idempotency on every Stage 3/4 publisher, `repo1.maven.org` readiness poll before npm & Stage 5, Stage 4e Homebrew tap gated on Stage 4a–4f completion, and `actions/attest-build-provenance@v2` for every GitHub Release archive.
  - `.github/workflows/ci.yml`: add `ci-upstream-dioxus` job and PR dry-run checks for `package-sdk.sh`, `publish-npm.sh --dry-run`, `publish-pub.sh --dry-run`, and `publishToMavenLocal`.
  - `scripts/smoke-release.sh`: Stage 5 clean-room consumer smoke suite testing fresh external installs across all 7 channels (`cargo add nativeview`, `npm i @nativeview/host @nativeview/web @nativeview/cli`, `swift package resolve`, Gradle resolution from `repo1.maven.org`, `dart pub add nativeview_host`, CMake `FetchContent` over `.tar.gz`, and `brew install nativeview/tap/nativeview`).
- **Verification:**
  - Cut `v0.1.0-rc.1`, observe green Stages 1–5 across every registry (including re-running a failed/completed job to verify idempotency), verify clean-room consumer installs on macOS/Linux/Windows, then tag `v0.1.0`.

---

## 12. One-Time Bootstrap & Security Runbook

Complete these manual setup steps **once** before tagging `v0.1.0-rc.1`:

### 12.1 GitHub Organization, Repositories & App (`github.com/nativeview`)

1. Create public repositories:
   - `github.com/nativeview/homebrew-tap` (initialized with `README.md` + `Formula/`)
   - `github.com/nativeview/nativeview-swift` (initialized with `README.md` + `LICENSE`)
2. Create a GitHub App **`nativeview-release-bot`** owned by `nativeview` with **Contents: Read & Write** scoped strictly to `homebrew-tap` and `nativeview-swift`. Store `RELEASE_BOT_APP_ID` (variable) and `RELEASE_BOT_PRIVATE_KEY` (secret) in the `release` GitHub Environment on `nativeview/nativeview`.
3. Create GitHub Environment **`release`** on `nativeview/nativeview` with tag protection `v*.*.*` and required maintainer approval before Stage 4 executes.

### 12.2 crates.io Bootstrap & OIDC Transition

1. **At least 7 days before `v0.1.0`:** Email `help@crates.io` requesting a temporary new-crate publish burst increase for initial launch of the **125 `nativeview-*` crates** (link `github.com/nativeview/nativeview`). Do not tag `v0.1.0-rc.1` until granted.
2. Create a temporary 24-hour crates.io API token (`publish-new` + `publish-update`) as `CRATES_IO_BOOTSTRAP_TOKEN` in the `release` GitHub Environment **for `v0.1.0-rc.1` initial creation only**.
3. Immediately after `v0.1.0-rc.1` creates all 125 crates:
   - Configure **Trusted Publishing** (`GitHub Actions`, owner `nativeview`, repo `nativeview`, workflow `release.yml`, environment `release`) on every one of the 125 crates.
   - Delete `CRATES_IO_BOOTSTRAP_TOKEN` from GitHub Environment secrets and revoke it on crates.io so `v0.1.0` and all subsequent releases run 100% tokenless via `rust-lang/crates-io-auth-action@v1`.

### 12.3 npm (`@nativeview` Scope) Bootstrap & OIDC Transition

1. Create npm organization **`@nativeview`** on `npmjs.com` with 2FA enforced for all maintainers.
2. Perform initial one-time creation of the 16 `@nativeview/*` packages (`v0.1.0-rc.1`) using a 24-hour granular access token scoped to `@nativeview`.
3. On each of the 16 packages in npmjs.com:
   - Under **Settings → Trusted Publishers → Add GitHub Actions**, bind `owner: nativeview`, `repo: nativeview`, `workflow: release.yml`, `environment: release`.
   - Set **Publishing access** to **"Require two-factor authentication and disallow tokens"**.
4. Revoke and delete the bootstrap npm token so `v0.1.0` onward runs tokenless via npm CLI `>= 11.5.1` OIDC + Sigstore provenance.

### 12.4 Maven Central Portal (`io.github.nativeview`) & GPG Key

1. Sign in to `https://central.sonatype.com/` with GitHub (`nativeview` org admin) and verify namespace **`io.github.nativeview`**.
2. Generate a dedicated 4096-bit RSA release GPG key (`NativeView Release Bot <release@nativeview.dev>`, live fingerprint `677FCAF1906DA9569AC60A1E8D35A7B423942264`) and publish its public key to `keyserver.ubuntu.com` and `keys.openpgp.org`.
3. Generate a Central Portal **User Token** (`Account → View Account → Generate User Token`).
4. Store four secrets in the `release` GitHub Environment (`ORG_GRADLE_PROJECT_*`): `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD`, `GPG_SIGNING_KEY`, and `GPG_PASSPHRASE`.

### 12.5 pub.dev (`nativeview.org` Publisher) & OIDC Setup

1. Verify `nativeview.org` in Google Search Console and create the verified publisher **`nativeview.org`** on `https://pub.dev/create-publisher`.
2. Perform initial `v0.1.0-rc.1` publication of the 29 Wave 1 `nativeview_*` packages under `nativeview.org` (`dart pub publish` for pure-Dart packages, `flutter pub publish` for `sdk: flutter` packages).
3. On each package's admin page (`https://pub.dev/packages/<pkg>/admin`), enable **Automated publishing from GitHub Actions**: repository `nativeview/nativeview`, tag pattern `v{{version}}`, environment `release`.

### 12.6 Final Go / No-Go Checklist for `v0.1.0`

- [ ] Atomic `nativeview` / `nv` rename landed on `main` and `./scripts/check-all.sh` is green.
- [ ] Written confirmation of `help@crates.io` temporary new-crate burst limit grant received for the 125 Wave 1 crates.
- [ ] Workstreams W1–W6 merged to `main`; `[INV:publish-closure-clean]` and `ci-upstream-dioxus` are green; Layer-0 `cargo package --locked` (without `--no-verify`) passes.
- [ ] All Wave 1 areas audited in `docs/progress.json` (`cargo xtask progress check` green).
- [ ] `v0.1.0-rc.1` published cleanly across all 7 channels, Stage 4 idempotent re-run verified, and `scripts/smoke-release.sh` passed in clean-room CI environments.
- [ ] OIDC Trusted Publishing active and bootstrap tokens revoked on crates.io, npm, and pub.dev.
- [ ] Push signed annotated tag `git tag -s v0.1.0 -m "Release v0.1.0" && git push origin v0.1.0`.
