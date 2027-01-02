//! `nv-repo` (`cargo repo …`): repository tooling for scripts, CI workflows and release jobs.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use nativeview_repo_tools::dev;
use nativeview_repo_tools::release::{bump, crates, homebrew, manifests, npm, pubdev, sdk, swift_mirror, RELEASE_BASE_URL};
use nativeview_repo_tools::util::{fail, io, resolve_repo_root, Fail, Res};

#[derive(Parser)]
#[command(name = "nv-repo", version, about = "Repository tooling (`cargo repo`)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Release versions, packaging and staging.
    #[command(subcommand)]
    Release(Release),
    /// npm publishing helpers.
    #[command(subcommand)]
    Npm(Npm),
    /// pub.dev publishing helpers.
    #[command(subcommand)]
    Pub(Pub),
    /// crates.io publishing helpers.
    #[command(subcommand)]
    Crates(Crates),
    /// JSON on stdin.
    #[command(subcommand)]
    Json(Json),
    /// Seed this worktree's cargo target dir from a saved build (scripts/worktree-setup.sh).
    Seed {
        #[arg(value_enum)]
        mode: SeedMode,
        /// `restore`: replace an existing build.
        #[arg(long)]
        force: bool,
    },
    /// Web bundle glue and packing.
    #[cfg(feature = "web-pack")]
    #[command(subcommand)]
    Wasm(Wasm),
    /// Live `wasmtime serve` E2E of a WASI P2 component.
    Wasip2E2e { component: PathBuf },
    /// The workspace packages a change to FILES affects: `ALL`, or `<package>\t<doctests 0|1>` lines.
    Affected {
        /// Revision the Cargo files are compared with (default: the merge base with `main`).
        #[arg(long)]
        base: Option<String>,
        /// Only the packages that own FILES, not what depends on them.
        #[arg(long)]
        owners: bool,
        #[arg(required = true)]
        files: Vec<String>,
    },
    /// Enumerate workspace spec crates (or all SDK module crates with `--all-sdk`) from Cargo
    /// metadata as `<pkg_name>\t<crate_rel>\t<slug>\t<is_spec: 1|0>`.
    SpecCrates {
        /// Include non-spec SDK modules (e.g. table/policy modules with Dart/TS parity tests).
        #[arg(long, default_value_t = false)]
        all_sdk: bool,
    },
    /// Exit 0 when an exclusive non-blocking flock(2) on the inherited descriptor FD succeeds.
    LockFd { fd: i32 },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum SeedMode {
    Save,
    Restore,
    Sync,
    XtaskFresh,
}

#[cfg(feature = "web-pack")]
#[derive(Subcommand)]
enum Wasm {
    /// Generate `--target web` JS glue for a compiled `wasm32` cdylib (`<stem>.js` +
    /// `<stem>_bg.wasm`) in process, with the default WASM URL the packer rewrites.
    Bindgen {
        /// The `wasm32-unknown-unknown` cdylib cargo built.
        input: PathBuf,
        /// Directory for the generated glue (created if missing).
        #[arg(long)]
        out_dir: PathBuf,
        /// Strip the `producers` custom section (release bundles).
        #[arg(long)]
        remove_producers_section: bool,
    },
    /// Pack a `wasm-bindgen --target web` bundle via `nativeview-web-pack` (oxc flatten/minify,
    /// wasm-opt, xxh64 content hashing, `.br`/`.gz`/`.dcb`, step cache, and manifests).
    Pack(Box<WasmPackCliArgs>),
    /// Explicitly collect expired owned bundle generations inside `<dir>/nv-bundles/`.
    Collect {
        /// Published bundle root directory containing `manifest.json` and `nv-bundles/`.
        dir: PathBuf,
        /// Number of prior generations to retain alongside the live manifest generation.
        #[arg(long, default_value_t = 2)]
        keep_previous: usize,
        /// Minimum age in seconds before an old generation may be removed.
        #[arg(long, default_value_t = 1800)]
        min_age_secs: u64,
    },
}

#[cfg(feature = "web-pack")]
#[derive(clap::Args)]
struct WasmPackCliArgs {
    /// Primary `wasm-bindgen` entry JS file (e.g. `nativeview_web_shell.js`).
    #[arg(long)]
    entry_js: PathBuf,
    /// Optional `.wasm` binary paired with `entry_js`.
    #[arg(long)]
    wasm: Option<PathBuf>,
    /// Output directory where packed assets and `assets.manifest.json` are written.
    #[arg(long)]
    out_dir: PathBuf,
    /// Subdirectory inside `out_dir` for hashed assets (default `assets`).
    #[arg(long, default_value = "assets")]
    assets_subdir: String,
    /// Fast dev mode: flatten snippets without minification, `wasm-opt`, or `.br`/`.gz`.
    #[arg(long)]
    dev: bool,
    /// Optional combined JS + WASM brotli budget in bytes.
    #[arg(long)]
    brotli_budget: Option<u64>,
    /// Fail with non-zero exit status if `brotli_budget` is exceeded.
    #[arg(long)]
    strict_budget: bool,
    /// Fail if `wasm-opt` is missing on PATH.
    #[arg(long)]
    strict_tools: bool,
    /// Optional `xxh64` step build cache directory (e.g. `target/nv-web-cache`).
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Optional history directory of prior release `.wasm` files for RFC 9842 `.dcb` deltas.
    #[arg(long)]
    dict_history_dir: Option<PathBuf>,
    /// Maximum number of prior `.wasm` binaries retained in `dict_history_dir`.
    #[arg(long, default_value_t = 5)]
    dict_history_limit: usize,
    /// Optional hosting adapter (`static`, `cloudflare`, `netlify`, `vercel`, `server`).
    #[arg(long)]
    adapter: Option<String>,
    /// Optional path to also emit a web-shell `manifest.json` (`{"js","wasm","hash"}`).
    #[arg(long)]
    shell_manifest: Option<PathBuf>,
    /// Optional static asset directories copied into `<out>/assets/` before atomic publication.
    #[arg(long = "asset-dir")]
    asset_dirs: Vec<PathBuf>,
    /// Atomically publish into `<dir>/<hash>/` and swap `<dir>/manifest.json` as the last step.
    #[arg(long)]
    publish_to: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Release {
    /// Verify every release manifest carries VERSION (exit 1 on drift, 2 on bad usage).
    CheckVersions {
        #[arg(long)]
        version: String,
        /// Also fail on missing Wave 1 manifests / Gradle version.
        #[arg(long)]
        strict: bool,
        #[arg(long)]
        repo_root: Option<PathBuf>,
    },
    /// Rewrite every release version and internal pin to VERSION.
    Bump {
        #[arg(long)]
        version: String,
        #[arg(long)]
        dry_run: bool,
        /// Exit 1 if any file differs from VERSION; never writes.
        #[arg(long)]
        check: bool,
        #[arg(long)]
        repo_root: Option<PathBuf>,
    },
    /// Render Formula/nativeview.rb from SHA256SUMS.txt.
    Homebrew {
        #[arg(long)]
        version: String,
        #[arg(long)]
        checksums: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Stage the SwiftPM mirror repository.
    SwiftMirror {
        #[arg(long)]
        version: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        repo_root: Option<PathBuf>,
        #[arg(long)]
        xcframework_url: Option<String>,
        #[arg(long)]
        xcframework_checksum: Option<String>,
        /// Local NvRuntime.xcframework.zip: computes the checksum and the default release URL.
        #[arg(long)]
        xcframework_zip: Option<PathBuf>,
    },
    /// Stage the SDK tree with generated-files.sha256 and sdk-manifest.json.
    SdkStage {
        #[arg(long)]
        repo_root: PathBuf,
        #[arg(long)]
        stage: PathBuf,
        #[arg(long)]
        version: String,
        /// Default: NV_RUNTIME_ABI_VERSION of packages/core/abi.
        #[arg(long)]
        abi_version: Option<u64>,
        #[arg(long)]
        git_sha: String,
        #[arg(long, default_value = RELEASE_BASE_URL)]
        base_url: String,
        #[arg(long)]
        checksums: Option<PathBuf>,
        #[arg(long)]
        artifacts_dir: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum Npm {
    /// Check a packed tarball (version, entry points, no `../../` escapes or placeholders).
    VerifyTarball {
        tgz: PathBuf,
        #[arg(long, default_value = "")]
        version: String,
        /// js | cli-bin | cli-launcher
        #[arg(long, default_value = "js")]
        kind: String,
    },
    /// Stage a publishable copy of a native kit with the stamped XCFramework checksum.
    StageKit {
        #[arg(long)]
        name: String,
        #[arg(long)]
        src: PathBuf,
        #[arg(long)]
        dst: PathBuf,
        #[arg(long)]
        version: String,
        #[arg(long)]
        xcframework_sha256: String,
        #[arg(long)]
        repo_root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum Pub {
    /// Fail when DIR/.pubignore drops generated Dart files outside test/.
    CheckPubignore { dir: PathBuf },
    /// Print `flutter` or `dart` for DIR/pubspec.yaml.
    Tool { dir: PathBuf },
    /// Fail unless DIR/pubspec.yaml has NAME, VERSION and is publishable.
    CheckPubspec {
        dir: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        version: String,
    },
    /// Exit 0 if the pub.dev package JSON on stdin lists VERSION.
    HasVersion { version: String },
    /// Stage the Darwin camera sources + ABI headers into DIR.
    StageCameraVendor {
        dir: PathBuf,
        #[arg(long)]
        repo_root: Option<PathBuf>,
    },
    /// Stage self-contained Darwin AppleCore sources + ABI/policy headers for MODULE into DIR.
    StageDarwinVendor {
        module: String,
        dir: PathBuf,
        #[arg(long)]
        repo_root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum Crates {
    /// Publish layers from `cargo metadata --no-deps` JSON on stdin: one line per layer.
    Layers {
        #[arg(long)]
        version: Option<String>,
    },
    /// Exit 0 if the sparse-index file on stdin lists VERSION.
    IndexHas { version: String },
    /// Print the seconds to wait after a 429 logged in LOG (nothing if unknown).
    RetryAfter { log: PathBuf },
}

#[derive(Subcommand)]
enum Json {
    /// Print the string / number at a JSON pointer (`/token`); exit 1 if missing or empty.
    Get { pointer: String },
}

fn stdin() -> Res<String> {
    let mut s = String::new();
    io(std::io::stdin().read_to_string(&mut s), Path::new("<stdin>"))?;
    Ok(s)
}

#[cfg(unix)]
fn run_seed(mode: SeedMode, force: bool) -> Res<()> {
    use nativeview_repo_tools::dev::seed;
    let repo = nativeview_repo_tools::util::repo_root()?;
    let (target, root) = (seed::target_dir(&repo), seed::seed_root());
    match mode {
        SeedMode::Save => seed::save(&repo, &target, &root),
        SeedMode::Restore => seed::restore(&repo, &target, &root, force),
        SeedMode::Sync => seed::sync(&repo, &root),
        SeedMode::XtaskFresh => check(seed::xtask_is_fresh(&repo, &target, &root)?),
    }
}

#[cfg(not(unix))]
fn run_seed(_mode: SeedMode, _force: bool) -> Res<()> {
    fail("seed needs a unix host (APFS / reflink clones and utimensat)")
}

fn check(ok: bool) -> Res<()> {
    if ok { Ok(()) } else { Err(Fail { code: 1, msg: String::new() }) }
}

fn run(cmd: Cmd) -> Res<()> {
    match cmd {
        Cmd::Release(r) => match r {
            Release::CheckVersions { version, strict, repo_root } => {
                manifests::run(&resolve_repo_root(repo_root.as_deref())?, &version, strict)
            }
            Release::Bump { version, dry_run, check, repo_root } => {
                bump::run(&resolve_repo_root(repo_root.as_deref())?, &version, dry_run, check)
            }
            Release::Homebrew { version, checksums, out, base_url } => {
                homebrew::run(&version, &checksums, &out, base_url.as_deref())
            }
            Release::SwiftMirror { version, out, repo_root, xcframework_url, xcframework_checksum, xcframework_zip } => {
                let repo = resolve_repo_root(repo_root.as_deref())?;
                swift_mirror::run(&swift_mirror::Args {
                    version: &version,
                    out: &out,
                    repo: &repo,
                    url: xcframework_url.as_deref(),
                    checksum: xcframework_checksum.as_deref(),
                    zip: xcframework_zip.as_deref(),
                })
            }
            Release::SdkStage { repo_root, stage, version, abi_version, git_sha, base_url, checksums, artifacts_dir } => {
                sdk::run(&sdk::Args {
                    repo: &repo_root,
                    stage: &stage,
                    version: &version,
                    abi_version,
                    git_sha: &git_sha,
                    base_url: &base_url,
                    checksums: checksums.as_deref(),
                    artifacts_dir: artifacts_dir.as_deref(),
                })
            }
        },
        Cmd::Npm(Npm::VerifyTarball { tgz, version, kind }) => npm::verify_tarball(&tgz, &version, &kind),
        Cmd::Npm(Npm::StageKit { name, src, dst, version, xcframework_sha256, repo_root }) => {
            npm::stage_kit(&resolve_repo_root(repo_root.as_deref())?, &name, &src, &dst, &version, &xcframework_sha256)
        }
        Cmd::Pub(p) => match p {
            Pub::CheckPubignore { dir } => pubdev::check_pubignore(&dir),
            Pub::Tool { dir } => pubdev::tool(&dir).map(|t| println!("{t}")),
            Pub::CheckPubspec { dir, name, version } => pubdev::check_pubspec(&dir, &name, &version),
            Pub::HasVersion { version } => check(pubdev::has_version(&stdin()?, &version)),
            Pub::StageCameraVendor { dir, repo_root } => {
                pubdev::stage_camera_vendor(&resolve_repo_root(repo_root.as_deref())?, &dir)
            }
            Pub::StageDarwinVendor { module, dir, repo_root } => {
                pubdev::stage_darwin_vendor(&resolve_repo_root(repo_root.as_deref())?, &module, &dir)
            }
        },
        Cmd::Crates(c) => match c {
            Crates::Layers { version } => {
                for layer in crates::layers(&stdin()?, version.as_deref())? {
                    println!("{}", layer.join(" "));
                }
                Ok(())
            }
            Crates::IndexHas { version } => check(crates::index_has(&stdin()?, &version)),
            Crates::RetryAfter { log } => {
                let text = String::from_utf8_lossy(&io(std::fs::read(&log), &log)?).into_owned();
                if let Some(s) = crates::retry_after(&text, crates::now_epoch()) {
                    println!("{s}");
                }
                Ok(())
            }
        },
        Cmd::Seed { mode, force } => run_seed(mode, force),
        #[cfg(feature = "web-pack")]
        Cmd::Wasm(Wasm::Bindgen { input, out_dir, remove_producers_section }) => {
            nativeview_web_pack::bindgen::bindgen_web(
                &input,
                &out_dir,
                &nativeview_web_pack::bindgen::BindgenOptions {
                    remove_producers_section,
                    ..Default::default()
                },
            )
            .map(drop)
            .or_else(fail)
        }
        #[cfg(feature = "web-pack")]
        Cmd::Wasm(Wasm::Pack(args)) => {
            let WasmPackCliArgs {
                entry_js,
                wasm,
                out_dir,
                assets_subdir,
                dev: is_dev,
                brotli_budget,
                strict_budget,
                strict_tools,
                cache_dir,
                dict_history_dir,
                dict_history_limit,
                adapter,
                shell_manifest,
                asset_dirs,
                publish_to,
            } = *args;
            dev::wasm_pack::pack(&dev::wasm_pack::WasmPackArgs {
                entry_js,
                wasm,
                out_dir,
                assets_subdir,
                dev: is_dev,
                brotli_budget,
                strict_budget,
                strict_tools,
                cache_dir,
                dict_history_dir,
                dict_history_limit,
                adapter,
                shell_manifest,
                asset_dirs,
                publish_to,
            })
        }
        #[cfg(feature = "web-pack")]
        Cmd::Wasm(Wasm::Collect { dir, keep_previous, min_age_secs }) => {
            dev::wasm_pack::collect(&dir, keep_previous, min_age_secs)
        }
        Cmd::Wasip2E2e { component } => dev::wasip2_e2e::run(&component),
        Cmd::SpecCrates { all_sdk } => {
            let root = nativeview_repo_tools::util::repo_root()?;
            for entry in dev::spec_crates::list_workspace_crates(&root, all_sdk)? {
                println!(
                    "{}\t{}\t{}\t{}",
                    entry.package_name,
                    entry.crate_rel,
                    entry.slug,
                    if entry.is_spec { 1 } else { 0 }
                );
            }
            Ok(())
        }
        Cmd::LockFd { fd } => check(dev::lock_fd(fd)),
        Cmd::Affected { base, owners, files } => {
            print!("{}", dev::affected::report(&nativeview_repo_tools::util::repo_root()?, &files, base.as_deref(), owners)?);
            Ok(())
        }
        Cmd::Json(Json::Get { pointer }) => {
            let v: serde_json::Value = serde_json::from_str(&stdin()?).or_else(|e| fail(format!("invalid JSON: {e}")))?;
            let value = match v.pointer(&pointer) {
                Some(serde_json::Value::String(s)) if !s.is_empty() => s.clone(),
                Some(serde_json::Value::Number(n)) => n.to_string(),
                _ => return check(false),
            };
            println!("{value}");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail { code, msg }) => {
            if !msg.is_empty() {
                eprintln!("error: {msg}");
            }
            ExitCode::from(code)
        }
    }
}
