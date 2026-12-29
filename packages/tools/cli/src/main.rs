//! `nv` — Pure-Rust developer CLI for `native-view-engine`.
//!
//! Subcommands:
//! - `nv new app`   — scaffolds a standalone NativeView app (`Cargo.toml`, `nativeview.toml`, `src/lib.rs`, `web/index.html`).
//! - `nv init`      — initializes a NativeView app in the current directory.
//! - `nv dev`       — starts the 2-tier hot-reload daemon (`--skia`, `--web` standalone PWA, `--pair`).
//! - `nv pair`      — streams live `NvWireFrame` binary deltas over QUIC/WebTransport/WSS and ingests remote `InputEvents`.
//! - `nv build`     — builds any NV app (desktop, iOS Simulator, Android, Web PWA, Companion `wasm-guest`, or `web-pkg` / `rn-pkg` / `nitro-ui-pkg`).
//! - `nv package`   — packages signed distributables (`.app`, `.dmg`, `.pkg`, `.msix`, `.appinstaller`, `.AppImage`, `.deb`, `.rpm`, `.apk`, `.aab`, `.ipa`, Web PWA) and `package-artifacts.json`.
//! - `nv release`   — manages Ed25519 release keys, checksums/signatures, `NVDELTA1` binary deltas, and signed native/OTA update manifests.
//! - `nv deploy`    — publishes releases to GitHub Releases, S3/R2, App Store Connect, Google Play, Microsoft Store, and scaffolds CI workflows.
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
//! - `nv check`     — checks utility spelling, accessibility, and platform compatibility in Rust sources.
//! - `nv verify`    — runs app-owned `nv_verify` route matrices across viewports, themes, and text scales.
//! - `nv test`      — runs UI and `nativeview-test-driver` suites across headless, socket, and live hosts.
//! - `nv lsp`       — runs the NativeView stdio Language Server Protocol endpoint.
//! - `nv doctor`    — verifies Rust targets, CMake/Ninja, Xcode/Android/Flutter/Swift SDKs, and caches.

mod args;
mod args_release;
mod build;
mod cache;
mod cmd_check;
mod cmd_lsp;
mod cmd_test;
mod cmd_verify;
mod cmd_deploy;
mod cmd_package;
mod cmd_release;
mod debug;
pub(crate) mod deploy;
mod dev;
mod docs;
mod doctor;
mod icons;
mod mcp;
mod new;
mod pair;
mod sdk;
mod source;
mod static_http;
mod web_shell;

pub(crate) use nativeview_cli::{add, cargo_env, codegen, manifest, net, release, shader, theme};

use clap::{Parser, Subcommand};

pub(crate) use crate::args::{
    BuildArgs, DebugArgs, DevArgs, InitArgs, McpArgs, PairArgs, RunArgs, ServeArgs, XcframeworkArgs,
};
pub(crate) use crate::args_release::{DeployAction, PackageArgs, ReleaseAction};

use crate::add::AddArgs;
use crate::build::{AppBuildOptions, AppRunOptions, XcframeworkOptions};
use crate::cache::CacheAction;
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
    /// Check utility spelling, accessibility and platform compatibility in Rust sources.
    Check(cmd_check::Args),
    /// Run the app's nv_verify example across viewport, theme and text-size combinations.
    Verify(cmd_verify::Args),
    /// Run UI and `nativeview-test-driver` tests across Cargo targets, headless specs, driver sockets, or live `nv dev` hosts.
    Test(cmd_test::Args),
    /// Run the NativeView stdio Language Server Protocol server for editors.
    Lsp(cmd_lsp::Args),
    /// Check local toolchain, mobile SDKs, compilation caches, and React Native sources.
    Doctor,
    /// Serve a directory over local HTTP (e.g. a prebuilt `hosts/web-shell` bundle).
    Serve(ServeArgs),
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
    Init(InitArgs),
    /// Run the 2-tier hot-reload daemon (`nv dev`) or query/wait on a running session (`nv dev wait`, `nv dev status`).
    #[command(subcommand_precedence_over_arg = true)]
    Dev(DevArgs),
    /// Live element/component inspection, hit-testing, and ephemeral overrides against `nv dev`.
    Debug(DebugArgs),
    /// Run the Model Context Protocol (MCP) stdio JSON-RPC server exposing live DevTools to AI agents.
    Mcp(McpArgs),
    /// Stream live `NvWireFrame` binary deltas over UDP + TCP/WebSocket and ingest remote `InputEvents`.
    Pair(PairArgs),
    /// Build an NV app for desktop (macOS `.app`, Linux, Windows), iOS Simulator (`ios-sim`), physical iPhone (`ios` + `.xcodeproj`), Android APK (`view` | `compose`), Web (PWA + optional MV3 extension), or Companion WASM guest (`wasm-guest`).
    Build(BuildArgs),
    /// Package distributable installers, archives, store bundles, and `package-artifacts.json` across macOS, iOS, Windows, Linux, Android, and Web.
    Package(PackageArgs),
    /// Generate Ed25519 updater keys, sign checksums/artifacts, compute `NVDELTA1` binary deltas, and emit signed release & OTA update manifests.
    Release {
        #[command(subcommand)]
        action: ReleaseAction,
    },
    /// Publish releases across GitHub Releases, S3/R2, App Store Connect, Google Play, and Microsoft Store, or scaffold a GitHub Actions workflow.
    Deploy {
        #[command(subcommand)]
        action: DeployAction,
    },
    /// Build and launch an NV app on desktop, iOS Simulator, physical iPhone (`devicectl`), Android (`adb`), or serve its Web PWA over localhost.
    Run(RunArgs),
    /// Build Apple Tier-3 staticlib targets (`tvos`, `tvos-sim`, `visionos`, `visionos-sim`, `watchos`, `watchos-sim`) and `.xcframework` bundles.
    Xcframework(XcframeworkArgs),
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

fn finish_check(result: Result<bool, String>) {
    match result {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2)
        }
    }
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::Check(args) => finish_check(cmd_check::run(args)),
        Commands::Verify(args) => finish_check(cmd_verify::run(args)),
        Commands::Test(args) => finish_check(cmd_test::run(args)),
        Commands::Lsp(args) => {
            let code = cmd_lsp::run(args);
            if code != 0 {
                std::process::exit(code);
            }
        }
        Commands::Doctor => doctor::cmd_doctor(),
        Commands::Serve(ServeArgs { dir, port, bind, release }) => {
            static_http::cmd_serve(dir, &bind, port, release)
        }
        Commands::Sdk { action } => sdk::cmd_sdk(action),
        Commands::New { action } => new::cmd_new(action),
        Commands::Init(InitArgs {
            name,
            template,
            sdk_version,
            cache_endpoint,
            cache_bucket,
            cache_region,
            cache_prefix,
            no_cache,
        }) => new::cmd_init(
            name,
            template,
            &sdk_version,
            ScaffoldCacheOptions {
                endpoint: cache_endpoint,
                bucket: cache_bucket,
                region: cache_region,
                prefix: cache_prefix,
                no_cache,
            },
        ),
        Commands::Dev(DevArgs {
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
        }) => {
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
        Commands::Debug(DebugArgs { action, app_path, package, host, timeout_ms, json }) => {
            debug::cmd_debug(debug::DebugOptions { action, app_path, package, host, timeout_ms, json })
        }
        Commands::Mcp(McpArgs { app_path, package, host, timeout_ms }) => {
            mcp::cmd_mcp(mcp::McpOptions { app_path, package, host, timeout_ms })
        }
        Commands::Pair(PairArgs {
            dylib, package, host, udp_port, ws_port, token, width, height, fps,
        }) => pair::cmd_pair(PairOptions {
            dylib, package, host, udp_port, ws_port, token, width, height, fps,
        }),
        Commands::Build(BuildArgs {
            app_path, package, target, shell, web_engine, kit, platforms, release, out, sdk_root,
            team, pair_only, xcode_only, open, dmg, dry_run, companion, app_clip,
            build_number, archive, export, upload, submit, asc_key_path, asc_key_id, asc_issuer_id,
            profile_args, signing,
        }) => build::cmd_build(AppBuildOptions {
            app_path, package, target, shell, web_engine, kit, platforms, release, out, sdk_root,
            team, pair_only, xcode_only, open, dmg, dry_run, companion, app_clip,
            build_number, archive, export, upload, submit, asc_key_path, asc_key_id, asc_issuer_id,
            profile_args, signing,
        }),
        Commands::Package(args) => cmd_package::cmd_package(args),
        Commands::Release { action } => cmd_release::cmd_release(action),
        Commands::Deploy { action } => cmd_deploy::cmd_deploy(action),
        Commands::Run(RunArgs {
            app_path, package, target, shell, release, sdk_root, http_port, direct,
            device, team, headless, pair_only, pair_uri, pair_dev, app_clip, clip_url,
            route, dry_run, shell_args, profile_args, signing,
        }) => build::cmd_run(AppRunOptions {
            app_path, package, target, shell, release, sdk_root, http_port, direct,
            device, team, headless, pair_only, pair_uri, pair_dev, app_clip, clip_url,
            route, dry_run, shell_args, profile_args, signing,
        }),
        Commands::Xcframework(XcframeworkArgs {
            targets, package, lib_name, release, xcframework, headers, target_dir, dry_run,
        }) => build::cmd_xcframework(XcframeworkOptions {
            targets, package, lib_name, release, xcframework, headers, target_dir, dry_run,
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
