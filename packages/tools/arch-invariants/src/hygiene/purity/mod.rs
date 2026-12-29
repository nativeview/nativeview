//! Track 1B-1d staged debt scanners and permanent Track 1B-1e codegen guards:
//! - `#[derive(NvTable)]` field hygiene (`#[bits(N)]`, magic sentinel defaults, split bool sentinels)
//! - Hand-rolled `Unset` enum variants, manual `SET_*` masks, Tier-1 `encode_bytes`/`decode_bytes`
//! - Platform purity (`packages/core/*` zero CSS/HTML formatters & zero `motion`/`MotionClock`)
//! - Banned 4-letter format acronyms
//! - Dart-web / TypeScript 53-bit integer safety & legacy codegen path bans (always enforced)

mod tables;
#[cfg(test)]
mod tests;

pub use tables::scan_table_and_codec_hygiene;

use syn::visit::{self, Visit};

use crate::codegen_53bit;
use crate::{
    is_binary_ext, is_cfg_test_attr, is_self_invariant_file, line_at,
    RepoIndex, Violation, DOC_EXCLUDES,
};

/// Retired legacy 4-letter format acronyms enforced at hard zero-tolerance (`0` occurrences).
const RETIRED_ZERO_TOLERANCE_ACRONYMS: &[&str] = &[
    "NVT1", "NVD1", "NVC1", "NV_RELOC", "NVRELOC", "NV_MET1", "NVH1", "NVW1", "NK1", "NV01",
    "NWS1", "NVN1", "NVS2", "NVNP", "NVNC", "NVK2", "NKCM", "NVWS1", "NVB1", "NVP1",
];

const BANNED_CORE_CSS_FN_PREFIXES: &[&str] = &[
    "write_css",
    "as_css",
    "as_html",
    "to_css_keyword",
    "write_html",
    "format_css",
    "parse_box_shadow",
];

const LEGACY_CODEGEN_PATHS: &[&str] = &[
    "packages/core/codegen/src/schema/wire.rs",
    "packages/core/codegen/src/schema/reloc",
    "packages/core/codegen/src/frontend/hybrid_rust",
    "packages/core/codegen/src/schema/scene_abi.rs",
    "packages/core/codegen/src/schema/hybrid/core_abi.rs",
    "packages/core/codegen/src/targets/hash",
];

/// Scans `packages/core/*` for CSS/HTML formatters/parsers (belonging in `nativeview-backend-web`) and
/// stateful `motion`/`MotionClock` references (belonging in `packages/modules/motion/`).
pub fn scan_platform_purity(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    if !rel.starts_with("packages/core/") || is_cfg_test_attr(&ast.attrs) {
        return;
    }
    if rel.contains("motion") {
        out.push(Violation::new(
            rel,
            1,
            rel,
            "Stateful runtime engine `motion` must live in standalone `packages/modules/motion/`, never in core crates",
        ));
    }

    struct PurityScan<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }

    impl PurityScan<'_> {
        fn check_fn_name(&mut self, ident: &syn::Ident) {
            let name = ident.to_string();
            if BANNED_CORE_CSS_FN_PREFIXES.iter().any(|p| name.starts_with(p)) {
                let ln = ident.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    "Web CSS/HTML formatters/parsers belong in `nativeview-backend-web`, never `packages/core/*`",
                ));
            }
        }
    }

    impl<'ast> Visit<'ast> for PurityScan<'_> {
        fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            if node.ident == "motion" {
                let ln = node.ident.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    "Stateful runtime engine `motion` must live in standalone `packages/modules/motion/`, never in core crates",
                ));
            }
            visit::visit_item_mod(self, node);
        }

        fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            self.check_fn_name(&node.sig.ident);
            visit::visit_item_fn(self, node);
        }

        fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            self.check_fn_name(&node.sig.ident);
            visit::visit_impl_item_fn(self, node);
        }

        fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
            if is_cfg_test_attr(&node.attrs) {
                return;
            }
            self.check_fn_name(&node.sig.ident);
            visit::visit_trait_item_fn(self, node);
        }

        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_impl(self, node);
            }
        }

        fn visit_ident(&mut self, i: &'ast syn::Ident) {
            if i == "MotionClock" {
                let ln = i.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    line_at(self.raw, ln),
                    "Stateful runtime engine `motion` must live in standalone `packages/modules/motion/`, never in core crates",
                ));
            }
        }
    }

    PurityScan {
        rel,
        raw,
        out,
    }
    .visit_file(ast);
}

fn contains_any_ascii_ci(haystack: &str, needles: &[&str]) -> bool {
    let bytes = haystack.as_bytes();
    needles.iter().any(|needle| {
        let nb = needle.as_bytes();
        !nb.is_empty()
            && bytes.len() >= nb.len()
            && bytes.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
    })
}

fn scan_acronyms_with_prefilter(rel: &str, text: &str, list: &[&str]) -> Vec<Violation> {
    if !contains_any_ascii_ci(text, list) {
        return Vec::new();
    }
    let mut out = Vec::new();
    scan_acronyms_in_list(rel, text, list, &mut out);
    out
}

fn check_acronym_list(idx: &RepoIndex, list: &[&str]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for rel in &idx.tracked {
        if is_binary_ext(rel)
            || rel == "Cargo.lock"
            || DOC_EXCLUDES.contains(&rel.as_str())
            || is_self_invariant_file(rel)
        {
            continue;
        }
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        scanned += 1;
        let hits = crate::source::memo::memo_file_scan(
            "retired_zero_tolerance_acronyms",
            rel,
            &content,
            |r, text| scan_acronyms_with_prefilter(r, text, list),
        );
        violations.extend(hits.iter().cloned());
    }
    assert!(scanned > 0, "banned acronym scanner must scan > 0 tracked files");
    violations
}

fn scan_acronyms_in_list(rel: &str, content: &str, list: &[&str], out: &mut Vec<Violation>) {
    for (idx, line) in content.lines().enumerate() {
        for &acr in list {
            if line_contains_ident(line, acr) {
                out.push(Violation::new(
                    rel,
                    idx + 1,
                    line,
                    format!("Banned legacy 4-letter format acronym `{acr}`; use clear self-documenting names"),
                ));
            }
        }
    }
}

/// Scans all tracked non-binary text files outside `DOC_EXCLUDES` for zero-tolerance retired acronyms.
pub fn check_retired_zero_tolerance_acronyms(idx: &RepoIndex) -> Vec<Violation> {
    check_acronym_list(idx, RETIRED_ZERO_TOLERANCE_ACRONYMS)
}

pub fn scan_retired_acronyms_str(rel: &str, content: &str, out: &mut Vec<Violation>) {
    out.extend(scan_acronyms_with_prefilter(
        rel,
        content,
        RETIRED_ZERO_TOLERANCE_ACRONYMS,
    ));
}

/// Scans `packages/core/codegen/src/targets` for Dart-web 53-bit `const int 0x...` safety and
/// bans legacy codegen paths (`targets/**/*wire.rs`, `targets/**/reloc*`, `targets/**/*core_abi.rs`,
/// `targets/**/scene_abi.rs`, `targets/hash`, `schema/wire.rs`, `schema/reloc`,
/// `schema/hybrid/core_abi.rs`, `frontend/hybrid_rust`, `schema/scene_abi.rs`).
pub fn check_codegen_hygiene_and_dart_53bit(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;

    for rel in idx.rs_files_under("packages/core/codegen/src/targets") {
        if idx.is_test_tooling(&rel) {
            continue;
        }
        let Some(src) = idx.read_text(&rel) else {
            continue;
        };
        scanned += 1;
        if rel.contains("/dart/") || rel.ends_with("/dart.rs") {
            codegen_53bit::scan_dart_53bit_safety(&rel, &src, &mut violations);
        }
        if rel.contains("/typescript/") || rel.ends_with("/typescript.rs") {
            codegen_53bit::scan_ts_53bit_safety(&rel, &src, &mut violations);
        }
        let file = rel.rsplit('/').next().unwrap_or("");
        if file.ends_with("wire.rs")
            || file.starts_with("reloc")
            || file.ends_with("core_abi.rs")
            || file == "scene_abi.rs"
        {
            violations.push(Violation::new(
                &rel,
                1,
                &rel,
                "Legacy codegen target (`*wire.rs` / `reloc*` / `*core_abi.rs` / `scene_abi.rs`) must stay deleted: host ABI data is rendered from `templates/` by `src/abi`",
            ));
        }
    }
    assert!(scanned > 0, "codegen hygiene scanner must scan > 0 target files");

    for &legacy_path in LEGACY_CODEGEN_PATHS {
        if idx.exists(legacy_path) {
            violations.push(Violation::new(
                legacy_path,
                1,
                legacy_path,
                "Legacy codegen schema/frontend path must be deleted post-1B-1e",
            ));
        }
    }
    violations
}

fn line_contains_ident(line: &str, ident: &str) -> bool {
    let bytes = line.as_bytes();
    let nb = ident.as_bytes();
    if nb.is_empty() || bytes.len() < nb.len() {
        return false;
    }
    for abs in 0..=bytes.len() - nb.len() {
        let slice = &bytes[abs..abs + nb.len()];
        if !slice.eq_ignore_ascii_case(nb) {
            continue;
        }
        let first = slice[0];
        let last = slice[nb.len() - 1];
        let before_ok = abs == 0
            || !bytes[abs - 1].is_ascii_alphanumeric()
            || (bytes[abs - 1].is_ascii_lowercase() && first.is_ascii_uppercase());
        let after = abs + nb.len();
        let after_ok = after == bytes.len()
            || !bytes[after].is_ascii_alphanumeric()
            || ((last.is_ascii_lowercase() || last.is_ascii_digit())
                && bytes[after].is_ascii_uppercase());
        if before_ok && after_ok {
            return true;
        }
    }
    false
}
