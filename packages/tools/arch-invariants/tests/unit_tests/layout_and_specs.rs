//! Sync layout locks, retired acronyms and Direct-FFI batch parity.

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
        #[nve_hybrid_spec(namespace = "unit_batch")]
        pub mod ffi {
            #[nve_hybrid_module(name = "Mini", binding = "direct", impl = "host", interface_id = 0x2201)]
            #[batchable]
            pub trait MiniSpec {
                fn ping(&self, x: u32) -> Result<(), NveModStatus>;
            }
        }
        "#,
    )
    .expect("parse batch spec");
    let non_batch_spec = nve_codegen::parse_hybrid_rust_spec(
        r#"
        #[nve_hybrid_spec(namespace = "unit_plain")]
        pub mod ffi {
            #[nve_hybrid_module(name = "Plain", binding = "direct", impl = "host", interface_id = 0x2202)]
            pub trait PlainSpec {
                fn ping(&self, x: u32) -> Result<(), NveModStatus>;
            }
        }
        "#,
    )
    .expect("parse plain spec");

    let missing = nve_arch_invariants::direct_ffi_guard::verify_batch_spec_codegen_parity(
        "mini.rs",
        &batch_spec,
        "pub struct NveModMiniHostOps {}",
        "typedef struct NveModMiniHostOps {} NveModMiniHostOps;",
    );
    assert_eq!(missing.len(), 2, "expected missing Rust + C11 lock violations: {missing:?}");

    let leak = nve_arch_invariants::direct_ffi_guard::verify_batch_spec_codegen_parity(
        "plain.rs",
        &non_batch_spec,
        "pub submit_batch: Option<fn()>",
        "int32_t (*submit_batch)(void);",
    );
    assert_eq!(leak.len(), 2, "expected non-batchable Rust + C11 leak violations: {leak:?}");
}
