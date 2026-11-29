//! Positive and negative unit tests for the Direct-First Hybrid FFI invariant guards
//! (`[INV:no-legacy-os-service-ids]`, `[INV:no-oversized-retry-cache]`,
//! `[INV:direct-ffi-specs-registered-in-codegen]`).

use nve_arch_invariants::direct_ffi_guard::{
    detect_legacy_os_service_id, detect_oversized_retry_symbol, extract_registered_direct_specs,
};

#[test]
fn detects_banned_legacy_os_service_ids_as_whole_identifiers_only() {
    assert_eq!(
        detect_legacy_os_service_id("invoke(SERVICE_CLIPBOARD, 1)"),
        Some("SERVICE_CLIPBOARD")
    );
    assert_eq!(
        detect_legacy_os_service_id("const X: u32 = SERVICE_SYSTEM_ENV;"),
        Some("SERVICE_SYSTEM_ENV")
    );
    assert_eq!(
        detect_legacy_os_service_id("pub const SERVICE_NOTIFICATIONS: u32 = 0x15;"),
        Some("SERVICE_NOTIFICATIONS")
    );
    // Allowed lean IDs & new Direct-FFI IDs must pass cleanly.
    assert_eq!(detect_legacy_os_service_id("SERVICE_CHANNEL"), None);
    assert_eq!(detect_legacy_os_service_id("SERVICE_WINDOW"), None);
    assert_eq!(
        detect_legacy_os_service_id("NVE_MOD_CLIPBOARD_SERVICE_ID"),
        None
    );
    assert_eq!(
        detect_legacy_os_service_id("MY_SERVICE_CLIPBOARD_HELPER"),
        None
    );
}

#[test]
fn detects_banned_oversized_retry_symbols_as_whole_identifiers_only() {
    assert_eq!(
        detect_oversized_retry_symbol("retry: OversizedRetryCache::new()"),
        Some("OversizedRetryCache")
    );
    assert_eq!(
        detect_oversized_retry_symbol("dispatch_ffi_invoke_with_cache::<H>(ctx)"),
        Some("dispatch_ffi_invoke_with_cache")
    );
    assert_eq!(
        detect_oversized_retry_symbol("HostServiceByteTransport::new(&host)"),
        Some("HostServiceByteTransport")
    );
    assert_eq!(
        detect_oversized_retry_symbol("struct CallbackRetryIds;"),
        Some("CallbackRetryIds")
    );
    assert_eq!(
        detect_oversized_retry_symbol("dispatch_wire_to_reply(buf)"),
        Some("dispatch_wire_to_reply")
    );
    assert_eq!(detect_oversized_retry_symbol("dispatch_ffi_invoke"), None);
    assert_eq!(detect_oversized_retry_symbol("PairByteTransport"), None);
}

#[test]
fn extracts_builtin_direct_specs_from_syn_ast_and_rejects_malformed_defs() {
    let valid = r#"
        pub(crate) const BUILTIN_DIRECT_SPECS: &[DirectSpecTarget] = &[
            DirectSpecTarget {
                spec_rel: "packages/modules/clipboard/spec/clipboard.nve.rs",
                cap_dir: "clipboard",
                stem: "clipboard",
                swift_target: "NveClipboardApple",
            },
            DirectSpecTarget {
                spec_rel: "packages/modules/haptics/spec/haptics.nve.rs",
                cap_dir: "haptics",
                stem: "haptics",
                swift_target: "NveHapticsApple",
            },
        ];
    "#;
    let specs = extract_registered_direct_specs(valid).expect("valid BUILTIN_DIRECT_SPECS");
    assert_eq!(specs.len(), 2);
    assert!(specs.contains("packages/modules/clipboard/spec/clipboard.nve.rs"));
    assert!(specs.contains("packages/modules/haptics/spec/haptics.nve.rs"));

    assert!(extract_registered_direct_specs("const OTHER: usize = 1;").is_err());
    assert!(
        extract_registered_direct_specs(
            "const BUILTIN_DIRECT_SPECS: &[DirectSpecTarget] = &[DirectSpecTarget { cap_dir: \"a\" }];"
        )
        .is_err()
    );
}
