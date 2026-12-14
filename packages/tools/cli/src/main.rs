//! `nv` — Pure-Rust developer CLI for `native-view-engine`.
//!
//! Subcommands:
//! - `nv new app`   — scaffolds a standalone NativeView app (`Cargo.toml`, `nativeview.toml`, `src/lib.rs`, `web/index.html`).
//! - `nv init`      — initializes a NativeView app in the current directory.
//! - `nv dev`       — starts the 2-tier hot-reload daemon (`--skia`, `--web` standalone PWA, `--pair`).
//! - `nv pair`      — streams live `NvWireFrame` binary deltas over QUIC/WebTransport/WSS and ingests remote `InputEvents`.
//! - `nv build`     — builds any NV app (desktop, iOS Simulator, Android, Web PWA, Companion `wasm-guest`, or `web-pkg` / `rn-pkg` / `nitro-ui-pkg`).
//! - `nv run`       — builds and launches an NV app on desktop, iOS Simulator, Android, or Web.
//! - `nv xcframework` — builds Apple Tier-3 staticlib targets and `.xcframework` bundles.
//! - `nv sdk`       — installs, resolves, and verifies the cached read-only NativeView SDK (`sdk-manifest.json`).
//! - `nv codegen`   — hybrid FFI, React Native import, and multi-target component export codegen.
//! - `nv docs`      — validates, statically builds (SSR + WASM), and serves NV documentation sites.
//! - `nv icons`     — compiles Iconify JSON sets / SVG directories into zero-cost binary `.nvpack`s.
//! - `nv add`       — copies editable `recipe!`-styled UI component sources into `src/ui`.
//! - `nv theme`     — imports Tailwind v4 / shadcn / Uniwind CSS themes into Rust with WCAG contrast checks.
//! - `nv shader`    — validates and compiles portable WGSL/WESL fragment shaders to 6 targets and `.nvshader` bundles.
//! - `nv cache`     — inspects, configures, and pulls from the remote OCI (`ghcr.io/nativeview/kache-cache`) or S3/R2 `kache` cache.
//! - `nv doctor`    — verifies Rust targets, CMake/Ninja, Xcode/Android/Flutter/Swift SDKs, and caches.

mod build;
mod cache;
mod debug;
mod dev;
mod docs;
mod doctor;
mod icons;
mod mcp;
mod new;
mod pair;
mod sdk;
mod static_http;
mod web_shell;

pub(crate) use nativeview_cli::{add, cargo_env, codegen, hot_diff, manifest, shader, theme};

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::add::AddArgs;
use crate::build::{AppBuildOptions, AppRunOptions, BuildProfileCliArgs, SigningCliArgs, XcframeworkOptions};
use crate::cache::CacheAction;
use crate::cargo_env::sdk::CLI_VERSION;
use crate::codegen::CodegenAction;
pub(crate) use crate::dev::wait::DevAction;
use crate::dev::DevOptions;
use crate::docs::DocsAction;
use crate::icons::IconsAction;
use crate::new::{NewAction, ScaffoldCacheOptions};
use crate::pair::PairOptions;
use crate::sdk::SdkAction;
use crate::shader::ShaderAction;
use crate::theme::ThemeAction;

#[derive(Parser)]
#[command(name = "nv", version, about = "Native View Engine developer CLI")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// Check local toolchain, mobile SDKs, compilation caches, and React Native sources.
    Doctor,
    /// Serve a directory over local HTTP (e.g. a prebuilt `hosts/web-shell` bundle).
    Serve {
        /// Directory to serve.
        dir: PathBuf,
        /// TCP port.
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Bind address (`0.0.0.0` allows LAN/phone clients).
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        /// Serve with production caching (`immutable`/`must-revalidate`), strong `ETag`/`304`,
        /// `Link` Early Hints, `Use-As-Dictionary`, and `.dcb`/`.br`/`.gz` content negotiation.
        #[arg(long)]
        release: bool,
    },
    /// Manage the read-only cached NativeView SDK (`install`, `path`, `verify`).
    Sdk {
        #[command(subcommand)]
        action: SdkAction,
    },
    /// Scaffold a new standalone NativeView project (`nv new app <name>`).
    New {
        #[command(subcommand)]
        action: NewAction,
    },
    /// Initialize a standalone NativeView app in the current directory.
    Init {
        /// Optional kebab-case app name (defaults to the current directory name).
        #[arg(long)]
        name: Option<String>,
        /// `nativeview` crate version constraint (defaults to this CLI's version).
        #[arg(long, default_value = CLI_VERSION)]
        sdk_version: String,
        /// Optional S3/R2 remote kache endpoint URL (or `NV_CACHE_ENDPOINT`) to also emit a read-only `.kache.toml`.
        #[arg(long)]
        cache_endpoint: Option<String>,
        /// Optional S3/R2 remote kache bucket name (or `NV_CACHE_BUCKET`) to also emit a read-only `.kache.toml`.
        #[arg(long)]
        cache_bucket: Option<String>,
        /// Optional S3/R2 remote kache region (defaults to `NV_CACHE_REGION` or `auto`).
        #[arg(long)]
        cache_region: Option<String>,
        /// Optional S3/R2 remote kache key prefix (defaults to `NV_CACHE_PREFIX` or `nativeview/v1`).
        #[arg(long)]
        cache_prefix: Option<String>,
        /// Opt out of configuring or mentioning the public remote build cache in generated files.
        #[arg(long, default_value_t = false)]
        no_cache: bool,
    },
    /// Run the 2-tier hot-reload daemon (`nv dev`) or query/wait on a running session (`nv dev wait`, `nv dev status`).
    #[command(subcommand_precedence_over_arg = true)]
    Dev {
        #[command(subcommand)]
        action: Option<DevAction>,
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or `nativeview-studio-workspace`).
        #[arg(value_name = "APP_PATH")]
        app_path: Option<PathBuf>,
        /// Crate/package name of the cdylib app to watch and hot-rebuild (defaults to cwd or `nativeview-studio-workspace`).
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
        #[arg(long)]
        sdk_root: Option<PathBuf>,
        /// Directory(ies) to watch for Rust source changes (repeatable; defaults to app + transitive path deps).
        #[arg(long)]
        watch: Vec<PathBuf>,
        /// Bind address for the hot-reload WebSocket server (`0.0.0.0` allows LAN/phone clients).
        #[arg(long, default_value = "0.0.0.0")]
        host: String,
        /// WebSocket port for Tier-1/Tier-2 hot-reload clients (`0` selects an ephemeral port).
        #[arg(long, default_value_t = 8089)]
        port: u16,
        /// Rebuild and serve the app's Web WASM bundle on save (`hosts/web-shell` for workspace apps or standalone `[features] web` PWA).
        #[arg(long, default_value_t = false)]
        web: bool,
        /// HTTP port serving the Web dev bundle while rebuilt on save.
        #[arg(long, default_value_t = 8088)]
        web_port: u16,
        /// Skip rebuilding and serving the Web WASM dev bundle on save.
        #[arg(long, default_value_t = false)]
        no_web: bool,
        /// Launch the live cross-platform Skia desktop preview window (`nativeview-skia-shell`) instead of the OS-native shell.
        #[arg(long, default_value_t = false)]
        skia: bool,
        /// Desktop host shell override (`macos`, `windows`, `gtk`, `qt`, `skia`, `tui`; or `view`/`compose` with `--target android` / `android-sim`).
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
        /// Enable live `NvWireFrame` device pairing (now on by default; kept for explicitness, use `--no-pair` to disable).
        #[arg(long, default_value_t = false)]
        pair: bool,
        /// Disable the live `NvWireFrame` device pairing server.
        #[arg(long, default_value_t = false)]
        no_pair: bool,
        /// UDP port for live `NvWireFrame` delta pairing.
        #[arg(long, default_value_t = 8091)]
        pair_udp_port: u16,
        /// TCP/WebSocket port for live `NvWireFrame` delta pairing.
        #[arg(long, default_value_t = 8092)]
        pair_ws_port: u16,
        /// Optional pairing token secret (auto-generated when omitted).
        #[arg(long)]
        pair_token: Option<String>,
        /// Bind ephemeral OS-assigned ports (`:0`) for WS, HTTP, and Pair so parallel worktrees never collide.
        #[arg(long, default_value_t = false)]
        auto_ports: bool,
        /// Automatically launch a connected preview target once the dev server is ready (`ios`, `ios-sim`, `android`, `android-sim`, `desktop`, `macos`, `windows`, `gtk`, `qt`, `skia`, `tui`, `web`).
        #[arg(long, short = 't', value_name = "TARGET")]
        target: Option<String>,
        /// Target iPhone / iOS Simulator name or UDID, Android `adb` serial (`--target android`), or `apksim` profile (`--target android-sim`).
        #[arg(long, value_name = "DEVICE")]
        device: Option<String>,
        /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) when launching `--target ios`.
        #[arg(long, value_name = "TEAM_ID")]
        team: Option<String>,
        /// Skip launching a desktop preview window (omit Simulator GUI for `--target ios-sim`, or emit headless cell-grid snapshots to `tui-screenshot.txt` for `--target tui`).
        #[arg(long, default_value_t = false)]
        headless: bool,
        /// Launch an already-installed Native View Companion Shell directly with the live `nv://pair?...` URI (zero host compilation; incompatible with `--no-pair`).
        #[arg(long, default_value_t = false)]
        companion: bool,
        /// Target platform for `--companion` / `[c]` shortcut (`macos`, `ios-sim`, `android`, `windows`, `linux`; defaults to host OS; implies `--companion`).
        #[arg(long, value_name = "TARGET")]
        companion_target: Option<String>,
        /// Disable LAN mDNS / Bonjour `_nativeview-dev._udp.local` discovery advertisement.
        #[arg(long, default_value_t = false)]
        no_mdns: bool,
    },
    /// Live element/component inspection, hit-testing, and ephemeral overrides against `nv dev`.
    Debug {
        #[command(subcommand)]
        action: debug::DebugAction,
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd).
        #[arg(long, global = true)]
        app_path: Option<PathBuf>,
        /// Target package name to disambiguate multiple running `nv dev` sessions.
        #[arg(long, short = 'p', global = true)]
        package: Option<String>,
        /// Target connected host id or kind (e.g. `ws-1`, `skia`, `web`).
        #[arg(long, global = true)]
        host: Option<String>,
        /// Timeout in milliseconds waiting for the host response.
        #[arg(long, default_value_t = 5_000, global = true)]
        timeout_ms: u64,
        /// Emit machine-readable JSON output.
        #[arg(long, default_value_t = false, global = true)]
        json: bool,
    },
    /// Run the Model Context Protocol (MCP) stdio JSON-RPC server exposing live DevTools to AI agents.
    Mcp {
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd).
        #[arg(long)]
        app_path: Option<PathBuf>,
        /// Target crate/package name of the running `nv dev` session.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Default target host id when multiple hosts are connected.
        #[arg(long)]
        host: Option<String>,
        /// Timeout in milliseconds waiting for a host response.
        #[arg(long, default_value_t = 5_000)]
        timeout_ms: u64,
    },
    /// Stream live `NvWireFrame` binary deltas over UDP + TCP/WebSocket and ingest remote `InputEvents`.
    Pair {
        /// Direct path to an already-built app cdylib exporting `nv_get_interface`.
        #[arg(long)]
        dylib: Option<PathBuf>,
        /// Workspace crate/package name of the cdylib to load (builds automatically if missing).
        #[arg(long)]
        package: Option<String>,
        /// Bind address (`0.0.0.0` allows LAN/phone clients).
        #[arg(long, default_value = "0.0.0.0")]
        host: String,
        /// UDP port for low-latency QUIC/WebTransport `NvWireFrame` datagrams.
        #[arg(long, default_value_t = 8091)]
        udp_port: u16,
        /// TCP / RFC-6455 binary WebSocket port for framed `NvWireFrame` streams.
        #[arg(long, default_value_t = 8092)]
        ws_port: u16,
        /// Optional pairing token secret (auto-generated when omitted).
        #[arg(long)]
        token: Option<String>,
        /// Initial logical viewport width in points.
        #[arg(long, default_value_t = 393.0)]
        width: f32,
        /// Initial logical viewport height in points.
        #[arg(long, default_value_t = 852.0)]
        height: f32,
        /// Target frame/poll cadence in Hz.
        #[arg(long, default_value_t = 60)]
        fps: u32,
    },
    /// Build an NV app for desktop (macOS `.app`, Linux, Windows), iOS Simulator (`ios-sim`), physical iPhone (`ios` + `.xcodeproj`), Android APK (`view` | `compose`), Web (PWA + optional MV3 extension), or Companion WASM guest (`wasm-guest`).
    Build {
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
        #[arg(value_name = "APP_PATH")]
        app_path: Option<PathBuf>,
        /// Cargo package name of the `cdylib` app to build.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Target platform (`macos`, `linux`, `windows`, `web`, `wasm-guest`, `ios-sim`, `ios`, `android`, `android-sim`, `web-pkg`, `rn-pkg`, `nitro-ui-pkg`; defaults to host OS).
        #[arg(long, short = 't')]
        target: Option<String>,
        /// Host shell (`macos`, `skia`, `tui`, `gtk`, `qt`, `windows`, `view`, `compose`; overrides `nativeview.toml [app.shell]`).
        #[arg(long)]
        shell: Option<String>,
        /// Build a shared mobile host runtime kit (`rn` | `nitro-ui`) with `NvRuntime.xcframework` and `libnv_android_shell.so`.
        #[arg(long)]
        kit: Option<String>,
        /// Comma-separated mobile native slices for `--target rn-pkg` / `nitro-ui-pkg` / `--kit` (`ios-sim`, `ios-device`, `ios`, `android`, `android-arm64`, `android-x86_64`, `all`, `none`).
        #[arg(long)]
        platforms: Option<String>,
        /// Build with the release profile (`--release` / `CMAKE_BUILD_TYPE=Release`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Output directory override (defaults to `<target_dir>/nv-apps/<lib_name>/<target[-shell]>/`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
        #[arg(long)]
        sdk_root: Option<PathBuf>,
        /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) for `--target ios` signing.
        #[arg(long, value_name = "TEAM_ID")]
        team: Option<String>,
        /// Build `--target ios` or `--target ios-sim` without embedding a local app library (thin pairing client).
        #[arg(long, default_value_t = false)]
        pair_only: bool,
        /// Generate `<Executable>.xcodeproj` + prebuilt iOS host/framework without running `xcodebuild` (`--target ios`).
        #[arg(long, default_value_t = false)]
        xcode_only: bool,
        /// Open the generated `<Executable>.xcodeproj` in Xcode after `--target ios`.
        #[arg(long, default_value_t = false)]
        open: bool,
        /// Package the macOS `.app` bundle into a compressed `.dmg` disk image (`--target macos`).
        #[arg(long, default_value_t = false)]
        dmg: bool,
        /// Print the deterministic build plan without invoking Cargo, CMake, Gradle, or packagers.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
        /// Build & package the unified 5-OS Native View Companion Shell (`-DNV_ENABLE_COMPANION=ON`).
        #[arg(long, default_value_t = false)]
        companion: bool,
        /// Build the iOS App Clip target configured in `[apple.app_clip]` (`--target ios` or `--target ios-sim`).
        #[arg(long, default_value_t = false)]
        app_clip: bool,
        /// Monotonically increasing Apple build number (`CFBundleVersion` / `CURRENT_PROJECT_VERSION`, ASCII `[0-9.]`; supported on `ios`, `ios-sim`, `macos`).
        #[arg(long, value_name = "BUILD_NUMBER")]
        build_number: Option<String>,
        /// Run `xcodebuild archive` producing `<out_dir>/<Scheme>.xcarchive` instead of a plain build (`--target ios`).
        #[arg(long, default_value_t = false)]
        archive: bool,
        /// Export the `.xcarchive` via `xcodebuild -exportArchive` (`app-store-connect`, `ad-hoc`, `development`, `enterprise`; implies `--archive`, `--target ios`).
        #[arg(long, value_name = "METHOD")]
        export: Option<String>,
        /// Archive and upload directly to App Store Connect / TestFlight (implies `--archive` and `--export app-store-connect`, `--target ios`).
        #[arg(long, default_value_t = false)]
        upload: bool,
        /// Archive, upload, and submit the build for App Store Review via the App Store Connect API (implies `--archive`, `--export app-store-connect`, and `--upload`; requires `--asc-*` or `NV_ASC_*` / `APP_STORE_CONNECT_*` credentials; `--target ios`).
        #[arg(long, default_value_t = false)]
        submit: bool,
        /// Path to an App Store Connect API `.p8` key for `xcodebuild` (env: `NV_ASC_KEY_PATH` / `APP_STORE_CONNECT_KEY_PATH`; `--target ios`).
        #[arg(long, value_name = "PATH")]
        asc_key_path: Option<PathBuf>,
        /// App Store Connect API Key ID for `xcodebuild` (env: `NV_ASC_KEY_ID` / `APP_STORE_CONNECT_KEY_ID`; `--target ios`).
        #[arg(long, value_name = "KEY_ID")]
        asc_key_id: Option<String>,
        /// App Store Connect API Issuer ID UUID for `xcodebuild` (env: `NV_ASC_ISSUER_ID` / `APP_STORE_CONNECT_ISSUER_ID`; `--target ios`).
        #[arg(long, value_name = "ISSUER_ID")]
        asc_issuer_id: Option<String>,
        #[command(flatten)]
        profile_args: BuildProfileCliArgs,
        #[command(flatten)]
        profile_args: BuildProfileCliArgs,
        #[command(flatten)]
        signing: SigningCliArgs,
    },
    /// Build and launch an NV app on desktop, iOS Simulator, physical iPhone (`devicectl`), Android (`adb`), or serve its Web PWA over localhost.
    Run {
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
        #[arg(value_name = "APP_PATH")]
        app_path: Option<PathBuf>,
        /// Cargo package name of the `cdylib` app to run.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Target platform (`macos`, `linux`, `windows`, `web`, `ios-sim`, `ios`, `android`, `android-sim`; defaults to host OS).
        #[arg(long, short = 't')]
        target: Option<String>,
        /// Host shell (`macos`, `skia`, `tui`, `gtk`, `qt`, `windows`, `view`, `compose`; overrides `nativeview.toml [app.shell]`).
        #[arg(long)]
        shell: Option<String>,
        /// Build with the release profile (`--release` / `CMAKE_BUILD_TYPE=Release`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Override NV SDK root (defaults to `$NV_SDK_ROOT`, cached SDK, or ancestor discovery).
        #[arg(long)]
        sdk_root: Option<PathBuf>,
        /// Local HTTP port when running `--target web` (`http://localhost:<port>/`).
        #[arg(long, default_value_t = 8090)]
        http_port: u16,
        /// Exec macOS `Contents/MacOS/<Executable>` directly instead of `open -W -n` (auto-enabled for `--screenshot` / `--help`).
        #[arg(long, default_value_t = false)]
        direct: bool,
        /// Target iOS Simulator/iPhone UDID/name (`--target ios-sim`/`ios`), Android `adb` serial (`--target android`), or `apksim` profile (`--target android-sim`).
        #[arg(long, value_name = "DEVICE")]
        device: Option<String>,
        /// Apple Development Team ID (10-char `DEVELOPMENT_TEAM`) for `--target ios` signing.
        #[arg(long, value_name = "TEAM_ID")]
        team: Option<String>,
        /// Run headless without opening a Simulator/apksim GUI window (`--target ios-sim` or `--target android-sim`).
        #[arg(long, default_value_t = false)]
        headless: bool,
        /// Build/launch `--target ios-sim` or `--target ios` without bundling a local iOS Rust library (connect via pairing).
        #[arg(long, default_value_t = false)]
        pair_only: bool,
        /// Connect launched `--target ios-sim` or `--target ios` shell to a live `nv dev --pair` or `nv pair` URI (implies `--pair-only`).
        #[arg(long, value_name = "URI")]
        pair_uri: Option<String>,
        /// Auto-discover the active worktree's `nv dev --pair` URI from `session.json` (uses LAN IP on `--target ios`; implies `--pair-only`).
        #[arg(long, default_value_t = false)]
        pair_dev: bool,
        /// Build and launch the iOS App Clip configured in `[apple.app_clip]` (`--target ios` or `--target ios-sim`).
        #[arg(long, default_value_t = false)]
        app_clip: bool,
        /// Invocation URL passed via `_XCAppClipURL` when launching an App Clip (`--app-clip`; defaults to `[apple.app_clip].invocation_url`).
        #[arg(long, value_name = "URL")]
        clip_url: Option<String>,
        /// Print the deterministic build + launch plan without executing.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
        /// Extra arguments passed through to the launched host shell (after `--`).
        #[arg(last = true, value_name = "SHELL_ARGS")]
        shell_args: Vec<String>,
        #[command(flatten)]
        profile_args: BuildProfileCliArgs,
        #[command(flatten)]
        signing: SigningCliArgs,
    },
    /// Build Apple Tier-3 staticlib targets (`tvos`, `tvos-sim`, `visionos`, `visionos-sim`, `watchos`, `watchos-sim`) and `.xcframework` bundles.
    Xcframework {
        /// Target(s) to compile (repeatable or comma-separated): `tvos`, `tvos-sim`, `visionos`, `visionos-sim`, `watchos`, `watchos-sim`.
        #[arg(long = "target", short = 't', required = true, value_delimiter = ',')]
        targets: Vec<String>,
        /// Workspace crate/package name to compile as a staticlib exporting `nv_get_interface`.
        #[arg(long, short = 'p', default_value = "nativeview-studio-workspace")]
        package: String,
        /// Optional Rust library name override (defaults to `package` with `-` replaced by `_`).
        #[arg(long)]
        lib_name: Option<String>,
        /// Build with the release profile (`--release`, `profile.release.panic="abort"`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Rustup toolchain for Tier-3 `-Z build-std=std,panic_abort` builds.
        #[arg(long, default_value = "nightly")]
        toolchain: String,
        /// Bundle built `.a` slices + `nv_abi.generated.h` into an `.xcframework` (optional path; defaults to `target/xcframework/<lib>.xcframework`).
        #[arg(long, num_args = 0..=1, default_missing_value = "auto")]
        xcframework: Option<PathBuf>,
        /// Directory containing `nv_abi.generated.h` for `.xcframework` bundling.
        #[arg(long)]
        headers: Option<PathBuf>,
        /// Override Cargo target directory (defaults to `$CARGO_TARGET_DIR` or `<repo>/target`).
        #[arg(long)]
        target_dir: Option<PathBuf>,
        /// Print the deterministic Cargo + `xcodebuild` commands, env vars, and static linkage plan without executing.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
    /// Bi-directional React Native <-> NV and multi-framework (Flutter, SwiftUI, Compose, Web) codegen.
    Codegen {
        #[command(subcommand)]
        action: CodegenAction,
    },
    /// Validate, statically build (SSR + WASM), and serve NV documentation sites.
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },
    /// Compile, fetch, inspect, search, and audit licenses for Iconify `.nvpack` icon packs.
    Icons {
        #[command(subcommand)]
        action: IconsAction,
    },
    /// Copy editable `recipe!`-styled UI component sources into `src/ui`.
    Add(AddArgs),
    /// Import Tailwind v4 / shadcn / Uniwind CSS themes into Rust with WCAG contrast checks.
    Theme {
        #[command(subcommand)]
        action: ThemeAction,
    },
    /// Validate and compile portable WGSL/WESL fragment shaders across 6 backend targets and `.nvshader` bundles.
    Shader {
        #[command(subcommand)]
        action: ShaderAction,
    },
    /// Inspect, configure, and pull from the remote OCI (`ghcr.io/nativeview/kache-cache`) or S3/R2 `kache` build cache.
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::Doctor => doctor::cmd_doctor(),
        Commands::Serve { dir, port, bind, release } => {
            static_http::cmd_serve(dir, &bind, port, release)
        }
        Commands::Sdk { action } => sdk::cmd_sdk(action),
        Commands::New { action } => new::cmd_new(action),
        Commands::Init {
            name,
            sdk_version,
            cache_endpoint,
            cache_bucket,
            cache_region,
            cache_prefix,
            no_cache,
        } => new::cmd_init(
            name,
            &sdk_version,
            ScaffoldCacheOptions {
                endpoint: cache_endpoint,
                bucket: cache_bucket,
                region: cache_region,
                prefix: cache_prefix,
                no_cache,
            },
        ),
        Commands::Dev {
            action,
            app_path,
            package,
            sdk_root,
            watch,
            host,
            port,
            web,
            web_port,
            no_web,
            skia,
            shell,
            pair,
            no_pair,
            pair_udp_port,
            pair_ws_port,
            pair_token,
            auto_ports,
            target,
            device,
            team,
            headless,
            companion,
            companion_target,
            no_mdns,
        } => {
            let opts = DevOptions {
                app_path,
                package,
                sdk_root,
                watch,
                host,
                port,
                web,
                web_port,
                no_web,
                skia,
                shell,
                pair,
                no_pair,
                pair_udp_port,
                pair_ws_port,
                pair_token,
                auto_ports,
                target,
                device,
                team,
                headless,
                companion,
                companion_target,
                no_mdns,
            };
            if let Some(ref act) = action
                && let Err(err) = dev::wait::validate_dev_subcommand_flags(act, &opts)
            {
                eprintln!("error: {err}");
                std::process::exit(2);
            }
            match action {
                Some(DevAction::Wait {
                    paths,
                    package: wait_pkg,
                    timeout_ms,
                    wait_for,
                    require_host,
                    json,
                }) => {
                    let (repo_root, target_dir) = dev::wait::resolve_dev_client_workspace_dirs(
                        opts.app_path.as_deref(),
                        &paths,
                    );
                    let eff_pkg = wait_pkg.as_deref().or(opts.package.as_deref());
                    let code = dev::wait::run_dev_wait(
                        &target_dir,
                        &repo_root,
                        eff_pkg,
                        paths,
                        timeout_ms,
                        wait_for,
                        require_host,
                        json,
                    );
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                Some(DevAction::Status {
                    package: status_pkg,
                    json,
                }) => {
                    let (repo_root, target_dir) =
                        dev::wait::resolve_dev_client_workspace_dirs(opts.app_path.as_deref(), &[]);
                    let eff_pkg = status_pkg.as_deref().or(opts.package.as_deref());
                    let code = dev::wait::run_dev_status(&target_dir, &repo_root, eff_pkg, json);
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                None => dev::cmd_dev(opts),
            }
        }
        Commands::Debug { action, app_path, package, host, timeout_ms, json } => {
            debug::cmd_debug(debug::DebugOptions { action, app_path, package, host, timeout_ms, json })
        }
        Commands::Mcp { app_path, package, host, timeout_ms } => {
            mcp::cmd_mcp(mcp::McpOptions { app_path, package, host, timeout_ms })
        }
        Commands::Pair {
            dylib, package, host, udp_port, ws_port, token, width, height, fps,
        } => pair::cmd_pair(PairOptions {
            dylib, package, host, udp_port, ws_port, token, width, height, fps,
        }),
        Commands::Build {
            app_path, package, target, shell, kit, platforms, release, out, sdk_root,
            team, pair_only, xcode_only, open, dmg, dry_run, companion, app_clip,
            build_number, archive, export, upload, submit, asc_key_path, asc_key_id, asc_issuer_id,
            profile_args, signing,
        } => build::cmd_build(AppBuildOptions {
            app_path, package, target, shell, kit, platforms, release, out, sdk_root,
            team, pair_only, xcode_only, open, dmg, dry_run, companion, app_clip,
            build_number, archive, export, upload, submit, asc_key_path, asc_key_id, asc_issuer_id,
            profile_args, signing,
        }),
        Commands::Run {
            app_path, package, target, shell, release, sdk_root, http_port, direct,
            device, team, headless, pair_only, pair_uri, pair_dev, app_clip, clip_url,
            dry_run, shell_args, profile_args, signing,
        } => build::cmd_run(AppRunOptions {
            app_path, package, target, shell, release, sdk_root, http_port, direct,
            device, team, headless, pair_only, pair_uri, pair_dev, app_clip, clip_url,
            dry_run, shell_args, profile_args, signing,
        }),
        Commands::Xcframework {
            targets, package, lib_name, release, toolchain, xcframework, headers, target_dir, dry_run,
        } => build::cmd_xcframework(XcframeworkOptions {
            targets, package, lib_name, release, toolchain, xcframework, headers, target_dir, dry_run,
        }),
        Commands::Codegen { action } => codegen::cmd_codegen(action),
        Commands::Docs { action } => docs::cmd_docs(action),
        Commands::Icons { action } => icons::cmd_icons(action),
        Commands::Add(args) => add::cmd_add(args),
        Commands::Theme { action } => theme::cmd_theme(action),
        Commands::Shader { action } => shader::cmd_shader(action),
        Commands::Cache { action } => cache::cmd_cache(action),
    }
}

#[cfg(test)]
mod main_tests;
