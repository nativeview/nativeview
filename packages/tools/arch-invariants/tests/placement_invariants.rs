//! Placement guards of the backend-slimming plan (`docs/design/backend-slimming.md` §4): the live
//! repository passes each one, and a mutation test per guard proves it fails on the drift it
//! exists to stop.

use std::collections::{BTreeMap, BTreeSet};

use nve_arch_invariants::placement::backend_allowlist::{
    check_backend_submodules, scan_backend_tree, BackendTree, BACKEND_SUBMODULES, PENDING_CEILING,
};
use nve_arch_invariants::placement::capability_names::{
    capability_tokens, check_capability_names, file_hits, module_dirs, scan_backend_name_hits,
    CAPABILITY_NAME_EXCEPTIONS,
};
use nve_arch_invariants::placement::host_policy::{
    check_policy_families, scan_policy_sources, strip_comments_and_strings, POLICY_FAMILIES,
    POLICY_FAMILY_BASELINE,
};
use nve_arch_invariants::placement::loc_ratchet::{
    backend_units, check_loc_ceilings, host_units, measure_units, BACKEND_PROD_LOC, HOST_PROD_LOC,
    LOC_SLACK,
};
use nve_arch_invariants::placement::policy_constants::{
    check_policy_constants, constant_hits, scan_host_language_sources, MANIFEST,
    POLICY_CONSTANT_EXCEPTIONS,
};
use nve_arch_invariants::placement::{identifier_words, Backend};
use nve_arch_invariants::source_files::{is_production_source, production_loc};
use nve_arch_invariants::{assert_no_violations, repo_index, Violation};

fn live_tree() -> BackendTree {
    scan_backend_tree(&repo_index().root)
}

fn live_tokens() -> Vec<Vec<String>> {
    capability_tokens(&module_dirs(&repo_index().root))
}

fn reasons(v: &[Violation]) -> Vec<String> {
    v.iter().map(|v| format!("{}: {}", v.path, v.reason)).collect()
}

/// [INV:backend-submodule-allowlist] every top-level backend `src/` entry is allowlisted with a
/// kind and a >= 24-character reason; unknown and stale entries fail; Pending count is ratcheted.
#[test]
fn backend_submodules_are_allowlisted() {
    let v = check_backend_submodules(BACKEND_SUBMODULES, &live_tree(), PENDING_CEILING);
    assert_no_violations("[INV:backend-submodule-allowlist]", &v);
}

/// [INV:backend-submodule-allowlist] mutation: a new `image_cache2.rs`, an undeclared test file, a
/// vanished path and a raised Pending count each fail.
#[test]
fn backend_allowlist_rejects_drift() {
    let mut tree = live_tree();
    tree.entries.insert((Backend::Skia, "image_cache2.rs".into()));
    let v = check_backend_submodules(BACKEND_SUBMODULES, &tree, PENDING_CEILING);
    assert!(
        v.iter().any(|v| v.path.ends_with("skia/src/image_cache2.rs") && v.reason.contains("unknown backend submodule")),
        "[INV:backend-submodule-allowlist] a dummy image_cache2.rs must fail: {:?}",
        reasons(&v)
    );

    let mut tree = live_tree();
    tree.entries.insert((Backend::Web, "orphan_tests.rs".into()));
    let v = check_backend_submodules(BACKEND_SUBMODULES, &tree, PENDING_CEILING);
    assert!(v.iter().any(|v| v.reason.contains("not declared as a `#[cfg(test)] mod`")), "{:?}", reasons(&v));

    let mut tree = live_tree();
    tree.entries.remove(&(Backend::Skia, "slab_lru.rs".into()));
    let v = check_backend_submodules(BACKEND_SUBMODULES, &tree, PENDING_CEILING);
    assert!(v.iter().any(|v| v.path.ends_with("slab_lru.rs") && v.reason.contains("stale")), "{:?}", reasons(&v));

    let v = check_backend_submodules(BACKEND_SUBMODULES, &live_tree(), PENDING_CEILING - 1);
    assert!(v.iter().any(|v| v.reason.contains("may only decrease")), "{:?}", reasons(&v));
    let v = check_backend_submodules(BACKEND_SUBMODULES, &live_tree(), PENDING_CEILING + 1);
    assert!(v.iter().any(|v| v.reason.contains("lower the ceiling")), "{:?}", reasons(&v));
}

/// [INV:backend-no-capability-names] no backend directory, file, inline `mod` or `pub` type is
/// named after a capability, outside Pending entries and reviewed central exceptions.
#[test]
fn backends_hold_no_capability_names() {
    let tokens = live_tokens();
    assert!(tokens.contains(&vec!["image".to_string(), "cache".to_string()]));
    assert!(tokens.contains(&vec!["haptics".to_string()]), "module directories must be tokens");
    let hits = scan_backend_name_hits(repo_index(), &tokens);
    let v = check_capability_names(&hits, BACKEND_SUBMODULES, CAPABILITY_NAME_EXCEPTIONS);
    assert_no_violations("[INV:backend-no-capability-names]", &v);
}

/// [INV:backend-no-capability-names] mutation: a capability-named type, file or new module token
/// fails; words must match whole (`retained` holds no `tv`).
#[test]
fn capability_names_reject_drift() {
    let tokens = live_tokens();
    let ast: syn::File = syn::parse_quote! {
        pub struct HapticsEngine;
        pub(crate) enum ImageCacheState { Idle }
        struct PrivateGamepadHelper;
        #[cfg(test)] mod golden_probe { pub struct GoldenThing; }
        pub struct RetainedTvLikeName;
    };
    let rel = "packages/backends/skia/src/retained/image_cache2.rs";
    let hits: BTreeSet<_> = file_hits(&tokens, rel, &ast).into_iter().collect();
    let names: BTreeSet<&str> = hits.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        BTreeSet::from(["HapticsEngine", "ImageCacheState", "RetainedTvLikeName", "image_cache2"]),
        "private and cfg(test) items are not names of the backend's surface"
    );
    let v = check_capability_names(&hits, BACKEND_SUBMODULES, CAPABILITY_NAME_EXCEPTIONS);
    assert!(
        v.iter().any(|v| v.snippet == "HapticsEngine"),
        "[INV:backend-no-capability-names] a capability-named type must fail: {:?}",
        reasons(&v)
    );
    assert!(v.iter().any(|v| v.snippet == "image_cache2"), "{:?}", reasons(&v));
    assert!(file_hits(&tokens, "packages/backends/skia/src/retained/mod.rs", &syn::parse_quote! {}).is_empty());

    let mut dirs = module_dirs(&repo_index().root);
    dirs.push("speech-synthesis".into());
    let ast: syn::File = syn::parse_quote! { pub trait SpeechSynthesisVoice {} };
    assert_eq!(file_hits(&capability_tokens(&dirs), "packages/backends/web/src/x.rs", &ast).len(), 1);

    let stale = check_capability_names(&BTreeSet::new(), BACKEND_SUBMODULES, CAPABILITY_NAME_EXCEPTIONS);
    assert_eq!(stale.len(), CAPABILITY_NAME_EXCEPTIONS.len(), "unused exceptions fail as stale");
}

fn measured(units: &[(&str, usize)]) -> BTreeMap<String, usize> {
    units.iter().map(|&(u, n)| (u.to_string(), n)).collect()
}

/// [INV:backend-prod-loc-ratchet] production LOC per backend crate stays within
/// `[ceiling - 250, ceiling]`.
#[test]
fn backend_prod_loc_within_ratchet() {
    let idx = repo_index();
    let v = check_loc_ceilings("BACKEND_PROD_LOC", BACKEND_PROD_LOC, &measure_units(idx, &backend_units(idx)));
    assert_no_violations("[INV:backend-prod-loc-ratchet]", &v);
}

/// [INV:host-prod-loc-ratchet] production LOC per host (`hosts/*`, `packages/core/host-*`), every
/// language, stays within `[ceiling - 250, ceiling]`.
#[test]
fn host_prod_loc_within_ratchet() {
    let idx = repo_index();
    let v = check_loc_ceilings("HOST_PROD_LOC", HOST_PROD_LOC, &measure_units(idx, &host_units(idx)));
    assert_no_violations("[INV:host-prod-loc-ratchet]", &v);
}

/// [INV:backend-prod-loc-ratchet] [INV:host-prod-loc-ratchet] mutation: a one-line bump, a shrink
/// past the slack, an unknown unit and a vanished unit each fail.
#[test]
fn loc_ratchet_rejects_drift() {
    let table = &[("packages/backends/skia", 1_000)];
    assert!(check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_000)])).is_empty());
    assert!(check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_000 - LOC_SLACK)])).is_empty());
    let bump = check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_001)]));
    assert!(
        bump.iter().any(|v| v.reason.contains("grew past its ceiling")),
        "[INV:backend-prod-loc-ratchet] a LOC bump must fail: {:?}",
        reasons(&bump)
    );
    let shrink = check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 999 - LOC_SLACK)]));
    assert!(shrink.iter().any(|v| v.reason.contains("lower T")), "{:?}", reasons(&shrink));
    let unknown = check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_000), ("hosts/new-shell", 5)]));
    assert!(unknown.iter().any(|v| v.path == "hosts/new-shell"), "{:?}", reasons(&unknown));
    let gone = check_loc_ceilings("T", table, &measured(&[]));
    assert!(gone.iter().any(|v| v.reason.contains("stale")), "{:?}", reasons(&gone));
}

/// [INV:host-prod-loc-ratchet] counting: tests, benches, e2e, generated files and `#[cfg(test)]`
/// bodies are not production; every host language is.
#[test]
fn production_loc_excludes_tests_and_generated() {
    for rel in ["hosts/qt-shell/NveQtHost.cpp", "hosts/swiftui-kit/Sources/NveSwiftUI/X.swift", "packages/core/host-dart/lib/a.dart", "hosts/skia-shell/src/hit_test.rs"] {
        assert!(is_production_source(rel), "{rel}");
    }
    for rel in [
        "hosts/qt-shell/tests/a.cpp",
        "hosts/swiftui-kit/Tests/NveSwiftUITests/A.swift",
        "hosts/web-shell/e2e/run_e2e.mjs",
        "packages/core/host-dart/test/a_test.dart",
        "hosts/compose-kit/src/test/kotlin/A.kt",
        "packages/core/host-cxx/include/nve/x.generated.hpp",
        "packages/core/host-java/src/main/java/dev/nve/host/generated/A.java",
        "hosts/skia-shell/src/window/input_tests.rs",
        "hosts/qt-shell/CMakeLists.txt",
    ] {
        assert!(!is_production_source(rel), "{rel}");
    }
    let src = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\nfn c() {}\n";
    assert_eq!(production_loc("x.rs", src), 2);
    assert_eq!(production_loc("x.swift", src), 6);
}

/// [INV:host-policy-single-source] policy-family fingerprints (image cache, Escape/Back close,
/// deep-link queue, image fit) match only their owner and the shrink-only baseline.
#[test]
fn host_policy_families_single_source() {
    let v = check_policy_families(POLICY_FAMILIES, POLICY_FAMILY_BASELINE, &scan_policy_sources(repo_index()));
    assert_no_violations("[INV:host-policy-single-source] families", &v);
}

/// [INV:host-policy-single-source] no host language hand-copies a manifest policy constant
/// outside the central reviewed exceptions.
#[test]
fn host_policy_constants_single_source() {
    let v = check_policy_constants(MANIFEST, POLICY_CONSTANT_EXCEPTIONS, &scan_host_language_sources(repo_index()));
    assert_no_violations("[INV:host-policy-single-source] constants", &v);
}

fn stripped(rel: &str, text: &str) -> Vec<(String, String)> {
    vec![(rel.to_string(), strip_comments_and_strings(rel, text))]
}

/// [INV:host-policy-single-source] mutation: a new image-cache class, a copied or drifted constant
/// and a copied bucket table fail; comments, strings and generated reads do not.
#[test]
fn host_policy_rejects_copies() {
    let class = stripped("hosts/gtk-shell/NveGtkImageCache.hpp", "class NveGtkImageCache final {\n};\n");
    let v = check_policy_families(POLICY_FAMILIES, &[], &class);
    assert!(
        v.iter().any(|v| v.reason.contains("`image-cache`") && v.line == 1),
        "[INV:host-policy-single-source] a new image-cache class must fail: {:?}",
        reasons(&v)
    );
    let quiet = stripped("hosts/gtk-shell/A.cpp", "// class OldImageCache\nauto s = \"class XImageCache\";\n");
    assert!(check_policy_families(POLICY_FAMILIES, &[], &quiet).is_empty());
    let owner = stripped("packages/modules/linking/src/queue.rs", "struct PendingUrlQueue;\n");
    assert!(check_policy_families(POLICY_FAMILIES, &[], &owner).is_empty(), "the owner may define it");
    let stale = check_policy_families(POLICY_FAMILIES, POLICY_FAMILY_BASELINE, &[]);
    assert_eq!(stale.len(), POLICY_FAMILY_BASELINE.len(), "a baseline row whose copy is gone fails");

    let hits = |text: &str| constant_hits(MANIFEST, &strip_comments_and_strings("a.swift", text));
    assert_eq!(hits("static let maxUrlBytes = 8192\n"), [("MAX_URL_BYTES", 1)]);
    assert_eq!(hits("static let maxUrlBytes = 4096 // drifted\n"), [("MAX_URL_BYTES", 1)]);
    assert_eq!(hits("let kMaxPendingUrls: Int = 16\n"), [("MAX_PENDING_URLS", 1)]);
    assert_eq!(hits("let failedDecodeRetryMs = 2000\n"), [("FAILED_DECODE_RETRY_MS", 1)]);
    assert_eq!(hits("let buckets = [96, 192, 384, 768]\n"), [("IMAGE_DECODE_BUCKETS", 1)]);
    assert!(hits("let retry = NveImageCachePolicy.failedDecodeRetryMs / 1000\n").is_empty());
    assert!(hits("// maxUrlBytes = 8192\nlet s = \"maxUrlBytes = 8192\"\n").is_empty());
    assert!(hits("let kClipboardRetryDelayMs = 5\nlet pendingJobs = 0\nlet maxShadow = 4096\n").is_empty());
    assert!(hits("cache(64, 32 * 1024 * 1024)\n").is_empty(), "common values are no bucket table");

    let copied = stripped("hosts/flutter-plugin/lib/src/a.dart", "const int maxLinkingUrlBytes = 8 * 1024;\n");
    let v = check_policy_constants(MANIFEST, POLICY_CONSTANT_EXCEPTIONS, &copied);
    assert!(
        v.iter().any(|v| v.reason.contains("MAX_URL_BYTES")),
        "[INV:host-policy-single-source] a hand-copied constant must fail: {:?}",
        reasons(&v)
    );
}

#[test]
fn identifier_words_split_every_convention() {
    assert_eq!(identifier_words("SVGPathImageCache"), ["svg", "path", "image", "cache"]);
    assert_eq!(identifier_words("desktop-menu"), ["desktop", "menu"]);
    assert_eq!(identifier_words("image_cache2"), ["image", "cache", "2"]);
    assert_eq!(identifier_words("kMaxUrlBytes"), ["k", "max", "url", "bytes"]);
}
