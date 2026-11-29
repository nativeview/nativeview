//! Placement guards (backend slimming, `docs/design/backend-slimming.md` §4): deny-by-default
//! rules that keep capability logic out of `packages/backends/*` and hand-copied policy out of the
//! native hosts.
//!
//! - [`backend_allowlist`] guards `[INV:backend-submodule-allowlist]`
//! - [`capability_names`] guards `[INV:backend-no-capability-names]`
//! - [`loc_ratchet`] guards `[INV:backend-prod-loc-ratchet]` and `[INV:host-prod-loc-ratchet]`
//! - [`host_policy`] and [`policy_constants`] guard `[INV:host-policy-single-source]`
//!
//! Every check is a pure function over its inputs plus a `scan_*` that reads the live repository,
//! so the mutation tests feed synthetic trees through the same code. The tables start as a snapshot
//! (ratchet mode); each slice of the plan deletes the entries it retires in the same commit.

pub mod backend_allowlist;
pub mod capability_names;
pub mod host_policy;
pub mod loc_ratchet;
pub mod policy_constants;

/// A slice of the backend-slimming plan (§5) that retires a snapshot entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slice {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
    S7,
    S8,
    S9,
    S10,
    S11,
    S12,
    S13,
}

/// A crate under `packages/backends/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Backend {
    Headless,
    Skia,
    Web,
}

impl Backend {
    pub const ALL: [Self; 3] = [Self::Headless, Self::Skia, Self::Web];

    /// Directory name under `packages/backends/`.
    pub const fn dir(self) -> &'static str {
        match self {
            Self::Headless => "headless",
            Self::Skia => "skia",
            Self::Web => "web",
        }
    }

    /// `packages/backends/<dir>/src/`.
    pub fn src_prefix(self) -> String {
        format!("packages/backends/{}/src/", self.dir())
    }

    pub fn from_dir(dir: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.dir() == dir)
    }
}

/// Minimum length of every `why` justification in the placement tables.
pub const MIN_WHY_CHARS: usize = 24;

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
