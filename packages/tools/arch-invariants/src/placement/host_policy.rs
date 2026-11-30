//! `[INV:host-policy-single-source]`, part (a): fingerprints of policy families that hosts
//! re-implement per language. A match outside the family's owner fails unless it is in
//! [`POLICY_FAMILY_BASELINE`], the snapshot of today's copies keyed on `(family, path, count)`:
//! a file with more matches than its row fails, one with fewer must lower the row, and a row
//! whose matches are gone fails as stale. Each slice that deletes a copy deletes its row.
//!
//! Scanned: production code of every language under `hosts/`, `packages/core/host-*`,
//! `packages/modules/` and `packages/backends/`, with comments and string / char literals blanked
//! by the shared [`crate::source_lexer`] (so a doc comment or a string naming a family never
//! matches, and a `'"'` cannot desynchronise the rest of a file).
//!
//! **Honest limit:** fingerprints are names. A copy written under a new name (`class
//! NvePictureStore` instead of `NveImageCache`) passes. The real fix is S2: `#[nve_policy]`
//! generates every shared constant and API symbol, and a check that every host reads every
//! manifest symbol turns "did not copy the name" into "uses the single source".

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;

use super::{count_violation, Slice};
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
    copy("image-cache", "hosts/apple-common/NveAppleImageCache.h", 1, Slice::S7),
    copy("image-cache", "hosts/apple-common/NveAppleImageCache.mm", 1, Slice::S7),
    copy("image-cache", "hosts/flutter-plugin/lib/src/scene_image_cache.dart", 1, Slice::S7),
    copy("image-cache", "hosts/qt-shell/NveQtImageCache.hpp", 1, Slice::S7),
    copy("image-cache", "hosts/swiftui-kit/Sources/NveSwiftUI/NveImageCache.swift", 1, Slice::S7),
    copy("image-cache", "hosts/swiftui-kit/Sources/NveSwiftUI/NveImageLru.swift", 1, Slice::S7),
    copy("image-cache", "packages/backends/skia/src/image_cache/lru.rs", 1, Slice::S7),
    copy("image-cache", "packages/core/host-android/src/main/java/dev/nve/android/NveBitmapCache.java", 1, Slice::S7),
    copy("close-request", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSurface.kt", 2, Slice::S5),
    copy("deep-link-queue", "packages/modules/linking/apple/Sources/NveLinkingApple/AppleLinkingHost.swift", 2, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/android/NveLinkingAndroid.cpp", 1, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/apple/NveLinkingApple.h", 1, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/gtk/NveLinkingGtk.hpp", 1, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/include/nve/linking/incoming_urls.hpp", 7, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/include/nve/linking/linking_validate.hpp", 6, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/qt/NveLinkingQt.hpp", 1, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/cxx/windows/NveLinkingWin.hpp", 1, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/dart/lib/src/dart_linking_host.dart", 3, Slice::S8),
    copy("deep-link-queue", "packages/modules/linking/web/src/lib.rs", 3, Slice::S8),
    copy("image-fit", "hosts/android-shell/android-app/src/dev/nve/android/NveViewStyle.java", 1, Slice::S7),
    copy("image-fit", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveScene.kt", 1, Slice::S7),
    copy("image-fit", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSceneCapture.kt", 1, Slice::S7),
    copy("image-fit", "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSurface.kt", 1, Slice::S7),
    copy("image-fit", "packages/core/host-android/src/main/java/dev/nve/android/NveBitmapCache.java", 1, Slice::S7),
];

/// Directory prefixes whose production code is scanned for host-copied policy.
pub const POLICY_SCAN_ROOTS: &[&str] = &["hosts/", "packages/core/host-", "packages/modules/", "packages/backends/"];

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

/// The shrink-only baseline check.
pub fn check_policy_families(
    families: &[PolicyFamily],
    baseline: &[FamilyCopy],
    sources: &[(String, String)],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut seen = BTreeSet::new();
    for ((family, rel), (count, line)) in family_matches(families, sources) {
        seen.insert((family, rel.clone()));
        let owner = families.iter().find(|f| f.family == family).map_or("", |f| f.owner);
        let copy_reason = || format!("hand copy of the `{family}` policy family: consume it from {owner} through a scene fact, Direct-FFI or generated #[nve_policy] constants");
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
    v
}
