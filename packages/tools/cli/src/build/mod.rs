//! `nv build`, `nv run`, and `nv xcframework` subcommands.

pub(crate) mod android;
pub(crate) mod apple;
pub(crate) mod artwork;
pub(crate) mod assets_stage;
pub(crate) mod companion;
pub(crate) mod export_pkg;
pub(crate) mod host_cache;
pub(crate) mod hygiene;
pub(crate) mod options;
pub(crate) mod package;
pub(crate) mod pipeline;
pub(crate) mod plan_format;
pub(crate) mod probe;
pub(crate) mod signing;
pub(crate) mod static_leaf;
pub(crate) mod summary;
pub(crate) mod svg_raster;
pub(crate) mod target;
pub(crate) mod wasm_guest;
pub(crate) mod web_bundle;

#[cfg(test)]
mod app_build_mobile_tests;
#[cfg(test)]
mod app_build_tests;
#[cfg(test)]
mod size_profile_tests;
#[cfg(test)]
mod splash_tests;
#[cfg(test)]
mod static_link_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tui_tests;

pub(crate) use apple::xcframework::{cmd_xcframework, XcframeworkOptions};
pub(crate) use options::BuildProfileCliArgs;
pub(crate) use pipeline::{cmd_build, cmd_run, AppBuildOptions, AppRunOptions};
pub(crate) use signing::SigningCliArgs;

/// Recursively copies a directory tree from `src` to `dst`, creating `dst` and subdirectories.
pub(crate) fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| format!("failed to read '{}': {e}", src.display()))?
        .flatten()
    {
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            std::fs::copy(&src_path, &dst_path).map_err(|e| {
                format!("failed to copy '{}' -> '{}': {e}", src_path.display(), dst_path.display())
            })?;
        }
    }
    Ok(())
}
