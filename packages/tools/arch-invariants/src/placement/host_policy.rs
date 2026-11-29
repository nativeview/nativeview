//! `[INV:host-policy-single-source]`, part (a): fingerprints of policy families that hosts
//! re-implement per language. A match outside the family's owner fails unless it is in
//! [`POLICY_FAMILY_BASELINE`], the snapshot of today's copies, which may only shrink: each slice
//! that deletes a copy deletes its row, and a row whose match is gone fails as stale.
//!
//! Scanned: production code of every language under `hosts/`, `packages/core/host-*`,
//! `packages/modules/` and `packages/backends/`, with comments and string literals blanked by
//! [`strip_comments_and_strings`] (so a doc comment naming a family never matches).

use std::collections::BTreeSet;

use regex::Regex;

use super::Slice;
use crate::source_files::is_production_source;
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
        family: "image-cache",
        owner: "packages/core/resources/",
        pattern: r"\b(class|struct)\s+\w*(ImageCache|BitmapCache|ImageLru)\b",
    },
    PolicyFamily {
        family: "close-request",
        owner: "packages/core/runtime/",
        pattern: r"\b(handleEscapeKey|handleBackOrEscape|BackHandler|OnBackPressedCallback)\b|keyCode\s*==\s*53\b",
    },
    PolicyFamily {
        family: "deep-link-queue",
        owner: "packages/modules/linking/src/",
        pattern: r"\b(PendingUrl\w*|IncomingUrls)\b",
    },
    PolicyFamily {
        family: "image-fit",
        owner: "packages/core/layout/",
        pattern: r"(?i)\bobjectFit\b|\bImageFit\s*\.\s*(cover|contain)\b",
    },
];

/// A known copy of a family, retired by `slice`.
#[derive(Clone, Copy, Debug)]
pub struct FamilyCopy {
    pub family: &'static str,
    pub path: &'static str,
    pub slice: Slice,
}

const fn copy(family: &'static str, path: &'static str, slice: Slice) -> FamilyCopy {
    FamilyCopy { family, path, slice }
}

/// Today's copies. May only shrink.
pub const POLICY_FAMILY_BASELINE: &[FamilyCopy] = &[
    copy("image-cache", "hosts/apple-common/NveAppleImageCache.h", Slice::S7),
    copy("image-cache", "hosts/apple-common/NveAppleImageCache.mm", Slice::S7),
    copy("image-cache", "hosts/flutter-plugin/lib/src/scene_image_cache.dart", Slice::S7),
    copy("image-cache", "hosts/qt-shell/NveQtImageCache.hpp", Slice::S7),
    copy("image-cache", "hosts/swiftui-kit/Sources/NveSwiftUI/NveImageCache.swift", Slice::S7),
    copy("image-cache", "hosts/swiftui-kit/Sources/NveSwiftUI/NveImageLru.swift", Slice::S7),
    copy("image-cache", "packages/backends/skia/src/image_cache/lru.rs", Slice::S7),
    copy("image-cache", "packages/core/host-android/src/main/java/dev/nve/android/NveBitmapCache.java", Slice::S7),
    copy("close-request", "hosts/android-shell/android-app/src/dev/nve/android/NveMainActivity.java", Slice::S5),
    copy("close-request", "hosts/android-shell/android-app/src/dev/nve/android/NveOverlayLayer.java", Slice::S5),
    copy("close-request", "hosts/android-shell/android-app/src/dev/nve/android/NveSceneRenderer.java", Slice::S5),
    copy("close-request", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSurface.kt", Slice::S5),
    copy("close-request", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSurfaceController.kt", Slice::S5),
    copy("deep-link-queue", "packages/modules/linking/apple/Sources/NveLinkingApple/AppleLinkingHost.swift", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/android/NveLinkingAndroid.cpp", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/apple/NveLinkingApple.h", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/gtk/NveLinkingGtk.hpp", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/include/nve/linking/incoming_urls.hpp", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/include/nve/linking/linking_validate.hpp", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/qt/NveLinkingQt.hpp", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/windows/NveLinkingWin.hpp", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/dart/lib/src/dart_linking_host.dart", Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/web/src/lib.rs", Slice::S8),
    copy("image-fit", "hosts/android-shell/android-app/src/dev/nve/android/NveViewStyle.java", Slice::S7),
    copy("image-fit", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveScene.kt", Slice::S7),
    copy("image-fit", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSurface.kt", Slice::S7),
    copy("image-fit", "packages/core/host-android/src/main/java/dev/nve/android/NveBitmapCache.java", Slice::S7),
];

/// Directory prefixes whose production code is scanned for host-copied policy.
pub const POLICY_SCAN_ROOTS: &[&str] = &["hosts/", "packages/core/host-", "packages/modules/", "packages/backends/"];

/// Blanks comments and string / char literals (newlines kept, so line numbers survive).
/// `'` opens a literal everywhere but Rust, where it also starts lifetimes.
pub fn strip_comments_and_strings(rel: &str, text: &str) -> String {
    let quote_chars: &[u8] = if rel.ends_with(".rs") { b"\"`" } else { b"\"'`" };
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, c: u8| out.push(if c == b'\n' { b'\n' } else { b' ' });
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            out.extend_from_slice(b"  ");
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                blank(&mut out, b[i]);
                i += 1;
            }
            let end = (i + 2).min(b.len());
            out.resize(out.len() + (end - i), b' ');
            i = end;
        } else if quote_chars.contains(&c) {
            out.push(b' ');
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' && i + 1 < b.len() {
                    blank(&mut out, b[i]);
                    i += 1;
                }
                blank(&mut out, b[i]);
                i += 1;
            }
            if i < b.len() {
                out.push(b' ');
                i += 1;
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// `(repository-relative path, stripped text)` of every scanned production file.
pub fn scan_policy_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    idx.tracked
        .iter()
        .filter(|rel| POLICY_SCAN_ROOTS.iter().any(|r| rel.starts_with(r)) && is_production_source(rel))
        .filter_map(|rel| Some((rel.clone(), strip_comments_and_strings(rel, &idx.read_text(rel)?))))
        .collect()
}

/// `(family, path, first matching line)` for every family match outside its owner.
pub fn family_matches(families: &[PolicyFamily], sources: &[(String, String)]) -> Vec<(&'static str, String, usize)> {
    let mut out = Vec::new();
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
            if let Some(m) = re.find(text) {
                let line = text[..m.start()].matches('\n').count() + 1;
                out.push((fam.family, rel.clone(), line));
            }
        }
    }
    out
}

/// The shrink-only baseline check.
pub fn check_policy_families(
    families: &[PolicyFamily],
    baseline: &[FamilyCopy],
    sources: &[(String, String)],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut seen = BTreeSet::new();
    for (family, rel, line) in family_matches(families, sources) {
        let known = baseline.iter().any(|c| c.family == family && c.path == rel);
        seen.insert((family, rel.clone()));
        if !known {
            let owner = families.iter().find(|f| f.family == family).map_or("", |f| f.owner);
            v.push(Violation::new(
                &rel,
                line,
                "",
                format!("hand copy of the `{family}` policy family: consume it from {owner} through a scene fact, Direct-FFI or generated #[nve_policy] constants"),
            ));
        }
    }
    for c in baseline {
        if !seen.contains(&(c.family, c.path.to_string())) {
            v.push(Violation::new(c.path, 0, c.family, "stale POLICY_FAMILY_BASELINE row: the copy is gone, delete the row"));
        }
    }
    v
}
