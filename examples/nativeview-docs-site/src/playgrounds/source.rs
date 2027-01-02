//! The `Code` tab of a playground, cut out of the file that compiles it.
//!
//! At build time (`build_regions.rs`), only the trimmed `// region: <name>` bodies from
//! `src/playgrounds/**/*.rs` and the playground-referenced snippet files are packed into
//! `OUT_DIR/embedded_playground_regions.generated.{txt,deflate}` so neither browser nor Companion
//! WASM builds embed whole `.rs` source files or `#[cfg(test)]` modules.

include!(concat!(
    env!("OUT_DIR"),
    "/embedded_playground_regions.generated.rs"
));

#[cfg(feature = "embedded-deflate")]
fn playground_regions_blob() -> &'static str {
    use std::io::Read as _;
    use std::sync::OnceLock;

    const COMPRESSED: &[u8] = include_bytes!(concat!(
        env!("OUT_DIR"),
        "/embedded_playground_regions.generated.deflate"
    ));
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut decoded = Vec::with_capacity(EMBEDDED_PLAYGROUND_REGIONS_RAW_LEN);
            let mut reader = flate2::read::DeflateDecoder::new(COMPRESSED);
            if reader.read_to_end(&mut decoded).is_err() {
                return String::new();
            }
            String::from_utf8(decoded).unwrap_or_default()
        })
        .as_str()
}

#[cfg(not(feature = "embedded-deflate"))]
fn playground_regions_blob() -> &'static str {
    static RAW: &str = include_str!(concat!(
        env!("OUT_DIR"),
        "/embedded_playground_regions.generated.txt"
    ));
    RAW
}

/// Normalizes a `file!()` path or package-relative path (`src/playgrounds/...`, `snippets/...`)
/// to the canonical forward-slash key stored in `EMBEDDED_PLAYGROUND_REGIONS_INDEX`.
fn canonical_rel_path(path: &str) -> std::borrow::Cow<'_, str> {
    let normalized = if path.contains('\\') {
        std::borrow::Cow::Owned(path.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(path)
    };
    for anchor in ["src/playgrounds/", "snippets/"] {
        if let Some(pos) = normalized.rfind(anchor) {
            return match normalized {
                std::borrow::Cow::Borrowed(s) => std::borrow::Cow::Borrowed(&s[pos..]),
                std::borrow::Cow::Owned(s) => std::borrow::Cow::Owned(s[pos..].to_owned()),
            };
        }
    }
    normalized
}

/// Returns the pre-extracted trimmed `// region: <name>` body for `file` (accepting `file!()` or
/// a package-relative path like `"snippets/ui_components.rs"`), or `""` when absent.
pub(crate) fn file_region(file: &str, name: &str) -> &'static str {
    let rel = canonical_rel_path(file);
    let Ok(idx) = EMBEDDED_PLAYGROUND_REGIONS_INDEX
        .binary_search_by(|&(r, n, _, _)| r.cmp(rel.as_ref()).then_with(|| n.cmp(name)))
    else {
        return "";
    };
    let (_, _, offset, len) = EMBEDDED_PLAYGROUND_REGIONS_INDEX[idx];
    let start = offset as usize;
    let Some(end) = start.checked_add(len as usize) else {
        return "";
    };
    playground_regions_blob().get(start..end).unwrap_or("")
}

/// The region `demo` of `file`: the code a playground shows next to what it runs.
pub(crate) fn demo_source(file: &str) -> &'static str {
    file_region(file, "demo")
}

#[cfg(test)]
mod tests {
    use super::file_region;

    #[test]
    fn build_time_regions_resolve_module_multi_region_and_snippet_paths() {
        let a11y = file_region(
            "examples/nativeview-docs-site/src/playgrounds/modules/interaction/accessibility.rs",
            "demo",
        );
        assert!(a11y.contains("pub fn"), "expected accessibility demo region, got: {a11y:?}");
        assert!(!a11y.contains("#[cfg(test)]"), "tests must not leak into region");

        let win_path = file_region(
            r"examples\nativeview-docs-site\src\playgrounds\modules\interaction\accessibility.rs",
            "demo",
        );
        assert_eq!(win_path, a11y);

        // Multi-region file (`access.rs`) must resolve every named region cleanly.
        for key in ["biometrics", "network", "permissions"] {
            let body = file_region(
                "examples/nativeview-docs-site/src/playgrounds/modules/system/access.rs",
                key,
            );
            assert!(!body.is_empty(), "missing access.rs region `{key}`");
            assert!(!body.contains("// endregion:"), "untrimmed endregion in `{key}`");
        }

        // All 4 snippet-backed playground regions resolve; nonexistent keys return "".
        for (snippet, region) in [
            ("snippets/collection.rs", "collection_view"),
            ("snippets/rounded_drawer.rs", "rounded_drawer"),
            ("snippets/ui_components.rs", "fading_scroll_edges"),
            ("snippets/ui_components.rs", "docked_sheet"),
        ] {
            let body = file_region(snippet, region);
            assert!(!body.is_empty(), "missing {snippet}::{region}");
        }
        assert_eq!(file_region("snippets/ui_components.rs", "nonexistent"), "");
    }
}
