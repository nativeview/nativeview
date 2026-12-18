//! Positive and negative unit tests for the Direct-First Hybrid FFI invariant guards
//! (`[INV:no-legacy-os-service-ids]`, `[INV:no-oversized-retry-cache]`,
//! `[INV:direct-ffi-specs-discovered]`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_arch_invariants::direct_ffi_guard::{
    check_direct_ffi_specs_discovered, check_discovered_direct_specs,
    detect_legacy_os_service_id, detect_oversized_retry_symbol,
};
use nativeview_arch_invariants::{assert_no_violations, repo_index};
use nativeview_codegen::{CodegenError, SpecCrate};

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
        detect_legacy_os_service_id("NV_MOD_CLIPBOARD_SERVICE_ID"),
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
    let spec = |rel: &str| SpecCrate {
        package_name: "nativeview-clipboard".into(),
        crate_rel: "packages/modules/clipboard".into(),
        spec_rel: rel.into(),
        crate_dir: "packages/modules/clipboard".into(),
        spec_path: rel.into(),
        cap_dir: "clipboard".into(),
        stem: "clipboard".into(),
        swift_target: Some("NativeViewClipboardApple".into()),
        java_package: None,
        android_host_jni: true,
        cxx_abi_header_rel: Some("nv/clipboard/ClipboardHybridAbi.generated.h".into()),
        android_jni_sources: vec!["ClipboardHybridJni.generated.cpp".into()],
        android_kotlin_specs: vec!["ClipboardHybridSpec.generated.kt".into()],
    };
    let ok = "packages/modules/clipboard/src/spec.rs";
    let stray = "packages/modules/clipboard/src/other_spec.rs";
    let disk: BTreeSet<String> = [ok.to_owned()].into();
    assert!(check_discovered_direct_specs(&disk, Ok(vec![spec(ok)])).is_empty());

    let with_stray: BTreeSet<String> = [ok.to_owned(), stray.to_owned()].into();
    let v = check_discovered_direct_specs(&with_stray, Ok(vec![spec(ok)]));
    assert!(v.len() == 1 && v[0].path == stray && v[0].reason.contains("never discovers"), "{v:?}");

    let v = check_discovered_direct_specs(&BTreeSet::new(), Ok(vec![spec(ok)]));
    assert!(v.len() == 1 && v[0].reason.contains("not a file"), "{v:?}");

    let missing = CodegenError::validation("packages/modules/x/src/spec.rs: no `swift_target`");
    let v = check_discovered_direct_specs(&disk, Err(missing));
    assert!(v.len() == 1 && v[0].reason.contains("swift_target"), "{v:?}");
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("direct-ffi-guard")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// [INV:direct-ffi-specs-discovered] negative/mutation test: stray `*.nv.rs` files and stray
/// `#[nativeview_hybrid_spec]` (direct, aliased, and `#[cfg_attr]`) outside `src/spec.rs` are rejected.
#[test]
fn guard_rejects_stray_nv_rs_and_stray_hybrid_spec_attributes() {
    let stray_nv = "packages/modules/clipboard/spec/legacy.nv.rs";
    let stray_direct = "packages/modules/clipboard/src/stray_direct.rs";
    let stray_alias = "packages/modules/clipboard/src/stray_alias.rs";
    let stray_cfg_attr = "packages/modules/clipboard/src/stray_cfg_attr.rs";

    let idx = repo_index().overlaid(
        [
            (stray_nv.to_owned(), "// legacy spec\n".to_owned()),
            (
                stray_direct.to_owned(),
                "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"stray\")]\npub mod ffi {}\n"
                    .to_owned(),
            ),
            (
                stray_alias.to_owned(),
                "use nativeview_hybrid_macros::nativeview_hybrid_spec as my_spec;\n#[my_spec(namespace = \"stray\")]\npub mod ffi {}\n"
                    .to_owned(),
            ),
            (
                stray_cfg_attr.to_owned(),
                "#[cfg_attr(all(), nativeview_hybrid_spec(namespace = \"stray\"))]\npub mod ffi {}\n"
                    .to_owned(),
            ),
        ],
        &scratch_dir("stray-specs"),
    );

    let violations = check_direct_ffi_specs_discovered(&idx);
    assert!(
        violations
            .iter()
            .any(|v| v.path == stray_nv && v.reason.contains(".nv.rs")),
        "expected stray .nv.rs violation: {violations:#?}"
    );
    for stray in [stray_direct, stray_alias, stray_cfg_attr] {
        assert!(
            violations
                .iter()
                .any(|v| v.path == stray && v.reason.contains("never discovers")),
            "expected stray spec violation for {stray}: {violations:#?}"
        );
    }
}

/// [INV:direct-ffi-specs-discovered] negative/mutation test: both direct and transitive
/// `nativeview-codegen` dependencies under `packages/modules/` are rejected.
#[test]
fn guard_rejects_direct_and_transitive_nv_codegen_module_deps() {
    let base = repo_index();
    let clip_manifest_rel = "packages/modules/clipboard/Cargo.toml";
    let hap_manifest_rel = "packages/modules/haptics/Cargo.toml";

    let clip_toml = base
        .read_text(clip_manifest_rel)
        .expect("clipboard Cargo.toml")
        .replacen(
            "[dependencies]\n",
            "[dependencies]\nnativeview-codegen = { workspace = true }\n",
            1,
        );
    let hap_toml = base
        .read_text(hap_manifest_rel)
        .expect("haptics Cargo.toml")
        .replacen(
            "[dependencies]\n",
            "[dependencies]\nnativeview-clipboard = { workspace = true }\n",
            1,
        );

    let idx = base.overlaid(
        [
            (clip_manifest_rel.to_owned(), clip_toml),
            (hap_manifest_rel.to_owned(), hap_toml),
        ],
        &scratch_dir("codegen-dep"),
    );

    let violations = check_direct_ffi_specs_discovered(&idx);
    assert!(
        violations
            .iter()
            .any(|v| v.path == clip_manifest_rel && v.reason.contains("must not depend on `nativeview-codegen`")),
        "expected direct nativeview-codegen violation for clipboard: {violations:#?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.path == hap_manifest_rel && v.reason.contains("transitively depend on `nativeview-codegen`")),
        "expected transitive nativeview-codegen violation for haptics: {violations:#?}"
    );
}

/// Enforces [INV:origin-proxy-covers-all-direct-modules].
#[test]
fn origin_proxy_explicitly_classifies_every_direct_ffi_module() {
    let idx = repo_index();
    let violations = nativeview_arch_invariants::native::origin_proxy::check_origin_proxy_covers_all_direct_modules(idx);
    assert_no_violations(
        "Every Direct-FFI module under packages/modules/* must have an explicit policy entry in ORIGIN_POLICY_TABLE with deny-by-default fallback",
        &violations,
    );
}

/// Negative/mutation test for [INV:origin-proxy-covers-all-direct-modules]: dropping a module
/// entry from `ORIGIN_POLICY_TABLE` or removing the deny-by-default wildcard arm must fail.
#[test]
fn origin_proxy_guard_rejects_missing_module_and_missing_wildcard_deny() {
    let base = repo_index();
    let policy_rel = "packages/framework/guest-wasm/src/policy/mod.rs";
    let rewrite_rel = "packages/framework/guest-wasm/src/policy/rewrite.rs";

    let policy_missing_http = base
        .read_text(policy_rel)
        .expect("policy/mod.rs")
        .lines()
        .filter(|l| !l.contains("\"http\""))
        .collect::<Vec<_>>()
        .join("\n");
    let rewrite_no_deny = base
        .read_text(rewrite_rel)
        .expect("policy/rewrite.rs")
        .replace(
            "_ => ProxyAction::Deny(NvModStatus::PermissionDenied),",
            "_ => ProxyAction::Forward { req: Cow::Borrowed(req), post_reply: PostReplyAction::None },",
        );

    let idx = base.overlaid(
        [
            (policy_rel.to_owned(), policy_missing_http),
            (rewrite_rel.to_owned(), rewrite_no_deny.clone()),
        ],
        &scratch_dir("origin-proxy-neg"),
    );

    let violations = nativeview_arch_invariants::native::origin_proxy::check_origin_proxy_covers_all_direct_modules(&idx);
    assert!(
        violations
            .iter()
            .any(|v| v.reason.contains("missing from ORIGIN_POLICY_TABLE") && v.reason.contains("http")),
        "expected missing http module violation: {violations:#?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.reason.contains("deny-by-default")),
        "expected missing deny-by-default violation: {violations:#?}"
    );

    // A wildcard deny in another helper function must NOT satisfy the evaluate_call guard!
    let rewrite_decoy = format!(
        "{rewrite_no_deny}\nfn decoy_helper(x: u32) -> ProxyAction<'static> {{ match x {{ _ => ProxyAction::Deny(NvModStatus::PermissionDenied) }} }}\n"
    );
    let idx_decoy = base.overlaid(
        [(rewrite_rel.to_owned(), rewrite_decoy)],
        &scratch_dir("origin-proxy-decoy"),
    );
    let decoy_violations =
        nativeview_arch_invariants::native::origin_proxy::check_origin_proxy_covers_all_direct_modules(&idx_decoy);
    assert!(
        decoy_violations
            .iter()
            .any(|v| v.reason.contains("deny-by-default")),
        "decoy wildcard arm outside evaluate_call must still fail guard: {decoy_violations:#?}"
    );
}

/// Enforces [INV:no-literal-service-ids]: zero hand-written/copied literal service IDs and
/// collision-free automatic XXH64 IDs strictly outside reserved core ranges across all specs.
#[test]
fn no_literal_service_ids_and_collision_free_automatic_ids() {
    let idx = repo_index();
    let violations = nativeview_arch_invariants::native::service_ids::check_no_literal_service_ids(idx);
    assert_no_violations(
        "Zero hand-copied literal service IDs and collision-free automatic XXH64 IDs outside reserved core ranges",
        &violations,
    );

    // Negative checks: literal service ID definitions and assertions must be caught.
    assert!(nativeview_arch_invariants::native::service_ids::detect_literal_service_id(
        "pub const SVC_CLIPBOARD: u32 = 0x0010;"
    )
    .is_some());
    assert!(nativeview_arch_invariants::native::service_ids::detect_literal_service_id(
        "#define NV_MOD_CLIPBOARD_SERVICE_ID 0x0010u"
    )
    .is_some());
    assert!(nativeview_arch_invariants::native::service_ids::detect_literal_service_id(
        "assertEquals(0x0018, StorageDirectConstants.SERVICE_ID)"
    )
    .is_some());
    assert!(nativeview_arch_invariants::native::service_ids::detect_literal_service_id(
        "pub const SVC_CLIPBOARD: u32 = nativeview_clipboard::NV_MOD_CLIPBOARD_SERVICE_ID.raw();"
    )
    .is_none());
    assert!(nativeview_arch_invariants::native::service_ids::detect_literal_service_id(
        "assertTrue(StorageDirectConstants.SERVICE_ID >= 0x10000000)"
    )
    .is_none());
}
