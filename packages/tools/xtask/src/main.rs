//! `nativeview-xtask` (`cargo xtask`) — Monorepo contributor and maintainer automation.
//!
//! Subcommands:
//! - `cargo xtask codegen`   — host ABI / module table / policy / Direct-FFI codegen (`abi`, `hybrid`, `import-rn`, `export`).
//! - `cargo xtask inspect`   — headless `nativeview-view` surface probe dumping layout rects.
//! - `cargo xtask bench`        — 1,000-node multi-backend profiler & v2 benchmark regression suite.
//! - `cargo xtask bench-paired` — alternating A/B/B/A hardware-counter paired release benchmark runner.
//! - `cargo xtask progress`  — inspect, update, snapshot, and validate `docs/progress.json`.
//! - `cargo xtask new`       — scaffold workspace modules (`module`) and scene facts (`scene-fact`).
//! - `cargo xtask prerender` — pre-bake Frame-0 `frame0.nv02` keyframes for native `cdylib` apps.
//! - `cargo xtask docs-site` — monorepo `nativeview-docs-site` check, build, and dev automation.
//! - `cargo xtask docs`      — sync and verify publishable crate `README.md` files from `src/lib.rs`.

mod bench;
mod codegen;
mod docs_site;
mod docs_sync;
mod inspect;
mod module;
mod new;
mod prerender;
mod progress;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::bench::BenchAction;
use crate::codegen::CodegenAction;
use crate::docs_site::DocsSiteAction;
use crate::docs_sync::DocsAction;
use crate::module::ModuleAction;
use crate::new::NewAction;
use crate::prerender::PrerenderOptions;
use crate::progress::ProgressAction;
use nativeview_xtask::bench_paired::{self, BenchPairedArgs};

#[derive(Parser)]
#[command(name = "xtask", about = "Native View Engine monorepo maintainer xtask")]
pub(crate) struct XtaskCli {
    #[command(subcommand)]
    pub command: XtaskCommands,
}

#[derive(Subcommand)]
pub(crate) enum XtaskCommands {
    /// Host ABI / module table / policy / Direct-FFI code generation (`abi`, `hybrid`, `import-rn`, `export`).
    Codegen {
        #[command(subcommand)]
        action: CodegenAction,
    },
    /// Render a `nativeview-view` surface headlessly, simulate native taps, and print the layout tree.
    Inspect,
    /// Benchmark profiler (`bench` / `profile`) and v2 benchmark regression suite (`capture`, `compare`, `record`, `check`, `paired`).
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
    /// Alternating A/B/B/A hardware-counter paired release benchmark runner with Bonferroni-corrected CIs.
    BenchPaired(BenchPairedArgs),
    /// Scaffold new workspace pieces (`module <cap>`, `scene-fact <name>`).
    New {
        #[command(subcommand)]
        action: NewAction,
    },
    /// Inspect, update, snapshot, and validate `docs/progress.json` and `docs/progress-history.jsonl`.
    Progress {
        #[command(subcommand)]
        action: ProgressAction,
    },
    /// Pre-bake a Frame-0 `frame0.nv02` keyframe for any native NV `cdylib` app.
    Prerender {
        /// Direct path to an already-built NV app `cdylib` exporting `nv_get_interface`.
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
        /// Output file path for the pre-baked `frame0.nv02` binary.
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
        /// Optional `app_build_id` tag written into the `frame0.nv02` footer (default `0`).
        #[arg(long, default_value_t = 0)]
        app_build_id: u64,
        /// Optional `env_hash` tag written into the `frame0.nv02` footer (default `0`).
        #[arg(long, default_value_t = 0)]
        env_hash: u64,
    },
    /// Monorepo `nativeview-docs-site` check, build, and dev automation.
    DocsSite {
        #[command(subcommand)]
        action: DocsSiteAction,
    },
    /// Publishable Rust crate README & rustdoc synchronization (`sync [--check]`).
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },
    /// Build per-module `impl = "rust"` dynamic libraries linked against shared `libnv_runtime`.
    Module {
        #[command(subcommand)]
        action: ModuleAction,
    },
}

fn main() {
    let cli = XtaskCli::parse();
    match cli.command {
        XtaskCommands::Codegen { action } => codegen::cmd_codegen(action),
        XtaskCommands::Inspect => inspect::cmd_inspect(),
        XtaskCommands::Bench {
            action,
            rows,
            frames,
            trace,
        } => bench::cmd_bench(action, rows, frames, trace),
        XtaskCommands::BenchPaired(args) => match bench_paired::cmd_bench_paired(args) {
            Ok(0) => {}
            Ok(code) => std::process::exit(code),
            Err(err) => {
                eprintln!("xtask bench-paired: {err}");
                std::process::exit(1);
            }
        },
        XtaskCommands::New { action } => new::cmd_new(action),
        XtaskCommands::Progress { action } => progress::cmd_progress(action),
        XtaskCommands::Prerender {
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
        XtaskCommands::DocsSite { action } => docs_site::cmd_docs_site(action),
        XtaskCommands::Docs { action } => docs_sync::cmd_docs(action),
        XtaskCommands::Module { action } => {
            if module::cmd_module(action) != std::process::ExitCode::SUCCESS {
                std::process::exit(1);
            }
        }
    }
}
