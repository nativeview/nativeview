//! CLI argument structs for `nv package`, `nv release`, and `nv deploy`.
//!
//! Each argument-heavy subcommand carries its own `#[derive(Args)]` struct so clap builds each
//! parser in its own stack frame (avoiding `clippy::large_unopt_stack_frames`).

use std::path::PathBuf;

use clap::{Args, Subcommand};

use crate::build::{BuildProfileCliArgs, SigningCliArgs};
use crate::release::{DEFAULT_DELTA_ZSTD_LEVEL, DEFAULT_EXPIRES_HOURS};

#[derive(Args)]
pub(crate) struct PackageArgs {
    /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
    #[arg(value_name = "APP_PATH")]
    pub(crate) app_path: Option<PathBuf>,
    /// Cargo package name of the `cdylib` app to package.
    #[arg(long, short = 'p')]
    pub(crate) package: Option<String>,
    /// Target platform (`macos`, `ios`, `ios-sim`, `windows`, `linux`, `android`, `web`; defaults to host OS).
    #[arg(long, short = 't')]
    pub(crate) target: Option<String>,
    /// Host shell override (`macos`, `skia`, `tui`, `gtk`, `qt`, `windows`, `view`, `compose`).
    #[arg(long)]
    pub(crate) shell: Option<String>,
    /// Package format(s) to emit (repeatable or comma-separated: `app`, `dmg`, `pkg`, `tar.zst`, `msix`, `appinstaller`, `zip`, `exe`, `appimage`, `deb`, `rpm`, `apk`, `aab`, `xcarchive`, `ipa`, `sim-zip`, `pwa`, `extension`, `sw-manifest`).
    #[arg(long = "format", value_delimiter = ',')]
    pub(crate) formats: Vec<String>,
    /// Assemble a macOS universal (`arm64` + `x86_64`) binary via `lipo`.
    #[arg(long, default_value_t = false)]
    pub(crate) universal: bool,
    /// Android ABI(s) to bundle (repeatable or comma-separated: `arm64-v8a`, `x86_64`, `armeabi-v7a`, `x86`).
    #[arg(long = "abis", value_delimiter = ',')]
    pub(crate) abis: Vec<String>,
    /// Package the configured iOS App Clip target (`[apple.app_clip]`).
    #[arg(long, default_value_t = false)]
    pub(crate) app_clip: bool,
    /// Package the unified 5-OS Native View Companion Shell.
    #[arg(long, default_value_t = false)]
    pub(crate) companion: bool,
    /// Monotonically increasing Apple build number (`CFBundleVersion` / `CURRENT_PROJECT_VERSION`).
    #[arg(long, value_name = "BUILD_NUMBER")]
    pub(crate) build_number: Option<String>,
    /// Monotonic native updater sequence number (`>= 1`) embedded into `nv_updater_config.json`.
    #[arg(long, value_name = "N")]
    pub(crate) sequence: Option<u64>,
    /// Package using the release profile (enabled by default; pass `--debug` to opt out).
    #[arg(long, default_value_t = false, conflicts_with = "debug")]
    pub(crate) release: bool,
    /// Opt out of the default release profile and package a debug build.
    #[arg(long, default_value_t = false, conflicts_with = "release")]
    pub(crate) debug: bool,
    /// Package prebuilt binaries or staged outputs from an existing build directory without recompiling.
    #[arg(long, value_name = "DIR")]
    pub(crate) from_build: Option<PathBuf>,
    /// Output directory override (defaults to `<target_dir>/nv-packages/<lib_name>/<target>/` or `./dist/<target>`).
    #[arg(long, value_name = "DIR")]
    pub(crate) out: Option<PathBuf>,
    /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
    #[arg(long, value_name = "DIR")]
    pub(crate) sdk_root: Option<PathBuf>,
    /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) for Apple signing/archiving.
    #[arg(long, value_name = "TEAM_ID")]
    pub(crate) team: Option<String>,
    /// Print the deterministic packaging plan without running builds or packagers.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
    #[command(flatten)]
    pub(crate) profile_args: BuildProfileCliArgs,
    #[command(flatten)]
    pub(crate) signing: SigningCliArgs,
}

impl PackageArgs {
    /// Returns `true` unless the user explicitly passed `--debug`.
    #[must_use]
    pub(crate) const fn effective_release(&self) -> bool {
        !self.debug
    }
}

#[derive(Subcommand)]
pub(crate) enum ReleaseAction {
    /// Generate an Ed25519 release signing keypair (`0600` PKCS#8 PEM private key + `.pub`) and optionally update `nativeview.toml`.
    Keygen(ReleaseKeygenArgs),
    /// Generate deterministic `SHA256SUMS.txt`, sign artifacts with Ed25519 `.sig` files, or verify signatures.
    Sign(ReleaseSignArgs),
    /// Generate or verify `NVDELTA1` zstd binary delta patches (single file pair or batch artifact directories).
    Delta(ReleaseDeltaArgs),
    /// Emit an Ed25519-signed multi-target `latest.json` plus optional Sparkle `appcast.xml`, Windows `.appinstaller`, and Web `sw-manifest.json`.
    Manifest(ReleaseManifestArgs),
    /// Emit a store-compliant Ed25519-signed WASM + `NVAM0001` asset `ota-manifest.json`.
    Ota(ReleaseOtaArgs),
}

#[derive(Args)]
pub(crate) struct ReleaseKeygenArgs {
    /// Destination path for the PKCS#8 PEM private key (written with `0600` permissions on Unix).
    #[arg(long, value_name = "PATH", default_value = "nv-release-key.pem")]
    pub(crate) out_private: PathBuf,
    /// Destination path for the base64 Ed25519 public key (defaults to sibling `.pub`).
    #[arg(long, value_name = "PATH")]
    pub(crate) out_public: Option<PathBuf>,
    /// Update `[updater].pubkey` / `[updater.pubkeys]` in `nativeview.toml` (defaults to `./nativeview.toml` when passed without a path).
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "nativeview.toml")]
    pub(crate) write_manifest: Option<PathBuf>,
    /// Explicit key identifier recorded under `[updater.pubkeys]` (defaults to 16-hex SHA-256 fingerprint).
    #[arg(long, value_name = "KEY_ID")]
    pub(crate) key_id: Option<String>,
    /// Append to `[updater.pubkeys]` for multi-key rotation without removing existing keys.
    #[arg(long, default_value_t = false)]
    pub(crate) rotate: bool,
    /// Overwrite existing private/public key files.
    #[arg(long, default_value_t = false)]
    pub(crate) force: bool,
    /// Preview keygen outputs without writing files to disk.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct ReleaseSignArgs {
    /// Artifact files and/or directories to checksum and sign (or verify target when `--verify` is set).
    #[arg(value_name = "FILES")]
    pub(crate) files: Vec<PathBuf>,
    /// Directory containing artifacts to checksum and sign (convenience alias for passing `<DIR>`).
    #[arg(long, value_name = "DIR")]
    pub(crate) dir: Option<PathBuf>,
    /// Destination path for `SHA256SUMS.txt` (defaults to `<first_dir>/SHA256SUMS.txt`).
    #[arg(long, value_name = "PATH")]
    pub(crate) checksums: Option<PathBuf>,
    /// Ed25519 private key file path or environment variable name (defaults to `NV_RELEASE_SIGNING_KEY` when set).
    #[arg(long, value_name = "KEY")]
    pub(crate) private_key: Option<String>,
    /// Verify `SHA256SUMS.txt` and detached `.sig` files against this Ed25519 public key (base64 or `.pub` path).
    #[arg(long, value_name = "PUBKEY")]
    pub(crate) verify: Option<String>,
    /// Allow overwriting an existing `SHA256SUMS.txt` and `.sig` files.
    #[arg(long, default_value_t = false)]
    pub(crate) force: bool,
    /// Preview checksums and signatures without writing files to disk.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct ReleaseDeltaArgs {
    /// Previous-version artifact file path (single-file or verify mode).
    #[arg(long, value_name = "PATH")]
    pub(crate) from: Option<PathBuf>,
    /// New-version artifact file path (single-file mode, or expected target in verify mode).
    #[arg(long, value_name = "PATH")]
    pub(crate) to: Option<PathBuf>,
    /// Destination `.nvdelta` file path (single-file mode, or existing patch path in verify mode).
    #[arg(long, value_name = "PATH")]
    pub(crate) out: Option<PathBuf>,
    /// Directory of previous-version artifacts (batch mode).
    #[arg(long, value_name = "DIR")]
    pub(crate) from_dir: Option<PathBuf>,
    /// Directory of new-version artifacts (batch mode).
    #[arg(long, value_name = "DIR")]
    pub(crate) to_dir: Option<PathBuf>,
    /// Output directory for batch `.nvdelta` patches and `delta-index.json`.
    #[arg(long, value_name = "DIR")]
    pub(crate) out_dir: Option<PathBuf>,
    /// Optional source SemVer recorded in `delta-index.json`.
    #[arg(long, value_name = "VERSION")]
    pub(crate) from_version: Option<String>,
    /// Optional target SemVer recorded in `delta-index.json`.
    #[arg(long, value_name = "VERSION")]
    pub(crate) to_version: Option<String>,
    /// Zstd compression level (`1..=22`).
    #[arg(long, default_value_t = DEFAULT_DELTA_ZSTD_LEVEL)]
    pub(crate) level: i32,
    /// Sign generated `.nvdelta` patch(es) with Ed25519 (`.nvdelta.sig`).
    #[arg(long, default_value_t = false)]
    pub(crate) sign: bool,
    /// Ed25519 private key file path or environment variable name (implies `--sign`).
    #[arg(long, value_name = "KEY")]
    pub(crate) private_key: Option<String>,
    /// Re-apply every generated patch in memory (or verify an existing `--out` patch against `--from`).
    #[arg(long, default_value_t = false)]
    pub(crate) verify: bool,
    /// Optional Ed25519 public key (base64 or `.pub` path) for verifying `<delta>.sig` in verify mode.
    #[arg(long, value_name = "PUBKEY")]
    pub(crate) public_key: Option<String>,
    /// Preview delta statistics without writing output files.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct ReleaseManifestArgs {
    /// One or more `package-artifacts.json` files or artifact directories (repeatable; `--dir` is an alias).
    #[arg(long = "artifacts", alias = "dir", value_name = "PATH")]
    pub(crate) artifacts: Vec<PathBuf>,
    /// Release SemVer version (inferred from `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// Application reverse-DNS identifier (inferred from `package-artifacts.json` or `nativeview.toml` when omitted).
    #[arg(long, value_name = "APP_ID")]
    pub(crate) app_id: Option<String>,
    /// Monotonic anti-downgrade sequence number (`>= 1`).
    #[arg(long, default_value_t = 1)]
    pub(crate) sequence: u64,
    /// Optional Apple build number (`CFBundleVersion`) emitted in Sparkle `<sparkle:version>`.
    #[arg(long, value_name = "BUILD_NUMBER")]
    pub(crate) build_number: Option<String>,
    /// Release channel name (e.g. `stable`, `beta`; inherits from `package-artifacts.json` / `nativeview.toml` when omitted).
    #[arg(long, value_name = "CHANNEL")]
    pub(crate) channel: Option<String>,
    /// Public HTTPS base URL where artifacts and delta patches are hosted.
    #[arg(long, value_name = "URL")]
    pub(crate) base_url: Option<String>,
    /// Inline release notes string or `@<path>` file reference.
    #[arg(long, value_name = "NOTES")]
    pub(crate) notes: Option<String>,
    /// Staged rollout percentage (`0..=100`).
    #[arg(long, default_value_t = 100)]
    pub(crate) rollout_percent: u8,
    /// Mark this release as mandatory.
    #[arg(long, default_value_t = false)]
    pub(crate) mandatory: bool,
    /// Manifest expiration horizon in hours from publication.
    #[arg(long, default_value_t = DEFAULT_EXPIRES_HOURS)]
    pub(crate) expires_hours: u64,
    /// Explicit Ed25519 key identifier for multi-key rotation.
    #[arg(long, value_name = "KEY_ID")]
    pub(crate) key_id: Option<String>,
    /// Ed25519 private key file path or environment variable name (defaults to `NV_RELEASE_SIGNING_KEY` when set).
    #[arg(long, value_name = "KEY")]
    pub(crate) private_key: Option<String>,
    /// Directory containing `.nvdelta` patches and optional `delta-index.json`.
    #[arg(long, value_name = "DIR")]
    pub(crate) delta_dir: Option<PathBuf>,
    /// Also emit a Sparkle 2 `appcast.xml` feed (optional output path; defaults to `<out-dir>/appcast.xml`).
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "auto")]
    pub(crate) sparkle: Option<PathBuf>,
    /// Also emit a Windows MSIX `.appinstaller` XML descriptor (optional output path; defaults to `<out-dir>/<app>.appinstaller`).
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "auto")]
    pub(crate) appinstaller: Option<PathBuf>,
    /// Explicit MSIX architecture (`x64`, `arm64`, `x86`, `neutral`) when disambiguating multi-MSIX `.appinstaller` feeds.
    #[arg(long, value_name = "ARCH")]
    pub(crate) appinstaller_arch: Option<String>,
    /// Also emit a Web `sw-manifest.json` from a built web directory (optional web dir; auto-detects `pwa/` when omitted).
    #[arg(long, value_name = "WEB_DIR", num_args = 0..=1, default_missing_value = "auto")]
    pub(crate) sw_manifest: Option<PathBuf>,
    /// Output directory for `latest.json` and optional feed sidecars.
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub(crate) out_dir: PathBuf,
    /// Preview emitted manifests without writing files to disk.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct ReleaseOtaArgs {
    /// Path to `wasm-guest-meta.json` produced by `nv build -t wasm-guest`.
    #[arg(long, value_name = "PATH")]
    pub(crate) wasm_meta: PathBuf,
    /// Optional explicit path to the `.wasm` module (defaults to sibling `<meta.wasm>`).
    #[arg(long, value_name = "PATH")]
    pub(crate) wasm: Option<PathBuf>,
    /// Optional path to binary `assets.nvmanifest` (`NVAM0001`).
    #[arg(long, value_name = "PATH")]
    pub(crate) assets_manifest: Option<PathBuf>,
    /// Optional directory of static OTA assets to audit for App Store / Play compliance.
    #[arg(long, value_name = "DIR")]
    pub(crate) assets_dir: Option<PathBuf>,
    /// Acknowledge that blobs referenced by a non-empty `assets.nvmanifest` are hosted externally (skipping local staging).
    #[arg(long, default_value_t = false)]
    pub(crate) external_assets: bool,
    /// Application reverse-DNS identifier (inferred from `nativeview.toml` when omitted; must be non-empty).
    #[arg(long, value_name = "APP_ID")]
    pub(crate) app_id: Option<String>,
    /// OTA SemVer version string.
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: String,
    /// Monotonic anti-downgrade sequence number (`>= 1`).
    #[arg(long, default_value_t = 1)]
    pub(crate) sequence: u64,
    /// Release channel name (e.g. `stable`, `beta`; inherits from `nativeview.toml` when omitted).
    #[arg(long, value_name = "CHANNEL")]
    pub(crate) channel: Option<String>,
    /// Public HTTPS base URL where the `.wasm` and asset manifest are hosted.
    #[arg(long, value_name = "URL")]
    pub(crate) base_url: String,
    /// Minimum native host SemVer required to run this OTA bundle.
    #[arg(long, value_name = "VERSION")]
    pub(crate) min_native_version: String,
    /// Optional maximum native host SemVer supported by this OTA bundle.
    #[arg(long, value_name = "VERSION")]
    pub(crate) max_native_version: Option<String>,
    /// Inline release notes string or `@<path>` file reference.
    #[arg(long, value_name = "NOTES")]
    pub(crate) notes: Option<String>,
    /// Staged rollout percentage (`0..=100`).
    #[arg(long, default_value_t = 100)]
    pub(crate) rollout_percent: u8,
    /// Mark this OTA release as mandatory.
    #[arg(long, default_value_t = false)]
    pub(crate) mandatory: bool,
    /// Manifest expiration horizon in hours from publication.
    #[arg(long, default_value_t = DEFAULT_EXPIRES_HOURS)]
    pub(crate) expires_hours: u64,
    /// Explicit Ed25519 key identifier for multi-key rotation.
    #[arg(long, value_name = "KEY_ID")]
    pub(crate) key_id: Option<String>,
    /// Ed25519 private key file path or environment variable name (defaults to `NV_RELEASE_SIGNING_KEY` when set).
    #[arg(long, value_name = "KEY")]
    pub(crate) private_key: Option<String>,
    /// Destination path for `ota-manifest.json`.
    #[arg(long, value_name = "PATH", default_value = "ota-manifest.json")]
    pub(crate) out: PathBuf,
    /// Preview OTA manifest generation and compliance checks without writing to disk.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Subcommand)]
pub(crate) enum DeployAction {
    /// Publish packaged artifacts and release feeds to GitHub Releases.
    Github(DeployGithubArgs),
    /// Upload versioned binaries (immutable first) and release feeds (last) to S3 or Cloudflare R2.
    S3(DeployS3Args),
    /// Upload iOS `.ipa` or macOS `.pkg` builds to App Store Connect / TestFlight and optionally submit for review.
    Apple(DeployAppleArgs),
    /// Upload Android `.aab`/`.apk` builds to Google Play via Android Publisher API v3.
    GooglePlay(DeployGooglePlayArgs),
    /// Upload Windows `.msix`/`.msixbundle` packages to Microsoft Store Partner Center.
    MicrosoftStore(DeployMicrosoftStoreArgs),
    /// Execute all deployment channels configured in `[deploy].channels` (or `--channels`) in deterministic order.
    All(DeployAllArgs),
    /// Scaffold a multi-OS GitHub Actions release workflow (`.github/workflows/release.yml`).
    Init(DeployInitArgs),
}

#[derive(Args)]
pub(crate) struct DeployGithubArgs {
    /// Git release tag (e.g. `v1.2.3`; overrides `[deploy.github].tag_prefix` + version).
    #[arg(long, value_name = "TAG")]
    pub(crate) tag: Option<String>,
    /// Directory containing packaged artifacts (`package-artifacts.json` + feeds) or a single artifact path.
    #[arg(long, value_name = "PATH", default_value = "dist")]
    pub(crate) artifacts: PathBuf,
    /// GitHub `owner/repo` slug (overrides `[deploy.github].repo` and `GITHUB_REPOSITORY`).
    #[arg(long, value_name = "OWNER/REPO")]
    pub(crate) repo: Option<String>,
    /// Keep the GitHub release in draft state instead of publishing immediately.
    #[arg(long, default_value_t = false)]
    pub(crate) draft: bool,
    /// Mark the GitHub release as a prerelease.
    #[arg(long, default_value_t = false)]
    pub(crate) prerelease: bool,
    /// Release notes text or `@<path>` file reference.
    #[arg(long, value_name = "NOTES")]
    pub(crate) notes: Option<String>,
    /// Refuse to overwrite colliding release assets on an existing tag.
    #[arg(long, default_value_t = false)]
    pub(crate) no_clobber: bool,
    /// Application SemVer version (inferred from `--tag` or `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// Print the redacted deployment plan without calling the GitHub API.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct DeployS3Args {
    /// Directory containing packaged artifacts and release feeds.
    #[arg(long, value_name = "PATH", default_value = "dist")]
    pub(crate) artifacts: PathBuf,
    /// Application SemVer version (inferred from `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// S3 / Cloudflare R2 endpoint URL (overrides `NV_S3_ENDPOINT`).
    #[arg(long, value_name = "URL")]
    pub(crate) endpoint: Option<String>,
    /// Target S3 / R2 bucket name (overrides `NV_S3_BUCKET`).
    #[arg(long, value_name = "BUCKET")]
    pub(crate) bucket: Option<String>,
    /// AWS/S3 region (overrides `[deploy.s3].region` and `NV_S3_REGION`).
    #[arg(long, value_name = "REGION")]
    pub(crate) region: Option<String>,
    /// Optional object key prefix inside the bucket.
    #[arg(long, value_name = "PREFIX")]
    pub(crate) prefix: Option<String>,
    /// Use path-style S3 URLs (`<endpoint>/<bucket>/<key>`) instead of virtual-host style.
    #[arg(long, default_value_t = false)]
    pub(crate) path_style: bool,
    /// Print the redacted upload plan without performing network requests.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct DeployAppleArgs {
    /// Direct path to an iOS `.ipa` or macOS `.pkg` file.
    #[arg(long, value_name = "PATH")]
    pub(crate) artifact: Option<PathBuf>,
    /// Directory containing packaged artifacts (used when `--artifact` is omitted).
    #[arg(long, value_name = "DIR")]
    pub(crate) artifacts: Option<PathBuf>,
    /// Target Apple platform (`ios` or `macos`; inferred from artifacts when omitted).
    #[arg(long, value_name = "PLATFORM")]
    pub(crate) platform: Option<String>,
    /// Application SemVer marketing version (inferred from `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// Apple build number (`CFBundleVersion`) used when submitting for review.
    #[arg(long, value_name = "BUILD_NUMBER")]
    pub(crate) build_number: Option<String>,
    /// Submit the uploaded build for App Store Review after processing completes.
    #[arg(long, default_value_t = false)]
    pub(crate) submit: bool,
    /// Path to the App Store Connect `.p8` API key (overrides `NV_ASC_KEY_PATH`).
    #[arg(long, value_name = "PATH")]
    pub(crate) asc_key_path: Option<PathBuf>,
    /// App Store Connect API Key ID (overrides `NV_ASC_KEY_ID`).
    #[arg(long, value_name = "KEY_ID")]
    pub(crate) asc_key_id: Option<String>,
    /// App Store Connect Issuer ID UUID (overrides `NV_ASC_ISSUER_ID`).
    #[arg(long, value_name = "ISSUER_ID")]
    pub(crate) asc_issuer_id: Option<String>,
    /// Print the redacted Apple deployment plan without invoking `altool` or ASC APIs.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct DeployGooglePlayArgs {
    /// Direct path to an `.aab` or `.apk` artifact.
    #[arg(long, value_name = "PATH")]
    pub(crate) artifact: Option<PathBuf>,
    /// Directory containing packaged artifacts (used when `--artifact` is omitted).
    #[arg(long, value_name = "DIR")]
    pub(crate) artifacts: Option<PathBuf>,
    /// Android application package name (overrides `nativeview.toml` / `package-artifacts.json`).
    #[arg(long, value_name = "PACKAGE")]
    pub(crate) package_name: Option<String>,
    /// Google Play release track (`internal`, `alpha`, `beta`, `production`).
    #[arg(long, value_name = "TRACK")]
    pub(crate) track: Option<String>,
    /// Release status (`completed`, `draft`, `inProgress`, `halted`).
    #[arg(long, value_name = "STATUS")]
    pub(crate) status: Option<String>,
    /// Existing Play version code(s) to target when halting a release (`--status halted`).
    #[arg(long = "version-code", value_name = "CODE")]
    pub(crate) version_codes: Vec<i64>,
    /// Staged user rollout fraction in `(0.0, 1.0]` (e.g. `0.1` for 10%).
    #[arg(long, value_name = "FRACTION")]
    pub(crate) rollout: Option<f64>,
    /// Release notes text or `@<path>` file reference.
    #[arg(long, value_name = "NOTES")]
    pub(crate) notes: Option<String>,
    /// Application SemVer version (inferred from `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// Print the redacted Google Play deployment plan without performing network requests.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct DeployMicrosoftStoreArgs {
    /// Direct path to a `.msix`, `.msixbundle`, or `.appx` artifact.
    #[arg(long, value_name = "PATH")]
    pub(crate) artifact: Option<PathBuf>,
    /// Directory containing packaged artifacts (used when `--artifact` is omitted).
    #[arg(long, value_name = "DIR")]
    pub(crate) artifacts: Option<PathBuf>,
    /// Microsoft Store Partner Center application ID (overrides `NV_MS_STORE_APP_ID`).
    #[arg(long, value_name = "APP_ID")]
    pub(crate) app_id: Option<String>,
    /// Optional Partner Center package flight ID (overrides `NV_MS_STORE_FLIGHT_ID`).
    #[arg(long, value_name = "FLIGHT_ID")]
    pub(crate) flight_id: Option<String>,
    /// Upload packages into the submission without committing for certification.
    #[arg(long, default_value_t = false)]
    pub(crate) no_commit: bool,
    /// Delete an existing pending Partner Center submission before creating a new one (preserved by default).
    #[arg(long, default_value_t = false)]
    pub(crate) replace_pending: bool,
    /// Application SemVer version (inferred from `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// Print the redacted Microsoft Store deployment plan without performing network requests.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct DeployAllArgs {
    /// Directory containing packaged artifacts and release feeds.
    #[arg(long, value_name = "PATH", default_value = "dist")]
    pub(crate) artifacts: PathBuf,
    /// Application SemVer version (inferred from `--tag` or `package-artifacts.json` when omitted).
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
    /// Optional release tag override (e.g. `v1.2.3`).
    #[arg(long, value_name = "TAG")]
    pub(crate) tag: Option<String>,
    /// Channels to deploy (repeatable or comma-separated: `github`, `s3`, `apple`, `google-play`, `microsoft-store`).
    #[arg(long = "channels", value_delimiter = ',')]
    pub(crate) channels: Vec<String>,
    /// Print redacted plans for every channel without performing network requests.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct DeployInitArgs {
    /// Output workflow path (defaults to `.github/workflows/release.yml`).
    #[arg(long, value_name = "PATH")]
    pub(crate) out: Option<PathBuf>,
    /// Target platforms to package (repeatable or comma-separated: `macos`, `windows`, `linux`, `android`, `ios`, `web`).
    #[arg(long = "platforms", value_delimiter = ',')]
    pub(crate) platforms: Vec<String>,
    /// Deployment channels to invoke (repeatable or comma-separated: `github`, `s3`, `apple`, `google-play`, `microsoft-store`).
    #[arg(long = "channels", value_delimiter = ',')]
    pub(crate) channels: Vec<String>,
    /// Overwrite an existing workflow file.
    #[arg(long, default_value_t = false)]
    pub(crate) force: bool,
}
