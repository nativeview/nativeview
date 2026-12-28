//! `nv icons` — Iconify JSON & SVG directory → zero-cost binary `.nvpack` toolchain.
//!
//! Subcommands:
//! - `nv icons pack <input> --out <out.nvpack>` — compiles an Iconify JSON file or SVG folder.
//! - `nv icons fetch <prefixes>...` — downloads official Iconify sets and compiles `.nvpack`s.
//! - `nv icons inspect <pack.nvpack>` — displays pack metadata, size, and sample icons.
//! - `nv icons search <pack.nvpack> <query>` — searches icons by substring or fuzzy match.
//! - `nv icons licenses <paths>...` — prints SPDX license attribution for `.nvpack` files.

pub mod animated;
pub mod archive;
pub mod iconify;
pub mod preview;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Subcommand;
use nativeview_icons::{is_valid_segment, IconPack};

use self::animated::{
    run_fetch_animated, run_inspect_animated, run_pack_animated, run_search_animated,
    MotionProfile,
};
use self::iconify::{compile_iconify_json, compile_svg_dir, PackCompileOptions};
use self::preview::{run_preview_animated, PreviewTheme};

/// Default Iconify icon-set raw JSON URL template (`{prefix}` replaced per collection).
const DEFAULT_ICONIFY_SOURCE: &str =
    "https://raw.githubusercontent.com/iconify/icon-sets/master/json/{prefix}.json";

#[derive(Subcommand, Debug)]
pub enum IconsAction {
    /// Compile an Iconify JSON file (e.g. `@iconify/json/json/lucide.json`) or a directory of
    /// `.svg` files into a validated binary `.nvpack`.
    Pack {
        /// Path to an Iconify `.json` collection file or a directory of `.svg` files.
        input: PathBuf,
        /// Output `.nvpack` file path.
        #[arg(short, long)]
        out: PathBuf,
        /// Override the collection prefix (defaults to JSON `prefix` or directory name).
        #[arg(long)]
        prefix: Option<String>,
        /// Comma-separated allowlist of short icon names to include (tree-shaken pack).
        #[arg(long, value_delimiter = ',')]
        include: Option<Vec<String>>,
        /// Comma-separated blocklist of short icon names to exclude.
        #[arg(long, value_delimiter = ',')]
        exclude: Vec<String>,
        /// Omit the UTF-8 short-name table for smallest possible production packs.
        #[arg(long, default_value_t = false)]
        no_names: bool,
        /// Fail if any icon in the input uses SVG features outside `nv.svg`.
        #[arg(long, default_value_t = false)]
        strict: bool,
    },
    /// Fetch one or more Iconify icon sets (e.g. `lucide tabler heroicons`) and compile them into
    /// `.nvpack` files ready for `icon!("lucide:search")` and `icon_pack!`.
    Fetch {
        /// Iconify collection prefixes to fetch (e.g. `lucide`, `tabler`, `ph`, `mdi`).
        #[arg(required = true)]
        prefixes: Vec<String>,
        /// Output directory for compiled `<prefix>.nvpack` files.
        #[arg(short, long, default_value = "assets/icons")]
        out: PathBuf,
        /// URL template containing `{prefix}` (defaults to `iconify/icon-sets` GitHub raw JSON).
        #[arg(long, default_value = DEFAULT_ICONIFY_SOURCE)]
        source: String,
        /// Comma-separated allowlist of short icon names to keep.
        #[arg(long, value_delimiter = ',')]
        include: Option<Vec<String>>,
        /// Omit the UTF-8 short-name table for smallest possible packs.
        #[arg(long, default_value_t = false)]
        no_names: bool,
        /// Fail if any icon in a fetched set is skipped.
        #[arg(long, default_value_t = false)]
        strict: bool,
    },
    /// Inspect an `.nvpack` file's metadata, icon count, and sample icons.
    Inspect {
        /// Path to a compiled `.nvpack` file.
        pack: PathBuf,
    },
    /// Search icon names inside an `.nvpack` file (substring + fuzzy Levenshtein matches).
    Search {
        /// Path to a compiled `.nvpack` file.
        pack: PathBuf,
        /// Search query (matched against short icon names).
        query: String,
        /// Maximum number of results to display.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Print SPDX license attribution for one or more `.nvpack` files or directories.
    Licenses {
        /// `.nvpack` files or directories containing `.nvpack` files.
        #[arg(default_value = "assets/icons")]
        paths: Vec<PathBuf>,
    },
    /// Compile Lottie `.json`, `.tgs`, `.lottie` (dotLottie v1/v2), or `.tgz` npm tarballs into a
    /// validated binary `NVAP` v1 `.nvapack`.
    PackAnimated {
        /// Path to a directory of `.json`/`.tgs`/`.lottie` files, a single animation file, or a `.tgz` tarball.
        input: PathBuf,
        /// Output `.nvapack` file path.
        #[arg(short, long)]
        out: PathBuf,
        /// Override the collection prefix (defaults to directory/archive name).
        #[arg(long)]
        prefix: Option<String>,
        /// Comma-separated allowlist of short icon names to include.
        #[arg(long, value_delimiter = ',')]
        include: Option<Vec<String>>,
        /// Comma-separated blocklist of short icon names to exclude.
        #[arg(long, value_delimiter = ',')]
        exclude: Vec<String>,
        /// Motion intensity profile when an input offers `strong` and `light` variants.
        #[arg(long, value_enum, default_value_t = MotionProfile::Strong)]
        motion: MotionProfile,
        /// Omit the UTF-8 short-name table for smallest possible production packs.
        #[arg(long, default_value_t = false)]
        no_names: bool,
        /// Fail if any icon in the input fails parsing.
        #[arg(long, default_value_t = false)]
        strict: bool,
    },
    /// Fetch an animated icon collection (e.g. `generative-icons` from npm) and compile it into an
    /// `NVAP` v1 `.nvapack`.
    FetchAnimated {
        /// Collection name (`generative-icons`) or direct `.tgz` URL.
        source: String,
        /// Output directory for compiled `<prefix>.nvapack` files.
        #[arg(short, long, default_value = "assets/animated-icons")]
        out: PathBuf,
        /// Motion intensity profile (`strong` or `light`).
        #[arg(long, value_enum, default_value_t = MotionProfile::Strong)]
        motion: MotionProfile,
        /// Comma-separated allowlist of short icon names to keep.
        #[arg(long, value_delimiter = ',')]
        include: Option<Vec<String>>,
        /// Omit the UTF-8 short-name table for smallest possible packs.
        #[arg(long, default_value_t = false)]
        no_names: bool,
        /// Fail if any icon in the fetched collection fails parsing.
        #[arg(long, default_value_t = false)]
        strict: bool,
    },
    /// Inspect an `.nvapack` file's metadata, icon count, flags, and sample icons.
    InspectAnimated {
        /// Path to a compiled `.nvapack` file.
        pack: PathBuf,
    },
    /// Search animated icon names inside an `.nvapack` file (substring + fuzzy Levenshtein matches).
    SearchAnimated {
        /// Path to a compiled `.nvapack` file.
        pack: PathBuf,
        /// Search query (matched against short icon names).
        query: String,
        /// Maximum number of results to display.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Render an optical review contact-sheet PNG across multiple frames, sizes, and light/dark
    /// themes for an icon in an `.nvapack`.
    PreviewAnimated {
        /// Path to a compiled `.nvapack` file.
        pack: PathBuf,
        /// Short name or full `"<prefix>:<name>"` icon identifier.
        name: String,
        /// Output PNG file path.
        #[arg(short, long)]
        out: PathBuf,
        /// Comma-separated frame numbers to render (default `0,10,20,30,45,60`).
        #[arg(long, value_delimiter = ',')]
        frames: Vec<f32>,
        /// Comma-separated pixel sizes to render (default `24,32,48,192`).
        #[arg(long, value_delimiter = ',')]
        sizes: Vec<u32>,
        /// Theme polarity rows to render (`light`, `dark`, or `both`).
        #[arg(long, value_enum, default_value_t = PreviewTheme::Both)]
        theme: PreviewTheme,
    },
}

pub fn cmd_icons(action: IconsAction) {
    let result = match action {
        IconsAction::Pack {
            input,
            out,
            prefix,
            include,
            exclude,
            no_names,
            strict,
        } => run_pack(&input, &out, prefix, include, exclude, !no_names, strict),
        IconsAction::Fetch {
            prefixes,
            out,
            source,
            include,
            no_names,
            strict,
        } => run_fetch(&prefixes, &out, &source, include, !no_names, strict),
        IconsAction::Inspect { pack } => run_inspect(&pack),
        IconsAction::Search { pack, query, limit } => run_search(&pack, &query, limit),
        IconsAction::Licenses { paths } => run_licenses(&paths),
        IconsAction::PackAnimated {
            input,
            out,
            prefix,
            include,
            exclude,
            motion,
            no_names,
            strict,
        } => run_pack_animated(
            &input,
            &out,
            prefix,
            include,
            exclude,
            motion,
            !no_names,
            strict,
        ),
        IconsAction::FetchAnimated {
            source,
            out,
            motion,
            include,
            no_names,
            strict,
        } => run_fetch_animated(&source, &out, motion, include, !no_names, strict),
        IconsAction::InspectAnimated { pack } => run_inspect_animated(&pack),
        IconsAction::SearchAnimated { pack, query, limit } => {
            run_search_animated(&pack, &query, limit)
        }
        IconsAction::PreviewAnimated {
            pack,
            name,
            out,
            frames,
            sizes,
            theme,
        } => run_preview_animated(&pack, &name, &out, &frames, &sizes, theme),
    };
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn lower_owned(mut s: String) -> String {
    s.make_ascii_lowercase();
    s
}

fn run_pack(
    input: &Path,
    out: &Path,
    prefix_override: Option<String>,
    include: Option<Vec<String>>,
    exclude: Vec<String>,
    include_names: bool,
    strict: bool,
) -> Result<(), String> {
    let opts = PackCompileOptions {
        prefix_override,
        include: include.map(|v| v.into_iter().map(lower_owned).collect()),
        exclude: exclude.into_iter().map(lower_owned).collect(),
        include_names,
        strict,
    };
    let report = if input.is_dir() {
        compile_svg_dir(input, &opts)?
    } else {
        let json = std::fs::read_to_string(input).map_err(|e| format!("{}: {e}", input.display()))?;
        compile_iconify_json(&json, &opts)?
    };
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(out, &report.bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "packed {} icons for `{}` -> {} ({:.1} KiB, license: {}, skipped: {})",
        report.packed_count,
        report.prefix,
        out.display(),
        report.bytes.len() as f64 / 1024.0,
        if report.license_spdx.is_empty() {
            "unspecified"
        } else {
            &report.license_spdx
        },
        report.skipped.len()
    );
    Ok(())
}

fn run_fetch(
    prefixes: &[String],
    out_dir: &Path,
    source: &str,
    include: Option<Vec<String>>,
    include_names: bool,
    strict: bool,
) -> Result<(), String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let include_set: Option<HashSet<String>> =
        include.map(|v| v.into_iter().map(lower_owned).collect());

    for raw_prefix in prefixes {
        let prefix = lower_owned(raw_prefix.clone());
        if !is_valid_segment(&prefix) {
            return Err(format!("invalid Iconify prefix {raw_prefix:?}"));
        }
        let url = source.replace("{prefix}", &prefix);
        let output = Command::new("curl")
            .args(["-fsSL", "--max-time", "60", &url])
            .output()
            .map_err(|e| format!("failed to invoke curl for {url}: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("failed to fetch {url}: {stderr}"));
        }
        let json = String::from_utf8(output.stdout)
            .map_err(|e| format!("{url}: response is not valid UTF-8: {e}"))?;
        let report = compile_iconify_json(
            &json,
            &PackCompileOptions {
                prefix_override: Some(prefix.clone()),
                include: include_set.clone(),
                exclude: HashSet::new(),
                include_names,
                strict,
            },
        )?;
        let out_path = out_dir.join(format!("{prefix}.nvpack"));
        std::fs::write(&out_path, &report.bytes)
            .map_err(|e| format!("{}: {e}", out_path.display()))?;
        println!(
            "fetched `{prefix}` -> {} ({} icons, {:.1} KiB, license: {}, skipped: {})",
            out_path.display(),
            report.packed_count,
            report.bytes.len() as f64 / 1024.0,
            if report.license_spdx.is_empty() {
                "unspecified"
            } else {
                &report.license_spdx
            },
            report.skipped.len()
        );
    }
    Ok(())
}

fn run_inspect(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let pack = IconPack::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let info = pack.info();
    println!("pack:      {}", path.display());
    println!("prefix:    {}", info.prefix);
    println!("icons:     {}", info.item_count);
    println!("size:      {} bytes ({:.1} KiB)", bytes.len(), bytes.len() as f64 / 1024.0);
    println!("names:     {}", if info.has_names { "included" } else { "stripped" });
    if !info.license_spdx.is_empty() {
        println!("license:   {}", info.license_spdx);
    }
    if !info.author.is_empty() {
        println!("author:    {}", info.author);
    }
    if !info.version.is_empty() {
        println!("version:   {}", info.version);
    }
    if info.has_names {
        let sample: Vec<String> = pack
            .iter_names()
            .take(10)
            .map(|(n, _)| format!("{}:{n}", info.prefix))
            .collect();
        if !sample.is_empty() {
            println!("sample:    {}", sample.join(", "));
        }
    }
    Ok(())
}

pub(super) fn search_pack_file<F: nativeview_resources::word_pack::WordPackFormat>(
    path: &Path,
    query: &str,
    limit: usize,
) -> Result<(), String> {
    use nativeview_resources::word_pack::WordPackLookup as _;

    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let pack = F::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if !pack.pack_has_names() {
        return Err(format!("{} was compiled with --no-names", path.display()));
    }
    let q = lower_owned(query.to_owned());
    let mut matches: Vec<&str> = pack
        .pack_names()
        .into_iter()
        .filter(|n| n.contains(&q))
        .collect();
    matches.sort_unstable();
    matches.truncate(limit);
    if matches.is_empty() {
        matches = pack.suggest_raw(&q, limit);
    }
    for name in matches {
        println!("{}:{name}", pack.pack_prefix());
    }
    Ok(())
}

fn run_search(path: &Path, query: &str, limit: usize) -> Result<(), String> {
    search_pack_file::<IconPack<'static>>(path, query, limit)
}

fn run_licenses(paths: &[PathBuf]) -> Result<(), String> {
    let mut files = Vec::new();
    for p in paths {
        if p.is_dir() {
            for entry in std::fs::read_dir(p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(Result::ok)
            {
                let ep = entry.path();
                if ep.extension().and_then(|e| e.to_str()) == Some("nvpack") {
                    files.push(ep);
                }
            }
        } else if p.is_file() {
            files.push(p.clone());
        }
    }
    files.sort();
    for file in files {
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let pack = IconPack::parse(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        let info = pack.info();
        println!(
            "{}\t{}\t{}\t{} icons\t{}",
            info.prefix,
            if info.license_spdx.is_empty() {
                "unspecified"
            } else {
                info.license_spdx
            },
            info.author,
            info.item_count,
            file.display()
        );
    }
    Ok(())
}
