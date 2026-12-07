//! Shrink-only monotonic ratchet allowlist for pre-existing duplicate enum match/assignment tables.
//!
//! - Any **new** duplicate enum match/assignment anywhere in the workspace fails `cargo test -p nativeview-arch-invariants` immediately.
//! - Any **stale** entry in `ALLOWLISTED_DUPLICATES` whose actual hit count drops below `expected_count` fails immediately,
//!   forcing the author who deduplicated it to shrink or delete the entry.
//! - Under `NV_STRICT_INVARIANTS=1b1d`, `allowlisted_violations` are also reported and enforced.

use std::collections::BTreeMap;

use crate::Violation;

use super::fingerprint::{DuplicateKind, MatchDuplicate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowlistedDuplicate {
    pub kind: DuplicateKind,
    pub file_a: &'static str,
    pub symbol_a: &'static str,
    pub file_b: &'static str,
    pub symbol_b: &'static str,
    pub enum_name: &'static str,
    pub expected_count: usize,
    pub tracking: &'static str,
    pub reason: &'static str,
}

impl AllowlistedDuplicate {
    fn sort_key(&self) -> (DuplicateKind, &str, &str, &str, &str, &str) {
        (
            self.kind,
            self.file_a,
            self.symbol_a,
            self.file_b,
            self.symbol_b,
            self.enum_name,
        )
    }
}

#[derive(Debug, Default)]
pub struct DuplicateMatchReport {
    /// New un-allowlisted duplicates AND stale/malformed allowlist entries (always enforced).
    pub active_violations: Vec<Violation>,
    /// Pre-existing allowlisted duplicates (reported/enforced under `Stage::Post1B1D`).
    pub allowlisted_violations: Vec<Violation>,
}

/// Strictly sorted shrink-only baseline of verified legacy duplicate enum match/assignment tables.
/// Now empty (0 entries): every pre-existing duplicate enum match table has been eliminated.
pub const ALLOWLISTED_DUPLICATES: &[AllowlistedDuplicate] = &[];

type PairKey<'a> = (DuplicateKind, &'a str, &'a str, &'a str, &'a str, &'a str);

pub fn evaluate_duplicates_with_ratchet(
    duplicates: &[MatchDuplicate],
    allowlist: &[AllowlistedDuplicate],
) -> DuplicateMatchReport {
    let mut report = DuplicateMatchReport::default();

    for w in allowlist.windows(2) {
        if w[0].sort_key() >= w[1].sort_key() {
            report.active_violations.push(Violation::new(
                "packages/tools/arch-invariants/src/ast_enums/baseline.rs",
                0,
                format!(
                    "{}::{} vs {}::{}",
                    w[1].file_a, w[1].symbol_a, w[1].file_b, w[1].symbol_b
                ),
                "ALLOWLISTED_DUPLICATES must remain strictly sorted with unique keys",
            ));
        }
    }

    let mut allowed_map: BTreeMap<PairKey<'_>, &AllowlistedDuplicate> = BTreeMap::new();
    for item in allowlist {
        if item.expected_count == 0 {
            report.active_violations.push(Violation::new(
                item.file_a,
                0,
                format!("{}::{}", item.file_a, item.symbol_a),
                "ALLOWLISTED_DUPLICATES entry has expected_count == 0; delete it",
            ));
            continue;
        }
        allowed_map.insert(item.sort_key(), item);
    }

    let mut seen_counts: BTreeMap<PairKey<'_>, usize> = BTreeMap::new();

    for dup in duplicates {
        let key: PairKey<'_> = (
            dup.kind,
            dup.file_a.as_str(),
            dup.symbol_a.as_str(),
            dup.file_b.as_str(),
            dup.symbol_b.as_str(),
            dup.enum_name.as_str(),
        );
        let violation = format_duplicate_violation(dup, allowed_map.get(&key).copied());

        if let Some(&allowed) = allowed_map.get(&key) {
            let count = seen_counts.entry(key).or_insert(0);
            *count += 1;
            if *count > allowed.expected_count {
                report.active_violations.push(Violation::new(
                    &dup.file_a,
                    dup.line_a,
                    &dup.snippet_a,
                    format!(
                        "Duplicate enum match count grew to {count} (allowlist ceiling {}): {}",
                        allowed.expected_count, violation.reason
                    ),
                ));
            } else {
                report.allowlisted_violations.push(violation);
            }
        } else {
            report.active_violations.push(violation);
        }
    }

    for item in allowlist {
        if item.expected_count == 0 {
            continue;
        }
        let key = item.sort_key();
        let actual = seen_counts.get(&key).copied().unwrap_or(0);
        if actual < item.expected_count {
            report.active_violations.push(Violation::new(
                item.file_a,
                0,
                format!(
                    "[{}] {}::{} <-> {}::{} (enum {}, actual={actual}, allowlist={})",
                    item.kind.label(),
                    item.file_a,
                    item.symbol_a,
                    item.file_b,
                    item.symbol_b,
                    item.enum_name,
                    item.expected_count
                ),
                "Stale ALLOWLISTED_DUPLICATES entry (duplicate was fixed or reduced) — lower `expected_count` or delete it from baseline.rs",
            ));
        }
    }

    report
}

fn format_duplicate_violation(
    dup: &MatchDuplicate,
    allowed: Option<&AllowlistedDuplicate>,
) -> Violation {
    let tag = allowed
        .map(|e| format!(" [allowlisted: {} — {}]", e.tracking, e.reason))
        .unwrap_or_default();
    let reason = match dup.kind {
        DuplicateKind::SameDirection => format!(
            "Duplicated enum match/assignment dispatch on `{}` ({} identical arms, {} distinct bodies) between `{}` ({}:{}) and `{}` ({}:{}) — extract one shared helper/table{tag}",
            dup.enum_name,
            dup.overlap_arms,
            dup.distinct_bodies,
            dup.symbol_a,
            dup.file_a,
            dup.line_a,
            dup.symbol_b,
            dup.file_b,
            dup.line_b,
        ),
        DuplicateKind::Mirrored => format!(
            "Duplicated bidirectional/mirrored enum mapping on `{}` ({} mirrored arms) between `{}` ({}:{}) and `{}` ({}:{}) — generate from one source of truth{tag}",
            dup.enum_name,
            dup.overlap_arms,
            dup.symbol_a,
            dup.file_a,
            dup.line_a,
            dup.symbol_b,
            dup.file_b,
            dup.line_b,
        ),
    };
    Violation::new(&dup.file_a, dup.line_a, &dup.snippet_a, reason)
}
