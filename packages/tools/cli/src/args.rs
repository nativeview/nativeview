//! Per-subcommand `clap::Args` of the `nv` CLI ([`crate::Commands`]).
//!
//! Each argument-heavy subcommand carries its own `Args` struct so clap builds each one in its own
//! function; inline struct variants made the derived `Commands` parser one multi-hundred-KiB stack
//! frame in unoptimized builds.

use std::path::PathBuf;

use clap::Args;

use crate::build::{BuildProfileCliArgs, SigningCliArgs};
use crate::cargo_env::sdk::CLI_VERSION;
use crate::debug;
use crate::new::AppTemplate;
use crate::DevAction;

#[derive(Args)]
pub(crate) struct InitArgs {
    /// Optional kebab-case app name (defaults to the current directory name).
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// Starter template to scaffold.
    #[arg(long, value_enum, default_value_t = AppTemplate::Basic)]
    pub(crate) template: AppTemplate,
    /// `nativeview` crate version constraint (defaults to this CLI's version).
    #[arg(long, default_value = CLI_VERSION)]
    pub(crate) sdk_version: String,
    /// Optional S3/R2 remote kache endpoint URL (or `NV_CACHE_ENDPOINT`) to also emit a read-only `.kache.toml`.
    #[arg(long)]
    pub(crate) cache_endpoint: Option<String>,
    /// Optional S3/R2 remote kache bucket name (or `NV_CACHE_BUCKET`) to also emit a read-only `.kache.toml`.
    #[arg(long)]
    pub(crate) cache_bucket: Option<String>,
    /// Optional S3/R2 remote kache region (defaults to `NV_CACHE_REGION` or `auto`).
    #[arg(long)]
    pub(crate) cache_region: Option<String>,
    /// Optional S3/R2 remote kache key prefix (defaults to `NV_CACHE_PREFIX` or `nativeview/v1`).
    #[arg(long)]
    pub(crate) cache_prefix: Option<String>,
    /// Opt out of configuring or mentioning the public remote build cache in generated files.
    #[arg(long, default_value_t = false)]
    pub(crate) no_cache: bool,
    
}

#[derive(Args)]
pub(crate) struct DevArgs {
    #[command(subcommand)]
    pub(crate) action: Option<DevAction>,
    /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or `nativeview-studio-workspace`).
    #[arg(value_name = "APP_PATH")]
    pub(crate) app_path: Option<PathBuf>,
    /// Crate/package name of the cdylib app to watch and hot-rebuild (defaults to cwd or `nativeview-studio-workspace`).
    #[arg(long, short = 'p')]
    pub(crate) package: Option<String>,
    /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
    #[arg(long)]
    pub(crate) sdk_root: Option<PathBuf>,
    /// Directory(ies) to watch for Rust source changes (repeatable; defaults to app + transitive path deps).
    #[arg(long)]
    pub(crate) watch: Vec<PathBuf>,
    /// Bind address for the hot-reload WebSocket server (`0.0.0.0` allows LAN/phone clients).
    #[arg(long, default_value = "0.0.0.0")]
    pub(crate) host: String,
    /// WebSocket port for Tier-1/Tier-2 hot-reload clients (`0` selects an ephemeral port).
    #[arg(long, default_value_t = 8089)]
    pub(crate) port: u16,
    /// Rebuild and serve the app's Web WASM bundle on save (`hosts/web-shell` for workspace apps or standalone `[features] web` PWA).
    #[arg(long, default_value_t = false)]
    pub(crate) web: bool,
    /// HTTP port serving the Web dev bundle while rebuilt on save.
    #[arg(long, default_value_t = 8088)]
    pub(crate) web_port: u16,
    /// Skip rebuilding and serving the Web WASM dev bundle on save.
    #[arg(long, default_value_t = false)]
    pub(crate) no_web: bool,
    /// Launch the live cross-platform Skia desktop preview window (`nativeview-skia-shell`) instead of the OS-native shell.
    #[arg(long, default_value_t = false)]
    pub(crate) skia: bool,
    /// Desktop host shell override (`macos`, `windows`, `gtk`, `qt`, `skia`, `tui`; or `view`/`compose` with `--target android` / `android-sim`).
    #[arg(long, value_name = "SHELL")]
    pub(crate) shell: Option<String>,
    /// Enable live `NvWireFrame` device pairing (now on by default; kept for explicitness, use `--no-pair` to disable).
    #[arg(long, default_value_t = false)]
    pub(crate) pair: bool,
    /// Disable the live `NvWireFrame` device pairing server.
    #[arg(long, default_value_t = false)]
    pub(crate) no_pair: bool,
    /// UDP port for live `NvWireFrame` delta pairing.
    #[arg(long, default_value_t = 8091)]
    pub(crate) pair_udp_port: u16,
    /// TCP/WebSocket port for live `NvWireFrame` delta pairing.
    #[arg(long, default_value_t = 8092)]
    pub(crate) pair_ws_port: u16,
    /// Optional pairing token secret (auto-generated when omitted).
    #[arg(long)]
    pub(crate) pair_token: Option<String>,
    /// Bind ephemeral OS-assigned ports (`:0`) for WS, HTTP, and Pair so parallel worktrees never collide.
    #[arg(long, default_value_t = false)]
    pub(crate) auto_ports: bool,
    /// Automatically launch a connected preview target once the dev server is ready (`ios`, `ios-sim`, `android`, `android-sim`, `desktop`, `macos`, `windows`, `gtk`, `qt`, `skia`, `tui`, `web`).
    #[arg(long, short = 't', value_name = "TARGET")]
    pub(crate) target: Option<String>,
    /// Target iPhone / iOS Simulator name or UDID, Android `adb` serial (`--target android`), or `apksim` profile (`--target android-sim`).
    #[arg(long, value_name = "DEVICE")]
    pub(crate) device: Option<String>,
    /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) when launching `--target ios`.
    #[arg(long, value_name = "TEAM_ID")]
    pub(crate) team: Option<String>,
    /// Skip launching a desktop preview window (omit Simulator GUI for `--target ios-sim`, or emit headless cell-grid snapshots to `tui-screenshot.txt` for `--target tui`).
    #[arg(long, default_value_t = false)]
    pub(crate) headless: bool,
    /// Launch an already-installed Native View Companion Shell directly with the live `nv://pair?...` URI (zero host compilation; incompatible with `--no-pair`).
    #[arg(long, default_value_t = false)]
    pub(crate) companion: bool,
    /// Target platform for `--companion` / `[c]` shortcut (`macos`, `ios-sim`, `android`, `windows`, `linux`; defaults to host OS; implies `--companion`).
    #[arg(long, value_name = "TARGET")]
    pub(crate) companion_target: Option<String>,
    /// Disable LAN mDNS / Bonjour `_nativeview-dev._udp.local` discovery advertisement.
    #[arg(long, default_value_t = false)]
    pub(crate) no_mdns: bool,
    
}

#[derive(Args)]
pub(crate) struct DebugArgs {
    #[command(subcommand)]
    pub(crate) action: debug::DebugAction,
    /// Optional path to an app directory or `Cargo.toml` (defaults to cwd).
    #[arg(long, global = true)]
    pub(crate) app_path: Option<PathBuf>,
    /// Target package name to disambiguate multiple running `nv dev` sessions.
    #[arg(long, short = 'p', global = true)]
    pub(crate) package: Option<String>,
    /// Target connected host id or kind (e.g. `ws-1`, `skia`, `web`).
    #[arg(long, global = true)]
    pub(crate) host: Option<String>,
    /// Timeout in milliseconds waiting for the host response.
    #[arg(long, default_value_t = 5_000, global = true)]
    pub(crate) timeout_ms: u64,
    /// Emit machine-readable JSON output.
    #[arg(long, default_value_t = false, global = true)]
    pub(crate) json: bool,
    
}

#[derive(Args)]
pub(crate) struct McpArgs {
    /// Optional path to an app directory or `Cargo.toml` (defaults to cwd).
    #[arg(long)]
    pub(crate) app_path: Option<PathBuf>,
    /// Target crate/package name of the running `nv dev` session.
    #[arg(long, short = 'p')]
    pub(crate) package: Option<String>,
    /// Default target host id when multiple hosts are connected.
    #[arg(long)]
    pub(crate) host: Option<String>,
    /// Timeout in milliseconds waiting for a host response.
    #[arg(long, default_value_t = 5_000)]
    pub(crate) timeout_ms: u64,
    
}

#[derive(Args)]
pub(crate) struct PairArgs {
    /// Direct path to an already-built app cdylib exporting `nv_get_interface`.
    #[arg(long)]
    pub(crate) dylib: Option<PathBuf>,
    /// Workspace crate/package name of the cdylib to load (builds automatically if missing).
    #[arg(long)]
    pub(crate) package: Option<String>,
    /// Bind address (`0.0.0.0` allows LAN/phone clients).
    #[arg(long, default_value = "0.0.0.0")]
    pub(crate) host: String,
    /// UDP port for low-latency QUIC/WebTransport `NvWireFrame` datagrams.
    #[arg(long, default_value_t = 8091)]
    pub(crate) udp_port: u16,
    /// TCP / RFC-6455 binary WebSocket port for framed `NvWireFrame` streams.
    #[arg(long, default_value_t = 8092)]
    pub(crate) ws_port: u16,
    /// Optional pairing token secret (auto-generated when omitted).
    #[arg(long)]
    pub(crate) token: Option<String>,
    /// Initial logical viewport width in points.
    #[arg(long, default_value_t = 393.0)]
    pub(crate) width: f32,
    /// Initial logical viewport height in points.
    #[arg(long, default_value_t = 852.0)]
    pub(crate) height: f32,
    /// Target frame/poll cadence in Hz.
    #[arg(long, default_value_t = 60)]
    pub(crate) fps: u32,
    
}

#[derive(Args)]
pub(crate) struct BuildArgs {
    /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
    #[arg(value_name = "APP_PATH")]
    pub(crate) app_path: Option<PathBuf>,
    /// Cargo package name of the `cdylib` app to build.
    #[arg(long, short = 'p')]
    pub(crate) package: Option<String>,
    /// Target platform (`macos`, `linux`, `windows`, `web`, `wasm-guest`, `ios-sim`, `ios`, `android`, `android-sim`, `web-pkg`, `rn-pkg`, `nitro-ui-pkg`; defaults to host OS).
    #[arg(long, short = 't')]
    pub(crate) target: Option<String>,
    /// Host shell (`macos`, `skia`, `tui`, `gtk`, `qt`, `windows`, `view`, `compose`; overrides `nativeview.toml [app.shell]`).
    #[arg(long)]
    pub(crate) shell: Option<String>,
    /// Web compilation engine (`wasm`, `dual`, `js`; overrides `nativeview.toml [web].engine`, `--target web`).
    #[arg(long, value_name = "ENGINE")]
    pub(crate) web_engine: Option<String>,
    /// Build a shared mobile host runtime kit (`rn` | `nitro-ui`) with `NvRuntime.xcframework` and `libnv_android_shell.so`.
    #[arg(long)]
    pub(crate) kit: Option<String>,
    /// Comma-separated mobile native slices for `--target rn-pkg` / `nitro-ui-pkg` / `--kit` (`ios-sim`, `ios-device`, `ios`, `android`, `android-arm64`, `android-x86_64`, `all`, `none`).
    #[arg(long)]
    pub(crate) platforms: Option<String>,
    /// Build with the release profile (`--release` / `CMAKE_BUILD_TYPE=Release`).
    #[arg(long, default_value_t = false)]
    pub(crate) release: bool,
    /// Output directory override (defaults to `<target_dir>/nv-apps/<lib_name>/<target[-shell]>/`).
    #[arg(long)]
    pub(crate) out: Option<PathBuf>,
    /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
    #[arg(long)]
    pub(crate) sdk_root: Option<PathBuf>,
    /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) for `--target ios` signing.
    #[arg(long, value_name = "TEAM_ID")]
    pub(crate) team: Option<String>,
    /// Build `--target ios` or `--target ios-sim` without embedding a local app library (thin pairing client).
    #[arg(long, default_value_t = false)]
    pub(crate) pair_only: bool,
    /// Generate `<Executable>.xcodeproj` + prebuilt iOS host/framework without running `xcodebuild` (`--target ios`).
    #[arg(long, default_value_t = false)]
    pub(crate) xcode_only: bool,
    /// Open the generated `<Executable>.xcodeproj` in Xcode after `--target ios`.
    #[arg(long, default_value_t = false)]
    pub(crate) open: bool,
    /// Package the macOS `.app` bundle into a compressed `.dmg` disk image (`--target macos`).
    #[arg(long, default_value_t = false)]
    pub(crate) dmg: bool,
    /// Print the deterministic build plan without invoking Cargo, CMake, Gradle, or packagers.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
    /// Build & package the unified 5-OS Native View Companion Shell (`-DNV_ENABLE_COMPANION=ON`).
    #[arg(long, default_value_t = false)]
    pub(crate) companion: bool,
    /// Build the iOS App Clip target configured in `[apple.app_clip]` (`--target ios` or `--target ios-sim`).
    #[arg(long, default_value_t = false)]
    pub(crate) app_clip: bool,
    /// Monotonically increasing Apple build number (`CFBundleVersion` / `CURRENT_PROJECT_VERSION`, ASCII `[0-9.]`; supported on `ios`, `ios-sim`, `macos`).
    #[arg(long, value_name = "BUILD_NUMBER")]
    pub(crate) build_number: Option<String>,
    /// Run `xcodebuild archive` producing `<out_dir>/<Scheme>.xcarchive` instead of a plain build (`--target ios`).
    #[arg(long, default_value_t = false)]
    pub(crate) archive: bool,
    /// Export the `.xcarchive` via `xcodebuild -exportArchive` (`app-store-connect`, `ad-hoc`, `development`, `enterprise`; implies `--archive`, `--target ios`).
    #[arg(long, value_name = "METHOD")]
    pub(crate) export: Option<String>,
    /// Archive and upload directly to App Store Connect / TestFlight (implies `--archive` and `--export app-store-connect`, `--target ios`).
    #[arg(long, default_value_t = false)]
    pub(crate) upload: bool,
    /// Archive, upload, and submit the build for App Store Review via the App Store Connect API (implies `--archive`, `--export app-store-connect`, and `--upload`; requires `--asc-*` or `NV_ASC_*` / `APP_STORE_CONNECT_*` credentials; `--target ios`).
    #[arg(long, default_value_t = false)]
    pub(crate) submit: bool,
    /// Path to an App Store Connect API `.p8` key for `xcodebuild` (env: `NV_ASC_KEY_PATH` / `APP_STORE_CONNECT_KEY_PATH`; `--target ios`).
    #[arg(long, value_name = "PATH")]
    pub(crate) asc_key_path: Option<PathBuf>,
    /// App Store Connect API Key ID for `xcodebuild` (env: `NV_ASC_KEY_ID` / `APP_STORE_CONNECT_KEY_ID`; `--target ios`).
    #[arg(long, value_name = "KEY_ID")]
    pub(crate) asc_key_id: Option<String>,
    /// App Store Connect API Issuer ID UUID for `xcodebuild` (env: `NV_ASC_ISSUER_ID` / `APP_STORE_CONNECT_ISSUER_ID`; `--target ios`).
    #[arg(long, value_name = "ISSUER_ID")]
    pub(crate) asc_issuer_id: Option<String>,
    #[command(flatten)]
    pub(crate) profile_args: BuildProfileCliArgs,
    #[command(flatten)]
    pub(crate) signing: SigningCliArgs,
    
}

#[derive(Args)]
pub(crate) struct RunArgs {
    /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
    #[arg(value_name = "APP_PATH")]
    pub(crate) app_path: Option<PathBuf>,
    /// Cargo package name of the `cdylib` app to run.
    #[arg(long, short = 'p')]
    pub(crate) package: Option<String>,
    /// Target platform (`macos`, `linux`, `windows`, `web`, `ios-sim`, `ios`, `android`, `android-sim`; defaults to host OS).
    #[arg(long, short = 't')]
    pub(crate) target: Option<String>,
    /// Host shell (`macos`, `skia`, `tui`, `gtk`, `qt`, `windows`, `view`, `compose`; overrides `nativeview.toml [app.shell]`).
    #[arg(long)]
    pub(crate) shell: Option<String>,
    /// Build with the release profile (`--release` / `CMAKE_BUILD_TYPE=Release`).
    #[arg(long, default_value_t = false)]
    pub(crate) release: bool,
    /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
    #[arg(long)]
    pub(crate) sdk_root: Option<PathBuf>,
    /// Local HTTP port when running `--target web` (`http://localhost:<port>/`).
    #[arg(long, default_value_t = 8090)]
    pub(crate) http_port: u16,
    /// Exec macOS `Contents/MacOS/<Executable>` directly instead of `open -W -n` (auto-enabled for `--screenshot` / `--help`).
    #[arg(long, default_value_t = false)]
    pub(crate) direct: bool,
    /// Target iOS Simulator/iPhone UDID/name (`--target ios-sim`/`ios`), Android `adb` serial (`--target android`), or `apksim` profile (`--target android-sim`).
    #[arg(long, value_name = "DEVICE")]
    pub(crate) device: Option<String>,
    /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) for `--target ios` signing.
    #[arg(long, value_name = "TEAM_ID")]
    pub(crate) team: Option<String>,
    /// Run headless without opening a Simulator/apksim GUI window (`--target ios-sim` or `--target android-sim`).
    #[arg(long, default_value_t = false)]
    pub(crate) headless: bool,
    /// Build/launch `--target ios-sim` or `--target ios` without bundling a local iOS Rust library (connect via pairing).
    #[arg(long, default_value_t = false)]
    pub(crate) pair_only: bool,
    /// Connect launched `--target ios-sim` or `--target ios` shell to a live `nv dev --pair` or `nv pair` URI (implies `--pair-only`).
    #[arg(long, value_name = "URI")]
    pub(crate) pair_uri: Option<String>,
    /// Auto-discover the active worktree's `nv dev --pair` URI from `session.json` (uses LAN IP on `--target ios`; implies `--pair-only`).
    #[arg(long, default_value_t = false)]
    pub(crate) pair_dev: bool,
    /// Build and launch the iOS App Clip configured in `[apple.app_clip]` (`--target ios` or `--target ios-sim`).
    #[arg(long, default_value_t = false)]
    pub(crate) app_clip: bool,
    /// Invocation URL passed via `_XCAppClipURL` when launching an App Clip (`--app-clip`; defaults to `[apple.app_clip].invocation_url`).
    #[arg(long, value_name = "URL")]
    pub(crate) clip_url: Option<String>,
    /// Initial route path or `nv://open?route=...` handoff URI to open directly inside the launched app (forwarded via `set_props("route", ...)`).
    #[arg(long, value_name = "ROUTE")]
    pub(crate) route: Option<String>,
    /// Print the deterministic build + launch plan without executing.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
    /// Extra arguments passed through to the launched host shell (after `--`).
    #[arg(last = true, value_name = "SHELL_ARGS")]
    pub(crate) shell_args: Vec<String>,
    #[command(flatten)]
    pub(crate) profile_args: BuildProfileCliArgs,
    #[command(flatten)]
    pub(crate) signing: SigningCliArgs,
    
}

#[derive(Args)]
pub(crate) struct XcframeworkArgs {
    /// Target(s) to compile (repeatable or comma-separated): `tvos`, `tvos-sim`, `visionos`, `visionos-sim`, `watchos`, `watchos-sim`.
    #[arg(long = "target", short = 't', required = true, value_delimiter = ',')]
    pub(crate) targets: Vec<String>,
    /// Workspace crate/package name to compile as a staticlib exporting `nv_get_interface`.
    #[arg(long, short = 'p', default_value = "nativeview-studio-workspace")]
    pub(crate) package: String,
    /// Optional Rust library name override (defaults to `package` with `-` replaced by `_`).
    #[arg(long)]
    pub(crate) lib_name: Option<String>,
    /// Build with the release profile (`--release`, `profile.release.panic="abort"`).
    #[arg(long, default_value_t = false)]
    pub(crate) release: bool,
    /// Bundle built `.a` slices + `nv_abi.generated.h` into an `.xcframework` (optional path; defaults to `target/xcframework/<lib>.xcframework`).
    #[arg(long, num_args = 0..=1, default_missing_value = "auto")]
    pub(crate) xcframework: Option<PathBuf>,
    /// Directory containing `nv_abi.generated.h` for `.xcframework` bundling.
    #[arg(long)]
    pub(crate) headers: Option<PathBuf>,
    /// Override Cargo target directory (defaults to `$CARGO_TARGET_DIR` or `<repo>/target`).
    #[arg(long)]
    pub(crate) target_dir: Option<PathBuf>,
    /// Print the deterministic Cargo + `xcodebuild` commands, env vars, and static linkage plan without executing.
    #[arg(long, default_value_t = false)]
    pub(crate) dry_run: bool,
    
}

#[derive(Args)]
pub(crate) struct ServeArgs {
    /// Directory to serve.
    pub(crate) dir: PathBuf,
    /// TCP port.
    #[arg(long, default_value_t = 8080)]
    pub(crate) port: u16,
    /// Bind address (`0.0.0.0` allows LAN/phone clients).
    #[arg(long, default_value = "127.0.0.1")]
    pub(crate) bind: String,
    /// Serve with production caching (`immutable`/`must-revalidate`), strong `ETag`/`304`,
    /// `Link` Early Hints, `Use-As-Dictionary`, and `.dcb`/`.br`/`.gz` content negotiation.
    #[arg(long)]
    pub(crate) release: bool,
    
}
