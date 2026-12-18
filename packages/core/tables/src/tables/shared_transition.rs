//! `SharedTransition` sparse table (`nv.shared_transition`) plus deterministic, CSS-ident-safe,
//! document-unique `view-transition-name` derivation shared across SSR, live Web DOM, router
//! `Hero`, and native iOS 18+ / Android zoom transitions.

use core::fmt::Write as _;

use nativeview_abi::hash::HashSet;
use nativeview_abi::xxh64;
use nativeview_store::{NvTable, Str, WordEnum};

/// Shared-element transition presentation mode (`nv.shared_transition.mode`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SharedTransitionMode {
    /// Use platform-native shared-element / zoom transitions when supported by the host
    /// (Web CSS View Transitions, iOS 18+ UIKit/SwiftUI zoom, Android Views/Compose shared-element
    /// + predictive back), falling back automatically to the cross-platform spring solver elsewhere.
    #[default]
    Native = 0,
    /// Always use the engine's cross-platform spring shared-element solver; disable native OS zoom
    /// presentation and CSS `view-transition-name` emission.
    CrossPlatform = 1,
}

/// Role of a node participating in a shared-element transition (`nv.shared_transition.role`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SharedTransitionRole {
    /// Shared-element participant (thumbnail or detail hero element; emits `view-transition-name`
    /// on Web and marks the source/target geometry on native hosts).
    #[default]
    Element = 0,
    /// Presented destination container whose entry/dismiss zooms from the matching `tag` source
    /// element on native hosts (iOS 18+ `UIViewController.preferredTransition = .zoom` / SwiftUI
    /// `.navigationTransition(.zoom)` and Android Views/Compose shared-element + predictive back).
    ZoomDestination = 1,
}

/// Cross-platform shared-element transition descriptor (`nv.shared_transition`).
///
/// Sparse: only nodes participating in a shared-element or native zoom transition allocate a row.
#[derive(NvTable)]
#[nv_table(name = "nv.shared_transition", storage = "sparse", flags = "publish")]
pub struct SharedTransition {
    /// Author shared-element identifier matching source and destination nodes across routes or documents.
    #[effect(paint)]
    pub tag: Str,
    /// Native-by-default vs cross-platform opt-out transition presentation mode.
    #[effect(paint)]
    pub mode: SharedTransitionMode,
    /// Whether this node is an individual shared element or a zoom-presented destination container.
    #[effect(paint)]
    pub role: SharedTransitionRole,
}

const _: () = assert!(SharedTransition::DESC.words() == 3);

/// Prefix applied to every derived CSS `view-transition-name` `<custom-ident>`.
///
/// Starting with `nv-vt-` guarantees the identifier can never collide with CSS-wide keywords
/// (`none`, `auto`, `initial`, `inherit`, `unset`, `revert`, `revert-layer`, `match-element`),
/// custom property syntax (`--*`), or leading digits.
pub const VIEW_TRANSITION_NAME_PREFIX: &str = "nv-vt-";

const MAX_CLEAN_TAG_LEN: usize = 48;
const MAX_SLUG_LEN: usize = 24;

#[inline]
fn is_clean_ident_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_CLEAN_TAG_LEN
        && !tag.contains("--")
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Derives a deterministic, CSS `<custom-ident>`-safe `view-transition-name` from an author
/// shared-element `tag`.
///
/// Returns `None` when `tag` is empty or whitespace-only.
///
/// Encoding is collision-free across arbitrary UTF-8 inputs:
/// - Clean ASCII tags (`1..=48` bytes of `[A-Za-z0-9_-]` without `"--"`) emit `nv-vt-{tag}`.
/// - Any other tag emits `nv-vt-{slug}--{xxh64:016x}` (or `nv-vt-h--{xxh64:016x}` when no ASCII
///   alphanumeric characters remain), using `"--"` as a separator that clean tags never contain.
pub fn derive_view_transition_name(tag: &str) -> Option<String> {
    if tag.trim().is_empty() {
        return None;
    }
    if is_clean_ident_tag(tag) {
        let mut out = String::with_capacity(VIEW_TRANSITION_NAME_PREFIX.len() + tag.len());
        out.push_str(VIEW_TRANSITION_NAME_PREFIX);
        out.push_str(tag);
        return Some(out);
    }

    let mut slug = String::with_capacity(MAX_SLUG_LEN);
    let mut prev_dash = true;
    for b in tag.bytes() {
        if slug.len() >= MAX_SLUG_LEN {
            break;
        }
        if b.is_ascii_alphanumeric() {
            slug.push(b.to_ascii_lowercase() as char);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }

    let hash = xxh64(tag.as_bytes(), 0);
    let mut out = String::with_capacity(VIEW_TRANSITION_NAME_PREFIX.len() + slug.len() + 20);
    out.push_str(VIEW_TRANSITION_NAME_PREFIX);
    if slug.is_empty() {
        out.push('h');
    } else {
        out.push_str(&slug);
    }
    let _ = write!(&mut out, "--{hash:016x}");
    Some(out)
}

/// Per-document uniqueness registry ensuring no two rendered nodes ever share the same CSS
/// `view-transition-name` (duplicate names abort cross-document View Transitions in browsers).
///
/// The first occurrence of a tag receives its canonical [`derive_view_transition_name`] value;
/// subsequent occurrences in the same document receive deterministic `--dup2`, `--dup3`, ...
/// suffixes that cannot collide with clean tags (no `"--"`) or hashed tags (`[0-9a-f]{16}`).
#[derive(Debug, Default, Clone)]
pub struct ViewTransitionNameScope {
    seen: HashSet<String>,
}

impl ViewTransitionNameScope {
    /// Creates an empty per-document `view-transition-name` scope.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all tracked names for reuse on a fresh render pass.
    #[inline]
    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// Allocates a CSS-ident-safe, document-unique `view-transition-name` for `tag`.
    pub fn allocate(&mut self, tag: &str) -> Option<String> {
        let base = derive_view_transition_name(tag)?;
        if self.seen.insert(base.clone()) {
            return Some(base);
        }
        let mut n = 2u32;
        loop {
            let mut candidate = String::with_capacity(base.len() + 12);
            candidate.push_str(&base);
            let _ = write!(&mut candidate, "--dup{n}");
            if self.seen.insert(candidate.clone()) {
                return Some(candidate);
            }
            n = n.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_valid_css_view_transition_ident(s: &str) -> bool {
        if s.is_empty()
            || matches!(
                s,
                "none" | "auto" | "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "match-element"
            )
            || s.starts_with("--")
            || s.as_bytes()[0].is_ascii_digit()
        {
            return false;
        }
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }

    #[test]
    fn clean_tags_derive_readable_deterministic_idents() {
        assert_eq!(derive_view_transition_name("cover").as_deref(), Some("nv-vt-cover"));
        assert_eq!(
            derive_view_transition_name("Issue_42-hero").as_deref(),
            Some("nv-vt-Issue_42-hero")
        );
        // Case sensitivity preserved.
        assert_ne!(
            derive_view_transition_name("Cover"),
            derive_view_transition_name("cover")
        );
        // Reserved CSS keywords remain safe because of the `nv-vt-` prefix.
        for kw in ["none", "auto", "initial", "inherit", "root", "match-element", "123"] {
            let name = derive_view_transition_name(kw).unwrap();
            assert!(is_valid_css_view_transition_ident(&name), "invalid ident: {name}");
        }
        assert_eq!(derive_view_transition_name(""), None);
        assert_eq!(derive_view_transition_name("   \t\n "), None);
    }

    #[test]
    fn unsafe_and_unicode_tags_hash_without_collisions() {
        let a = derive_view_transition_name("photo/42").unwrap();
        let b = derive_view_transition_name("photo-42").unwrap();
        let c = derive_view_transition_name("photo 42").unwrap();
        let d = derive_view_transition_name("photo--42").unwrap();
        let emoji = derive_view_transition_name("🚀✨").unwrap();
        let long = derive_view_transition_name(&"a".repeat(80)).unwrap();

        for name in [&a, &b, &c, &d, &emoji, &long] {
            assert!(is_valid_css_view_transition_ident(name), "invalid ident: {name}");
        }
        assert_eq!(b, "nv-vt-photo-42");
        assert!(a.starts_with("nv-vt-photo-42--"));
        assert!(emoji.starts_with("nv-vt-h--"));
        let unique: HashSet<&String> = [&a, &b, &c, &d, &emoji, &long].into_iter().collect();
        assert_eq!(unique.len(), 6);
    }

    #[test]
    fn scope_enforces_document_uniqueness_for_duplicates() {
        let mut scope = ViewTransitionNameScope::new();
        let first = scope.allocate("cover").unwrap();
        let second = scope.allocate("cover").unwrap();
        let third = scope.allocate("cover").unwrap();
        let dup_named_tag = scope.allocate("cover--dup2").unwrap();

        assert_eq!(first, "nv-vt-cover");
        assert_eq!(second, "nv-vt-cover--dup2");
        assert_eq!(third, "nv-vt-cover--dup3");
        // Tag containing `--` hashes so it can never collide with a disambiguated duplicate.
        assert_ne!(dup_named_tag, second);
        assert!(is_valid_css_view_transition_ident(&dup_named_tag));
    }
}
