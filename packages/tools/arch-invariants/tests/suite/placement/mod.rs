//! Placement guards of the backend-slimming plan (`docs/design/backend-slimming.md` §4): the live
//! repository passes each one, and mutation tests prove each fails on the drift it exists to
//! stop, through the same scanners (synthetic inputs, mutated tables, temp-dir fixture trees).

mod fixture;
mod generated;
mod growth;
mod lexer;

use std::collections::{BTreeMap, BTreeSet};

use nativeview_arch_invariants::placement::backend_allowlist::{check_backend_submodules, BackendSubmodule, SubmoduleKind, BACKEND_SUBMODULES};
use nativeview_arch_invariants::placement::backend_tree::BackendTree;
use nativeview_arch_invariants::placement::capability_names::{
    capability_tokens, check_capability_names, file_hits, module_dirs, CAPABILITY_NAME_EXCEPTIONS,
};
use nativeview_arch_invariants::placement::host_policy::{
    check_policy_families, scan_policy_sources, validate_no_ffi_targets, NoFfiTarget, NO_FFI_TARGETS,
    POLICY_FAMILIES, POLICY_FAMILY_BASELINE, POLICY_SCAN_ROOTS,
};
use nativeview_arch_invariants::placement::loc_ratchet::{
    check_loc_ceilings, LOC_SLACK,
};
use nativeview_arch_invariants::placement::policy_constants::{
    check_policy_constants, constant_hits, PolicyConstantException, POLICY_CONSTANT_EXCEPTIONS,
};
use nativeview_arch_invariants::placement::policy_reads::{check_policy_reads, scan_policy_consumer_sources, POLICY_READ_GAPS};
use nativeview_xtask::policy_registry::POLICIES;
use nativeview_arch_invariants::placement::{identifier_words, live};
use nativeview_arch_invariants::rust_modules::RustFileKinds;
use nativeview_arch_invariants::source_files::{is_production_source, production_loc, unknown_ext};
use nativeview_arch_invariants::source_lexer::{strip_path, Strip};
use nativeview_arch_invariants::{assert_no_violations, repo_index, Violation};

fn live_tree() -> &'static BackendTree {
    static TREE: std::sync::OnceLock<BackendTree> = std::sync::OnceLock::new();
    TREE.get_or_init(|| live::backend_tree(repo_index()))
}

fn live_tokens() -> Vec<Vec<String>> {
    live::live_tokens(repo_index())
}

pub fn reasons(v: &[Violation]) -> Vec<String> {
    v.iter().map(|v| format!("{}: {} [{}]", v.path, v.reason, v.snippet)).collect()
}

/// [INV:backend-submodule-allowlist] every top-level backend `src/` entry is allowlisted with a
/// kind and a >= 24-character reason naming no capability; every Rust file is reached by the
/// module tree; Pending entries stay within their LOC ceilings; stale entries fail.
#[test]
fn backend_submodules_are_allowlisted() {
    assert_eq!(
        live_tree().crates,
        BTreeSet::from([
            "headless".into(),
            "skia".into(),
            "skia-desktop".into(),
            "web".into(),
            "web-runtime".into(),
        ]),
        "backend crates come from the directories"
    );
    assert_no_violations("[INV:backend-submodule-allowlist]", &live::check_backend_allowlist(repo_index()));
}

/// [INV:backend-submodule-allowlist] mutation: a new top-level file, a vanished path, a Pending
/// entry over its ceiling (mutated table), and a glue `why` naming a capability each fail.
#[test]
fn backend_allowlist_rejects_drift() {
    let tokens = live_tokens();
    let mut tree = live::backend_tree(repo_index());
    tree.entries.insert(("skia".into(), "image_cache2.rs".into()));
    let v = check_backend_submodules(BACKEND_SUBMODULES, &tree, &tokens);
    assert!(
        v.iter().any(|v| v.path.ends_with("skia/src/image_cache2.rs") && v.reason.contains("unknown backend submodule")),
        "[INV:backend-submodule-allowlist] a dummy image_cache2.rs must fail: {:?}",
        reasons(&v)
    );
    tree.entries.remove(&("skia".into(), "image_cache2.rs".into()));
    tree.entries.remove(&("skia".into(), "hit_test.rs".into()));
    let v = check_backend_submodules(BACKEND_SUBMODULES, &tree, &tokens);
    assert!(v.iter().any(|v| v.path.ends_with("hit_test.rs") && v.reason.contains("stale")), "{:?}", reasons(&v));
    tree.entries.insert(("skia".into(), "hit_test.rs".into()));

    let mut table: Vec<BackendSubmodule> = BACKEND_SUBMODULES.to_vec();
    let ht = table.iter_mut().find(|e| e.krate == "skia" && e.path == "hit_test.rs").expect("skia hit_test.rs is allowlisted");
    ht.kind = SubmoduleKind::Pending {
        slice: nativeview_arch_invariants::placement::Slice::S7,
        target: "nativeview-layout",
        loc: 1,
    };
    table.push(BackendSubmodule { krate: "web", path: "probe.rs", kind: SubmoduleKind::PlatformGlue, why: "binds the image cache to the DOM" });
    let v = check_backend_submodules(&table, live_tree(), &tokens);
    assert!(v.iter().any(|v| v.path.ends_with("hit_test.rs") && v.reason.contains("grew past its ceiling")), "{:?}", reasons(&v));
    assert!(v.iter().any(|v| v.reason.contains("names capability token `image_cache`")), "{:?}", reasons(&v));
}

/// [INV:backend-no-capability-names] no backend directory, file or item of any kind and
/// visibility is named after a capability, outside Pending entries and reviewed exceptions.
#[test]
fn backends_hold_no_capability_names() {
    let tokens = live_tokens();
    assert!(tokens.contains(&vec!["image".to_string(), "cache".to_string()]));
    assert!(tokens.contains(&vec!["haptics".to_string()]), "module directories must be tokens");
    assert_no_violations("[INV:backend-no-capability-names]", &live::check_backend_capability_names(repo_index()));
}

/// [INV:backend-no-capability-names] mutation: every item kind at any visibility and depth is
/// checked; `#[cfg(test)]` items are not; words match whole (`retained` holds no `tv`).
#[test]
fn capability_names_reject_drift() {
    let tokens = live_tokens();
    let ast: syn::File = syn::parse_quote! {
        pub struct HapticsEngine;
        pub(crate) enum ImageCacheState { Idle }
        struct PrivateGamepadHelper;
        fn inspector_overlay() { fn nested_golden() {} }
        const LRU_SLOTS: usize = 1;
        static TV_REMOTE: u8 = 0;
        type GoldenRows = u8;
        macro_rules! deep_link_probe { () => {} }
        impl Foo { fn haptics_tick(&self) {} const CANVAS_MAX: u8 = 0; }
        trait Bar { fn storage_key(&self); }
        extern "C" { fn nv_clipboard_read(); }
        #[cfg(test)] mod golden_probe { pub struct GoldenThing; }
        #[cfg(test)] fn golden_helper() {}
        pub struct RetainedTvLikeName;
        fn retained_paint() {}
    };
    let rel = "packages/backends/skia/src/retained/image_cache2.rs";
    let hits: BTreeSet<_> = file_hits(&tokens, rel, &ast).into_iter().collect();
    let names: BTreeSet<&str> = hits.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "HapticsEngine", "ImageCacheState", "PrivateGamepadHelper", "inspector_overlay", "nested_golden", "LRU_SLOTS",
            "TV_REMOTE", "GoldenRows", "deep_link_probe", "haptics_tick", "CANVAS_MAX", "storage_key", "nv_clipboard_read",
            "RetainedTvLikeName", "image_cache2",
        ]),
        "every named item kind is checked; cfg(test) items are not"
    );
    let v = check_capability_names(&hits, BACKEND_SUBMODULES, CAPABILITY_NAME_EXCEPTIONS);
    assert!(v.iter().any(|v| v.snippet == "PrivateGamepadHelper"), "[INV:backend-no-capability-names] private items fail: {:?}", reasons(&v));

    let mut dirs = module_dirs(repo_index());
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
/// `[ceiling - 250, ceiling]`, and every file extension in a backend is classified.
#[test]
fn backend_prod_loc_within_ratchet() {
    assert_no_violations("[INV:backend-prod-loc-ratchet]", &live::check_backend_prod_loc(repo_index()));
}

/// [INV:host-prod-loc-ratchet] production LOC per host (`hosts/*`, `packages/core/host-*`), every
/// language, stays within `[ceiling - 250, ceiling]`, and every file extension is classified.
#[test]
fn host_prod_loc_within_ratchet() {
    assert_no_violations("[INV:host-prod-loc-ratchet]", &live::check_host_prod_loc(repo_index()));
}

/// [INV:backend-prod-loc-ratchet] [INV:host-prod-loc-ratchet] mutation: a one-line bump, a shrink
/// past the slack, an unknown unit and a vanished unit each fail.
#[test]
fn loc_ratchet_rejects_drift() {
    let table = &[("packages/backends/skia", 1_000)];
    assert!(check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_000)])).is_empty());
    assert!(check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_000 - LOC_SLACK)])).is_empty());
    let bump = check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_001)]));
    assert!(bump.iter().any(|v| v.reason.contains("grew past its ceiling")), "[INV:backend-prod-loc-ratchet] a LOC bump must fail: {:?}", reasons(&bump));
    let shrink = check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 999 - LOC_SLACK)]));
    assert!(shrink.iter().any(|v| v.reason.contains("lower T")), "{:?}", reasons(&shrink));
    let unknown = check_loc_ceilings("T", table, &measured(&[("packages/backends/skia", 1_000), ("hosts/new-shell", 5)]));
    assert!(unknown.iter().any(|v| v.path == "hosts/new-shell"), "{:?}", reasons(&unknown));
    let gone = check_loc_ceilings("T", table, &measured(&[]));
    assert!(gone.iter().any(|v| v.reason.contains("stale")), "{:?}", reasons(&gone));
}

/// [INV:host-prod-loc-ratchet] counting: tests, benches, e2e, generated files, Gradle scripts and
/// `#[cfg(test)]` bodies are not production; examples and every code language are; comments and
/// blank lines are not lines; an unknown extension is reported.
#[test]
fn production_loc_excludes_tests_comments_and_generated() {
    let rust = RustFileKinds::default();
    for rel in [
        "hosts/qt-shell/Host.cpp",
        "hosts/qt-shell/NvQtHost.cxx",
        "hosts/qt-shell/a.inl",
        "hosts/swiftui-kit/Sources/NativeViewSwiftUI/X.swift",
        "packages/core/host-dart/lib/a.dart",
        "packages/core/host-ts/src/a.mts",
        "hosts/web-shell/src/a.cjs",
        "hosts/flutter-plugin/example/lib/main.dart",
        "hosts/skia-shell/src/window/input/tests.rs",
    ] {
        assert!(is_production_source(&rust, rel), "{rel}");
    }
    for rel in [
        "hosts/qt-shell/tests/a.cpp",
        "hosts/swiftui-kit/Tests/NativeViewSwiftUITests/A.swift",
        "hosts/web-shell/e2e/run.mjs",
        "packages/core/host-dart/test/a_test.dart",
        "hosts/compose-kit/src/test/kotlin/A.kt",
        "hosts/compose-kit/src/test/resources/export-specs/counter_card.rs",
        "hosts/compose-kit/build.gradle.kts",
        "packages/core/host-cxx/include/nv/x.generated.hpp",
        "packages/core/host-java/src/main/java/io/github/nativeview/host/generated/A.java",
        "hosts/skia-shell/tests/input_tests.rs",
        "hosts/qt-shell/CMakeLists.txt",
    ] {
        assert!(!is_production_source(&rust, rel), "{rel}");
    }
    assert_eq!(unknown_ext("hosts/x/a.zig"), Some("zig"));
    assert_eq!(unknown_ext("hosts/x/a.md"), None);
    let src = "/// doc\nfn a() {}\n\n// note\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\nfn c() { /* x */ }\n/* block\n   comment */\n";
    assert_eq!(production_loc("x.rs", src), 2);
    assert_eq!(production_loc("x.swift", src), 6, "Swift has no cfg(test): only comments and blanks drop");
    assert_eq!(production_loc("x.rs", "#![cfg(test)]\nfn a() {}\n"), 0);
}

/// [INV:host-policy-single-source] policy-family fingerprints (image cache, Escape/Back close,
/// deep-link queue, image fit) match only their owner and the per-file counted baseline.
#[test]
fn host_policy_families_single_source() {
    assert_no_violations("[INV:host-policy-single-source] families", &live::check_host_policy_families(repo_index()));
}

/// [INV:host-policy-single-source] no host language hand-copies a manifest policy constant
/// outside the central reviewed, counted exceptions.
#[test]
fn host_policy_constants_single_source() {
    assert_no_violations("[INV:host-policy-single-source] constants", &live::check_host_policy_constants(repo_index(), POLICIES));
}

/// [INV:host-policy-single-source] every listed consumer of an `nv_policy!` family mentions every
/// generated symbol of it, outside the central counted gaps.
#[test]
fn host_policy_consumers_read_every_symbol() {
    assert_no_violations("[INV:host-policy-single-source] consumer reads", &live::check_host_policy_reads(repo_index(), POLICIES));
}

/// [INV:host-policy-single-source] mutation: a consumer that swaps a generated read for a local
/// value fails, a read inside a comment or string does not count, a closed gap is stale, and a
/// consumer without sources fails.
#[test]
fn host_policy_reads_reject_unread_symbols() {
    let live = scan_policy_consumer_sources(repo_index(), POLICIES);
    assert!(check_policy_reads(POLICIES, POLICY_READ_GAPS, &live).is_empty());
    let swift = "packages/modules/linking/apple/Sources/NativeViewLinkingApple/Host.swift";
    let (_, text) = live.iter().find(|(r, _)| r == swift).expect("Swift linking leaf is a consumer source");
    let local = text.replace("NvDeepLinkPolicy.maxUrlBytes", "maxUrlBytes");
    assert_ne!(&local, text, "the leaf reads the generated cap");
    let mutated: Vec<(String, String)> = live.iter().map(|(r, t)| (r.clone(), if r == swift { local.clone() } else { t.clone() })).collect();
    let v = check_policy_reads(POLICIES, POLICY_READ_GAPS, &mutated);
    assert!(
        v.len() == 1 && v[0].snippet == "MAX_URL_BYTES" && v[0].reason.contains("NvDeepLinkPolicy.maxUrlBytes"),
        "[INV:host-policy-single-source] an unread symbol must fail: {:?}",
        reasons(&v)
    );
    let commented = strip_path(swift, &format!("{local}\n// NvDeepLinkPolicy.maxUrlBytes\nlet s = \"NvDeepLinkPolicy.maxUrlBytes\"\n"), Strip::CommentsAndStrings).expect("swift");
    let mutated: Vec<(String, String)> = live.iter().map(|(r, t)| (r.clone(), if r == swift { commented.clone() } else { t.clone() })).collect();
    assert_eq!(check_policy_reads(POLICIES, POLICY_READ_GAPS, &mutated).len(), 1, "comments and strings are no read");

    let gap = POLICY_READ_GAPS[0];
    let closed: Vec<(String, String)> = live
        .iter()
        .map(|(r, t)| {
            (
                r.clone(),
                if r.starts_with(gap.consumer) {
                    format!("{t}\nint x = NV_{};\n", gap.name)
                } else {
                    t.clone()
                },
            )
        })
        .collect();
    let v = check_policy_reads(POLICIES, POLICY_READ_GAPS, &closed);
    assert!(v.iter().any(|v| v.reason.contains("stale POLICY_READ_GAPS")), "a closed gap is stale: {:?}", reasons(&v));
    let v = check_policy_reads(POLICIES, &[], &live);
    assert_eq!(v.len(), POLICY_READ_GAPS.len(), "every gap row is a real unread symbol: {:?}", reasons(&v));
    let v = check_policy_reads(POLICIES, POLICY_READ_GAPS, &[]);
    assert!(v.iter().any(|v| v.reason.contains("no Swift production source")), "{:?}", reasons(&v));
}

pub fn stripped(rel: &str, text: &str) -> Vec<(String, String)> {
    vec![(rel.to_string(), strip_path(rel, text, Strip::CommentsAndStrings).expect("known language"))]
}

/// [INV:host-policy-single-source] mutation: a new image-cache class, a second copy in a
/// baselined file, a copied or drifted constant and a copied bucket table fail; comments, strings
/// and generated reads do not.
#[test]
fn host_policy_rejects_copies() {
    let class = stripped("hosts/gtk-shell/NvGtkQueue.hpp", "class PendingUrlQueue final {\n};\n");
    let v = check_policy_families(POLICY_FAMILIES, &[], &[], &class);
    assert!(
        v.iter().any(|v| v.reason.contains("`deep-link-queue`") && v.line == 1),
        "[INV:host-policy-single-source] a new deep-link-queue class must fail: {:?}",
        reasons(&v)
    );
    let quiet = stripped("hosts/gtk-shell/A.cpp", "// class PendingUrlQueue\nauto s = \"PendingUrlQueue\";\n");
    assert!(check_policy_families(POLICY_FAMILIES, &[], &[], &quiet).is_empty());
    let owner = stripped("packages/modules/linking/src/queue.rs", "struct PendingUrlQueue;\n");
    assert!(check_policy_families(POLICY_FAMILIES, &[], &[], &owner).is_empty(), "the owner may define it");
    let stale = check_policy_families(POLICY_FAMILIES, POLICY_FAMILY_BASELINE, &[], &[]);
    assert_eq!(stale.len(), POLICY_FAMILY_BASELINE.len(), "a baseline row whose copy is gone fails");
    let stale_no_ffi = check_policy_families(POLICY_FAMILIES, &[], NO_FFI_TARGETS, &[]);
    assert_eq!(stale_no_ffi.len(), NO_FFI_TARGETS.len(), "a stale NO_FFI_TARGETS row must fail");

    let bad_no_ffi = [NoFfiTarget {
        family: "deep-link-queue",
        path: "packages/modules/linking/dart/lib/src/host.dart",
        vector_test: "packages/modules/linking/dart/test/missing_test.dart",
        vectors_ref: "linking_contract_vectors.generated.dart",
        why: "too short",
    }];
    let nv = validate_no_ffi_targets(repo_index(), &bad_no_ffi);
    assert!(nv.iter().any(|v| v.reason.contains("FFI-free")), "NO_FFI_TARGETS must reject dart:ffi files: {:?}", reasons(&nv));
    assert!(nv.iter().any(|v| v.reason.contains("contract-vector test")), "NO_FFI_TARGETS must require vector test: {:?}", reasons(&nv));
    assert!(nv.iter().any(|v| v.reason.contains("justify")), "NO_FFI_TARGETS must enforce MIN_WHY_CHARS: {:?}", reasons(&nv));

    let row = POLICY_FAMILY_BASELINE.iter().find(|c| c.family == "deep-link-queue").expect("a deep-link-queue row");
    let live = scan_policy_sources(repo_index());
    let (_, text) = live.iter().find(|(r, _)| r == row.path).expect("baselined file is scanned");
    let grown = vec![(row.path.to_string(), format!("{text}\nclass PendingUrlQueueExtra {{}};\n"))];
    let v = check_policy_families(POLICY_FAMILIES, &[*row], &[], &grown);
    assert!(v.iter().any(|v| v.reason.contains("hand copy")), "a second copy in a baselined file fails: {:?}", reasons(&v));

    let hits = |text: &str| constant_hits(POLICIES, &strip_path("a.swift", text, Strip::CommentsAndStrings).expect("swift"));
    assert_eq!(hits("static let maxUrlBytes = 8192\n"), [("MAX_URL_BYTES", 1)]);
    assert_eq!(hits("static let maxUrlBytes = 4096 // drifted\n"), [("MAX_URL_BYTES", 1)]);
    assert_eq!(hits("let kMaxPendingUrls: Int = 16\n"), [("MAX_PENDING_URLS", 1)]);
    assert_eq!(hits("let failedDecodeRetryMs = 2000\n"), [("FAILED_DECODE_RETRY_MS", 1)]);
    assert_eq!(hits("let buckets = [96, 192, 384, 768]\n"), [("IMAGE_DECODE_BUCKETS", 1)]);
    assert!(
        hits("static const uint8_t kDcVals[12] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11};\n").is_empty(),
        "unrelated tables with non-contiguous element overlap must not match an array policy"
    );
    assert!(
        hits("const val HAPTIC_TOGGLE_ON = 21\n").is_empty(),
        "scalar SDK enum constants must not match multi-element array policies"
    );
    assert_eq!(
        hits("const toggleOnMs = [5, 10, 15];\n"),
        [("INTERACTION_TOGGLE_ON_MS", 1)],
        "drifted array policy copies are still caught"
    );
    assert!(hits("let retry = NvImageCachePolicy.failedDecodeRetryMs / 1000\n").is_empty());
    assert!(hits("// maxUrlBytes = 8192\nlet s = \"maxUrlBytes = 8192\"\n").is_empty());
    assert!(hits("let kClipboardRetryDelayMs = 5\nlet pendingJobs = 0\nlet maxShadow = 4096\n").is_empty());
    assert!(hits("cache(64, 32 * 1024 * 1024)\n").is_empty(), "common values are no bucket table");
    assert!(hits("s.minIso = 50\n").is_empty(), "one shared one-letter word is no copy of `MIN_FLING_DP_S`");
    assert!(hits("case pointerLeave = 10\n").is_empty(), "one shared word is no copy of `MAX_ACTIVE_POINTERS`");
    assert_eq!(hits("let maxActivePointers = 10\n"), [("MAX_ACTIVE_POINTERS", 1)]);
    assert_eq!(hits("if longPressHeld * 1 >= 250000 {\n"), [("LONG_PRESS_MS", 1)], "a squared copy is a copy");
    assert_eq!(hits("let minFlingDpS = 50\n"), [("MIN_FLING_DP_S", 1)]);
    assert!(
        hits("const int _wColor = 6, _wAnchor = 7;\n").is_empty(),
        "unrelated sibling declarators must not cross-contaminate scalar matches"
    );
    assert_eq!(
        hits("const int _a = 1, flyoutAnchorGap = 9;\n"),
        [("FLYOUT_ANCHOR_GAP_PX", 1)],
        "later declarators on a comma-separated line are still checked"
    );
    assert!(
        hits("final double alpha = policyCornerRadiusPx + 0.6f;\n").is_empty(),
        "fractional float digits (0.6f) are not integer literals"
    );
    assert!(
        hits("final int fontWeight = styleWord & 0xFFFF;\n").is_empty(),
        "runtime bitmask extraction is not a hand-copied constant definition"
    );
    assert!(
        hits("final double opacity = NvDatePickerPolicy.datePickerDisabledAlphaPct / 100f;\n").is_empty(),
        "a squared policy value that lands in COMMON_VALUES (10^2 = 100) must not false-positive"
    );
    let unrelated_backend = stripped(
        "packages/backends/android/src/main/java/io/github/nativeview/android/NvTextView.java",
        "private int resolvedFontWeight = 400;\n",
    );
    assert!(
        check_policy_constants(POLICIES, POLICY_CONSTANT_EXCEPTIONS, &unrelated_backend).is_empty(),
        "module-owned policies must not false-positive on backends forbidden from importing modules"
    );
    assert!(
        hits("const std::array<uint32_t, 6> words{nv::date_picker::encode_date_payload(clamped), 0u};\n")
            .is_empty(),
        "module-family namespace stems alone without property stems must not match policy constants"
    );
    assert!(
        hits("uint16_t font_weight = 400u;\n").is_empty(),
        "plain field defaults without max/min must not match MAX_* bound constants"
    );
    assert_eq!(
        hits("uint16_t max_span_font_weight = 900u;\n"),
        [("MAX_TEXT_INPUT_SPAN_FONT_WEIGHT", 1)],
        "drifted MAX_* bound copies are still caught"
    );

    let copied = stripped("packages/packs/standard-flutter/lib/src/a.dart", "const int maxLinkingUrlBytes = 8 * 1024;\n");
    let v = check_policy_constants(POLICIES, POLICY_CONSTANT_EXCEPTIONS, &copied);
    assert!(v.iter().any(|v| v.reason.contains("MAX_URL_BYTES")), "[INV:host-policy-single-source] a hand-copied constant in a pack must fail: {:?}", reasons(&v));
    assert!(
        POLICY_SCAN_ROOTS.contains(&"packages/packs/"),
        "POLICY_SCAN_ROOTS must include packages/packs/"
    );

    let synth = PolicyConstantException {
        path: "hosts/flutter-plugin/lib/src/a.dart",
        name: "MAX_URL_BYTES",
        count: 1,
        retired_by: None,
        why: "synthetic exception for count-growth mutation test",
    };
    let grown = stripped(
        "hosts/flutter-plugin/lib/src/a.dart",
        "const int maxUrlBytes1 = 8192;\nconst int maxUrlBytes2 = 8192;\n",
    );
    let v = check_policy_constants(POLICIES, &[synth], &grown);
    assert!(
        v.iter().any(|v| v.snippet.contains("matches, baseline")),
        "an extra copy in an excepted file fails: {:?}",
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
