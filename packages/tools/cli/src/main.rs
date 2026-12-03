//! `nve` — Best-in-class developer CLI for `native-view-engine`.
//!
//! Subcommands:
//! - `nve doctor`    — verifies Rust targets, caches (kache/ccache), CMake/Ninja, Xcode/Android/Flutter/Swift SDKs, and RN checkout.
//! - `nve inspect`   — runs a Dioxus `rsx!` app headlessly, simulates native press events, and dumps ShadowTrees + Flexbox rects.
//! - `nve bench`     — runs 1,000-node initial + incremental multi-backend benchmarks and exports Perfetto/Chrome JSON traces.
//! - `nve dev`       — starts the 2-tier hot-reload daemon (`--skia` desktop preview, `--web` portable WASM rebuilds, `--pair` live `NveWireFrame` device pairing).
//! - `nve pair`        — streams live `NveWireFrame` binary deltas over UDP + TCP/WS and ingests remote `InputEvents`.
//! - `nve build`       — builds any NVE app (desktop `.app`/staged shell or Web PWA + MV3 extension) from `Cargo.toml` + `nve.toml`.
//! - `nve run`         — builds and launches an NVE app on desktop or serves its Web PWA over localhost.
//! - `nve xcframework` — builds Apple Tier-3 staticlib targets (`tvos`, `visionos`, `watchos`) and `.xcframework` bundles.
//! - `nve codegen`     — bi-directional RN <-> NVE + Flutter/SwiftUI/Compose/Web component code generation.
//! - `nve docs`      — validates, statically builds (SSR + WASM), and serves NVE documentation sites.
//! - `nve new`       — scaffolds a capability module (`nve new module <cap>`).
//! - `nve prerender` — pre-bakes a Frame-0 `frame0.nve2` keyframe for any native NVE `cdylib` app (`--dylib`, `--package`, or `--manifest-path`).
//! - `nve progress`  — inspects, updates, snapshots, and validates `docs/progress.json` and `docs/progress-history.jsonl`.

mod bench;
mod build;
mod cargo_env;
mod codegen;
mod dev;
mod docs;
mod doctor;
mod new;
mod pair;
mod prerender;
mod progress;
mod rsx_diff;
mod static_http;
mod web_shell;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::bench::BenchAction;
use crate::build::{AppBuildOptions, AppRunOptions, XcframeworkOptions};
use crate::codegen::CodegenAction;
use crate::dev::DevOptions;
use crate::docs::DocsAction;
use crate::new::NewAction;
use crate::pair::PairOptions;
use crate::prerender::PrerenderOptions;
use crate::progress::ProgressAction;

#[derive(Parser)]
#[command(name = "nve", about = "Native View Engine developer CLI")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// Check local toolchain, mobile SDKs, compilation caches, and React Native sources.
    Doctor,
    /// Render a Dioxus rsx! surface headlessly, simulate native taps, and print the layout tree.
    Inspect,
    /// Benchmark profiler (`nve bench` / `profile`) and v2 benchmark regression suite (`capture`, `compare`, `record`, `check`).
    Bench {
        #[command(subcommand)]
        action: Option<BenchAction>,
        /// Number of rows to benchmark in the virtual tree (when running default profiler).
        #[arg(long, default_value_t = 1000)]
        rows: usize,
        /// Number of incremental update frames to run (when running default profiler).
        #[arg(long, default_value_t = 50)]
        frames: usize,
        /// Optional path to write a Perfetto/Chrome trace JSON file (when running default profiler).
        #[arg(long)]
        trace: Option<PathBuf>,
    },
    /// Run the 2-tier hot-reload daemon (`nve dev`) or query/wait on a running session (`nve dev wait`, `nve dev status`).
    #[command(subcommand_precedence_over_arg = true)]
    Dev {
        #[command(subcommand)]
        action: Option<DevAction>,
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or `nve-studio-workspace`).
        #[arg(value_name = "APP_PATH")]
        app_path: Option<PathBuf>,
        /// Crate/package name of the cdylib app to watch and hot-rebuild (defaults to cwd or `nve-studio-workspace`).
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Override NVE SDK checkout root (defaults to `$NVE_SDK_ROOT` or dependency/ancestor discovery).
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
        /// Launch the live cross-platform desktop preview window (`nve-skia-shell`) connected to this daemon.
        #[arg(long, default_value_t = false)]
        skia: bool,
        /// Enable live `NveWireFrame` device pairing (UDP + TCP/WebSocket delta streaming + remote input backchannel).
        #[arg(long, default_value_t = false)]
        pair: bool,
        /// UDP port for live `NveWireFrame` delta pairing when `--pair` is enabled.
        #[arg(long, default_value_t = 8091)]
        pair_udp_port: u16,
        /// TCP/WebSocket port for live `NveWireFrame` delta pairing when `--pair` is enabled.
        #[arg(long, default_value_t = 8092)]
        pair_ws_port: u16,
        /// Optional pairing token secret for `--pair` (auto-generated when omitted).
        #[arg(long)]
        pair_token: Option<String>,
        /// Bind ephemeral OS-assigned ports (`:0`) for WS, HTTP, and Pair so parallel worktrees never collide.
        #[arg(long, default_value_t = false)]
        auto_ports: bool,
    },
    /// Stream live `NveWireFrame` binary deltas over UDP + TCP/WebSocket and ingest remote `InputEvents`.
    Pair {
        /// Direct path to an already-built app cdylib exporting `nve_get_interface`.
        #[arg(long)]
        dylib: Option<PathBuf>,
        /// Workspace crate/package name of the cdylib to load (builds automatically if missing).
        #[arg(long)]
        package: Option<String>,
        /// Bind address (`0.0.0.0` allows LAN/phone clients).
        #[arg(long, default_value = "0.0.0.0")]
        host: String,
        /// UDP port for low-latency QUIC/WebTransport `NveWireFrame` datagrams.
        #[arg(long, default_value_t = 8091)]
        udp_port: u16,
        /// TCP / RFC-6455 binary WebSocket port for framed `NveWireFrame` streams.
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
    /// Build an NVE app for desktop (macOS `.app`, Linux, Windows), Android APK (`view` | `compose`), or Web (PWA + optional MV3 extension).
    Build {
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
        #[arg(value_name = "APP_PATH")]
        app_path: Option<PathBuf>,
        /// Cargo package name of the `cdylib` app to build.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Target platform (`macos`, `linux`, `windows`, `web`, `ios-sim`, `android`, `web-pkg`, `rn-pkg`, `nitro-ui-pkg`; defaults to host OS).
        #[arg(long, short = 't')]
        target: Option<String>,
        /// Host shell (`macos`, `skia`, `gtk`, `qt`, `windows`, `view`, `compose`; overrides `nve.toml [app.shell]`).
        #[arg(long)]
        shell: Option<String>,
        /// Build a shared mobile host runtime kit (`rn` | `nitro-ui`) with `NveRuntime.xcframework` and `libnve_android_shell.so`.
        #[arg(long)]
        kit: Option<String>,
        /// Comma-separated mobile native slices for `--target rn-pkg` / `nitro-ui-pkg` / `--kit` (`ios-sim`, `ios-device`, `ios`, `android`, `android-arm64`, `android-x86_64`, `all`, `none`).
        #[arg(long)]
        platforms: Option<String>,
        /// Build with the release profile (`--release` / `CMAKE_BUILD_TYPE=Release`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Output directory override (defaults to `<target_dir>/nve-apps/<lib_name>/<target[-shell]>/`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Override NVE SDK checkout root (defaults to `$NVE_SDK_ROOT` or dependency/ancestor discovery).
        #[arg(long)]
        sdk_root: Option<PathBuf>,
        /// Print the deterministic build plan without invoking Cargo, CMake, Gradle, or packagers.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
    /// Build and launch an NVE app on desktop, iOS Simulator, Android (`adb`), or serve its Web PWA over localhost.
    Run {
        /// Optional path to an app directory or `Cargo.toml` (defaults to cwd or workspace app).
        #[arg(value_name = "APP_PATH")]
        app_path: Option<PathBuf>,
        /// Cargo package name of the `cdylib` app to run.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Target platform (`macos`, `linux`, `windows`, `web`, `ios-sim`, `android`; defaults to host OS).
        #[arg(long, short = 't')]
        target: Option<String>,
        /// Host shell (`macos`, `skia`, `gtk`, `qt`, `windows`, `view`, `compose`; overrides `nve.toml [app.shell]`).
        #[arg(long)]
        shell: Option<String>,
        /// Build with the release profile (`--release` / `CMAKE_BUILD_TYPE=Release`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Override NVE SDK checkout root (defaults to `$NVE_SDK_ROOT` or dependency/ancestor discovery).
        #[arg(long)]
        sdk_root: Option<PathBuf>,
        /// Local HTTP port when running `--target web` (`http://localhost:<port>/`).
        #[arg(long, default_value_t = 8090)]
        http_port: u16,
        /// Exec macOS `Contents/MacOS/<Executable>` directly instead of `open -W -n` (auto-enabled for `--screenshot` / `--help`).
        #[arg(long, default_value_t = false)]
        direct: bool,
        /// Target iOS Simulator UDID/name (`--target ios-sim`) or Android `adb` serial (`--target android`).
        #[arg(long, value_name = "DEVICE")]
        device: Option<String>,
        /// Do not open the Simulator GUI app when launching `--target ios-sim`.
        #[arg(long, default_value_t = false)]
        headless: bool,
        /// Build/launch `--target ios-sim` without bundling a local iOS Rust cdylib (connect via pairing).
        #[arg(long, default_value_t = false)]
        pair_only: bool,
        /// Connect launched `--target ios-sim` shell to a live `nve dev --pair` or `nve pair` URI (implies `--pair-only`).
        #[arg(long, value_name = "URI")]
        pair_uri: Option<String>,
        /// Auto-discover the active worktree's `nve dev --pair` URI from `session.json` (implies `--pair-only`).
        #[arg(long, default_value_t = false)]
        pair_dev: bool,
        /// Print the deterministic build + launch plan without executing.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
        /// Extra arguments passed through to the launched host shell (after `--`).
        #[arg(last = true, value_name = "SHELL_ARGS")]
        shell_args: Vec<String>,
    },
    /// Build Apple Tier-3 staticlib targets (`tvos`, `tvos-sim`, `visionos`, `visionos-sim`, `watchos`, `watchos-sim`) and `.xcframework` bundles.
    Xcframework {
        /// Target(s) to compile (repeatable or comma-separated): `tvos`, `tvos-sim`, `visionos`, `visionos-sim`, `watchos`, `watchos-sim`.
        #[arg(long = "target", short = 't', required = true, value_delimiter = ',')]
        targets: Vec<String>,
        /// Workspace crate/package name to compile as a staticlib exporting `nve_get_interface`.
        #[arg(long, short = 'p', default_value = "nve-studio-workspace")]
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
        /// Bundle built `.a` slices + `nve_abi.generated.h` into an `.xcframework` (optional path; defaults to `target/xcframework/<lib>.xcframework`).
        #[arg(long, num_args = 0..=1, default_missing_value = "auto")]
        xcframework: Option<PathBuf>,
        /// Directory containing `nve_abi.generated.h` for `.xcframework` bundling.
        #[arg(long)]
        headers: Option<PathBuf>,
        /// Override Cargo target directory (defaults to `$CARGO_TARGET_DIR` or `<repo>/target`).
        #[arg(long)]
        target_dir: Option<PathBuf>,
        /// Print the deterministic Cargo + `xcodebuild` commands, env vars, and static linkage plan without executing.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
    /// Bi-directional React Native <-> NVE and multi-framework (Flutter, SwiftUI, Compose, Web) codegen.
    Codegen {
        #[command(subcommand)]
        action: CodegenAction,
    },
    /// Validate, statically build (SSR + WASM), and serve NVE documentation sites.
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },
    /// Scaffold new workspace pieces (`nve new module <cap>`).
    New {
        #[command(subcommand)]
        action: NewAction,
    },
    /// Inspect, update, snapshot, and validate `docs/progress.json` and `docs/progress-history.jsonl`.
    Progress {
        #[command(subcommand)]
        action: ProgressAction,
    },
    /// Pre-bake a Frame-0 `frame0.nve2` keyframe for any native NVE `cdylib` app.
    Prerender {
        /// Direct path to an already-built NVE app `cdylib` exporting `nve_get_interface`.
        #[arg(
            long,
            conflicts_with_all = ["package", "manifest_path", "release"],
            required_unless_present_any = ["package", "manifest_path"]
        )]
        dylib: Option<PathBuf>,
        /// Cargo package name of a `cdylib` app to build and prerender.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Path to an external app's `Cargo.toml` (auto-selects its `cdylib` package, or pair with `--package`).
        #[arg(long)]
        manifest_path: Option<PathBuf>,
        /// Build the `cdylib` with `--release` (used with `--package` / `--manifest-path`).
        #[arg(long, default_value_t = false)]
        release: bool,
        /// Output file path for the pre-baked `frame0.nve2` binary.
        #[arg(long)]
        out: PathBuf,
        /// Target logical viewport width in points.
        #[arg(long, default_value_t = 1280.0)]
        width: f32,
        /// Target logical viewport height in points.
        #[arg(long, default_value_t = 800.0)]
        height: f32,
        /// Target HiDPI scale factor.
        #[arg(long, default_value_t = 1.0)]
        scale: f32,
        /// Optional `app_build_id` tag written into the `frame0.nve2` footer (default `0`).
        #[arg(long, default_value_t = 0)]
        app_build_id: u64,
        /// Optional `env_hash` tag written into the `frame0.nve2` footer (default `0`).
        #[arg(long, default_value_t = 0)]
        env_hash: u64,
    },
}

#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub(crate) enum DevAction {
    /// Block until `nve dev` processes recent edits and connected hosts acknowledge the new frame.
    Wait {
        /// Optional edited file path(s) to verify against watched roots and force-scan immediately.
        paths: Vec<PathBuf>,
        /// Target a specific package session when multiple `nve dev` daemons run in this worktree.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Maximum time to wait in milliseconds before returning exit code 2.
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
        /// Settlement condition: `auto` (wait for connected hosts, else build), `build`, or `ack`.
        #[arg(long, value_enum, default_value_t = dev::control::WaitForMode::Auto)]
        wait_for: dev::control::WaitForMode,
        /// Fail fast with exit code 2 if zero hosts are connected.
        #[arg(long, default_value_t = false)]
        require_host: bool,
        /// Emit machine-readable JSON output.
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Show the live worktree-scoped `nve dev` session endpoints, pair URI, and connected hosts.
    Status {
        /// Target a specific package session when multiple `nve dev` daemons run in this worktree.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Emit machine-readable JSON output.
        #[arg(long, default_value_t = false)]
        json: bool,
    },
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::Doctor => doctor::cmd_doctor(),
        Commands::Inspect => doctor::cmd_inspect(),
        Commands::Bench {
            action,
            rows,
            frames,
            trace,
        } => bench::cmd_bench(action, rows, frames, trace),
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
            pair,
            pair_udp_port,
            pair_ws_port,
            pair_token,
            auto_ports,
        } => {
            if let Some(ref act) = action
                && let Err(err) = dev::wait::validate_dev_subcommand_flags(
                    act,
                    sdk_root.as_ref(),
                    &watch,
                    &host,
                    port,
                    web,
                    web_port,
                    no_web,
                    skia,
                    pair,
                    pair_udp_port,
                    pair_ws_port,
                    pair_token.as_deref(),
                    auto_ports,
                )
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
                    let (repo_root, target_dir) =
                        dev::wait::resolve_dev_client_workspace_dirs(app_path.as_deref(), &paths);
                    let eff_pkg = wait_pkg.as_deref().or(package.as_deref());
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
                        dev::wait::resolve_dev_client_workspace_dirs(app_path.as_deref(), &[]);
                    let eff_pkg = status_pkg.as_deref().or(package.as_deref());
                    let code = dev::wait::run_dev_status(&target_dir, &repo_root, eff_pkg, json);
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                None => dev::cmd_dev(DevOptions {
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
                    pair,
                    pair_udp_port,
                    pair_ws_port,
                    pair_token,
                    auto_ports,
                }),
            }
        }
        Commands::Pair {
            dylib,
            package,
            host,
            udp_port,
            ws_port,
            token,
            width,
            height,
            fps,
        } => pair::cmd_pair(PairOptions {
            dylib,
            package,
            host,
            udp_port,
            ws_port,
            token,
            width,
            height,
            fps,
        }),
        Commands::Build {
            app_path,
            package,
            target,
            shell,
            kit,
            platforms,
            release,
            out,
            sdk_root,
            dry_run,
        } => build::cmd_build(AppBuildOptions {
            app_path,
            package,
            target,
            shell,
            kit,
            platforms,
            release,
            out,
            sdk_root,
            dry_run,
        }),
        Commands::Run {
            app_path,
            package,
            target,
            shell,
            release,
            sdk_root,
            http_port,
            direct,
            device,
            headless,
            pair_only,
            pair_uri,
            pair_dev,
            dry_run,
            shell_args,
        } => build::cmd_run(AppRunOptions {
            app_path,
            package,
            target,
            shell,
            release,
            sdk_root,
            http_port,
            direct,
            device,
            headless,
            pair_only,
            pair_uri,
            pair_dev,
            dry_run,
            shell_args,
        }),
        Commands::Xcframework {
            targets,
            package,
            lib_name,
            release,
            toolchain,
            xcframework,
            headers,
            target_dir,
            dry_run,
        } => build::cmd_xcframework(XcframeworkOptions {
            targets,
            package,
            lib_name,
            release,
            toolchain,
            xcframework,
            headers,
            target_dir,
            dry_run,
        }),
        Commands::Codegen { action } => codegen::cmd_codegen(action),
        Commands::Docs { action } => docs::cmd_docs(action),
        Commands::New { action } => new::cmd_new(action),
        Commands::Progress { action } => progress::cmd_progress(action),
        Commands::Prerender {
            dylib,
            package,
            manifest_path,
            release,
            out,
            width,
            height,
            scale,
            app_build_id,
            env_hash,
        } => prerender::cmd_prerender(PrerenderOptions {
            dylib,
            package,
            manifest_path,
            release,
            out,
            width,
            height,
            scale,
            app_build_id,
            env_hash,
        }),
    }
}

#[cfg(test)]
mod main_tests;
