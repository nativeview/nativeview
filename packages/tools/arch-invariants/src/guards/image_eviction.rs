//! Permanent `[INV:no-image-in-core-or-backends]` mechanical guard (Slice M6-1f).
//!
//! Now that all 13 backends and 5 static host runtimes have evicted `Image`, `ImageFit`,
//! `ImageSampling`, `ImageSrc`, `image_place`, `ImageCache` / `nve_image_cache_*`, and
//! `SceneFact::ImageDestRect` into `packages/modules/image/*` and `packages/modules/media-fit/*`,
//! this guard enforces zero tolerance for NVE image symbols, definitions, or table keys in
//! production source under `packages/core/**` and `packages/backends/**` across every language.
//!
//! Legitimate non-NVE-image identifiers (WAI-ARIA `AriaRole::Image` / `A11yRole::Image` /
//! `Role.Image` / `NVE_ARIA_ROLE_IMAGE`, Skia `skia_safe::Image`, Vulkan `ash_vk::Image`,
//! SwiftUI `Image(decorative:)`, Flutter `ui.Image`) remain allowed without false positives.

use syn::Item;

use crate::source_lexer::{strip_path, Strip};
use crate::{is_cfg_test_attr, is_self_invariant_file, line_at, RepoIndex, Violation};

const BANNED_EXACT_IDENTS: &[&str] = &[
    "ImageFit",
    "ImageSampling",
    "ImageSrc",
    "ImageSrcView",
    "ImageRow",
    "ImageCache",
    "ImageDestRect",
    "ImageTable",
    "ImageData",
    "ImagePlacement",
    "ResolvedSampling",
    "ImageDecodeError",
    "ImageDecodeHook",
    "ImageLookup",
    "ImageSlot",
    "ImageSlotHandle",
    "NveImageFit",
    "NveImageSampling",
    "NveImageCache",
    "NveImageCacheHandle",
    "NveImageLookupStatus",
    "NveImageLookupResult",
    "NveImageEvictCb",
    "NveImageRetainCb",
    "NveImageCachePolicy",
    "NveImageTables",
    "image_place",
    "local_image_path",
    "decode_image_src",
    "encode_image_url",
    "encode_image_bytes",
    "image_cache_key",
    "kImageSrcKind",
    "fill_image_dest_rect",
    "nve_image",
    "nve_media_fit",
];

const BANNED_IDENT_PREFIXES: &[&str] = &[
    "nve_image_cache_",
    "NVE_TABLE_IMAGE_",
    "NVE_IMAGE_FIT_",
    "NVE_IMAGE_SAMPLING_",
    "NVE_IMAGE_LOOKUP_",
    "SCENE_FACT_IMAGE_DEST_RECT",
    "IMAGE_CACHE_POLICY",
];

const BANNED_QUALIFIED_SPELLS: &[&str] = &[
    "NodeKind::Image",
    "NodeKind.Image",
    "NodeKind.IMAGE",
    "struct ImageSource",
    "class ImageSource",
];

const BANNED_STRING_KEYS: &[&str] = &[
    "\"nve.image\"",
    "'nve.image'",
    "\"nve.res.image_src\"",
    "'nve.res.image_src'",
];

const BANNED_RUST_ITEM_NAMES: &[&str] = &[
    "Image",
    "ImageFit",
    "ImageSampling",
    "ImageSrc",
    "ImageSrcView",
    "ImageRow",
    "ImageCache",
    "ImagePlacement",
];

/// Enforces `[INV:no-image-in-core-or-backends]` over every tracked production source file under
/// `packages/core/` and `packages/backends/`.
pub fn check_no_image_in_core_or_backends(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in &idx.tracked {
        if !is_guarded_path(rel) || is_self_invariant_file(rel) || !idx.is_production_source(rel) {
            continue;
        }
        let Some(raw) = idx.read_text(rel) else {
            continue;
        };
        scanned += 1;
        scan_image_eviction_source(rel, &raw, &mut violations);
    }
    assert!(
        scanned > 50,
        "[INV:no-image-in-core-or-backends] must scan production core/backend sources (got {scanned})"
    );
    violations
}

/// Returns `true` when `rel` sits inside `packages/core/` or `packages/backends/`.
pub fn is_guarded_path(rel: &str) -> bool {
    rel.starts_with("packages/core/") || rel.starts_with("packages/backends/")
}

/// Scans one production source file (any language supported by `source_lexer`) for evicted NVE
/// image symbols, table keys, or Rust type definitions.
pub fn scan_image_eviction_source(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    let Some(code_no_strings) = strip_path(rel, raw, Strip::CommentsAndStrings) else {
        return;
    };
    let Some(code_with_strings) = strip_path(rel, raw, Strip::Comments) else {
        return;
    };

    for (line_idx, line) in code_no_strings.lines().enumerate() {
        let ln = line_idx + 1;
        for &qual in BANNED_QUALIFIED_SPELLS {
            if line.contains(qual) {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "`{qual}` is banned in packages/core/* and packages/backends/* ([INV:no-image-in-core-or-backends]); Image lives exclusively in packages/modules/image/*"
                    ),
                ));
            }
        }
        for tok in ident_tokens(line) {
            if BANNED_EXACT_IDENTS.contains(&tok)
                || BANNED_IDENT_PREFIXES.iter().any(|p| tok.starts_with(p))
            {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "Image capability identifier `{tok}` is banned in packages/core/* and packages/backends/* ([INV:no-image-in-core-or-backends]); move image code to packages/modules/image/* or packages/modules/media-fit/*"
                    ),
                ));
            }
        }
    }

    for (line_idx, line) in code_with_strings.lines().enumerate() {
        let ln = line_idx + 1;
        for &lit in BANNED_STRING_KEYS {
            if line.contains(lit) {
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    format!(
                        "Image table/resource key {lit} is banned in packages/core/* and packages/backends/* ([INV:no-image-in-core-or-backends])"
                    ),
                ));
            }
        }
    }

    if rel.ends_with(".rs")
        && let Ok(ast) = syn::parse_file(raw)
        && !is_cfg_test_attr(&ast.attrs)
    {
        scan_rust_items(rel, raw, &ast.items, out);
    }
}

fn scan_rust_items(rel: &str, raw: &str, items: &[Item], out: &mut Vec<Violation>) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    scan_rust_items(rel, raw, sub, out);
                }
            }
            Item::Struct(st) if !is_cfg_test_attr(&st.attrs) => {
                check_rust_item_ident(rel, raw, &st.ident, "struct", out);
            }
            Item::Enum(en) if !is_cfg_test_attr(&en.attrs) => {
                check_rust_item_ident(rel, raw, &en.ident, "enum", out);
            }
            Item::Type(ty) if !is_cfg_test_attr(&ty.attrs) => {
                check_rust_item_ident(rel, raw, &ty.ident, "type", out);
            }
            _ => {}
        }
    }
}

fn check_rust_item_ident(
    rel: &str,
    raw: &str,
    ident: &syn::Ident,
    kind: &str,
    out: &mut Vec<Violation>,
) {
    let name = ident.to_string();
    if BANNED_RUST_ITEM_NAMES.contains(&name.as_str()) {
        let ln = ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!(
                "Core/backend `{kind} {name}` definition is banned ([INV:no-image-in-core-or-backends]); Image types live exclusively in packages/modules/image/* and packages/modules/media-fit/*"
            ),
        ));
    }
}

fn ident_tokens(line: &str) -> impl Iterator<Item = &str> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    std::iter::from_fn(move || {
        while i < bytes.len() && !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        Some(&line[start..i])
    })
}

#[cfg(test)]
mod tests {
    use super::scan_image_eviction_source;

    fn scan(rel: &str, src: &str) -> Vec<String> {
        let mut out = Vec::new();
        scan_image_eviction_source(rel, src, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn catches_image_definitions_symbols_keys_and_node_kinds() {
        assert!(
            !scan("packages/core/tables/src/tables/media.rs", "pub struct Image { pub src: u32 }")
                .is_empty(),
            "defining `struct Image` in core must fail"
        );
        assert!(
            !scan(
                "packages/core/abi/src/runtime/scene_facts.rs",
                "pub enum SceneFact { ImageDestRect }"
            )
            .is_empty(),
            "re-adding `ImageDestRect` must fail"
        );
        assert!(
            !scan(
                "packages/core/host-cxx/include/nve/host/scene_nodes.hpp",
                "enum class NodeKind { View, Image }; void f() { auto k = NodeKind::Image; }"
            )
            .is_empty(),
            "re-adding `NodeKind::Image` in C++ host must fail"
        );
        assert!(
            !scan(
                "packages/core/resources/src/lib.rs",
                "pub extern \"C\" fn nve_image_cache_lookup() {}"
            )
            .is_empty(),
            "re-adding `nve_image_cache_*` in core must fail"
        );
        assert!(
            !scan("packages/backends/web/src/lib.rs", "const KEY: &str = \"nve.image\";")
                .is_empty(),
            "referencing \"nve.image\" in a backend must fail"
        );
        assert!(
            !scan("packages/backends/skia/src/lib.rs", "use nve_media_fit::ImageFit;").is_empty(),
            "referencing `ImageFit` / `nve_media_fit` in a backend must fail"
        );
    }

    #[test]
    fn allows_aria_roles_skia_vulkan_images_and_comments() {
        let ok_cases = [
            (
                "packages/core/tables/src/tables/interaction.rs",
                "pub enum AriaRole { Image = 4 }\n// mentions ImageFit only in a comment",
            ),
            (
                "packages/backends/skia/src/gpu/external/mod.rs",
                "use skia_safe::Image;\nfn wrap(img: &Image, vk: ash_vk::Image) -> Option<Image> { None }",
            ),
            (
                "packages/backends/apple/NveAppleSceneNodes.mm",
                "case NVE_ARIA_ROLE_IMAGE: return A11yRole::Image;",
            ),
            (
                "packages/backends/compose/src/main/kotlin/dev/nve/compose/NveSurface.kt",
                "NveTables.Values.AriaRole.IMAGE -> role = Role.Image",
            ),
        ];
        for (rel, src) in ok_cases {
            let hits = scan(rel, src);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
