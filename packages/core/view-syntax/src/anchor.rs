//! Deterministic `XXH64` [`AnchorKey`] computation, canonical workspace path normalization,
//! and Tier-1 direct-root patchable allowlist.

pub use nativeview_hash::AnchorKey;

/// Computes the canonical `AnchorKey = xxh64(rel_file \0 ordinal_le \0 static_ast_path)` (`0 -> 1`).
#[inline]
pub fn compute_anchor_key(rel_file: &str, ordinal: u32, static_ast_path: &[u16]) -> AnchorKey {
    AnchorKey::compute(rel_file, ordinal, static_ast_path)
}

/// Normalizes a relative source path to forward slashes without leading `./` segments.
pub fn normalize_rel_file(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_owned();
    }
    s
}

/// Canonicalizes `path` relative to `workspace_root` using `/` separators, stripping optional
/// Windows `\\?\` verbatim prefixes and leading `./` segments so `view-macros` and `cli/view_diff`
/// always produce identical relative paths for [`AnchorKey`] hashing across OSes.
pub fn workspace_rel_file(path: &str, workspace_root: &str) -> String {
    let norm_path = strip_verbatim_prefix(&path.replace('\\', "/")).to_owned();
    let norm_root = strip_verbatim_prefix(&workspace_root.replace('\\', "/"))
        .trim_end_matches('/')
        .to_owned();
    let stripped = if norm_root.is_empty() {
        norm_path.as_str()
    } else if paths_prefix_match(&norm_path, &norm_root) {
        let rest = &norm_path[norm_root.len()..];
        if rest.is_empty() {
            ""
        } else if let Some(after_slash) = rest.strip_prefix('/') {
            after_slash
        } else {
            norm_path.as_str()
        }
    } else {
        norm_path.as_str()
    };
    normalize_rel_file(stripped)
}

fn strip_verbatim_prefix(s: &str) -> &str {
    s.strip_prefix("//?/").unwrap_or(s)
}

fn paths_prefix_match(path: &str, root: &str) -> bool {
    if path.len() < root.len() {
        return false;
    }
    let prefix = &path[..root.len()];
    if prefix == root {
        return true;
    }
    // Handle Windows drive-letter casing differences (`C:/...` vs `c:/...`).
    let pb = prefix.as_bytes();
    let rb = root.as_bytes();
    pb.len() >= 2
        && pb[1] == b':'
        && rb[1] == b':'
        && pb[0].eq_ignore_ascii_case(&rb[0])
        && pb[1..] == rb[1..]
}

/// Exact Tier-1 direct-root patchable tag allowlist.
///
/// Composite components (`Button`, `Card`, `Dialog`, etc.) are intentionally excluded and fall back
/// cleanly to Tier-2 reload.
pub const DIRECT_ROOT_PATCHABLE_TAGS: &[&str] = &[
    "Node",
    "LeafNode",
    "Text",
    "Pressable",
    "ScrollView",
    "Column",
    "Row",
];

/// Returns `true` iff an unqualified element tag is directly patchable at Tier-1 via `AnchoredView`.
///
/// Composite components (`Button`, `Card`, `Dialog`, etc.) return `false` (-> Tier-2).
#[inline]
pub fn is_direct_root_patchable(tag: &str) -> bool {
    matches!(
        tag,
        "Node" | "LeafNode" | "Text" | "Pressable" | "ScrollView" | "Column" | "Row"
    )
}
