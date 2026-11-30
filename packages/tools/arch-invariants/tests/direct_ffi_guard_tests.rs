//! Positive and negative unit tests for the Direct-First Hybrid FFI invariant guards
//! (`[INV:no-legacy-os-service-ids]`, `[INV:no-oversized-retry-cache]`,
//! `[INV:direct-ffi-specs-discovered]`).

use std::collections::BTreeSet;

use nve_arch_invariants::direct_ffi_guard::{
    check_discovered_direct_specs, detect_legacy_os_service_id, detect_oversized_retry_symbol,
};
use nve_codegen::{CodegenError, DirectSpec};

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

/// [INV:direct-ffi-specs-discovered] mutation: a spec discovery misses, a discovered path that is
/// not on disk, and a discovery error (missing `swift_target` metadata) each fail.
#[test]
fn discovered_direct_specs_must_match_disk() {
    let spec = |rel: &str| DirectSpec {
        spec_rel: rel.into(),
        path: rel.into(),
        cap_dir: "clipboard".into(),
        stem: "clipboard".into(),
        swift_target: "NveClipboardApple".into(),
    };
    let ok = "packages/modules/clipboard/spec/clipboard.nve.rs";
    let stray = "packages/modules/clipboard/apple/clipboard.nve.rs";
    let disk: BTreeSet<String> = [ok.to_owned()].into();
    assert!(check_discovered_direct_specs(&disk, Ok(vec![spec(ok)])).is_empty());

    let with_stray: BTreeSet<String> = [ok.to_owned(), stray.to_owned()].into();
    let v = check_discovered_direct_specs(&with_stray, Ok(vec![spec(ok)]));
    assert!(v.len() == 1 && v[0].path == stray && v[0].reason.contains("never discovers"), "{v:?}");

    let v = check_discovered_direct_specs(&BTreeSet::new(), Ok(vec![spec(ok)]));
    assert!(v.len() == 1 && v[0].reason.contains("not a file"), "{v:?}");

    let missing = CodegenError::validation("packages/modules/x/spec/x.nve.rs: no `swift_target`");
    let v = check_discovered_direct_specs(&disk, Err(missing));
    assert!(v.len() == 1 && v[0].reason.contains("swift_target"), "{v:?}");
}
