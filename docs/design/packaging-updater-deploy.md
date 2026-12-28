# NativeView Universal App Packaging, Self-Update, OTA & Multi-Channel Deployment

- **Status:** Active Implementation Specification
- **Scope:** Any NativeView application (workspace, standalone, Companion, Rust/Swift/Kotlin/Dart/TS/C++ SDKs)
- **Architecture Alignment:** `docs/architecture.md`, `docs/design/archive/backend-slimming.md`, `packages/tools/arch-invariants`

---

## 1. Research & Local Spike Findings

Before committing to custom code vs. third-party crates, we audited the live repository and ran local spikes (`/tmp/nv-updater-spike`, cleaned up after measurement).

### 1.1 Existing Frameworks Evaluation

| Candidate | Verdict | Rationale |
| :--- | :--- | :--- |
| **`cargo-packager` (`0.11.8`)** | **Do not adopt as backbone** | Covers only `App`, `Dmg`, `Wix`, `Nsis`, `Deb`, `AppImage`, `Pacman`. Missing `.pkg`, `.msix`/`.appinstaller`, `.rpm`, `.tar.zst`, and Android `.aab`/`.apk`, while duplicating NativeView's existing `macos_dmg.rs`, `android/bundle.rs`, `manifest/windows.rs`, and `build/signing/*`. |
| **`cargo-packager-updater` / `tauri-plugin-updater`** | **Feed-compat adapter via SPI** | Good JSON feed convention (`minisign` Ed25519), but lacks binary deltas, startup crash-rollback, MSIX integration, and WASM/asset OTA. Supported as an optional `UpdateProvider` adapter. |
| **`velopack` + `vpk` CLI** | **Optional SPI adapter only** | `vpk` requires the .NET SDK (`dotnet tool`), lacks Ed25519 manifest signatures (OS code-sign only), and mandates `VelopackApp::build().run()` at entry. Supported via consumer SPI adapter without forcing `.NET` into `nv`. |
| **Sparkle 2 (macOS)** | **Optional SPI adapter + `appcast.xml` emitter** | Gold standard for sandboxed Mac apps (XPC installer). NativeView emits Sparkle 2-compatible `appcast.xml` with `sparkle:edSignature` from `nv release manifest`, and supports `SparkleApplier` via SPI. |
| **MSIX `AppInstaller` + `PackageManager` (Windows)** | **First-class native Windows path** | OS-managed differential block downloads, Authenticode trust, and transactional rollback. NativeView emits `.msix` + `.appinstaller` and invokes WinRT `StoreContext` / `PackageManager` when running as MSIX. |
| **`tough` (TUF)** | **Optional enterprise SPI provider** | Full 4-role TUF offline-root ceremony is excessive for static GitHub/S3 app hosting. NativeView defaults to a lightweight Ed25519-signed manifest with `key_id` rotation, `expires_at`, and monotonic `sequence`/SemVer anti-downgrade, while allowing `TufProvider` via SPI. |
| **Existing NativeView foundations** | **Reuse directly** | `ring 0.17.14` (Ed25519, ES256/RS256 JWT, AWS SigV4), `tar`, `flate2`, `sha2`, `base64`, `semver`, `packages/framework/guest-wasm` (`ManifestLoader`, `WasmGuestApp`, ABI handshake, `snapshot_state`/`restore_state`), `packages/modules/assets` (`NVAM0001`, `AssetSourceChain`), `packages/core/macos-dmg-installer`. |

### 1.2 Local Spike Measurements (arm64 macOS, `zstd 1.5.7`)

1. **`zstd --patch-from` (`CCtx::ref_prefix` + LDM) Binary Deltas** (bit-for-bit SHA-256 verified):
   - Real recompiled Mach-O (`490 KB` → `490 KB`): full `zstd -19` = `161.3 KB`, delta `-9 --long=27` = **`21.0 KB` (88.9% smaller)**, gen `35.5 ms`, apply **`22.0 ms`**.
   - Real `.app` deterministic tar (`495 KB`): delta `-9 --long=27` = **`20.9 KB` (88.9% smaller)**, gen `22.2 ms`, apply **`20.9 ms`**.
   - `30 MB` Mach-O with 64 KiB scattered edits: full `zstd -19` = `9.58 MB`, delta `-9 --long=27` = **`74.2 KB` (99.3% smaller)**, gen `266.9 ms`, apply **`51.7 ms`**.
   - `30 MB` Mach-O with 64 KiB inserted mid-binary + 32 KiB edits: delta `-9 --long=27` = **`104.9 KB` (99.0% smaller)**, gen `165.9 ms`, apply **`41.7 ms`**.
   - **Decision**: Use `zstd` (`EnableLongDistanceMatching(true)` + `WindowLog` covering `old_len + new_len` + `ref_prefix`) at level `9` default for `.nvdelta` patches. Eliminates `bsdiff`/`qbsdiff` completely and reuses the same single `zstd` crate for `.tar.zst`, `.deb` `data.tar.zst`, and `.nvdelta`.
2. **macOS `pkgbuild` + `productbuild`**:
   - Verified end-to-end (`plutil -lint`, `codesign`, `pkgbuild`, `productbuild`, `installer -pkginfo`, `pkgutil --expand-full`).
   - Critical invariant: always emit `--component-plist` with `BundleIsRelocatable = false`, `BundleHasStrictIdentifier = true`, `BundleIsVersionChecked = true`, `BundleOverwriteAction = "upgrade"` so macOS Installer never silently overwrites copies in `~/Downloads` or `target/`.
   - Emit `<domains enable_anywhere="false" enable_currentUserHome="true" enable_localSystem="true"/>` so users can install into `~/Applications` (no admin) or `/Applications`.
3. **Detached macOS `.app` Swap + Crash Rollback**:
   - Post-sign tamper rejected by `codesign --verify --deep --strict` in `28 ms` (old bundle untouched).
   - Live swap `1.0.0 → 2.0.0`: quarantine strip + PID-wait + same-volume atomic rename (`1.0 ms` swap window) + `healthy.marker` verification in `197 ms`.
   - Crash rollback `2.0.0 → 2.0.1-bad` (exit `42` before `healthy.marker`): atomic backup restore + relaunch healthy `v2.0.0` in `101 ms`.

---

## 2. Three-Layer Universal Architecture

Everything factors into three orthogonal layers over a single `nativeview.toml` schema and shared cryptographic/archive primitives:

1. **Layer 1 — Universal App Packaging (`nv package` + `packages/tools/cli/src/build/package/`)**:
   - Extracts all companion-only packagers (`build/companion/`) into `build/package/` so **every** NativeView app and `--companion` share one packaging root:
     - **macOS**: `.app`, `.dmg` (`macos_dmg.rs` + `NvAutoInstallFromDMG`), `.pkg` (`pkgbuild` + `productbuild` + `productsign` + `notarytool`/`stapler`), `.tar.zst`, universal `lipo`.
     - **Windows**: `.msix` (`MakeAppx` + Authenticode), `.appinstaller` XML, pure-Rust portable `.zip`, per-user `.exe` installer (pure-Rust self-extracting stub / optional NSIS/Inno).
     - **Linux**: `AppDir` + `.AppImage` (`appimagetool`), pure-Rust cross-platform `.deb` (`ar` + `control.tar.gz` + `data.tar.zst`), pure-Rust/tool `.rpm`, `.tar.zst`, GPG/hook signing.
     - **Android**: Multi-ABI (`arm64-v8a`, `x86_64`, `armeabi-v7a`, `x86`) `.apk` + `.aab` (`bundleRelease` / `aapt2` + `signing/android.rs`).
     - **iOS**: Unified `.xcarchive` + `.ipa` (Automatic & Manual `.mobileprovision`) + App Clip + `ios-sim` `.app.zip`.
     - **Web**: Production PWA + MV3 extension + `sw-manifest.json` + `sw.js` update controller + distributable `.tar.zst` / `.zip`.
   - Always emits `<out>/package-artifacts.json` (`PackageManifest`) consumed directly by `nv release` and `nv deploy`.

2. **Layer 2 — Pluggable Runtime Updater & Signed WASM/Asset OTA (`packages/modules/updater` + `nv release`)**:
   - **Standalone hybrid module** (`packages/modules/updater`, `#[nativeview_hybrid_spec(namespace = "updater")]`, `impl = "rust"`, `nv_policy! UPDATER_POLICY` registered in `abi-codegen/src/policy_registry.rs`, `SVC_UPDATER` registered in `guest-wasm/src/policy/mod.rs`).
   - **Pluggable SPI (`src/spi.rs`)**: `UpdateProvider` (discovery/trust), `PayloadStager` (resumable download + `.nvdelta` zstd reconstruction), and `UpdateApplier` (OS-native install/swap/relaunch/health-check) composed via `UpdaterRouter` + `UpdaterBuilder`. Consumers get NativeView's zero-baggage default out of the box and can plug in Sparkle 2, Velopack, Tauri-compatible JSON feeds, TUF (`tough`), or a custom enterprise backend without touching app UI or FFI bindings.
   - **Signed WASM + Asset OTA (`src/ota/`)**:
     - Atomic A/B slot layout (`<app_data>/nv_updater/{state.json,slots/{a,b},staging,cwasm}`).
     - Ed25519-signed envelope (`nativeview-ota-manifest-v1\0`) with multi-key rotation (`key_id`), `expires_at`, monotonic `sequence` anti-downgrade, and strict ABI floor (`nv_abi_version`, `guest_abi_version`, `table_schema_hash`, `min_native_version`, `required_modules`).
     - Automatic crash rollback: increments `boot_attempts` before launching `pending_slot`; rolls back + blacklists (bounded ring of 16) after `MAX_BOOT_ATTEMPTS` (`2`) or runtime trap prior to `mark_healthy()`.
     - Supports both **cold-boot slot resolution** (`extern "C" fn nv_updater_boot_resolve_slot`) and **live hot-swap** via `WasmGuestApp::load` + `snapshot_state()` / `restore_state()` + `AssetSourceChain::global()` swap.
     - **App Store / Play compliance**: strictly interpreted WASM (`jsc`/`wasmi` on iOS; `wasmi`/`wasmtime` on Android) + static `NVAM0001` assets; rejects native binary extensions & ELF/Mach-O/PE/DEX magic bytes in OTA payloads. Android direct APK sideloading (`REQUEST_INSTALL_PACKAGES`) is strictly isolated in an opt-in `direct-apk` feature / `android-direct/` module and rejected at build time when `[android.updater].distribution = "play"` (default).
   - **All platform leaves** (`<= 250` production non-Rust LOC each per `[INV:module-foreign-leaf-thin]`):
     - macOS/iOS (`apple/`): `SKStoreProductViewController` / App Store lookup / MAS/Homebrew/Translocation detection + atomic bundle swap + Sparkle SPI hook.
     - Android (`android/` + opt-in `android-direct/`): Google Play In-App Updates (`AppUpdateManager` Flexible + Immediate) + opt-in `PackageInstaller` sideload.
     - Windows (`windows/`): WinRT `StoreContext` / MSIX `PackageManager` + WinGet/Scoop detection + Authenticode `WinVerifyTrust` + detached helper swap.
     - Linux (`linux/`): Flatpak/Snap/AppImage/dpkg/rpm detection + atomic AppImage/tarball swap.
     - Web (`web/js/host.js`): Service Worker `update()` / `NV_SKIP_WAITING` / `controllerchange` + `sw-manifest.json` ETag diff.
     - Cross-language SDK bindings auto-generated from `src/spec.rs`: Rust, Swift/SwiftUI, Kotlin/Compose, Dart/Flutter, C++20, TypeScript/Web.
   - **CLI Release Tooling (`nv release`)**: `keygen`, `sign`, `delta`, `manifest` (emitting `latest.json`, `ota-manifest.json`, optional Sparkle `appcast.xml`, Windows `.appinstaller`, `sw-manifest.json`).

3. **Layer 3 — Multi-Channel Deployment (`nv deploy`)**:
   - Unified `HttpTransport` (`CurlHttpTransport` with stdin `--config -` secret redaction & streaming `--upload-file` + `MockHttpTransport` for tests) and pure-Rust `ring` crypto (Ed25519, ES256 JWT, RS256 JWT, AWS SigV4 — zero `openssl` CLI dependency).
   - Providers under `packages/tools/cli/src/deploy/`:
     - `github`: Idempotent GitHub Releases REST API (draft → asset upload/clobber → publish).
     - `s3`: S3 / Cloudflare R2 SigV4 uploader (immutable binaries & deltas first, `latest.json`/`appcast.xml`/`.appinstaller` last for atomic cutover).
     - `apple`: Generalized `asc_api.rs` supporting both iOS `.ipa` and macOS `.pkg` upload, TestFlight, and App Review submission.
     - `google-play`: Android Publisher API v3 (RS256 service account OAuth2, transactional Edits, resumable `.aab`/`.apk` upload, track & staged rollout, commit).
     - `microsoft-store`: Partner Center Submission API (Entra ID v2 OAuth2, `.msix` submission zip upload to SAS Blob, commit / flight).
     - `all`: Orchestrates `[deploy].channels` in deterministic order.
     - `init`: Scaffolds a ready-to-use multi-OS GitHub Actions release workflow (`.github/workflows/release.yml`) calling `nv package` + `nv release` + `nv deploy`.

---

## 3. Manifest Configuration (`nativeview.toml`)

All secrets and private endpoints stay strictly out of `nativeview.toml` (only `*_env` var names validated via `validate_env_var_name` and resolved via `EnvLookup` + `SecretValue`):

- `[package]` + `[package.{macos,windows,linux,android,ios,web}]`
- `[updater]` (public keys only: `pubkeys` / `pubkey`, `channel`, `endpoints`, `delta`, `sparkle`, `appinstaller`, `ota`, `[android.updater].distribution`)
- `[deploy]` + `[deploy.{github,s3,apple,google_play,microsoft_store}]`

---

## 4. Implementation Slice Plan

1. **Slice 0 (CLI Foundation)** & **Slice U0 (`packages/modules/updater` Core + SPI + OTA Engine)** — parallel worktrees.
2. **Wave 1 (Packaging + Release)** — parallel worktrees off Slice 0:
   - `1A`: Apple packaging (`.app`, `.dmg`, `.pkg`, `.tar.zst`, `lipo`, unified iOS `.xcarchive`/`.ipa`/App Clip/`sim-zip`).
   - `1B`: Windows & Linux packaging (`.msix`, `.appinstaller`, `.zip`, `.exe` installer, `.AppImage`, pure-Rust `.deb`, `.rpm`, `.tar.zst`).
   - `1C`: Android & Web packaging (multi-ABI `.apk`/`.aab`, Web `sw-manifest.json`/`sw.js`/archives).
   - `1D`: `nv release` (`keygen`, `sign`, `delta`, `manifest` + Sparkle `appcast.xml` + `.appinstaller` + `ota-manifest.json`).
3. **Wave 2 (Deploy + Updater Platform Leaves)** — parallel worktrees:
   - `2A`: `nv deploy` GitHub Releases + S3/R2 CDN.
   - `2B`: `nv deploy` Apple ASC (iOS + macOS `.pkg`), Google Play API v3, Microsoft Store Partner Center API.
   - `2C`: `packages/modules/updater` platform leaves (Apple macOS/iOS, Android Play + opt-in `android-direct`, Windows WinRT/MSIX, Linux, Web SW, Dart/Flutter, C++/TS) + thin host boot hooks.
4. **Wave 3 (Integration, Wiring, Live Verification, Adversarial Review & Docs)**:
   - Wire `nv package`, `nv release`, `nv deploy all|init`, slim `build/companion/`, migrate `.github/workflows/`.
   - Live OS end-to-end verification (packaging + local HTTPS self-update + crash-rollback + WASM/asset OTA swap + Web SW update).
   - Multi-pass adversarial review (`gemini-4-neon`), public docs (`docs/content/`, `packages/modules/updater/docs/`, `nativeview-docs-site check`), `docs/BACKLOG.md`, `docs/CHANGELOG.md`.
