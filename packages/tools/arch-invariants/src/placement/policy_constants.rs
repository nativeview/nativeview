//! `[INV:host-policy-single-source]`, part (b): hand-copied policy constants in host languages.
//!
//! The manifest is every constant of the registered `nv_policy!` families (`nativeview_abi::policy`,
//! registered in `nativeview_xtask::policy_registry::POLICIES`, the families `nv codegen abi` renders), so
//! it never drifts from what hosts get generated. Over the comment- and string-stripped
//! production code of every non-Rust host language, a line is flagged when:
//!
//! 1. **value**: it holds a distinctive manifest value (not in [`COMMON_VALUES`]), or its square
//!    (a squared-distance slop), and identifiers sharing every distinctive stem of that
//!    constant's name, or at least 2 of them (one shared word such as the `pointer` of
//!    `pointerLeave = 10` or the variable `s` never makes a copy of `MAX_ACTIVE_POINTERS` /
//!    `MIN_FLING_DP_S`);
//! 2. **definition**: the name declared left of `=` / `:` shares >= 2 stems with a manifest name,
//!    among them every distinctive stem or at least 2, and the right side holds a literal other
//!    than `0` / `1` (a copy, drifted or not);
//! 3. **table**: it holds >= 3 distinct distinctive values of a manifest array.
//!
//! A line that reads the generated symbol shares its stems on the right side, so it never matches
//! as a definition. Each line reports its best-matching constant once. Every hit fails immediately
//! at zero tolerance (there is no inline silencing).
//!
//! **Honest limit:** the stem match is name-based, so a copy under an unrelated name with a
//! common value passes, and strings are blanked before the scan, so a copied list of names is not
//! seen here. [`super::policy_reads`] closes both for the listed consumers: each must read every
//! generated symbol of its policy.

use std::collections::BTreeSet;

use nativeview_abi::policy::{Policy, PolicyConstant, PolicyHome, PolicyValue};

use super::host_policy::{scan_stripped_sources, POLICY_SCAN_ROOTS};
use super::identifier_words;
use crate::source_files::code_ext;
use crate::{RepoIndex, Violation};

/// Values too common to identify a policy on their own.
pub const COMMON_VALUES: &[u64] = &[0, 1, 2, 4, 8, 16, 32, 64, 100, 255, 256, 1000, 1024];

/// Name stems that say nothing about which policy a constant belongs to.
pub const GENERIC_STEMS: &[&str] = &[
    "k", "max", "min", "ms", "byte", "px", "count", "size", "limit", "default", "num", "per",
    "total", "flag",
];

/// Host-language keywords and builtin types, never part of a constant's name (`inline` is a C++
/// keyword and a stem of `SYNC_INLINE_DECODE_MAX_BYTES`).
const KEYWORDS: &[&str] = &[
    "auto", "bool", "class", "const", "constexpr", "double", "final", "float", "fun", "func",
    "inline", "int", "internal", "let", "long", "private", "protected", "public", "readonly",
    "short", "size_t", "static", "struct", "uint32_t", "uint64_t", "unsigned", "val", "var",
];

fn stem(word: &str) -> String {
    match word.strip_suffix('s') {
        Some(s) if s.len() >= 3 => s.to_string(),
        _ => word.to_string(),
    }
}

fn stems(ident: &str) -> BTreeSet<String> {
    identifier_words(ident).iter().map(|w| stem(w)).collect()
}

/// The stems that identify a policy: the non-generic ones.
fn distinctive(stems: &BTreeSet<String>) -> BTreeSet<String> {
    stems.iter().filter(|s| !GENERIC_STEMS.contains(&s.as_str())).cloned().collect()
}

/// Whether `ident_stems` cover every distinctive stem of a name, or at least 2 of them, and
/// include at least one property stem outside the policy's own family name (so `nv::date_picker`
/// plus an unrelated `6` never matches `DATE_PICKER_CORNER_RADIUS_PX`).
fn covers_distinctive(
    ident_stems: &BTreeSet<String>,
    dist: &BTreeSet<String>,
    prop_dist: &BTreeSet<String>,
) -> bool {
    let prop_ok = prop_dist.is_empty() || !ident_stems.is_disjoint(prop_dist);
    prop_ok && ident_stems.intersection(dist).count() >= dist.len().clamp(1, 2)
}

/// Identifiers and integer literals of a stripped code line.
fn lex_line(line: &str) -> (Vec<&str>, Vec<u64>) {
    let (mut idents, mut ints) = (Vec::new(), Vec::new());
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if !KEYWORDS.contains(&&line[start..i]) {
                idents.push(&line[start..i]);
            }
        } else if c.is_ascii_digit() {
            let preceded_by_dot = i > 0 && b[i - 1] == b'.';
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if preceded_by_dot {
                // Fractional digits of a float literal (e.g. `0.6f`) are not integer literals.
                continue;
            }
            let lit: String = line[start..i].chars().filter(|&ch| ch != '_').collect();
            let digits: String = lit.chars().take_while(char::is_ascii_digit).collect();
            let hex = lit.strip_prefix("0x").or_else(|| lit.strip_prefix("0X"));
            let value = match hex {
                Some(h) => u64::from_str_radix(&h.chars().take_while(char::is_ascii_hexdigit).collect::<String>(), 16).ok(),
                None => digits.parse().ok(),
            };
            ints.extend(value.filter(|&v| !is_alignment_idiom(line, start, i, v)));
        } else {
            i += 1;
        }
    }
    (idents, ints)
}

/// Whether the literal `value` at `line[start..end]` is the low-bit mask of a power-of-two
/// alignment rather than a quantity: the operand of a bitwise `& 3` / `& 0xFF` (not `&&`), or the
/// `+ 3) / 4` of a round-up division. A word-padding idiom such as `(len + 3) / 4` or
/// `(bytes.length & 3) != 0` never copies a policy whose value happens to be `3`.
fn is_alignment_idiom(line: &str, start: usize, end: usize, value: u64) -> bool {
    let Some(unit) = value.checked_add(1).filter(|u| u.is_power_of_two() && *u >= 2) else {
        return false;
    };
    let before = line[..start].trim_end();
    let masked = before.ends_with('&') && !before.ends_with("&&");
    let after = line[end..].trim_start();
    let rounded = before.ends_with('+')
        && after.strip_prefix(')').map(str::trim_start).and_then(|a| a.strip_prefix('/')).is_some_and(|a| {
            let a = a.trim_start();
            let digits: String = a.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().is_ok_and(|d| d == unit)
        });
    masked || rounded
}

/// A declaration split at its first plain `=` or `:` into (declared name, right side).
fn definition(line: &str) -> Option<(&str, &str)> {
    let b = line.as_bytes();
    let at = (0..b.len()).find(|&i| {
        let prev = i.checked_sub(1).map(|p| b[p]);
        let next = b.get(i + 1).copied();
        let assign = b[i] == b'='
            && !matches!(prev, Some(b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'|' | b'&' | b'^'))
            && !matches!(next, Some(b'=' | b'>'));
        let colon = b[i] == b':' && prev != Some(b':') && next != Some(b':');
        assign || colon
    })?;
    let name = lex_line(&line[..at]).0.last().copied()?;
    Some((name, &line[at + 1..]))
}

/// How strongly `ident` names the constant: shared stems, when it covers every distinctive stem
/// of the name or at least 2 of them (and matches `max`/`min` for `MAX_*`/`MIN_*` or
/// `<FAMILY>_MAX_*`/`<FAMILY>_MIN_*` bound constants, so a plain field default like
/// `font_weight = 400` or `wbTemperatureK = 5500.0` does not match a min/max bound constant).
fn name_match(
    ident_stems: &BTreeSet<String>,
    all: &BTreeSet<String>,
    dist: &BTreeSet<String>,
    prop_dist: &BTreeSet<String>,
) -> usize {
    if all.contains("max") && !ident_stems.contains("max") {
        return 0;
    }
    if all.contains("min") && !ident_stems.contains("min") {
        return 0;
    }
    if !prop_dist.is_empty() && ident_stems.is_disjoint(prop_dist) {
        return 0;
    }
    let shared = ident_stems.intersection(all).count();
    let shared_dist = ident_stems.intersection(dist).count();
    if shared >= 2 && shared_dist >= dist.len().min(2) { shared } else { 0 }
}

/// Split a comma-separated multi-declarator line (e.g. `const int a = 6, b = 7;`) into its
/// individual `name = value` clauses so unrelated sibling declarators do not cross-contaminate
/// scalar value matches and later declarators are still checked as definitions. Returns `[line]`
/// for single declarations, expressions, and tables.
fn multi_decl_clauses(line: &str) -> Vec<&str> {
    let b = line.as_bytes();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut parts = Vec::new();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if parts.is_empty() {
        return vec![line];
    }
    parts.push(&line[start..]);
    let decl_count = parts.iter().filter(|p| definition(p).is_some()).count();
    if decl_count >= 2 && decl_count == parts.len() {
        parts
    } else {
        vec![line]
    }
}

/// Length of the longest common subsequence of non-common elements between `haystack` and `table`
/// (with distinct values so repeated elements cannot inflate the count).
fn ordered_table_overlap(haystack: &[u64], table: &[u64]) -> usize {
    let mut best = 0usize;
    let mut dp = vec![0usize; table.len() + 1];
    let mut prev = vec![0usize; table.len() + 1];
    let mut seen = BTreeSet::new();
    for &h in haystack {
        if COMMON_VALUES.contains(&h) || !seen.insert(h) {
            continue;
        }
        prev.copy_from_slice(&dp);
        for (j, &t) in table.iter().enumerate() {
            dp[j + 1] = if h == t { prev[j] + 1 } else { dp[j].max(prev[j + 1]) };
            best = best.max(dp[j + 1]);
        }
    }
    best
}

struct DeclClause {
    stems: BTreeSet<String>,
    ints: Vec<u64>,
    rhs_ints: Vec<u64>,
    decl: Option<(BTreeSet<String>, BTreeSet<String>, bool)>,
}

/// Whether `rel` is architecturally allowed to depend on `policy` (and therefore could hand-copy
/// its constants instead of importing the generated header).
///
/// `PolicyHome::Core` policies apply everywhere under [`POLICY_SCAN_ROOTS`]. `PolicyHome::Module(m)`
/// policies apply inside `packages/modules/<m>/`, any declared consumer prefix, `packages/packs/`,
/// and `hosts/` — never inside `packages/core/`, `packages/backends/`, or unrelated sibling modules
/// (which are forbidden from importing `packages/modules/<m>`).
fn policy_applies_to_path(policy: &Policy, rel: &str) -> bool {
    match policy.home {
        PolicyHome::Core => true,
        PolicyHome::Module(module) => {
            rel.starts_with(&format!("packages/modules/{module}/"))
                || rel.starts_with("packages/packs/")
                || rel.starts_with("hosts/")
                || policy.consumers.iter().any(|c| rel.starts_with(c.path))
        }
    }
}

/// `(manifest name, line)` of every suspected copy in one stripped file, best match per line.
pub fn constant_hits(policies: &[&Policy], stripped: &str) -> Vec<(&'static str, usize)> {
    constant_hits_impl(policies, None, stripped)
}

struct NamedConstant<'a> {
    constant: &'a PolicyConstant,
    all: BTreeSet<String>,
    dist: BTreeSet<String>,
    prop_dist: BTreeSet<String>,
}

fn constant_hits_impl(policies: &[&Policy], rel: Option<&str>, stripped: &str) -> Vec<(&'static str, usize)> {
    let named: Vec<NamedConstant<'_>> = policies
        .iter()
        .filter(|p| rel.is_none_or(|path| policy_applies_to_path(p, path)))
        .flat_map(|p| {
            let fam = stems(p.family);
            p.constants.iter().map(move |constant| {
                let all = stems(constant.name);
                let dist = distinctive(&all);
                let prop_dist: BTreeSet<String> = dist.difference(&fam).cloned().collect();
                NamedConstant { constant, all, dist, prop_dist }
            })
        })
        .collect();
    let mut hits = Vec::new();
    for (n, line) in stripped.lines().enumerate() {
        let (_line_idents, line_ints) = lex_line(line);
        if line_ints.is_empty() {
            continue;
        }
        let clauses: Vec<DeclClause> = multi_decl_clauses(line)
            .into_iter()
            .map(|seg| {
                let (idents, ints) = lex_line(seg);
                let seg_stems: BTreeSet<String> = idents.iter().flat_map(|id| stems(id)).collect();
                let mut rhs_ints_out = None;
                let decl = definition(seg).and_then(|(name, rhs)| {
                    let (rhs_idents, rhs_ints) = lex_line(rhs);
                    let has_policy_literal = rhs_ints.iter().any(|&v| v > 1);
                    let rhs_is_table = rhs_ints.len() >= 2 || rhs.contains('[') || rhs.contains('{');
                    // A bitwise/runtime expression reading a local variable (`styleWord & 0xFFFF`,
                    // `w10 & 0xFFFF`) is unpacking data, not defining a hand-copied constant.
                    let rhs_is_runtime_bitmask = !rhs_idents.is_empty() && (rhs.contains('&') || rhs.contains(">>") || rhs.contains("<<"));
                    let rhs_stems: BTreeSet<String> =
                        rhs_idents.iter().flat_map(|id| stems(id)).collect();
                    rhs_ints_out = Some(rhs_ints);
                    (has_policy_literal && !rhs_is_runtime_bitmask)
                        .then(|| (stems(name), rhs_stems, rhs_is_table))
                });
                let rhs_ints = rhs_ints_out.unwrap_or_else(|| ints.clone());
                DeclClause { stems: seg_stems, ints, rhs_ints, decl }
            })
            .collect();
        let mut best: Option<(&'static str, usize)> = None;
        for nc in &named {
            let c = nc.constant;
            let (all, dist, prop_dist) = (&nc.all, &nc.dist, &nc.prop_dist);
            let score = match c.value {
                PolicyValue::Int { value: v, .. } => clauses
                    .iter()
                    .map(|cl| {
                        let value_score = usize::from(
                            !COMMON_VALUES.contains(&v)
                                && (cl.ints.contains(&v)
                                    || v.checked_mul(v).is_some_and(|sq| {
                                        !COMMON_VALUES.contains(&sq) && cl.ints.contains(&sq)
                                    }))
                                && covers_distinctive(&cl.stems, dist, prop_dist),
                        );
                        let definition_score =
                            cl.decl.as_ref().map_or(0, |(name_stems, rhs_stems, _)| {
                                if rhs_stems.is_disjoint(dist) {
                                    name_match(name_stems, all, dist, prop_dist)
                                } else {
                                    0
                                }
                            });
                        value_score.max(definition_score)
                    })
                    .max()
                    .unwrap_or(0),
                PolicyValue::Table { values: t, .. } => {
                    let value_score = usize::from(
                        clauses.iter().any(|cl| ordered_table_overlap(&cl.rhs_ints, t) >= 3),
                    );
                    let definition_score = clauses
                        .iter()
                        .filter_map(|cl| cl.decl.as_ref())
                        .map(|(name_stems, rhs_stems, rhs_is_table)| {
                            if *rhs_is_table && rhs_stems.is_disjoint(dist) {
                                name_match(name_stems, all, dist, prop_dist)
                            } else {
                                0
                            }
                        })
                        .max()
                        .unwrap_or(0);
                    value_score.max(definition_score)
                }
                PolicyValue::Strings(_) => 0,
            };
            if score > 0 && best.is_none_or(|(_, s)| score > s) {
                best = Some((c.name, score));
            }
        }
        hits.extend(best.map(|(name, _)| (name, n + 1)));
    }
    hits
}

/// Stripped production sources of the non-Rust host languages.
pub fn scan_host_language_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    scan_stripped_sources(idx, POLICY_SCAN_ROOTS, |rel| code_ext(rel) != Some("rs"))
}

/// Zero-tolerance check: every suspected hand-copied policy constant fails immediately.
pub fn check_policy_constants(
    policies: &[&Policy],
    sources: &[(String, String)],
) -> Vec<Violation> {
    let mut v = Vec::new();
    for (rel, text) in sources {
        for (name, line) in constant_hits_impl(policies, Some(rel), text) {
            v.push(Violation::at(
                rel,
                text,
                line,
                format!("hand-copied policy constant resembling `{name}`: read the generated constant instead"),
            ));
        }
    }
    v
}
