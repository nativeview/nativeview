//! `[INV:host-policy-single-source]`, part (a): fingerprints of policy families that hosts
//! re-implement per language. A match outside the family's owner fails unless it is in
//! [`POLICY_FAMILY_BASELINE`], the snapshot of today's copies keyed on `(family, path, count)`:
//! a file with more matches than its row fails, one with fewer must lower the row, and a row
//! whose matches are gone fails as stale. Each slice that deletes a copy deletes its row.
//!
//! Scanned: production code of every language under `hosts/`, `packages/core/host-*`,
//! `packages/modules/`, `packages/backends/`, and `packages/packs/`, with comments and string /
//! char literals blanked by the shared [`crate::source_lexer`] (so a doc comment or a string
//! naming a family never matches, and a `'"'` cannot desynchronise the rest of a file).
//!
//! **Honest limit:** fingerprints are names. A copy written under a new name (`class
//! NvPictureStore` instead of `NvImageCache`) passes. [`super::policy_reads`] closes that for
//! generated constants: every listed consumer must read every `nv_policy!` symbol.

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;

use super::{count_violation, why_violations, Slice};
use crate::source_lexer::{strip_path, Strip};
use crate::{RepoIndex, Violation};

/// One re-implemented policy family and the single place it belongs.
#[derive(Clone, Copy, Debug)]
pub struct PolicyFamily {
    pub family: &'static str,
    /// Path prefix of the one implementation (may not exist yet: the plan creates it).
    pub owner: &'static str,
    pub pattern: &'static str,
}

pub const POLICY_FAMILIES: &[PolicyFamily] = &[
    PolicyFamily {
        family: "deep-link-queue",
        owner: "packages/modules/linking/src/",
        pattern: r"\b(PendingUrl\w*|IncomingUrls)\b",
    },
];

/// A known copy of a family: `count` matches in `path`, retired by `slice`.
#[derive(Clone, Copy, Debug)]
pub struct FamilyCopy {
    pub family: &'static str,
    pub path: &'static str,
    pub count: usize,
    pub slice: Slice,
}

const fn copy(family: &'static str, path: &'static str, count: usize, slice: Slice) -> FamilyCopy {
    FamilyCopy { family, path, count, slice }
}

/// Today's copies. May only shrink.
pub const POLICY_FAMILY_BASELINE: &[FamilyCopy] = &[
    copy("deep-link-queue", "packages/modules/linking/android/jni/Core.cpp", 1, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/apple/Sources/NativeViewLinkingApple/Host.swift", 2, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/include/nv/linking/incoming_urls.hpp", 4, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/include/nv/linking/validate.hpp", 2, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/dart/lib/src/host.dart", 1, Slice::S8),
];

/// Non-FFI runtime targets (e.g. Flutter Web / `dart2js`) allowed to keep a vector-checked copy
/// of a policy family (`docs/design/backend-slimming.md` §7 Q2). Every target must contain zero
/// FFI imports and pair with a tracked test file exercising its generated contract vectors.
#[derive(Clone, Copy, Debug)]
pub struct NoFfiTarget {
    pub family: &'static str,
    pub path: &'static str,
    pub vector_test: &'static str,
    pub vectors_ref: &'static str,
    pub why: &'static str,
}

/// Approved non-FFI vector-checked policy targets (shrink-only via `growth::RATCHET_TABLES`).
pub const NO_FFI_TARGETS: &[NoFfiTarget] = &[
    NoFfiTarget {
        family: "deep-link-queue",
        path: "packages/modules/linking/dart/lib/src/adapter.dart",
        vector_test: "packages/modules/linking/dart/test/web_test.dart",
        vectors_ref: "linking_contract_vectors.generated.dart",
        why: "Flutter Web and dart2js cannot link dart:ffi; verified against generated linking contract vectors",
    },
];

/// Directory prefixes whose production code is scanned for host-copied policy.
pub const POLICY_SCAN_ROOTS: &[&str] = &[
    "hosts/",
    "packages/core/host-",
    "packages/modules/",
    "packages/backends/",
    "packages/packs/",
];

/// `(repository-relative path, code with comments and literals blanked)` of every production
/// file under `roots`.
pub fn scan_stripped_sources(idx: &RepoIndex, roots: &[&str], keep: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    idx.tracked
        .iter()
        .filter(|rel| roots.iter().any(|r| rel.starts_with(r)) && keep(rel) && idx.is_production_source(rel))
        .filter_map(|rel| Some((rel.clone(), strip_path(rel, &idx.read_text(rel)?, Strip::CommentsAndStrings)?)))
        .collect()
}

/// Every scanned production file of [`POLICY_SCAN_ROOTS`].
pub fn scan_policy_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    scan_stripped_sources(idx, POLICY_SCAN_ROOTS, |_| true)
}

/// `(family, path) → (match count, first matching line)` for every family match outside its owner.
pub fn family_matches(families: &[PolicyFamily], sources: &[(String, String)]) -> BTreeMap<(&'static str, String), (usize, usize)> {
    let mut out = BTreeMap::new();
    for fam in families {
        let re = Regex::new(fam.pattern).unwrap_or_else(|e| {
            #[expect(clippy::panic, reason = "POLICY_FAMILIES patterns are static")]
            {
                panic!("POLICY_FAMILIES `{}`: {e}", fam.family)
            }
        });
        for (rel, text) in sources {
            if rel.starts_with(fam.owner) {
                continue;
            }
            let mut matches = re.find_iter(text);
            if let Some(first) = matches.next() {
                let line = text[..first.start()].matches('\n').count() + 1;
                out.insert((fam.family, rel.clone()), (1 + matches.count(), line));
            }
        }
    }
    out
}

/// The shrink-only baseline check, allowing reviewed [`NO_FFI_TARGETS`] vector-checked copies.
pub fn check_policy_families(
    families: &[PolicyFamily],
    baseline: &[FamilyCopy],
    no_ffi: &[NoFfiTarget],
    sources: &[(String, String)],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut seen = BTreeSet::new();
    for ((family, rel), (count, line)) in family_matches(families, sources) {
        seen.insert((family, rel.clone()));
        if no_ffi.iter().any(|t| t.family == family && t.path == rel) {
            continue;
        }
        let owner = families.iter().find(|f| f.family == family).map_or("", |f| f.owner);
        let copy_reason = || format!("hand copy of the `{family}` policy family: consume it from {owner} through a scene fact, Direct-FFI or generated nv_policy! constants");
        match baseline.iter().find(|c| c.family == family && c.path == rel) {
            None => v.push(Violation::new(&rel, line, "", copy_reason())),
            Some(c) => v.extend(count_violation(&rel, family, count, c.count, "POLICY_FAMILY_BASELINE", copy_reason)),
        }
    }
    for c in baseline {
        if !seen.contains(&(c.family, c.path.to_string())) {
            v.push(Violation::new(c.path, 0, c.family, "stale POLICY_FAMILY_BASELINE row: the copy is gone, delete the row"));
        }
    }
    for t in no_ffi {
        if !seen.contains(&(t.family, t.path.to_string())) {
            v.push(Violation::new(t.path, 0, t.family, "stale NO_FFI_TARGETS row: the copy is gone, delete the row"));
        }
    }
    v
}

/// Validates every [`NoFfiTarget`] entry: long enough `why`, genuinely FFI-free source file, and a
/// tracked contract-vector conformance test referencing `vectors_ref`.
pub fn validate_no_ffi_targets(idx: &RepoIndex, no_ffi: &[NoFfiTarget]) -> Vec<Violation> {
    let mut v = Vec::new();
    for t in no_ffi {
        v.extend(why_violations(t.path, t.family, t.why, None));
        match idx.read_text(t.path) {
            None => v.push(Violation::new(t.path, 0, t.family, "NO_FFI_TARGETS path does not exist")),
            Some(src) => {
                if src.contains("'dart:ffi'")
                    || src.contains("\"dart:ffi\"")
                    || src.contains("package:nativeview_host/ffi.dart")
                {
                    v.push(Violation::new(
                        t.path,
                        0,
                        t.family,
                        "NO_FFI_TARGETS file must be strictly FFI-free (no `dart:ffi` or `nativeview_host/ffi.dart` imports)",
                    ));
                }
            }
        }
        match idx.read_text(t.vector_test) {
            None => v.push(Violation::new(
                t.vector_test,
                0,
                t.family,
                "NO_FFI_TARGETS requires a tracked contract-vector test file",
            )),
            Some(test_src) => {
                if !test_src.contains(t.vectors_ref) {
                    v.push(Violation::new(
                        t.vector_test,
                        0,
                        t.vectors_ref,
                        "NO_FFI_TARGETS vector test must import and execute the generated contract vectors",
                    ));
                }
            }
        }
    }
    v
}
