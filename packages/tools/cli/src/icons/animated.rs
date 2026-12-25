//! Animated icon pack compiler & tooling (`nv icons pack-animated|fetch-animated|inspect-animated|search-animated`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::process::Command;

use clap::ValueEnum;
use nativeview_animated_icons::{
    detect_animated_icon_flags, is_valid_segment, AnimatedIconFlags, AnimatedIconPack,
    AnimatedIconPackBuilder,
};
use nativeview_lottie::LottieAsset;

use super::archive::{
    collect_files_recursive, decode_tgs_gzip, extract_dotlottie_json, extract_tgz_entries,
    is_metadata_json,
};

/// Default npm registry endpoint for `@lottiefiles/generative-icons`.
const GENERATIVE_ICONS_NPM_URL: &str =
    "https://registry.npmjs.org/@lottiefiles/generative-icons/latest";

/// Motion intensity profile selector for multi-profile collections (e.g. `generative-icons`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum MotionProfile {
    /// Stronger, more expressive motion curves.
    #[default]
    Strong,
    /// Subtler, reduced-amplitude motion curves.
    Light,
}

impl MotionProfile {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Strong => "strong",
            Self::Light => "light",
        }
    }

    fn opposite_tag(self) -> &'static str {
        match self {
            Self::Strong => "light",
            Self::Light => "strong",
        }
    }
}

/// Compilation options for [`compile_animated_input`].
#[derive(Debug, Clone)]
pub struct AnimatedPackOptions {
    pub prefix_override: Option<String>,
    pub license_spdx: String,
    pub author: String,
    pub version: String,
    pub include: Option<HashSet<String>>,
    pub exclude: HashSet<String>,
    pub motion: MotionProfile,
    pub include_names: bool,
    pub strict: bool,
}

impl Default for AnimatedPackOptions {
    fn default() -> Self {
        Self {
            prefix_override: None,
            license_spdx: String::new(),
            author: String::new(),
            version: String::new(),
            include: None,
            exclude: HashSet::new(),
            motion: MotionProfile::Strong,
            include_names: true,
            strict: false,
        }
    }
}

/// Summary report returned after compiling an `NVAP` v1 `.nvapack`.
#[derive(Debug)]
pub struct AnimatedPackReport {
    pub prefix: String,
    pub license_spdx: String,
    pub packed_count: usize,
    pub skipped: Vec<(String, String)>,
    pub bytes: Vec<u8>,
}

struct StagedSource {
    short_name: String,
    lottie_json: Vec<u8>,
    priority: u8,
}

#[allow(clippy::too_many_arguments)]
pub fn run_pack_animated(
    input: &Path,
    out: &Path,
    prefix_override: Option<String>,
    include: Option<Vec<String>>,
    exclude: Vec<String>,
    motion: MotionProfile,
    include_names: bool,
    strict: bool,
) -> Result<(), String> {
    let opts = AnimatedPackOptions {
        prefix_override,
        include: include.map(|v| v.into_iter().map(lower_owned).collect()),
        exclude: exclude.into_iter().map(lower_owned).collect(),
        motion,
        include_names,
        strict,
        ..AnimatedPackOptions::default()
    };
    let report = compile_animated_input(input, &opts)?;
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(out, &report.bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "packed {} animated icons for `{}` -> {} ({:.1} KiB, license: {}, skipped: {})",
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

pub fn run_fetch_animated(
    source: &str,
    out_dir: &Path,
    motion: MotionProfile,
    include: Option<Vec<String>>,
    include_names: bool,
    strict: bool,
) -> Result<(), String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let include_set: Option<HashSet<String>> =
        include.map(|v| v.into_iter().map(lower_owned).collect());

    let (prefix, license_spdx, author, version, tarball_bytes) = if source == "generative-icons" {
        let meta_bytes = curl_bytes(GENERATIVE_ICONS_NPM_URL)?;
        let meta: serde_json::Value = serde_json::from_slice(&meta_bytes)
            .map_err(|e| format!("failed to parse npm registry JSON: {e}"))?;
        let tarball_url = meta
            .pointer("/dist/tarball")
            .and_then(serde_json::Value::as_str)
            .ok_or("npm registry response missing `dist.tarball`")?;
        let version = meta
            .get("version")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        let license = meta
            .get("license")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("MIT")
            .to_owned();
        let tgz = curl_bytes(tarball_url)?;
        (
            "generative-icons".to_owned(),
            license,
            "LottieFiles".to_owned(),
            version,
            tgz,
        )
    } else if source.starts_with("https://") {
        let tgz = curl_bytes(source)?;
        let stem = source
            .rsplit('/')
            .next()
            .unwrap_or("animated-icons")
            .trim_end_matches(".tar.gz")
            .trim_end_matches(".tgz");
        let prefix = sanitize_segment(stem);
        (prefix, String::new(), String::new(), String::new(), tgz)
    } else {
        return Err(format!(
            "unsupported animated icon source {source:?}; expected `generative-icons` or an https:// .tgz URL"
        ));
    };

    let opts = AnimatedPackOptions {
        prefix_override: Some(prefix.clone()),
        license_spdx,
        author,
        version,
        include: include_set,
        exclude: HashSet::new(),
        motion,
        include_names,
        strict,
    };
    let report = compile_tgz_bytes(&tarball_bytes, &opts)?;
    let out_path = out_dir.join(format!("{prefix}.nvapack"));
    std::fs::write(&out_path, &report.bytes)
        .map_err(|e| format!("{}: {e}", out_path.display()))?;
    println!(
        "fetched `{prefix}` -> {} ({} icons, {:.1} KiB, motion: {}, license: {}, skipped: {})",
        out_path.display(),
        report.packed_count,
        report.bytes.len() as f64 / 1024.0,
        motion.tag(),
        if report.license_spdx.is_empty() {
            "unspecified"
        } else {
            &report.license_spdx
        },
        report.skipped.len()
    );
    Ok(())
}

pub fn run_inspect_animated(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let pack = AnimatedIconPack::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let info = pack.info();
    let (mut slotted, mut stateful, mut rtl, mut multicolor) = (0usize, 0usize, 0usize, 0usize);
    for (_, entry) in pack.iter_names() {
        slotted += usize::from(entry.flags.has_slots());
        stateful += usize::from(entry.flags.stateful());
        rtl += usize::from(entry.flags.mirror_rtl());
        multicolor += usize::from(entry.flags.multicolor());
    }
    println!("pack:       {}", path.display());
    println!("format:     NVAP v{}", pack.header().version);
    println!("prefix:     {}", info.prefix);
    println!("icons:      {}", info.icon_count);
    println!(
        "size:       {} bytes ({:.1} KiB)",
        bytes.len(),
        bytes.len() as f64 / 1024.0
    );
    println!(
        "names:      {}",
        if info.has_names { "included" } else { "stripped" }
    );
    if info.has_names {
        println!(
            "flags:      slots={slotted}, stateful={stateful}, rtl={rtl}, multicolor={multicolor}"
        );
    }
    if !info.license_spdx.is_empty() {
        println!("license:    {}", info.license_spdx);
    }
    if !info.author.is_empty() {
        println!("author:     {}", info.author);
    }
    if !info.version.is_empty() {
        println!("version:    {}", info.version);
    }
    if info.has_names {
        let sample: Vec<String> = pack
            .iter_names()
            .take(10)
            .map(|(n, _)| format!("{}:{n}", info.prefix))
            .collect();
        if !sample.is_empty() {
            println!("sample:     {}", sample.join(", "));
        }
    }
    Ok(())
}

pub fn run_search_animated(path: &Path, query: &str, limit: usize) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let pack = AnimatedIconPack::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if !pack.info().has_names {
        return Err(format!("{} was compiled with --no-names", path.display()));
    }
    let q = lower_owned(query.to_owned());
    let mut matches: Vec<&str> = pack
        .iter_names()
        .map(|(n, _)| n)
        .filter(|n| n.contains(&q))
        .collect();
    matches.sort_unstable();
    matches.truncate(limit);
    if matches.is_empty() {
        matches = pack.suggest(&q, limit);
    }
    for name in matches {
        println!("{}:{name}", pack.prefix());
    }
    Ok(())
}

/// Compiles a directory, single `.json`/`.tgs`/`.lottie` file, or `.tgz` npm tarball into `NVAP` v1.
pub fn compile_animated_input(
    input: &Path,
    opts: &AnimatedPackOptions,
) -> Result<AnimatedPackReport, String> {
    if input.is_dir() {
        let mut files = Vec::new();
        collect_files_recursive(input, &mut files)?;
        files.sort();
        let default_prefix = input
            .file_name()
            .and_then(|s| s.to_str())
            .map(sanitize_segment)
            .unwrap_or_else(|| "animated".to_owned());
        let mut raw_entries = Vec::with_capacity(files.len());
        for path in files {
            let rel = path
                .strip_prefix(input)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            raw_entries.push((rel, bytes));
        }
        compile_entries(raw_entries, &default_prefix, opts)
    } else {
        let name = input
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("animated");
        let lower = name.to_ascii_lowercase();
        let bytes = std::fs::read(input).map_err(|e| format!("{}: {e}", input.display()))?;
        if lower.ends_with(".tgz") || lower.ends_with(".tar.gz") {
            compile_tgz_bytes(&bytes, opts)
        } else {
            let stem = input
                .file_stem()
                .and_then(|s| s.to_str())
                .map(sanitize_segment)
                .unwrap_or_else(|| "animated".to_owned());
            compile_entries(vec![(name.to_owned(), bytes)], &stem, opts)
        }
    }
}

/// Compiles an in-memory `.tgz` / `.tar.gz` tarball (such as `@lottiefiles/generative-icons`) into
/// an `NVAP` v1 pack.
pub fn compile_tgz_bytes(
    tgz_bytes: &[u8],
    opts: &AnimatedPackOptions,
) -> Result<AnimatedPackReport, String> {
    let raw_entries = extract_tgz_entries(tgz_bytes)?;
    compile_entries(raw_entries, "generative-icons", opts)
}

fn compile_entries(
    raw_entries: Vec<(String, Vec<u8>)>,
    default_prefix: &str,
    opts: &AnimatedPackOptions,
) -> Result<AnimatedPackReport, String> {
    let prefix = opts
        .prefix_override
        .as_deref()
        .map(sanitize_segment)
        .unwrap_or_else(|| sanitize_segment(default_prefix));
    if !is_valid_segment(&prefix) {
        return Err(format!("invalid animated icon pack prefix {prefix:?}"));
    }

    let mut license_spdx = opts.license_spdx.clone();
    let mut author = opts.author.clone();
    let mut version = opts.version.clone();
    let mut reverse_companions: HashSet<String> = HashSet::new();
    let mut staged: BTreeMap<String, StagedSource> = BTreeMap::new();
    let mut skipped: Vec<(String, String)> = Vec::new();

    for (rel_path, bytes) in raw_entries {
        let lower_path = rel_path.to_ascii_lowercase();
        let file_name = Path::new(&lower_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if is_metadata_json(file_name) {
            if matches!(file_name, "manifest.json" | "package.json")
                && let Ok(meta) = serde_json::from_slice::<serde_json::Value>(&bytes)
            {
                if license_spdx.is_empty()
                    && let Some(v) = meta.get("license").and_then(serde_json::Value::as_str)
                {
                    license_spdx = v.to_owned();
                }
                if version.is_empty()
                    && let Some(v) = meta.get("version").and_then(serde_json::Value::as_str)
                {
                    version = v.to_owned();
                }
                if author.is_empty()
                    && let Some(v) = meta.get("author").and_then(serde_json::Value::as_str)
                {
                    author = v.to_owned();
                }
            }
            continue;
        }
        let ext = if lower_path.ends_with(".lottie") {
            "lottie"
        } else if lower_path.ends_with(".tgs") {
            "tgs"
        } else if lower_path.ends_with(".json") {
            "json"
        } else {
            continue;
        };

        let stem_raw = Path::new(&lower_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if let Some(base) = strip_reverse_marker(stem_raw) {
            let norm = sanitize_segment(&strip_motion_suffix(base));
            if is_valid_segment(&norm) {
                reverse_companions.insert(norm);
            }
            continue;
        }

        let path_motion = detect_path_motion(&lower_path);
        if path_motion == Some(opts.motion.opposite_tag()) {
            continue;
        }
        let priority = if path_motion == Some(opts.motion.tag()) {
            2u8
        } else {
            1u8
        };

        let short_name = sanitize_segment(&strip_motion_suffix(stem_raw));
        if !is_valid_segment(&short_name) {
            skipped.push((rel_path, format!("invalid icon name {short_name:?}")));
            continue;
        }
        if let Some(inc) = &opts.include
            && !inc.contains(&short_name)
        {
            continue;
        }
        if opts.exclude.contains(&short_name) {
            continue;
        }

        let json_res = match ext {
            "json" => Ok(bytes),
            "tgs" => decode_tgs_gzip(&bytes),
            "lottie" => extract_dotlottie_json(&bytes, opts.motion),
            _ => continue,
        };
        let lottie_json = match json_res {
            Ok(j) => j,
            Err(e) => {
                if opts.strict {
                    return Err(format!("{rel_path}: {e}"));
                }
                skipped.push((rel_path, e));
                continue;
            }
        };

        let replace = staged
            .get(&short_name)
            .is_none_or(|prev| priority > prev.priority);
        if replace {
            staged.insert(
                short_name.clone(),
                StagedSource {
                    short_name,
                    lottie_json,
                    priority,
                },
            );
        }
    }

    let mut builder = AnimatedIconPackBuilder::new(prefix.clone())
        .license_spdx(license_spdx.clone())
        .author(author)
        .version(version)
        .include_names(opts.include_names);

    let mut packed_count = 0usize;
    for (_, item) in staged {
        let asset = match LottieAsset::from_json_bytes(&item.lottie_json) {
            Ok(a) => a,
            Err(e) => {
                if opts.strict {
                    return Err(format!("{}: {e}", item.short_name));
                }
                skipped.push((item.short_name, e.to_string()));
                continue;
            }
        };
        let has_rev = reverse_companions.contains(&item.short_name);
        let flags: AnimatedIconFlags =
            detect_animated_icon_flags(&item.short_name, &asset, has_rev);
        builder
            .add_icon(&item.short_name, &asset, flags)
            .map_err(|e| format!("{}: {e}", item.short_name))?;
        packed_count += 1;
    }

    let bytes = builder.build().map_err(|e| e.to_string())?;
    Ok(AnimatedPackReport {
        prefix,
        license_spdx,
        packed_count,
        skipped,
        bytes,
    })
}

fn validate_https_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://")
        || url.len() <= "https://".len()
        || url
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(format!(
            "refusing to fetch non-https URL {url:?}: only https:// URLs are allowed"
        ));
    }
    Ok(())
}

fn curl_bytes(url: &str) -> Result<Vec<u8>, String> {
    validate_https_url(url)?;
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "120",
            "--max-filesize",
            "67108864",
            "--",
            url,
        ])
        .output()
        .map_err(|e| format!("failed to invoke curl for {url}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("failed to fetch {url}: {stderr}"));
    }
    Ok(output.stdout)
}

fn lower_owned(mut s: String) -> String {
    s.make_ascii_lowercase();
    s
}

fn detect_path_motion(lower_path: &str) -> Option<&'static str> {
    let fname = lower_path.rsplit('/').next().unwrap_or(lower_path);
    let stem = fname
        .trim_end_matches(".lottie")
        .trim_end_matches(".json")
        .trim_end_matches(".tgs");
    for seg in lower_path.split('/') {
        if seg == "strong" {
            return Some("strong");
        }
        if seg == "light" {
            return Some("light");
        }
    }
    if stem.ends_with("-strong") || stem.ends_with("_strong") {
        Some("strong")
    } else if stem.ends_with("-light") || stem.ends_with("_light") {
        Some("light")
    } else {
        None
    }
}

fn strip_motion_suffix(stem: &str) -> String {
    for suffix in ["-strong", "_strong", "-light", "_light"] {
        if let Some(stripped) = stem.strip_suffix(suffix)
            && !stripped.is_empty()
        {
            return stripped.to_owned();
        }
    }
    stem.to_owned()
}

fn strip_reverse_marker(stem: &str) -> Option<&str> {
    for suffix in ["-reverse", "_reverse"] {
        if let Some(base) = stem.strip_suffix(suffix)
            && !base.is_empty()
        {
            return Some(base);
        }
    }
    if let Some((base, _)) = stem.split_once("-reverse-")
        && !base.is_empty()
    {
        return Some(base);
    }
    None
}

fn sanitize_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.' {
            out.push(c);
            prev_dash = false;
        } else if (c == '-' || c == ' ' || c == '/') && !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{curl_bytes, validate_https_url};

    #[test]
    fn curl_bytes_rejects_non_https_urls_and_flag_injection() {
        for bad in [
            "file:///etc/passwd",
            "http://example.com/icons.tgz",
            "-o",
            "--output=/tmp/x",
            "https://",
            "https://example.com/a b.tgz",
        ] {
            let err = curl_bytes(bad).unwrap_err();
            assert!(err.contains("non-https"), "expected rejection for {bad:?}, got {err}");
        }
        assert!(validate_https_url("https://registry.npmjs.org/pkg.tgz").is_ok());
    }
}
