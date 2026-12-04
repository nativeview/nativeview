//! Permanent `[INV:no-image-in-core-or-backends]` mechanical guard (Slice M6-1f).
//!
//! Now that all 13 backends and 5 static host runtimes have evicted `Image`, `ImageFit`,
//! `ImageSampling`, `ImageSrc`, `image_place`, `ImageCache` / `nv_image_cache_*`, and
//! `SceneFact::ImageDestRect` into `packages/modules/image/*` and `packages/modules/media-fit/*`,
//! this guard enforces zero tolerance for NV image symbols, definitions, or table keys in
//! production source under `packages/core/**` and `packages/backends/**` across every language.
//!
//! Legitimate non-NV-image identifiers (WAI-ARIA `AriaRole::Image` / `A11yRole::Image` /
//! `Role.Image` / `NV_ARIA_ROLE_IMAGE`, Skia `skia_safe::Image`, Vulkan `ash_vk::Image`,
//! SwiftUI `Image(decorative:)`, Flutter `ui.Image`) remain allowed without false positives.

pub use super::is_guarded_path;
use super::{run_eviction_check, scan_eviction_source, EvictionSpec};
use crate::{RepoIndex, Violation};

const IMAGE_EVICTION_SPEC: EvictionSpec = EvictionSpec {
    inv_id: "no-image-in-core-or-backends",
    capability: "Image",
    owner_hint: "packages/modules/image/* or packages/modules/media-fit/*",
    exact_idents: &[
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
        "NvImageFit",
        "NvImageSampling",
        "NvImageCache",
        "NvImageCacheHandle",
        "NvImageLookupStatus",
        "NvImageLookupResult",
        "NvImageEvictCb",
        "NvImageRetainCb",
        "NvImageCachePolicy",
        "NvImageTables",
        "NvImageSource",
        "NvBitmapCache",
        "NvSceneImageCache",
        "NvNativeImageCache",
        "NV_IMAGE_DECODE_BUCKETS",
        "S_FACT_IMAGE_DEST_RECT",
        "image_dest_rect",
        "imageDestRect",
        "imageDestRectAt",
        "image_cache_c_api",
        "image_cache_abi",
        "image_place",
        "local_image_path",
        "decode_image_src",
        "encode_image_url",
        "encode_image_bytes",
        "image_cache_key",
        "kImageSrcKind",
        "fill_image_dest_rect",
        "nativeview_image",
        "nativeview_media_fit",
    ],
    ident_prefixes: &[
        "nv_image_cache_",
        "NV_TABLE_IMAGE_",
        "NV_IMAGE_FIT_",
        "NV_IMAGE_SAMPLING_",
        "NV_IMAGE_LOOKUP_",
        "SCENE_FACT_IMAGE_DEST_RECT",
        "IMAGE_CACHE_POLICY",
    ],
    qualified_spells: &[
        "NodeKind::Image",
        "NodeKind.Image",
        "NodeKind.IMAGE",
        "struct ImageSource",
        "class ImageSource",
    ],
    string_keys: &[
        "\"nv.image\"",
        "'nv.image'",
        "\"nv.res.image_src\"",
        "'nv.res.image_src'",
        "\"image_dest_rect\"",
        "'image_dest_rect'",
        "nv/image/",
        "image_cache_abi.h",
    ],
    rust_item_names: &[
        "Image",
        "ImageFit",
        "ImageSampling",
        "ImageSrc",
        "ImageSrcView",
        "ImageRow",
        "ImageCache",
        "ImagePlacement",
    ],
    rust_mod_names: &["image"],
    non_rust_type_names: &["Image"],
    enum_variants: &[("NodeKind", &["Image", "IMAGE"])],
};

/// Enforces `[INV:no-image-in-core-or-backends]` over every tracked production source file under
/// `packages/core/` and `packages/backends/`.
pub fn check_no_image_in_core_or_backends(idx: &RepoIndex) -> Vec<Violation> {
    run_eviction_check(idx, &IMAGE_EVICTION_SPEC)
}

/// Scans one production source file (any language supported by `source_lexer`) for evicted NV
/// image symbols, table keys, or Rust type definitions.
pub fn scan_image_eviction_source(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    scan_eviction_source(&IMAGE_EVICTION_SPEC, rel, raw, out);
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
            !scan("packages/core/tables/src/tables/scroll.rs", "pub struct Image { pub src: u32 }")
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
                "packages/core/host-cxx/include/nv/host/scene_nodes.hpp",
                "enum class NodeKind { View, Image }; void f() { auto k = NodeKind::Image; }"
            )
            .is_empty(),
            "re-adding `NodeKind::Image` in C++ host must fail"
        );
        assert!(
            !scan(
                "packages/core/resources/src/lib.rs",
                "pub extern \"C\" fn nv_image_cache_lookup() {}"
            )
            .is_empty(),
            "re-adding `nv_image_cache_*` in core must fail"
        );
        assert!(
            !scan("packages/backends/web/src/lib.rs", "const KEY: &str = \"nv.image\";")
                .is_empty(),
            "referencing \"nv.image\" in a backend must fail"
        );
        assert!(
            !scan("packages/backends/skia/src/lib.rs", "use nativeview_media_fit::ImageFit;").is_empty(),
            "referencing `ImageFit` / `nativeview_media_fit` in a backend must fail"
        );
        // Bypass holes closed in M6-1f review:
        assert!(
            !scan("packages/core/resources/src/lib.rs", "pub mod image;").is_empty(),
            "`mod image;` in core/backend must fail"
        );
        assert!(
            !scan("packages/core/resources/src/lib.rs", "mod image { pub fn f() {} }").is_empty(),
            "inline `mod image {{}}` in core/backend must fail"
        );
        for (rel, snippet) in [
            ("packages/core/host-ts/src/scene.ts", "const F = S_FACT_IMAGE_DEST_RECT;"),
            ("packages/core/host-cxx/include/nv/host/scene.hpp", "auto r = image_dest_rect();"),
            ("packages/core/host-java/src/main/java/io/github/nativeview/host/Scene.java", "int f() { return imageDestRect(); }"),
            ("packages/core/host-java/src/main/java/io/github/nativeview/host/Scene.java", "int f() { return imageDestRectAt(0); }"),
            ("packages/core/runtime/src/lib.rs", "mod image_cache_c_api;"),
            ("packages/core/runtime/src/lib.rs", "use crate::image_cache_abi;"),
            ("packages/backends/flutter/lib/src/a.dart", "NvImageSource? s;"),
            ("packages/backends/android/src/main/java/io/github/nativeview/android/A.java", "NvBitmapCache c;"),
            ("packages/backends/flutter/lib/src/a.dart", "NvSceneImageCache? c;"),
            ("packages/backends/android/src/main/java/io/github/nativeview/android/A.java", "NvNativeImageCache c;"),
            ("packages/backends/apple/NvA.m", "int x = NV_IMAGE_DECODE_BUCKETS[0];"),
            ("packages/core/abi/src/runtime/scene_facts.rs", "const K: &str = \"image_dest_rect\";"),
            ("packages/backends/gtk/src/a.cpp", "#include <nv/image/paint_state.hpp>"),
            ("packages/backends/qt/src/a.cpp", "#include \"image_cache_abi.h\""),
            ("packages/core/host-cxx/include/nv/host/a.hpp", "struct Image { int x; };"),
            ("packages/backends/flutter/lib/src/a.dart", "class Image { final int x; }"),
            ("packages/core/host-cxx/include/nv/host/scene_nodes.hpp", "enum class NodeKind : uint8_t {\n  View = 0,\n  Image = 1,\n};"),
            ("packages/core/host-java/src/main/java/io/github/nativeview/host/NodeKind.java", "public enum NodeKind { VIEW, IMAGE }"),
        ] {
            assert!(!scan(rel, snippet).is_empty(), "expected violation for {rel}: {snippet}");
        }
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
                "packages/backends/apple/NvAppleSceneNodes.mm",
                "case NV_ARIA_ROLE_IMAGE: return A11yRole::Image;",
            ),
            (
                "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvSurface.kt",
                "NvTables.Values.AriaRole.IMAGE -> role = Role.Image",
            ),
        ];
        for (rel, src) in ok_cases {
            let hits = scan(rel, src);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
