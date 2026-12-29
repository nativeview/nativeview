//! Manifest rewriting, temporary workspace generation, and runtime `DerivedProof` arm coverage
//! measurement for `variant_zero_regression`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Rewrites an example app's `Cargo.toml` so it compiles as a renamed derived workspace member
/// inside `tmp_ws` with absolute paths to `repo_root/packages/...` and no dev-deps/benches.
pub(crate) fn rewrite_app_manifest(
    orig_toml: &str,
    repo_root: &Path,
    new_pkg: &str,
    new_lib: &str,
) -> String {
    let abs_packages = repo_root.join("packages").display().to_string();
    let mut out = String::new();
    let mut skip_section = false;
    for line in orig_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            skip_section = trimmed.starts_with("[dev-dependencies")
                || trimmed.ends_with(".dev-dependencies]")
                || trimmed == "[[bench]]";
        }
        if skip_section {
            continue;
        }
        let rewritten = if trimmed.starts_with("name = \"nativeview-") && !out.contains(new_pkg) {
            format!("name = \"{new_pkg}\"")
        } else if trimmed.starts_with("name = \"nativeview_") && !out.contains(new_lib) {
            format!("name = \"{new_lib}\"")
        } else {
            line.replace("../../packages", &abs_packages)
        };
        out.push_str(&rewritten);
        out.push('\n');
    }
    out
}

/// Generates the temporary `[workspace]` root `Cargo.toml` reusing `repo_root/Cargo.toml`'s
/// `[workspace.package]`, `[workspace.lints]`, `[workspace.dependencies]`, and `[profile.*]`.
pub(crate) fn build_temp_workspace_toml(repo_root: &Path) -> String {
    let root_toml = fs::read_to_string(repo_root.join("Cargo.toml")).expect("read root workspace manifest");
    let ws_pkg_idx = root_toml
        .find("[workspace.package]")
        .expect("[workspace.package] in root Cargo.toml");
    let tail = &root_toml[ws_pkg_idx..];
    let root_str = repo_root.display().to_string();
    let rewritten_tail = tail
        .replace("path = \"packages/", &format!("path = \"{root_str}/packages/"))
        .replace("path = \"examples/", &format!("path = \"{root_str}/examples/"))
        .replace("path = \"hosts/", &format!("path = \"{root_str}/hosts/"));
    format!(
        "[workspace]\nresolver = \"2\"\nmembers = [\"studio-workspace\", \"kitchen-sink\", \"proof-runner\"]\n\n{rewritten_tail}"
    )
}

pub(crate) fn resolve_target_dir(repo_root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(raw) => {
            let p = PathBuf::from(raw);
            if p.is_absolute() { p } else { repo_root.join(p) }
        }
        None => repo_root.join("target"),
    }
}

pub(crate) const PROOF_RUNNER_TOML_TEMPLATE: &str = r#"[package]
name = "proof-runner"
version = "0.1.0"
edition.workspace = true

[dependencies]
orig_studio = { package = "nativeview-studio-workspace-app", path = "__REPO_ROOT__/examples/studio-workspace" }
derived_studio = { package = "nativeview-studio-workspace-app-derived", path = "../studio-workspace" }
orig_ks = { package = "nativeview-example-kitchen-sink-app", path = "__REPO_ROOT__/examples/kitchen-sink" }
derived_ks = { package = "nativeview-example-kitchen-sink-app-derived", path = "../kitchen-sink" }
nativeview-abi = { workspace = true }
nativeview-app = { workspace = true, features = ["origins"] }
nativeview-engine = { workspace = true }
nativeview-store = { workspace = true, features = ["devtools"] }
nativeview-style = { workspace = true, features = ["origins"] }
nativeview-tables = { workspace = true }
nativeview-view = { workspace = true, features = ["origins"] }
nativeview-backend-skia = { workspace = true }
nativeview-canvas-skia = { workspace = true }
nativeview-image-skia = { workspace = true }
nativeview-svg-skia = { workspace = true }
nativeview-text-input-skia = { workspace = true }
nativeview-button = { workspace = true, features = ["layout"] }
nativeview-button-skia = { workspace = true }
nativeview-checkbox = { workspace = true, features = ["layout"] }
nativeview-checkbox-skia = { workspace = true }
nativeview-color-picker = { workspace = true, features = ["layout"] }
nativeview-color-picker-skia = { workspace = true }
nativeview-date-picker = { workspace = true, features = ["layout"] }
nativeview-date-picker-skia = { workspace = true }
nativeview-progress = { workspace = true, features = ["layout"] }
nativeview-progress-skia = { workspace = true }
nativeview-segmented-control = { workspace = true, features = ["layout"] }
nativeview-segmented-control-skia = { workspace = true }
nativeview-select = { workspace = true, features = ["layout"] }
nativeview-select-skia = { workspace = true }
nativeview-slider = { workspace = true, features = ["layout"] }
nativeview-slider-skia = { workspace = true }
nativeview-stepper = { workspace = true, features = ["layout"] }
nativeview-stepper-skia = { workspace = true }
nativeview-time-picker = { workspace = true, features = ["layout"] }
nativeview-time-picker-skia = { workspace = true }
nativeview-toggle = { workspace = true, features = ["layout"] }
nativeview-toggle-skia = { workspace = true }
"#;

/// Maps each derived `(component, recipe, def_path)` entry's `<variant_name> => ...` arm line
/// span (strictly inside that component's own `recipe!` block) against the runtime-recorded style
/// origins (`file:line`), returning `(executed_components, unmounted_or_gated_components)`.
pub(crate) fn measure_executed_derived_arms(
    crate_subdir: &str,
    derived_entries: &[(String, String, PathBuf)],
    derived_files: &BTreeMap<PathBuf, String>,
    variant_name: &str,
    origins_raw: &str,
) -> (Vec<String>, Vec<String>) {
    let executed_origins: BTreeSet<(String, u32)> = origins_raw
        .lines()
        .filter_map(|line| {
            let (file, num) = line.rsplit_once(':')?;
            let line_no: u32 = num.parse().ok()?;
            Some((file.to_owned(), line_no))
        })
        .collect();

    let mut executed = Vec::new();
    let mut unmounted = Vec::new();
    for (comp, recipe_name, _def_path) in derived_entries {
        let mut hit = false;
        let recipe_marker = format!("struct {recipe_name}");
        for (rel, content) in derived_files {
            let Some(arm_ranges) = find_recipe_variant_arm_lines(content, &recipe_marker, variant_name)
            else {
                continue;
            };
            let rel_suffix = format!("{crate_subdir}/{}", rel.to_string_lossy().replace('\\', "/"));
            for (orig_file, orig_line) in &executed_origins {
                if orig_file.ends_with(&rel_suffix)
                    && arm_ranges.iter().any(|(s, e)| *orig_line >= *s && *orig_line <= *e)
                {
                    hit = true;
                    break;
                }
            }
            if hit {
                break;
            }
        }
        if hit {
            executed.push(comp.clone());
        } else {
            unmounted.push(comp.clone());
        }
    }
    (executed, unmounted)
}

/// Returns `Some(ranges)` of 1-based `(start_line, end_line)` spans for every `<variant_name> =>`
/// arm strictly inside `struct <RecipeName> { ... }` (never matching other recipes in the file).
fn find_recipe_variant_arm_lines(
    src: &str,
    recipe_marker: &str,
    variant_name: &str,
) -> Option<Vec<(u32, u32)>> {
    let marker_pos = src.find(recipe_marker)?;
    let brace_rel = src[marker_pos..].find('{')?;
    let recipe_open = marker_pos + brace_rel;
    let recipe_close = matching_close_brace(src, recipe_open)?;
    let recipe_slice = &src[..recipe_close];

    let mut out = Vec::new();
    let mut pos = recipe_open;
    let needle = format!("{variant_name} =>");
    while let Some(rel) = recipe_slice[pos..].find(&needle) {
        let start_byte = pos + rel;
        let start_line = src[..start_byte].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
        let after = &recipe_slice[start_byte + needle.len()..];
        let trimmed_skip = after.len() - after.trim_start().len();
        let body_start = start_byte + needle.len() + trimmed_skip;
        let end_byte = if recipe_slice.as_bytes().get(body_start) == Some(&b'{') {
            matching_close_brace(recipe_slice, body_start).unwrap_or(recipe_close)
        } else {
            recipe_slice[body_start..]
                .find('\n')
                .map_or(recipe_close, |n| body_start + n)
        };
        let end_line = src[..end_byte].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
        out.push((start_line, end_line));
        pos = end_byte;
    }
    Some(out)
}

fn matching_close_brace(src: &str, open_byte: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, b) in src[open_byte..].bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(open_byte + idx + 1);
                }
            }
            _ => {}
        }
    }
    None
}
