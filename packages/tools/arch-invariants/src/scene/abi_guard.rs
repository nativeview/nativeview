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
/// alongside `nv-fabric-host` and `NV_FABRIC_HOST` with zero heap allocations.
fn contains_squashed_token(haystack: &str, token: &str) -> bool {
    let tb = token.as_bytes();
    let Some(first_needle_idx) = tb.iter().position(|&b| b != b'_' && b != b'-') else {
        return false;
    };
    let first_needle = tb[first_needle_idx].to_ascii_lowercase();
    let hb = haystack.as_bytes();
    for start in 0..hb.len() {
        let first = hb[start];
        if first == b'_' || first == b'-' || first.to_ascii_lowercase() != first_needle {
            continue;
        }
        let mut ti = first_needle_idx + 1;
        let mut hi = start + 1;
        loop {
            while ti < tb.len() && (tb[ti] == b'_' || tb[ti] == b'-') {
                ti += 1;
            }
            if ti == tb.len() {
                return true;
            }
            while hi < hb.len() && (hb[hi] == b'_' || hb[hi] == b'-') {
                hi += 1;
            }
            if hi == hb.len() || !hb[hi].eq_ignore_ascii_case(&tb[ti]) {
                break;
            }
            ti += 1;
            hi += 1;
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
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        scanned += 1;
        let hits = crate::source::memo::memo_file_scan("no_legacy_single_run_text_abi", rel, &content, |r, text| {
            if !RETIRED_SINGLE_RUN_TEXT_ABI_SYMBOLS.iter().any(|s| text.contains(s)) {
                return Vec::new();
            }
            let mut out = Vec::new();
            for (i, line) in text.lines().enumerate() {
                if let Some(&sym) = RETIRED_SINGLE_RUN_TEXT_ABI_SYMBOLS
                    .iter()
                    .find(|&&s| contains_ident_word(line, s))
                {
                    out.push(Violation::new(
                        r,
                        i + 1,
                        line,
                        format!(
                            "`{sym}` is retired [INV:no-legacy-single-run-text-abi]: use `NvTextParagraphView` / `NvRuntimeMeasureParagraphFn`"
                        ),
                    ));
                }
            }
            out
        });
        violations.extend(hits.iter().cloned());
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
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        scanned += 1;
        let hits = crate::source::memo::memo_file_scan("single_scene_abi", rel, &content, |r, text| {
            let mut out = Vec::new();
            for (i, line) in text.lines().enumerate() {
                if let Some(hit) = detect_retired_scene_reference(line) {
                    out.push(Violation::new(
                        r,
                        i + 1,
                        line,
                        format!(
                            "`{hit}` is retired [INV:single-scene-abi]: read the one `NvSceneView` through `SceneReader`; no C++ Fabric bridge"
                        ),
                    ));
                }
            }
            out
        });
        violations.extend(hits.iter().cloned());
    }
    assert!(scanned > 0, "single-scene-abi scanner must scan > 0 files");
    violations
}
