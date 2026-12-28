//! Deterministic `NVIP` v1 builder for the curated Lucide `0.511.0` 24x24 icon pack.

use nativeview_icons::{
    is_directional_icon_name, IconFlags, IconPackBuildError, IconPackBuilder,
};
use nativeview_svg::{parse_svg_path_data, Paint, SvgPicture, VectorShape};

use crate::catalog;
use crate::{AUTHOR, LICENSE_SPDX, PACK_VERSION, PREFIX};

/// Builds a validated 24x24 Lucide `SvgPicture` from `paths`, failing loudly with
/// [`IconPackBuildError::InvalidPicture`] if `paths` is empty or any subpath parses to zero
/// commands (never silently dropping malformed subpaths).
pub(crate) fn picture_from_stroked_paths_strict(
    name: &str,
    paths: &[&str],
) -> Result<SvgPicture, IconPackBuildError> {
    if paths.is_empty() {
        return Err(IconPackBuildError::InvalidPicture(name.to_owned()));
    }
    let mut shapes = Vec::with_capacity(paths.len());
    for &d in paths {
        let cmds = parse_svg_path_data(d);
        if cmds.is_empty() {
            return Err(IconPackBuildError::InvalidPicture(name.to_owned()));
        }
        shapes.push(VectorShape::stroked(cmds, Paint::CURRENT_COLOR, 2.0));
    }
    Ok(SvgPicture::new((0.0, 0.0, 24.0, 24.0), shapes))
}

/// Builds the canonical `NVIP` v1 binary icon pack bytes (`.nvpack`) with embedded short names
/// from the curated Lucide `0.511.0` 24x24 stroke catalog.
///
/// The output is 100% deterministic and matches [`crate::PACK_BYTES`] byte-for-byte.
pub fn build_pack() -> Result<Vec<u8>, IconPackBuildError> {
    build_pack_with_names(true)
}

/// Builds the canonical `NVIP` v1 binary icon pack bytes with optional UTF-8 short-name table
/// (pass `include_names = false` to omit name strings for minimal bundles when search/suggestions
/// are not needed).
pub fn build_pack_with_names(include_names: bool) -> Result<Vec<u8>, IconPackBuildError> {
    let mut builder = IconPackBuilder::new(PREFIX)
        .license_spdx(LICENSE_SPDX)
        .author(AUTHOR)
        .version(PACK_VERSION)
        .include_names(include_names);

    for spec in catalog::all_specs() {
        let picture = picture_from_stroked_paths_strict(spec.name, spec.paths)?;
        let flags = if is_directional_icon_name(spec.name) {
            IconFlags::MIRROR_RTL
        } else {
            IconFlags::NONE
        };
        builder.add_icon(spec.name, &picture, flags)?;
    }

    builder.build()
}

#[cfg(test)]
mod tests {
    use super::picture_from_stroked_paths_strict;
    use nativeview_icons::IconPackBuildError;

    #[test]
    fn strict_builder_rejects_empty_or_malformed_subpaths() {
        assert_eq!(
            picture_from_stroked_paths_strict("empty", &[]),
            Err(IconPackBuildError::InvalidPicture("empty".to_owned()))
        );
        assert_eq!(
            picture_from_stroked_paths_strict("bad", &["M2 2 L20 20", "   "]),
            Err(IconPackBuildError::InvalidPicture("bad".to_owned()))
        );
        assert_eq!(
            picture_from_stroked_paths_strict("junk", &["not-a-path"]),
            Err(IconPackBuildError::InvalidPicture("junk".to_owned()))
        );
    }
}
