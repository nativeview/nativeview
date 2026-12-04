//! Permanent `[INV:single-scene-abi]` scanner: one scene ABI (`NvSceneView` published by
//! `libnv_runtime` straight from `NodeStore` slabs, read by one `SceneReader` per language) and
//! no C++ Fabric shadow-tree bridge. Bans the retired 64-byte per-node scene records, the legacy
//! readers / runtime-prefixed names, and every `cxx/nv-fabric-bridge` path or reference.


use crate::persistence_guard::{contains_ident_word, path_contains_norm_token};
use crate::persistence_guard::LIVE_TREES;
use crate::{DOC_EXCLUDES, RepoIndex, Violation, is_binary_ext, is_self_invariant_file};

/// Identifiers of the retired legacy scene ABI and bridge C API.
pub const RETIRED_SCENE_SYMBOLS: &[&str] = &[
    "NvRenderNode",
    "NvSceneTable",
    "NvSceneRef",
    "SceneNodeInput",
    "NvNodeMeta",
    "NvSceneBuffer",
    "NvRuntimeSceneView",
    "RuntimeSceneReader",
    "RuntimeSceneViewABI",
    "NvRuntimeScene",
    "NvTestRuntimeSceneView",
    "readRuntimeScene",
    "NV_SCENE_SCHEMA_HASH",
    "NvFabricHostHandle",
    "NvRnComponentBridge",
    "NvFrameStats",
    "AbiCFunctionDescriptor",
    "SceneMirror",
    "publish_scene_view",
    "nv_web_scene_view_ptr",
];

/// Case- and separator-insensitive (`-`/`_`/CamelCase) substrings naming the deleted bridge.
pub const RETIRED_BRIDGE_TOKENS: &[&str] = &["nv_fabric_bridge", "nv_fabric_host"];

/// Case- and `-`/`_`-normalized snake_case retired scene tokens checked across paths and text.
pub const RETIRED_SCENE_TOKENS: &[&str] = &[
    "nv_render_node",
    "nv_scene_table",
    "nv_scene_buffer",
    "nv_node_meta",
];

/// Historical research notes describe the code they measured; they are not live references.
const HISTORY_PREFIX: &str = "docs/research/";

fn exempt(rel: &str) -> bool {
    is_self_invariant_file(rel) || DOC_EXCLUDES.contains(&rel) || rel.starts_with(HISTORY_PREFIX)
}

/// Case-insensitive substring match that ignores `_` and `-`, catching CamelCase (`NvFabricHost`)
/// alongside `nv-fabric-host` and `NV_FABRIC_HOST`.
fn contains_squashed_token(haystack: &str, token: &str) -> bool {
    let needle: Vec<u8> = token
        .bytes()
        .filter(|&b| b != b'_' && b != b'-')
        .map(|b| b.to_ascii_lowercase())
        .collect();
    if needle.is_empty() {
        return false;
    }
    let hb = haystack.as_bytes();
    for start in 0..hb.len() {
        let first = hb[start];
        if first == b'_' || first == b'-' || first.to_ascii_lowercase() != needle[0] {
            continue;
        }
        let mut matched = 1usize;
        let mut idx = start + 1;
        while matched < needle.len() && idx < hb.len() {
            let b = hb[idx];
            idx += 1;
            if b == b'_' || b == b'-' {
                continue;
            }
            if b.to_ascii_lowercase() == needle[matched] {
                matched += 1;
            } else {
                break;
            }
        }
        if matched == needle.len() {
            return true;
        }
    }
    false
}

fn match_retired_path_token(rel: &str) -> Option<&'static str> {
    RETIRED_BRIDGE_TOKENS
        .iter()
        .copied()
        .find(|&tok| contains_squashed_token(rel, tok))
        .or_else(|| {
            RETIRED_SCENE_TOKENS
                .iter()
                .copied()
                .find(|&tok| path_contains_norm_token(rel, tok))
        })
}

/// Returns the retired symbol or bridge token `line` mentions, if any.
pub fn detect_retired_scene_reference(line: &str) -> Option<&'static str> {
    RETIRED_SCENE_SYMBOLS
        .iter()
        .copied()
        .find(|&sym| contains_ident_word(line, sym))
        .or_else(|| {
            RETIRED_BRIDGE_TOKENS
                .iter()
                .copied()
                .find(|&tok| contains_squashed_token(line, tok))
        })
        .or_else(|| {
            RETIRED_SCENE_TOKENS
                .iter()
                .copied()
                .find(|&tok| path_contains_norm_token(line, tok))
        })
}

/// Retired single-run text measurement ABI symbols replaced by `NvTextParagraphView` /
/// `NvRuntimeMeasureParagraphFn` (`[INV:no-legacy-single-run-text-abi]`).
pub const RETIRED_SINGLE_RUN_TEXT_ABI_SYMBOLS: &[&str] = &[
    "NvRuntimeMeasureTextFn",
    "NvRuntimeTextStyle",
    "realized_kind",
];

/// Scans every tracked file and live workspace tree (`packages/`, `hosts/`, `cxx/`, `examples/`)
/// for retired single-run text ABI symbols (`[INV:no-legacy-single-run-text-abi]`).
pub fn check_no_legacy_single_run_text_abi(idx: &RepoIndex) -> Vec<Violation> {
    let seen = idx.live_files(LIVE_TREES);
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in &seen {
        if exempt(rel) || is_binary_ext(rel) || rel == "Cargo.lock" || rel == "docs/architecture.md"
        {
            continue;
        }
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        scanned += 1;
        for (i, line) in content.lines().enumerate() {
            if let Some(&sym) = RETIRED_SINGLE_RUN_TEXT_ABI_SYMBOLS
                .iter()
                .find(|&&s| contains_ident_word(line, s))
            {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    format!(
                        "`{sym}` is retired [INV:no-legacy-single-run-text-abi]: use `NvTextParagraphView` / `NvRuntimeMeasureParagraphFn`"
                    ),
                ));
            }
        }
    }
    assert!(
        scanned > 0,
        "no-legacy-single-run-text-abi scanner must scan > 0 files"
    );
    violations
}

/// Scans every tracked file and live workspace tree (`packages/`, `hosts/`, `cxx/`, `examples/`)
/// for retired scene / bridge paths and references.
pub fn check_single_scene_abi(idx: &RepoIndex) -> Vec<Violation> {
    let seen = idx.live_files(LIVE_TREES);

    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in &seen {
        if exempt(rel) {
            continue;
        }
        if let Some(tok) = match_retired_path_token(rel) {
            violations.push(Violation::new(
                rel,
                0,
                rel,
                format!("Path re-introduces retired scene ABI or C++ Fabric bridge (`{tok}`) [INV:single-scene-abi]"),
            ));
        }
        if is_binary_ext(rel) || rel == "Cargo.lock" {
            continue;
        }
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        scanned += 1;
        for (i, line) in content.lines().enumerate() {
            if let Some(hit) = detect_retired_scene_reference(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    format!(
                        "`{hit}` is retired [INV:single-scene-abi]: read the one `NvSceneView` through `SceneReader`; no C++ Fabric bridge"
                    ),
                ));
            }
        }
    }
    assert!(scanned > 0, "single-scene-abi scanner must scan > 0 files");
    violations
}
