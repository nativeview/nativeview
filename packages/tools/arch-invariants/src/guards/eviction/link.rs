//! Permanent `[INV:no-link-in-core-or-backends]` mechanical guard (Slice M6-3).
//!
//! Now that `Link`, `LinkTarget`, `LinkRel`, `LinkValue`, `LinkDragContributor`, and `LinkWebSystem`
//! live exclusively in `packages/modules/linking/*`, and `NV_TEXT_RUN_FLAG_LINK` /
//! `TextRunFlags::LINK` / `NodeKind::Link` / `has_link` / `openable_link` are deleted from core
//! and backends, this guard enforces zero tolerance for NV link symbols, definitions, or table
//! keys in production source under `packages/core/**` and `packages/backends/**` across every
//! language.
//!
//! Legitimate non-NV-link identifiers (WAI-ARIA `AriaRole::Link` / `A11yRole::Link` / `Role.Link`
//! / `NV_ARIA_ROLE_LINK`, `CVDisplayLink`, `NvSkiaShellDisplayLinkTarget`, `DropEffect::Link`,
//! `link_target` in `retained_tree.hpp`) remain allowed without false positives.

use super::{run_eviction_check, scan_eviction_source, EvictionSpec};
use crate::{RepoIndex, Violation};

const LINK_EVICTION_SPEC: EvictionSpec = EvictionSpec {
    inv_id: "no-link-in-core-or-backends",
    capability: "Link",
    owner_hint: "packages/modules/linking/*",
    exact_idents: &[
        "LinkTarget",
        "LinkRel",
        "LinkValue",
        "LinkDragContributor",
        "LinkWebSystem",
        "NvLinkTarget",
        "NvLinkRel",
        "NvLinkingTables",
        "NV_LINKING_TABLES",
        "nvLinkingTables",
        "NV_TEXT_RUN_FLAG_LINK",
        "TEXT_RUN_FLAG_LINK",
        "textRunFlagLink",
        "NODE_KIND_LINK",
        "has_link",
        "is_link",
        "openable_link",
        "nativeview_linking",
        "nativeview_linking_web",
    ],
    ident_prefixes: &[
        "NV_TABLE_LINK_",
        "NV_LINK_TARGET_",
        "NV_LINK_REL_",
    ],
    qualified_spells: &[
        "NodeKind::Link",
        "NodeKind.Link",
        "NodeKind.LINK",
        "NvTables.Link",
        "TextRunFlags::LINK",
    ],
    string_keys: &["\"nv.link\"", "'nv.link'", "nv/linking/"],
    rust_item_names: &["Link", "LinkTarget", "LinkRel", "LinkValue"],
    rust_mod_names: &["link", "linking"],
    non_rust_type_names: &["Link"],
    enum_variants: &[("NodeKind", &["Link", "LINK"])],
};

/// Enforces `[INV:no-link-in-core-or-backends]` over every tracked production source file under
/// `packages/core/` and `packages/backends/`.
pub fn check_no_link_in_core_or_backends(idx: &RepoIndex) -> Vec<Violation> {
    run_eviction_check(idx, &LINK_EVICTION_SPEC)
}

/// Scans one production source file for evicted NV link symbols, table keys, or Rust definitions.
pub fn scan_link_eviction_source(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    scan_eviction_source(&LINK_EVICTION_SPEC, rel, raw, out);
}

#[cfg(test)]
mod tests {
    use super::scan_link_eviction_source;

    fn scan(rel: &str, src: &str) -> Vec<String> {
        let mut out = Vec::new();
        scan_link_eviction_source(rel, src, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn catches_link_definitions_symbols_keys_flags_and_node_kinds() {
        let bad_cases = [
            ("packages/core/tables/src/tables/scroll.rs", "pub struct Link { pub href: u32 }"),
            ("packages/core/tables/src/tables/scroll.rs", "pub enum LinkTarget { Default, Blank }"),
            ("packages/core/tables/src/lib.rs", "pub mod link;"),
            (
                "packages/core/abi/src/runtime/mod.rs",
                "pub const NV_TEXT_RUN_FLAG_LINK: u32 = 4;",
            ),
            (
                "packages/core/layout/src/paragraph/compile.rs",
                "if flags.contains(TextRunFlags::LINK) {}",
            ),
            (
                "packages/core/host-cxx/include/nv/host/scene_nodes.hpp",
                "enum class NodeKind : uint8_t {\n  View = 0,\n  Link = 1,\n};",
            ),
            (
                "packages/core/host-java/src/main/java/io/github/nativeview/host/NodeKind.java",
                "public enum NodeKind { VIEW, LINK }",
            ),
            (
                "packages/core/host-cxx/include/nv/host/urls.hpp",
                "inline std::optional<std::string> openable_link(std::string_view u) { return {}; }",
            ),
            (
                "packages/core/host-dart/lib/src/paragraph_slabs.dart",
                "const int textRunFlagLink = 1 << 2;",
            ),
            ("packages/backends/web/src/lib.rs", "const KEY: &str = \"nv.link\";"),
            ("packages/backends/web/src/lib.rs", "use nativeview_linking::LinkValue;"),
            ("packages/backends/gtk/NvGtkStyleA11y.cpp", "bool has_link = true;"),
            ("packages/backends/gtk/a.cpp", "#include <nv/linking/nv_linking_tables.generated.h>"),
            ("packages/core/host-cxx/include/nv/host/a.hpp", "struct Link { int x; };"),
            (
                "packages/core/host-ts/src/tables.ts",
                "export const t = NV_LINKING_TABLES;",
            ),
            (
                "packages/core/host-dart/lib/src/tables.dart",
                "final t = nvLinkingTables;",
            ),
            (
                "packages/core/host-cxx/include/nv/host/scene_nodes.hpp",
                "void foo(); enum class NodeKind : uint8_t { Link = 1 };",
            ),
        ];
        for (rel, src) in bad_cases {
            assert!(!scan(rel, src).is_empty(), "expected violation on {rel}: {src}");
        }
    }

    #[test]
    fn allows_aria_link_role_display_link_drop_effect_and_comments() {
        let ok_cases = [
            (
                "packages/core/tables/src/tables/interaction.rs",
                "pub enum AriaRole { Link = 3 }\n// mentions LinkTarget and openable_link only in a comment",
            ),
            (
                "packages/backends/skia-desktop/src/surface/vsync/macos.rs",
                "fn CVDisplayLinkRelease(link: CVDisplayLinkRef);\nconst CLS: &[u8] = b\"NvSkiaShellDisplayLinkTarget\\0\";",
            ),
            (
                "packages/backends/apple/NvAppleSceneNodes.mm",
                "case NV_ARIA_ROLE_LINK: return A11yRole::Link;",
            ),
            (
                "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvSurface.kt",
                "NvTables.Values.AriaRole.LINK -> role = Role.Link",
            ),
            (
                "packages/core/tables/src/tables/drag_drop.rs",
                "pub enum DropEffect { Copy, Move, Link }",
            ),
            (
                "packages/core/host-cxx/include/nv/host/retained_tree.hpp",
                "uint32_t link_target = 0u;",
            ),
            (
                "packages/core/host-cxx/include/nv/host/scene_nodes.hpp",
                "enum class NodeKind : uint8_t;\nenum class AriaRole : uint8_t { Link = 3 };",
            ),
        ];
        for (rel, src) in ok_cases {
            let hits = scan(rel, src);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
