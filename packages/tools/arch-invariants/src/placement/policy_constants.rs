//! `[INV:host-policy-single-source]`, part (b): hand-copied policy constants in host languages.
//!
//! [`MANIFEST`] lists the policy values `nve codegen abi` already emits for every host (image
//! cache policy from `nve_abi::image`, the deep-link contract from `nve_linking::contract`); it
//! reads the Rust constants, so it never drifts. S2's `#[nve_policy]` generator replaces it with
//! the generated manifest. Over the comment- and string-stripped production code of every
//! non-Rust host language, a line is flagged when:
//!
//! 1. **value**: it holds a distinctive manifest value (not in [`COMMON_VALUES`]) and an
//!    identifier sharing a distinctive stem with that constant's name;
//! 2. **definition**: the name declared left of `=` / `:` shares >= 2 stems with a manifest name,
//!    among them every distinctive stem or at least 2, and the right side holds a literal other
//!    than `0` / `1` (a copy, drifted or not);
//! 3. **table**: it holds >= 3 distinct distinctive values of a manifest array.
//!
//! A line that reads the generated symbol shares its stems on the right side, so it never matches
//! as a definition. Each line reports its best-matching constant once. Accepted hits are central
//! [`POLICY_CONSTANT_EXCEPTIONS`] keyed on `(path, constant, count)` with reasons (and the slice
//! that deletes the copy, if any): more hits than the row fail, fewer must lower it. There is no
//! inline silencing.
//!
//! **Honest limit:** the stem match is name-based, so a copy under an unrelated name with a
//! common value passes. S2's `#[nve_policy]` manifest plus a check that every host reads every
//! manifest symbol is the real fix.

use std::collections::BTreeSet;

use nve_abi::image::{
    FAILED_DECODE_RETRY_MS, IMAGE_DECODE_BUCKETS, MAX_PENDING_DECODE_JOBS,
    SMALL_ICON_NATURAL_THRESHOLD_PX, SYNC_INLINE_DECODE_MAX_BYTES,
};
use nve_linking::contract::{MAX_PENDING_URLS, MAX_URL_BYTES};

use super::host_policy::scan_stripped_sources;
use super::{count_violation, identifier_words, why_violations, Slice};
use crate::source_files::code_ext;
use crate::{RepoIndex, Violation};

#[derive(Clone, Copy, Debug)]
pub enum PolicyValue {
    Int(u64),
    Table(&'static [u64]),
}

#[derive(Clone, Copy, Debug)]
pub struct PolicyConstant {
    /// The Rust source-of-truth name (`SCREAMING_SNAKE`).
    pub name: &'static str,
    pub value: PolicyValue,
}

const DECODE_BUCKETS: [u64; IMAGE_DECODE_BUCKETS.len()] = {
    let mut out = [0; IMAGE_DECODE_BUCKETS.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = IMAGE_DECODE_BUCKETS[i] as u64;
        i += 1;
    }
    out
};

/// The policy values every host gets from codegen.
pub const MANIFEST: &[PolicyConstant] = &[
    PolicyConstant { name: "IMAGE_DECODE_BUCKETS", value: PolicyValue::Table(&DECODE_BUCKETS) },
    PolicyConstant { name: "SMALL_ICON_NATURAL_THRESHOLD_PX", value: PolicyValue::Int(SMALL_ICON_NATURAL_THRESHOLD_PX as u64) },
    PolicyConstant { name: "SYNC_INLINE_DECODE_MAX_BYTES", value: PolicyValue::Int(SYNC_INLINE_DECODE_MAX_BYTES as u64) },
    PolicyConstant { name: "MAX_PENDING_DECODE_JOBS", value: PolicyValue::Int(MAX_PENDING_DECODE_JOBS as u64) },
    PolicyConstant { name: "FAILED_DECODE_RETRY_MS", value: PolicyValue::Int(FAILED_DECODE_RETRY_MS as u64) },
    PolicyConstant { name: "MAX_PENDING_URLS", value: PolicyValue::Int(MAX_PENDING_URLS as u64) },
    PolicyConstant { name: "MAX_URL_BYTES", value: PolicyValue::Int(MAX_URL_BYTES as u64) },
];

/// Values too common to identify a policy on their own.
pub const COMMON_VALUES: &[u64] = &[0, 1, 2, 4, 8, 16, 32, 64, 100, 255, 256, 1000, 1024];

/// Name stems that say nothing about which policy a constant belongs to.
pub const GENERIC_STEMS: &[&str] = &[
    "k", "max", "min", "ms", "byte", "px", "count", "size", "limit", "default", "num", "per", "total",
];

/// Host-language keywords and builtin types, never part of a constant's name (`inline` is a C++
/// keyword and a stem of `SYNC_INLINE_DECODE_MAX_BYTES`).
const KEYWORDS: &[&str] = &[
    "auto", "bool", "class", "const", "constexpr", "double", "final", "float", "fun", "func",
    "inline", "int", "internal", "let", "long", "private", "protected", "public", "readonly",
    "short", "size_t", "static", "struct", "uint32_t", "uint64_t", "unsigned", "val", "var",
];

/// A reviewed hit: an unrelated value that only looks like the policy (`retired_by: None`), or a
/// known copy the plan deletes in `retired_by`.
#[derive(Clone, Copy, Debug)]
pub struct PolicyConstantException {
    pub path: &'static str,
    /// The manifest constant it resembles.
    pub name: &'static str,
    /// Lines of `path` that resemble it.
    pub count: usize,
    pub retired_by: Option<Slice>,
    pub why: &'static str,
}

const fn copy(path: &'static str, name: &'static str, count: usize, slice: Slice, why: &'static str) -> PolicyConstantException {
    PolicyConstantException { path, name, count, retired_by: Some(slice), why }
}

pub const POLICY_CONSTANT_EXCEPTIONS: &[PolicyConstantException] = &[
    copy("packages/core/host-cxx/include/nve/host/urls.hpp", "MAX_URL_BYTES", 1, Slice::S8, "openable_link hand-copies the 8 KiB deep-link URL cap"),
    PolicyConstantException {
        path: "packages/core/host-java/src/main/java/dev/nve/host/ImageSource.java",
        name: "MAX_URL_BYTES",
        count: 1,
        retired_by: None,
        why: "256 KiB cap on image source URLs (data URIs), unrelated to the deep-link cap",
    },
    copy("packages/modules/linking/apple/Sources/NveLinkingApple/AppleLinkingHost.swift", "MAX_PENDING_URLS", 1, Slice::S8, "Swift deep-link queue copy; S8 moves the queue behind the Rust inbound C ABI"),
    copy("packages/modules/linking/apple/Sources/NveLinkingApple/AppleLinkingHost.swift", "MAX_URL_BYTES", 1, Slice::S8, "Swift deep-link validator copy; S8 moves it behind the Rust inbound C ABI"),
    copy("packages/modules/linking/cxx/include/nve/linking/linking_validate.hpp", "MAX_PENDING_URLS", 1, Slice::S8, "C++ deep-link queue copy; S8 moves the queue behind the Rust inbound C ABI"),
    copy("packages/modules/linking/cxx/include/nve/linking/linking_validate.hpp", "MAX_URL_BYTES", 1, Slice::S8, "C++ deep-link validator copy; S8 moves it behind the Rust inbound C ABI"),
    copy("packages/modules/linking/dart/lib/src/dart_linking_host.dart", "MAX_PENDING_URLS", 1, Slice::S8, "Dart queue copy; S8 keeps it only for Flutter web, which cannot FFI"),
    copy("packages/modules/linking/dart/lib/src/dart_linking_host.dart", "MAX_URL_BYTES", 1, Slice::S8, "Dart validator copy; S8 keeps it only for Flutter web, which cannot FFI"),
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

fn distinctive(stems: &BTreeSet<String>) -> BTreeSet<String> {
    stems.iter().filter(|s| !GENERIC_STEMS.contains(&s.as_str())).cloned().collect()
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
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let lit: String = line[start..i].chars().filter(|&ch| ch != '_').collect();
            let digits: String = lit.chars().take_while(char::is_ascii_digit).collect();
            let hex = lit.strip_prefix("0x").or_else(|| lit.strip_prefix("0X"));
            let value = match hex {
                Some(h) => u64::from_str_radix(&h.chars().take_while(char::is_ascii_hexdigit).collect::<String>(), 16).ok(),
                None => digits.parse().ok(),
            };
            ints.extend(value);
        } else {
            i += 1;
        }
    }
    (idents, ints)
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
/// of the name or at least 2 of them.
fn name_match(ident_stems: &BTreeSet<String>, all: &BTreeSet<String>, dist: &BTreeSet<String>) -> usize {
    let shared = ident_stems.intersection(all).count();
    let shared_dist = ident_stems.intersection(dist).count();
    if shared >= 2 && shared_dist >= dist.len().min(2) { shared } else { 0 }
}

/// `(manifest name, line)` of every suspected copy in one stripped file, best match per line.
pub fn constant_hits(manifest: &[PolicyConstant], stripped: &str) -> Vec<(&'static str, usize)> {
    let named: Vec<(&PolicyConstant, BTreeSet<String>, BTreeSet<String>)> = manifest
        .iter()
        .map(|c| {
            let all = stems(c.name);
            let dist = distinctive(&all);
            (c, all, dist)
        })
        .collect();
    let mut hits = Vec::new();
    for (n, line) in stripped.lines().enumerate() {
        let (idents, ints) = lex_line(line);
        if ints.is_empty() {
            continue;
        }
        let line_stems: BTreeSet<String> = idents.iter().flat_map(|id| stems(id)).collect();
        let decl = definition(line).and_then(|(name, rhs)| {
            let (rhs_idents, rhs_ints) = lex_line(rhs);
            let has_policy_literal = rhs_ints.iter().any(|&v| v > 1);
            let rhs_stems: BTreeSet<String> = rhs_idents.iter().flat_map(|id| stems(id)).collect();
            has_policy_literal.then(|| (stems(name), rhs_stems))
        });
        let mut best: Option<(&'static str, usize)> = None;
        for (c, all, dist) in &named {
            let value_score = match c.value {
                PolicyValue::Int(v) => usize::from(!COMMON_VALUES.contains(&v) && ints.contains(&v) && !line_stems.is_disjoint(dist)),
                PolicyValue::Table(t) => {
                    let distinct: BTreeSet<_> = ints.iter().filter(|v| t.contains(v) && !COMMON_VALUES.contains(v)).collect();
                    usize::from(distinct.len() >= 3)
                }
            };
            let definition_score = decl.as_ref().map_or(0, |(name_stems, rhs_stems)| {
                if rhs_stems.is_disjoint(dist) { name_match(name_stems, all, dist) } else { 0 }
            });
            let score = value_score.max(definition_score);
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
    scan_stripped_sources(idx, &["hosts/", "packages/core/host-", "packages/modules/"], |rel| code_ext(rel) != Some("rs"))
}

/// Every unexcepted hit fails; an excepted `(path, constant)` must hit exactly its row's count;
/// every unused or unjustified exception fails.
pub fn check_policy_constants(
    manifest: &[PolicyConstant],
    exceptions: &[PolicyConstantException],
    sources: &[(String, String)],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut used = BTreeSet::new();
    for (rel, text) in sources {
        let reason = |name: &str| format!("hand-copied policy constant resembling `{name}`: read the generated constant instead");
        let mut counts: Vec<(usize, usize)> = Vec::new();
        for (name, line) in constant_hits(manifest, text) {
            if let Some(i) = exceptions.iter().position(|e| e.path == rel && e.name == name) {
                match counts.iter_mut().find(|(j, _)| *j == i) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((i, 1)),
                }
                continue;
            }
            v.push(Violation::new(rel, line, crate::line_at(text, line), reason(name)));
        }
        for (i, n) in counts {
            used.insert(i);
            let e = &exceptions[i];
            v.extend(count_violation(rel, e.name, n, e.count, "POLICY_CONSTANT_EXCEPTIONS", || reason(e.name)));
        }
    }
    for (i, e) in exceptions.iter().enumerate() {
        v.extend(why_violations(e.path, e.name, e.why, None));
        if !used.contains(&i) {
            v.push(Violation::new(e.path, 0, e.name, "stale POLICY_CONSTANT_EXCEPTIONS entry: delete it"));
        }
    }
    v
}
