//! Sync layout locks, `.nve.rs` exclusion, retired acronyms and Direct-FFI batch parity.

use super::*;

#[test]
fn unit_sync_layout_locks_ast_positive_and_negative() {
    let valid_src = r#"
        #[repr(C, align(64))]
        pub struct SyncSlotMeta { pub a: u64, pub b: u64 }
        #[repr(C)]
        pub struct PresenceSlotMeta { pub p: u64 }
        #[repr(C)]
        pub struct PresenceFrameHeader { pub h: u64 }
        #[repr(C)]
        pub struct PresenceEntryHeader { pub e: u64 }
        #[repr(C)]
        pub struct ExtraHeader { pub x: u32 }

        const HEADER_LEN: usize = 16;
        const _: () = {
            assert!(size_of::<SyncSlotMeta>() == 64 && align_of::<SyncSlotMeta>() == 64);
            assert!(offset_of!(SyncSlotMeta, a) == 0);
            assert!(offset_of!(SyncSlotMeta, b) == 8);

            assert!(size_of::<PresenceSlotMeta>() == 48);
            assert!(align_of::<PresenceSlotMeta>() == 8);
            assert!(offset_of!(PresenceSlotMeta, p) == 0);

            assert!(size_of::<PresenceFrameHeader>() == HEADER_LEN);
            assert!(align_of::<PresenceFrameHeader>() == 8);
            assert!(offset_of!(PresenceFrameHeader, h) == 0);

            assert!(size_of::<PresenceEntryHeader>() == 24);
            assert!(align_of::<PresenceEntryHeader>() == 8);
            assert!(offset_of!(PresenceEntryHeader, e) == 0);

            assert!(size_of::<ExtraHeader>() == 4);
            assert!(align_of::<ExtraHeader>() == 4);
            assert!(offset_of!(ExtraHeader, x) == 0);
        };
    "#;
    let ast_ok = syn::parse_file(valid_src).unwrap();
    let v_ok = ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/doc.rs".into(), &ast_ok)]);
    assert!(v_ok.is_empty(), "valid unconditional AST layout locks must pass: {v_ok:?}");

    // Negative 1: `#[cfg(...)]` gated layout lock const block must be rejected.
    let cfg_gated = valid_src.replace(
        "const _: () = {",
        "#[cfg(target_pointer_width = \"64\")]\nconst _: () = {",
    );
    let ast_cfg = syn::parse_file(&cfg_gated).unwrap();
    let v_cfg = ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/doc.rs".into(), &ast_cfg)]);
    assert!(
        v_cfg.iter().any(|v| v.reason.contains("#[cfg")),
        "cfg-gated layout const block must be flagged: {v_cfg:?}"
    );

    // Negative 2: stringify! / non-equality `!=` spoofing must NOT satisfy AST predicate lock.
    let spoofed = valid_src.replace(
        "assert!(size_of::<SyncSlotMeta>() == 64 && align_of::<SyncSlotMeta>() == 64);",
        "let _ = stringify!(size_of::<SyncSlotMeta>() == 64); assert!(size_of::<SyncSlotMeta>() != 0 && align_of::<SyncSlotMeta>() >= 8);",
    );
    let ast_spoof = syn::parse_file(&spoofed).unwrap();
    let v_spoof = ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/doc.rs".into(), &ast_spoof)]);
    assert!(
        v_spoof.iter().any(|v| v.snippet.contains("SyncSlotMeta")),
        "stringify! / non-eq predicates must fail SyncSlotMeta check: {v_spoof:?}"
    );

    // Negative 3: missing offset_of! for one field must fail.
    let missing_off = valid_src.replace("assert!(offset_of!(SyncSlotMeta, b) == 8);", "");
    let ast_miss = syn::parse_file(&missing_off).unwrap();
    let v_miss = ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/doc.rs".into(), &ast_miss)]);
    assert!(
        v_miss.iter().any(|v| v.reason.contains("missing_offsets=[\"b\"]")),
        "missing offset_of!(SyncSlotMeta, b) must fail: {v_miss:?}"
    );

    // Negative 4: extra unlocked `pub #[repr(C)]` struct must fail.
    let extra_unlocked = format!("{valid_src}\n#[repr(C)]\npub struct RogueWireStruct {{ pub z: u64 }}\n");
    let ast_extra = syn::parse_file(&extra_unlocked).unwrap();
    let v_extra = ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/wire.rs".into(), &ast_extra)]);
    assert!(
        v_extra.iter().any(|v| v.snippet.contains("RogueWireStruct")),
        "extra unlocked pub #[repr(C)] struct must be caught: {v_extra:?}"
    );

    // Negative 5: inner `#[cfg(any())]` block inside an unconditional `const _: () = { ... };`
    // referencing a named `usize` const (`HEADER_LEN`) must trigger a direct `#[cfg` violation
    // AND fail the `PresenceFrameHeader` layout lock check.
    let inner_cfg_block = valid_src.replace(
        "assert!(size_of::<PresenceFrameHeader>() == HEADER_LEN);",
        "#[cfg(any())] { assert!(size_of::<PresenceFrameHeader>() == HEADER_LEN); }",
    );
    let ast_inner_cfg = syn::parse_file(&inner_cfg_block).unwrap();
    let v_inner_cfg =
        ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/wire.rs".into(), &ast_inner_cfg)]);
    assert!(
        v_inner_cfg.iter().any(|v| v.reason.contains("#[cfg")),
        "inner #[cfg(any())] block with named usize const must emit direct cfg violation: {v_inner_cfg:?}"
    );
    assert!(
        v_inner_cfg.iter().any(|v| v.snippet.contains("PresenceFrameHeader")),
        "cfg-gated inner block must not satisfy PresenceFrameHeader size lock: {v_inner_cfg:?}"
    );

    // Negative 6: outer `#[cfg(any())]` const block whose assert compares against a named `usize`
    // const (`HEADER_LEN`) must still emit a direct `#[cfg` violation.
    let outer_cfg_named_const = format!(
        "{valid_src}\n#[cfg(any())]\nconst _: () = {{ assert!(size_of::<PresenceFrameHeader>() == HEADER_LEN); }};\n"
    );
    let ast_outer_named = syn::parse_file(&outer_cfg_named_const).unwrap();
    let v_outer_named =
        ast_layout::scan_sync_layout_locks(&[("packages/framework/sync/src/wire.rs".into(), &ast_outer_named)]);
    assert!(
        v_outer_named.iter().any(|v| v.reason.contains("#[cfg")),
        "outer #[cfg] const referencing named usize const HEADER_LEN must emit direct cfg violation: {v_outer_named:?}"
    );
}

#[test]
fn unit_nve_spec_rs_files_are_excluded_from_prod_walkers_while_regular_rs_are_checked() {
    assert!(nve_arch_invariants::is_nve_spec_rs(
        "packages/modules/clipboard/spec/clipboard.nve.rs"
    ));
    assert!(nve_arch_invariants::is_nve_spec_rs(
        "packages/core/codegen/tests/fixtures/direct_services.nve.rs"
    ));
    assert!(!nve_arch_invariants::is_nve_spec_rs(
        "packages/modules/clipboard/src/lib.rs"
    ));
    assert!(
        !nve_arch_invariants::is_nve_spec_rs("packages/modules/clipboard/src/bypass.nve.rs"),
        "src/*.nve.rs must NEVER be excluded from workspace scanners"
    );
    assert!(
        !nve_arch_invariants::is_nve_spec_rs("packages/core/abi/src/sneaky.nve.rs"),
        "core/src/*.nve.rs must NEVER be excluded from workspace scanners"
    );
    let idx = nve_arch_invariants::repo_index();
    assert!(!ast_enums::is_workspace_prod_rs_path(idx, "packages/modules/system-env/spec/system_env.nve.rs"));
    assert!(ast_enums::is_workspace_prod_rs_path(idx, "packages/modules/system-env/src/lib.rs"));
    assert!(
        ast_enums::is_workspace_prod_rs_path(idx, "packages/modules/system-env/src/bypass.nve.rs"),
        "src/*.nve.rs must remain scanned as a production Rust file"
    );
    assert!(!hygiene::is_misplaced_nve_spec_rs(
        "packages/modules/system-env/spec/system_env.nve.rs"
    ));
    assert!(!hygiene::is_misplaced_nve_spec_rs(
        "packages/core/codegen/tests/fixtures/edge_hybrid.nve.rs"
    ));
    assert!(hygiene::is_misplaced_nve_spec_rs(
        "packages/modules/system-env/src/bypass.nve.rs"
    ));
    assert!(hygiene::is_misplaced_nve_spec_rs(
        "packages/core/abi/src/sneaky.nve.rs"
    ));

    let idx = nve_arch_invariants::repo_index();
    let files = idx.rs_files_under("packages/modules/system-env");
    assert!(
        files.iter().any(|p| p == "packages/modules/system-env/src/lib.rs"),
        "regular .rs sources must still be scanned: {files:?}"
    );
    assert!(
        !files.iter().any(|p| p.ends_with(".nve.rs")),
        "spec/*.nve.rs codegen specs must be skipped by rs_files_under: {files:?}"
    );
}


#[test]
fn unit_retired_acronyms_scanner_enforces_hard_zero_and_allows_self_documenting_names() {
    let mut violations = Vec::new();
    let sample = concat!(
        "const A: &str = \"NVWS1\";\n",
        "const B: &str = \"NVB1\";\n",
        "const C: &[u8; 4] = b\"NVP1\";\n",
        "fn apply(patch_nvp1: &[u8]) {}\n",
        "func apply(_ patchNvp1: Data) {}\n",
        "const NVP1_MAGIC: u32 = 0;\n",
        "let nvws1_header = 1;\n",
        "let nvb1 = 2;\n",
        "const GOOD_1: &str = \"NVE_WEB_SNAPSHOT\";\n",
        "const GOOD_2: &str = \"NVE_WEB_STATE\";\n",
        "const GOOD_3: &[u8; 16] = b\"NVE_HOT_PATCH\\0\\0\\0\";\n",
        "let chunk1 = 42;\n",
        "struct DeepLink135;\n",
    );
    purity::scan_retired_acronyms_str("sample.rs", sample, &mut violations);
    assert_eq!(
        violations.len(),
        8,
        "expected exactly 8 retired acronym violations (including snake_case/camelCase/SCREAMING_CASE) and 0 false positives on chunk1/DeepLink135: {violations:?}"
    );
    for (line_no, needle) in [
        (1, "NVWS1"),
        (2, "NVB1"),
        (3, "NVP1"),
        (4, "NVP1"),
        (5, "NVP1"),
        (6, "NVP1"),
        (7, "NVWS1"),
        (8, "NVB1"),
    ] {
        assert!(
            violations
                .iter()
                .any(|v| v.line == line_no && v.reason.contains(needle)),
            "expected violation for {needle} on line {line_no}: {violations:?}"
        );
    }
}

#[test]
fn unit_direct_batch_parity_guard_catches_missing_locks_and_non_batch_leaks() {
    let batch_spec = nve_codegen::parse_hybrid_rust_spec(
        r#"
        #![nve_hybrid_namespace(name = "unit_batch")]
        #[nve_hybrid_module(name = "Mini", binding = "direct", impl = "host", interface_id = 0x2201)]
        #[batchable]
        pub trait MiniSpec {
            fn ping(&self, x: u32) -> Result<(), NveModStatus>;
        }
        "#,
    )
    .expect("parse batch spec");
    let non_batch_spec = nve_codegen::parse_hybrid_rust_spec(
        r#"
        #![nve_hybrid_namespace(name = "unit_plain")]
        #[nve_hybrid_module(name = "Plain", binding = "direct", impl = "host", interface_id = 0x2202)]
        pub trait PlainSpec {
            fn ping(&self, x: u32) -> Result<(), NveModStatus>;
        }
        "#,
    )
    .expect("parse plain spec");

    let missing = nve_arch_invariants::direct_ffi_guard::verify_batch_spec_codegen_parity(
        "mini.nve.rs",
        &batch_spec,
        "pub struct NveModMiniHostOps {}",
        "typedef struct NveModMiniHostOps {} NveModMiniHostOps;",
    );
    assert_eq!(missing.len(), 2, "expected missing Rust + C11 lock violations: {missing:?}");

    let leak = nve_arch_invariants::direct_ffi_guard::verify_batch_spec_codegen_parity(
        "plain.nve.rs",
        &non_batch_spec,
        "pub submit_batch: Option<fn()>",
        "int32_t (*submit_batch)(void);",
    );
    assert_eq!(leak.len(), 2, "expected non-batchable Rust + C11 leak violations: {leak:?}");
}

#[test]
fn unit_single_source_generated_abi_rules_a_b_c_positive_and_negative() {
    use std::collections::BTreeMap;
    use nve_arch_invariants::single_source_abi_guard as guard;

    let rk = nve_arch_invariants::repo_index().rust_file_kinds();

    // Path scoping via shared `source_files::is_production_source` (headers + C/C++/ObjC sources).
    assert!(guard::is_non_generated_prod_header(rk, "packages/core/host-cxx/include/nve/host/foo.h"));
    assert!(guard::is_non_generated_prod_header(rk, "hosts/apple-common/foo.hpp"));
    assert!(guard::is_non_generated_prod_header(rk, "packages/modules/foo/bar.hh"));
    assert!(guard::is_non_generated_prod_header(rk, "packages/modules/foo/bar.hxx"));
    assert!(guard::is_non_generated_prod_header(rk, "packages/modules/foo/bar.inl"));
    assert!(!guard::is_non_generated_prod_header(rk, "packages/modules/foo/bar.cpp"));
    assert!(guard::is_non_generated_prod_c_source(rk, "packages/modules/foo/bar.cpp"));
    assert!(guard::is_non_generated_prod_c_source(rk, "hosts/apple-common/foo.m"));
    assert!(guard::is_non_generated_prod_c_source(rk, "hosts/apple-common/foo.mm"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/core/host-cxx/include/nve/generated/nve_abi.generated.h"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/core/codegen/templates/c/records.h"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/core/host-swift/Tests/CNveHostTestABI/include/nve_host_test_abi.h"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/modules/camera/cxx/tests/foo.h"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/modules/foo/testFixtures/bar.h"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/modules/foo/e2e/bar.cpp"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/modules/foo/benches/bar.cpp"));
    assert!(!guard::is_non_generated_prod_c_source(rk, "packages/modules/foo/foo_test.h"));
    assert!(guard::is_rule_c_excluded_rust_path("packages/core/abi/src/external_frame.rs"));
    assert!(guard::is_rule_c_excluded_rust_path("packages/core/abi-macros/src/emit.rs"));
    assert!(guard::is_rule_c_excluded_rust_path("packages/core/codegen/src/abi/layout.rs"));
    assert!(!guard::is_rule_c_excluded_rust_path("packages/core/resources/src/c_api.rs"));
    assert!(!guard::is_rule_c_excluded_rust_path("hosts/skia-shell/src/window/drag_os.rs"));

    // Rule A positive: comments, strings, #define lines, and sizeof-only asserts pass (including UTF-8 BOM).
    let clean_hdr = "\u{feff}/* NVE_STATIC_ASSERT(offsetof(NveFoo, a) == 0, \"in comment\"); */\n\
        #define NVE_OFFSETOF(t, m) offsetof(t, m)\n\
        const char* msg = \"static_assert(offsetof(NveFoo, a) == 0) — café\";\n\
        NVE_STATIC_ASSERT(sizeof(float) == 4, \"IEEE-754 float\");\n";
    assert!(guard::scan_c_offsetof_asserts("foo.h", clean_hdr).is_empty());

    // Rule A negative: NVE_STATIC_ASSERT / static_assert / _Static_assert / C_ASSERT + __builtin_offsetof + BOM.
    let bad_hdr = "\u{feff}NVE_STATIC_ASSERT(offsetof(NveBad, x) == 0, \"x\");\n\
        static_assert(\n\
            __builtin_offsetof(NveBad, y) == 4,\n\
            \"y\"\n\
        );\n\
        _Static_assert(NVE_OFFSETOF(NveBad, z) == 8, \"z\");\n\
        C_ASSERT(offsetof(NveBad, w) == 12);\n";
    let a_hits = guard::scan_c_offsetof_asserts("bad.c", bad_hdr);
    assert_eq!(a_hits.len(), 4, "expected all 4 Rule A asserts caught: {a_hits:?}");

    // Rule B positive: forward decls, opaque pointers, inline fn params, sizeof(struct ...) in if,
    // qualified C++ nested classes, and @class are NOT definitions (even with UTF-8 BOM + Unicode).
    let non_def_hdr = "\u{feff}/* café — struct NveVideoFrame { int x; }; */\n\
        @class NveAppleHost;\n\
        struct NveVideoFrame;\n\
        typedef struct NveLinkingQueueHandle NveLinkingQueue;\n\
        static inline void f(const struct NveVideoFrame* f) { (void)f; }\n\
        static inline int check_sz(void) { if (sizeof(struct NveVideoFrame) == 144) { return 1; } return 0; }\n\
        template <class NveParam> struct OtherHelper { int x; };\n\
        class NveOuter::Inner final : public Base { int café_field; };\n";
    assert!(
        guard::extract_header_nve_definitions(non_def_hdr).is_empty(),
        "non-definitions must never trigger Rule B: {:?}",
        guard::extract_header_nve_definitions(non_def_hdr)
    );

    // Rule B negative: concrete struct/class/enum/union with attributes, alignas, final, base classes,
    // qualified typedefs, multi-declarator typedefs, and Rust #[repr(transparent|usize|C|u8)].
    let rust_ast = syn::parse_file(
        r#"
        #[repr(C)]
        pub struct NveVideoFrame { pub x: u32 }
        #[repr(u8)]
        #[nve_abi(name = "NveFramePixelFormat")]
        pub enum FramePixelFormat { Bgra8 = 0 }
        #[repr(transparent)]
        pub struct NveHandle(u64);
        #[repr(usize)]
        pub enum NveWordEnum { A = 0 }
        #[repr(C)]
        pub struct NvePacked { pub a: u8 }
        #[repr(C)]
        pub struct NveAligned { pub a: u64 }
        #[repr(C)]
        pub struct NveFinalClass { pub a: u32 }
        #[repr(C)]
        pub struct NveMultiTypedef { pub y: u32 }
        #[cfg(test)]
        #[repr(C)]
        pub struct NveTestOnly { pub z: u32 }
        "#,
    )
    .unwrap();
    let mut rust_types = BTreeMap::new();
    guard::collect_rust_repr_nve_types("packages/core/abi/src/external_frame.rs", &rust_ast, &mut rust_types);
    for expected in [
        "NveVideoFrame",
        "NveFramePixelFormat",
        "NveHandle",
        "NveWordEnum",
        "NvePacked",
        "NveAligned",
        "NveFinalClass",
        "NveMultiTypedef",
    ] {
        assert!(rust_types.contains_key(expected), "missing {expected}");
    }
    assert!(!rust_types.contains_key("NveTestOnly"), "#[cfg(test)] structs must be ignored");

    let mirror_hdr = "\u{feff}\
        typedef struct NveVideoFrame { uint32_t x; } NveVideoFrame;\n\
        enum class NveFramePixelFormat : uint8_t { BGRA8 = 0 };\n\
        struct NvePacked __attribute__((packed)) { uint8_t a; };\n\
        struct alignas(8) NveAligned { uint64_t a; };\n\
        class NveFinalClass final : public Base<int, long> { uint32_t a; };\n\
        typedef __attribute__((packed)) struct { uint32_t y; } NveMultiTypedef, *NveMultiTypedefPtr;\n\
        typedef struct NveHostOnlyHelper { int a; } NveHostOnlyHelper;\n";
    let defs: Vec<String> = guard::extract_header_nve_definitions(mirror_hdr)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        defs,
        vec![
            "NveVideoFrame",
            "NveFramePixelFormat",
            "NvePacked",
            "NveAligned",
            "NveFinalClass",
            "NveMultiTypedef",
            "NveHostOnlyHelper",
        ]
    );

    // Rule C: spaced `offset_of !(`, generics `MyFfi<A, B>`, and `#[cfg(test)]` on static/macro/mod.
    let rs_rule_c = syn::parse_file(
        r#"
        #[repr(C)]
        pub struct RogueFfi<A, B> { pub a: A, pub b: B }
        const _: () = {
            assert!(offset_of !(RogueFfi<u32, u64>, a) == 0);
            assert!(core::mem::offset_of!(crate::OtherFfi<Vec<u8>, i32>, b) == 4);
        };
        #[cfg(test)]
        static TEST_OFF: usize = core::mem::offset_of!(TestStaticStruct, x);
        #[cfg(test)]
        assert_eq!(core::mem::offset_of!(TestMacroStruct, x), 0);
        #[cfg(test)]
        mod tests {
            fn ok_in_test() {
                let _ = core::mem::offset_of!(TestModStruct, x);
            }
        }
        "#,
    )
    .unwrap();
    let c_hits: Vec<String> = guard::extract_rust_offset_of_targets(&rs_rule_c)
        .into_iter()
        .map(|(ty, _)| ty)
        .collect();
    assert_eq!(c_hits, vec!["RogueFfi", "OtherFfi"]);

    // End-to-end evaluator: allowlist suppression, new violations across packages/ + hosts/,
    // and stale-baseline detection for all 3 allowlists.
    let c_inputs = vec![
        ("packages/core/host-cxx/include/nve/host/legacy.h".to_owned(),
         "typedef struct NveLegacy { uint32_t x; } NveLegacy;\nNVE_STATIC_ASSERT(offsetof(NveLegacy, x) == 0, \"x\");\n".to_owned(),
         true),
        ("hosts/apple-common/bad.h".to_owned(),
         "struct NveRogue { uint32_t x; };\nstatic_assert(__builtin_offsetof(NveRogue, x) == 0, \"x\");\n".to_owned(),
         true),
    ];
    let rust_inputs = vec![
        ("packages/core/abi/src/abi.rs".to_owned(),
         "#[repr(C)] pub struct NveLegacy { pub x: u32 }\nconst _: () = { assert!(offset_of!(NveLegacy, x) == 0); };\n".to_owned()),
        ("hosts/skia-shell/src/rogue.rs".to_owned(),
         "#[repr(C)] pub struct NveRogue { pub x: u32 }\nconst _: () = { assert!(offset_of !(NveRogue, x) == 0); };\n".to_owned()),
        ("packages/core/resources/src/allowed.rs".to_owned(),
         "const _: () = { assert!(offset_of!(AllowedFfi, x) == 0); };\n".to_owned()),
    ];
    let v = guard::evaluate_single_source_abi(
        &c_inputs,
        &rust_inputs,
        &["packages/core/host-cxx/include/nve/host/legacy.h", "packages/stale/gone.h"],
        &[("packages/core/host-cxx/include/nve/host/legacy.h", "NveLegacy"), ("packages/stale/gone.h", "NveGone")],
        &[("packages/core/resources/src/allowed.rs", "AllowedFfi"), ("packages/stale/gone.rs", "StaleFfi")],
    );
    // Allowed legacy entries produce 0 violations; rogue entries + 3 stale entries produce exact 6 violations.
    assert!(!v.iter().any(|x| x.path.ends_with("legacy.h")), "allowlisted Rule A/B must pass: {v:?}");
    assert!(!v.iter().any(|x| x.path.ends_with("allowed.rs")), "allowlisted Rule C must pass: {v:?}");
    assert!(!v.iter().any(|x| x.path.ends_with("abi.rs")), "packages/core/abi Rule C must pass: {v:?}");
    assert!(v.iter().any(|x| x.path == "hosts/apple-common/bad.h" && x.reason.contains("offsetof")));
    assert!(v.iter().any(|x| x.path == "hosts/apple-common/bad.h" && x.reason.contains("NveRogue")));
    assert!(v.iter().any(|x| x.path == "hosts/skia-shell/src/rogue.rs" && x.reason.contains("NveRogue")));
    assert!(v.iter().any(|x| x.reason.contains("Stale `RULE_A_LEGACY_FILES`")));
    assert!(v.iter().any(|x| x.reason.contains("Stale `RULE_B_LEGACY_MIRRORS`")));
    assert!(v.iter().any(|x| x.reason.contains("Stale `RULE_C_ALLOWED_OFFSET_OF`")));
    assert_eq!(v.len(), 6, "expected exactly 3 rogue + 3 stale violations: {v:?}");
}
