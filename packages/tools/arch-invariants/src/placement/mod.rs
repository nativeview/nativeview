//! Placement guards (backend slimming, `docs/design/archive/backend-slimming.md` §4): deny-by-default
//! rules that keep capability logic out of `packages/backends/*` and hand-copied policy out of the
//! native hosts.
//!
//! - [`backend_allowlist`] guards `[INV:backend-submodule-allowlist]` over [`backend_tree`]
//! - [`capability_names`] guards `[INV:backend-no-capability-names]`
//! - [`loc_ratchet`] guards `[INV:backend-prod-loc-ratchet]` and `[INV:host-prod-loc-ratchet]`
//! - [`host_policy`], [`policy_constants`] and [`policy_reads`] guard
//!   `[INV:host-policy-single-source]`
//! - [`generated_outputs`] guards `[INV:core-generated-core-only]`
//! - [`growth`] makes every table above shrink-only against `origin/main`
//!
//! Every check is a pure function over its inputs plus a `scan_*` that reads a directory tree, so
//! the mutation tests feed synthetic (and temp-dir fixture) trees through the same code. The tables
//! start as a snapshot (ratchet mode); each slice of the plan deletes the entries it retires in the
//! same commit.

pub mod backend_allowlist;
pub mod backend_tree;
pub mod capability_names;
pub mod generated_outputs;
pub mod growth;
pub mod host_policy;
pub mod live;
pub mod loc_ratchet;
pub mod module_leaves;
pub mod policy_constants;
pub mod policy_reads;

use crate::Violation;

/// A slice of the backend-slimming plan (§5) that retires a snapshot entry (used by synthetic
/// placement mutation tests now that all live migration baselines are locked empty).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slice {
    S1,
    S7,
}

/// Parent of every backend crate; each directory in it is a backend (none is implicit).
pub const BACKENDS_DIR: &str = "packages/backends";

/// `packages/backends/<krate>/src/`.
pub fn backend_src(krate: &str) -> String {
    format!("{BACKENDS_DIR}/{krate}/src/")
}

/// Minimum length of every `why` justification in the placement tables.
pub const MIN_WHY_CHARS: usize = 24;

/// A `why` shorter than [`MIN_WHY_CHARS`], or (with `banned`) naming a capability token: a
/// rendering / glue reason that names a capability is a capability smuggled into a backend.
pub fn why_violations(at: &str, name: &str, why: &str, banned: Option<&[Vec<String>]>) -> Vec<Violation> {
    let mut v = Vec::new();
    if why.trim().chars().count() < MIN_WHY_CHARS {
        v.push(Violation::new(at, 0, name, format!("`why` must justify the entry in >= {MIN_WHY_CHARS} characters")));
    }
    if let Some(token) = banned.and_then(|tokens| matching_token(tokens, why)) {
        v.push(Violation::new(at, 0, why, format!("`why` names capability token `{token}`: capability code belongs in packages/modules")));
    }
    v
}

/// A counted `(path, key)` row whose live count differs: more is a new copy or name, fewer must
/// lower the row so it cannot come back.
pub fn count_violation(rel: &str, key: &str, count: usize, baseline: usize, table: &str, grew: impl Fn() -> String) -> Option<Violation> {
    let snippet = format!("{key}: {count} matches, baseline {baseline}");
    if count > baseline {
        Some(Violation::new(rel, 0, snippet, grew()))
    } else if count < baseline {
        Some(Violation::new(rel, 0, snippet, format!("fewer matches than the {table} row: lower its count to {count}")))
    } else {
        None
    }
}

/// The first longest (most specific) token whose words appear consecutively in `name`'s words.
pub fn matching_token(tokens: &[Vec<String>], name: &str) -> Option<String> {
    let words = identifier_words(name);
    let mut best: Option<&Vec<String>> = None;
    for t in tokens {
        if words.windows(t.len()).any(|w| w == t.as_slice()) && best.is_none_or(|b| t.len() > b.len()) {
            best = Some(t);
        }
    }
    best.map(|t| t.join("_"))
}

/// Lowercase words of an identifier or path component: splits `snake_case`, `kebab-case`,
/// `CamelCase`, acronym runs (`SVGPath` → `svg`, `path`) and digit runs (`cache2` → `cache`, `2`).
pub fn identifier_words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            flush_word(&mut cur, &mut words);
            continue;
        }
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let case_boundary = c.is_ascii_uppercase()
            && prev.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()))
            });
        let digit_boundary = prev.is_some_and(|p| p.is_ascii_alphanumeric() && p.is_ascii_digit() != c.is_ascii_digit());
        let boundary = case_boundary || digit_boundary;
        if boundary {
            flush_word(&mut cur, &mut words);
        }
        cur.push(c.to_ascii_lowercase());
    }
    flush_word(&mut cur, &mut words);
    words
}

fn flush_word(cur: &mut String, words: &mut Vec<String>) {
    if !cur.is_empty() {
        words.push(std::mem::take(cur));
    }
}
