//! Permanent `[INV:single-source-generated-abi]` mechanical guard preventing hand-written
//! cross-language C/C++ ABI mirrors and ad-hoc `offset_of!` FFI structs outside `packages/core/abi`.
//!
//! Reuses `crate::dup_functions::tokenize::Tokens` (zero-copy UTF-8-safe C/C++ token stream with
//! O(1) bracket pairing) and `crate::source_files::is_production_source` (shared test/generated
//! classification). Enforces three rules at zero tolerance for new violations and zero stale
//! baseline entries (all three allowlists in [`baseline`] are ratcheted shrink-only in
//! `crate::placement::growth::RATCHET_TABLES`):
//! - **Rule A**: Non-generated production C/C++/ObjC files under `packages/` or `hosts/` MUST NOT
//!   contain static `offsetof` / `NV_OFFSETOF` / `__builtin_offsetof` assertions (`static_assert`,
//!   `_Static_assert`, `NV_STATIC_ASSERT`, `C_ASSERT`).
//! - **Rule B**: Non-generated production C/C++ headers MUST NOT define `struct`/`enum`/`union`/
//!   `class` types named `Nv<Name>` duplicating a Rust `#[repr(C|transparent|<int>)]` item (or
//!   `#[nativeview_abi(name = "Nv...")]`) under `packages/` or `hosts/`.
//! - **Rule C**: Production Rust files under `packages/` or `hosts/` outside `packages/core/abi/`
//!   MUST NOT hand-lock `offset_of!` on structs unless explicitly listed in [`RULE_C_ALLOWED_OFFSET_OF`].

pub mod baseline;
mod c_rules;
mod rust_rules;

use std::collections::{BTreeMap, BTreeSet};

use crate::rust_modules::RustFileKinds;
use crate::source_files::is_production_source;
use crate::{is_self_invariant_file, line_at, RepoIndex, Violation};

pub use baseline::{RULE_A_LEGACY_FILES, RULE_B_LEGACY_MIRRORS, RULE_C_ALLOWED_OFFSET_OF};
pub use c_rules::{extract_header_nv_definitions, scan_c_offsetof_asserts};
pub use rust_rules::{collect_rust_repr_nv_types, extract_rust_offset_of_targets};

const HEADER_EXTS: &[&str] = &[".h", ".hpp", ".hh", ".hxx", ".inl"];
const C_FAMILY_EXTS: &[&str] = &[
    ".h", ".hpp", ".hh", ".hxx", ".inl", ".c", ".cc", ".cpp", ".cxx", ".m", ".mm",
];

fn has_any_ext(rel: &str, exts: &[&str]) -> bool {
    exts.iter().any(|ext| rel.ends_with(ext))
}

fn is_scoped_prod_c_family(rust_kinds: &RustFileKinds, rel: &str, exts: &[&str]) -> bool {
    (rel.starts_with("packages/") || rel.starts_with("hosts/"))
        && has_any_ext(rel, exts)
        && !rel.starts_with("packages/core/codegen/templates/")
        && !is_self_invariant_file(rel)
        && !rel
            .split('/')
            .any(|seg| seg.eq_ignore_ascii_case("third_party") || seg.eq_ignore_ascii_case("fixtures"))
        && is_production_source(rust_kinds, rel)
}

/// Returns `true` when `rel` is a non-generated production C/C++/ObjC source or header under
/// `packages/` or `hosts/` checked by Rule A.
pub fn is_non_generated_prod_c_source(rust_kinds: &RustFileKinds, rel: &str) -> bool {
    is_scoped_prod_c_family(rust_kinds, rel, C_FAMILY_EXTS)
}

/// Returns `true` when `rel` is a non-generated production C/C++ header under `packages/` or
/// `hosts/` checked by Rule B.
pub fn is_non_generated_prod_header(rust_kinds: &RustFileKinds, rel: &str) -> bool {
    is_scoped_prod_c_family(rust_kinds, rel, HEADER_EXTS)
}

/// Returns `true` when `rel` is exempt from Rule C (`packages/core/abi/`, proc-macros, codegen,
/// and arch-invariants itself).
pub fn is_rule_c_excluded_rust_path(rel: &str) -> bool {
    rel.starts_with("packages/core/abi/")
        || rel.starts_with("packages/core/abi-macros/")
        || rel.starts_with("packages/core/codegen/")
        || is_self_invariant_file(rel)
}

pub(crate) fn is_nv_type_name(s: &str) -> bool {
    s.starts_with("Nv")
        && s.as_bytes().get(2).is_some_and(u8::is_ascii_uppercase)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Pure end-to-end evaluator for Rules A, B, and C (plus stale-baseline enforcement), used by both
/// [`check_single_source_generated_abi`] and synthetic unit tests.
pub fn evaluate_single_source_abi(
    c_files: &[(String, String, bool)], // (rel, raw_content, is_header)
    rust_files: &[(String, String)],
    rule_a_allow: &[&str],
    rule_b_allow: &[(&str, &str)],
    rule_c_allow: &[(&str, &str)],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut rust_nv_types: BTreeMap<String, String> = BTreeMap::new();
    let mut rule_c_seen: BTreeSet<(String, String)> = BTreeSet::new();

    type RustSummary = (std::sync::Arc<[String]>, std::sync::Arc<[(String, usize)]>);
    static RUST_ABI_MEMO: std::sync::LazyLock<crate::source::memo::ContentMemo<(), RustSummary>> =
        std::sync::LazyLock::new(crate::source::memo::ContentMemo::new);

    for (rel, raw) in rust_files {
        let has_repr = raw.contains("repr");
        let has_offset_of = raw.contains("offset_of");
        if !has_repr && !has_offset_of {
            continue;
        }
        let (repr_names, offset_targets) = RUST_ABI_MEMO.get_or_insert((), raw, || {
            let Ok(ast) = syn::parse_file(raw) else {
                return (std::sync::Arc::from([]), std::sync::Arc::from([]));
            };
            let mut names = BTreeMap::new();
            if has_repr {
                collect_rust_repr_nv_types("", &ast, &mut names);
            }
            let targets = if has_offset_of {
                extract_rust_offset_of_targets(&ast)
            } else {
                Vec::new()
            };
            (
                names.into_keys().collect::<Vec<_>>().into(),
                targets.into(),
            )
        });
        for name in repr_names.iter() {
            rust_nv_types.entry(name.clone()).or_insert_with(|| rel.clone());
        }
        if has_offset_of && !is_rule_c_excluded_rust_path(rel) {
            let mut reported_types = BTreeSet::new();
            for (ty, line) in offset_targets.iter() {
                rule_c_seen.insert((rel.clone(), ty.clone()));
                let allowed = rule_c_allow.iter().any(|&(r, t)| r == rel && t == ty);
                if !allowed && reported_types.insert(ty.clone()) {
                    violations.push(Violation::new(
                        rel,
                        *line,
                        line_at(raw, *line),
                        format!(
                            "Hand-locked `offset_of!({ty}, ...)` outside `packages/core/abi` ([INV:single-source-generated-abi]); move FFI structs to `packages/core/abi` with `#[derive(NvAbi)]` or `packages/modules/<cap>/src/spec.rs`"
                        ),
                    ));
                }
            }
        }
    }

    type CSummary = (std::sync::Arc<[Violation]>, std::sync::Arc<[(String, usize)]>);
    static C_ABI_MEMO: std::sync::LazyLock<
        crate::source::memo::ContentMemo<(bool, u64, usize), CSummary>,
    > = std::sync::LazyLock::new(crate::source::memo::ContentMemo::new);

    let mut rule_a_seen_legacy: BTreeSet<String> = BTreeSet::new();
    let mut rule_b_seen_legacy: BTreeSet<(String, String)> = BTreeSet::new();

    for (rel, raw, is_header) in c_files {
        let maybe_offsetof = raw.contains("offsetof") || raw.contains("OFFSETOF");
        let maybe_nv = *is_header && raw.contains("Nv");
        if !maybe_offsetof && !maybe_nv {
            continue;
        }
        let rb = rel.as_bytes();
        let key = (*is_header, nativeview_hash::xxh64(rb, 0), rb.len());
        let (a_hits, b_defs) = C_ABI_MEMO.get_or_insert(key, raw, || {
            let (text, tokens) = c_rules::lex_cpp(raw);
            let a = if maybe_offsetof {
                c_rules::scan_c_offsetof_asserts_tokens(rel, text, &tokens)
            } else {
                Vec::new()
            };
            let b = if maybe_nv {
                c_rules::extract_header_nv_definitions_tokens(text, &tokens)
            } else {
                Vec::new()
            };
            (a.into(), b.into())
        });

        // Rule A (all non-generated production C/C++/ObjC files).
        if !a_hits.is_empty() {
            if rule_a_allow.contains(&rel.as_str()) {
                rule_a_seen_legacy.insert(rel.clone());
            } else {
                violations.extend(a_hits.iter().cloned());
            }
        }

        // Rule B (headers only).
        if *is_header {
            for (name, line) in b_defs.iter() {
                if let Some(rust_rel) = rust_nv_types.get(name) {
                    let is_legacy = rule_b_allow.iter().any(|&(h, t)| h == rel && t == name);
                    if is_legacy {
                        rule_b_seen_legacy.insert((rel.clone(), name.clone()));
                    } else {
                        violations.push(Violation::new(
                            rel,
                            *line,
                            line_at(raw, *line),
                            format!(
                                "Hand-written C/C++ definition `{name}` duplicates Rust ABI type in `{rust_rel}` ([INV:single-source-generated-abi]); use `#[derive(NvAbi)]` in `packages/core/abi` or `spec/*.nv.rs` and `nv codegen abi`"
                            ),
                        ));
                    }
                }
            }
        }
    }

    for &file in rule_a_allow {
        if !rule_a_seen_legacy.contains(file) {
            violations.push(Violation::new(
                file,
                0,
                file,
                "Stale `RULE_A_LEGACY_FILES` entry in `single_source_abi_guard/baseline.rs`: delete it ([INV:single-source-generated-abi])",
            ));
        }
    }
    for &(hdr, ty) in rule_b_allow {
        if !rule_b_seen_legacy.contains(&(hdr.to_owned(), ty.to_owned())) {
            violations.push(Violation::new(
                hdr,
                0,
                ty,
                format!(
                    "Stale `RULE_B_LEGACY_MIRRORS` entry `({hdr}, {ty})` in `single_source_abi_guard/baseline.rs`: delete it ([INV:single-source-generated-abi])"
                ),
            ));
        }
    }
    for &(rs, ty) in rule_c_allow {
        if !rule_c_seen.contains(&(rs.to_owned(), ty.to_owned())) {
            violations.push(Violation::new(
                rs,
                0,
                ty,
                format!(
                    "Stale `RULE_C_ALLOWED_OFFSET_OF` entry `({rs}, {ty})` in `single_source_abi_guard/baseline.rs`: delete it ([INV:single-source-generated-abi])"
                ),
            ));
        }
    }

    violations
}

/// Runs all three `[INV:single-source-generated-abi]` rules across the live repository index
/// (both `packages/` and `hosts/`).
pub fn check_single_source_generated_abi(idx: &RepoIndex) -> Vec<Violation> {
    let rust_kinds = idx.rust_file_kinds();
    let mut c_files = Vec::new();
    let mut header_count = 0usize;
    for rel in idx.live_files(&["packages", "hosts"]) {
        if !is_non_generated_prod_c_source(rust_kinds, &rel) {
            continue;
        }
        let Some(raw) = idx.read_text(&rel) else {
            continue;
        };
        let is_hdr = is_non_generated_prod_header(rust_kinds, &rel);
        if is_hdr {
            header_count += 1;
        }
        c_files.push((rel, raw, is_hdr));
    }
    assert!(
        header_count > 0 && c_files.len() >= header_count,
        "[INV:single-source-generated-abi] scanner must visit production C/C++/ObjC files"
    );

    let mut rust_files = Vec::new();
    for root in ["packages", "hosts"] {
        for rel in idx.rs_files_under(root) {
            if is_self_invariant_file(&rel)
                || !idx.is_production_source(&rel)
            {
                continue;
            }
            if let Some(raw) = idx.read_text(&rel) {
                rust_files.push((rel, raw));
            }
        }
    }
    assert!(
        !rust_files.is_empty(),
        "[INV:single-source-generated-abi] scanner must visit production Rust files"
    );

    evaluate_single_source_abi(
        &c_files,
        &rust_files,
        RULE_A_LEGACY_FILES,
        RULE_B_LEGACY_MIRRORS,
        RULE_C_ALLOWED_OFFSET_OF,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repr_prefilter_handles_whitespace_before_paren() {
        let c_files = vec![(
            "packages/core/sample/include/sample.h".to_owned(),
            "typedef struct NvSpacedRepr { int x; } NvSpacedRepr;\n".to_owned(),
            true,
        )];
        let rust_files = vec![(
            "packages/core/sample/src/lib.rs".to_owned(),
            "#[repr (C)]\npub struct NvSpacedRepr { pub x: i32 }\n".to_owned(),
        )];
        let v = evaluate_single_source_abi(&c_files, &rust_files, &[], &[], &[]);
        assert_eq!(v.len(), 1, "whitespace in `#[repr (C)]` must still detect C mirror: {v:?}");
    }
}
