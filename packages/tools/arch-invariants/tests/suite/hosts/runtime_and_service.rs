//! Static host runtime mirrors and in-place validators, and the single-binary service boundary
//! (`ServiceSlots`, no legacy OS service ids, no oversized retry cache).

use nativeview_arch_invariants::{
    assert_no_violations, dag, direct_ffi_guard, host_runtimes, repo_index,
    Violation,
};

/// The static host runtimes (`packages/core/host-*`) mirror status codes, `FieldKind`, value tags,
/// limits, and `Length` tags by hand: every copy must match the Rust source. (Golden XXH64 vectors
/// are generated from `nativeview_hash` by `nv codegen abi`.)
#[test]
fn host_runtime_mirrors_match_rust_sources() {
    let idx = repo_index();
    assert_no_violations(
        "Host runtime mirrors match nativeview_abi / nativeview_store",
        &host_runtimes::check_host_runtime_mirrors(idx),
    );
}

/// The `NvBinValue` validators of every managed host runtime check strings and skip bytes in place:
/// no view, slice, copy, or decoded string (allocation-free validation, enforced mechanically).
#[test]
fn host_runtime_validators_stay_in_place() {
    let idx = repo_index();
    assert_no_violations(
        "Host runtime BinReader validators never view, copy, or decode",
        &host_runtimes::check_in_place_validators(idx),
    );
}

/// Enforces [INV:no-duplicate-host-runtime]: backends, host shells and packs never redeclare a type
/// of the host runtimes (`packages/core/host-*`).
#[test]
fn no_duplicate_host_runtime_types() {
    use nativeview_arch_invariants::host_runtimes::duplicates::{
        canonical_host_types, check_no_duplicate_host_runtime, HostRuntimeFamily::{Cxx, Dart, Jvm, Script, Swift},
        CANONICAL_HOST_ROOTS, CONSUMER_ROOTS,
    };
    let idx = repo_index();
    for root in CANONICAL_HOST_ROOTS.iter().chain(CONSUMER_ROOTS) {
        assert!(idx.tracked.iter().any(|rel| rel.starts_with(root)), "`{root}` holds no tracked file");
    }
    let canonical = canonical_host_types(idx).top_level;
    for (family, name) in [(Swift, "SceneReader"), (Jvm, "Transport"), (Dart, "SceneReader"), (Cxx, "SceneReader"), (Script, "SceneReader")] {
        assert!(canonical.contains_key(&(family, name.to_string())), "the host runtime scan must index {family:?} `{name}` so it cannot pass vacuously");
    }
    assert_no_violations(
        "Backends, hosts and packs never redeclare host runtime types ([INV:no-duplicate-host-runtime])",
        &check_no_duplicate_host_runtime(idx),
    );
}

/// Enforces [INV:service-slots-single-binary]: `ServiceSlots` and `ServiceHandle` rely on
/// Rust-only `TypeId` + `Arc<dyn Trait>` and MUST NEVER cross the C ABI or `dlopen` loader
/// boundary (`packages/core/abi`, `packages/core/engine/src/app/c_abi/`,
/// `packages/core/engine/src/loader/`, `packages/core/runtime/src/app.rs`).
#[test]
fn service_slots_stay_single_binary_only() {
    use syn::visit::{self, Visit};

    struct ServiceSlotIdentFinder<'a> {
        rel: &'a str,
        raw: &'a str,
        out: &'a mut Vec<Violation>,
    }

    impl<'ast> Visit<'ast> for ServiceSlotIdentFinder<'_> {
        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            let name = ident.to_string();
            if name == "ServiceSlots" || name == "ServiceHandle" {
                let ln = ident.span().start().line;
                self.out.push(Violation::new(
                    self.rel,
                    ln,
                    nativeview_arch_invariants::line_at(self.raw, ln),
                    format!(
                        "`{name}` is single-binary only and must never appear in C-ABI/dlopen boundary file `{}`",
                        self.rel
                    ),
                ));
            }
            visit::visit_ident(self, ident);
        }
    }

    let idx = repo_index();
    let mut files = idx.rs_files_under("packages/core/abi/src");
    files.extend(idx.rs_files_under("packages/core/engine/src/app/c_abi"));
    files.extend(idx.rs_files_under("packages/core/engine/src/loader"));
    files.push("packages/core/runtime/src/app.rs".to_owned());
    let mut scanned = 0usize;
    let mut violations = Vec::new();
    for rel in files {
        if idx.is_test_tooling(&rel) {
            continue;
        }
        let Some(parsed) = idx.parse_rust(&rel) else {
            continue;
        };
        scanned += 1;
        ServiceSlotIdentFinder {
            rel: &rel,
            raw: &parsed.raw,
            out: &mut violations,
        }
        .visit_file(&parsed.ast);
    }
    assert!(
        scanned >= 3,
        "service_slots_stay_single_binary_only must visit packages/core/abi, loader.rs, and app.rs"
    );
    assert_no_violations(
        "Zero ServiceSlots / ServiceHandle references across C ABI and dlopen boundaries",
        &violations,
    );
}

/// Enforces [INV:no-legacy-os-service-ids]: retired `SERVICE_CLIPBOARD..SERVICE_HAPTICS` and
/// `SERVICE_NOTIFICATIONS` must never be re-introduced (only lean `SERVICE_CHANNEL` and
/// `SERVICE_WINDOW` remain on `NV_IFACE_HOST = 5`).
#[test]
fn no_legacy_os_service_ids() {
    let idx = repo_index();
    assert_no_violations(
        "Zero legacy OS service IDs (`SERVICE_CLIPBOARD..SERVICE_HAPTICS`, `SERVICE_NOTIFICATIONS`)",
        &direct_ffi_guard::check_no_legacy_os_service_ids(idx),
    );
}

/// Enforces [INV:no-oversized-retry-cache]: retired 4 KiB retry cache plumbing
/// (`OversizedRetryCache`, `dispatch_ffi_invoke_with_cache`, `HostServiceByteTransport`,
/// `CallbackRetryIds`, `dispatch_wire_to_reply`, `wire_transport.rs`) must never be re-introduced.
#[test]
fn no_oversized_retry_cache() {
    let idx = repo_index();
    assert_no_violations(
        "Zero legacy 4 KiB oversized retry-cache plumbing across workspace",
        &direct_ffi_guard::check_no_oversized_retry_cache(idx),
    );
}

/// Enforces [INV:direct-ffi-specs-discovered]: zero legacy `.nv.rs` files, every
/// `#[nativeview_hybrid_spec]` under `packages/modules` lives at `packages/modules/<cap>/src/spec.rs`
/// with its Swift target metadata, and zero capability modules depend on `nativeview-codegen`.
#[test]
fn direct_ffi_specs_discovered() {
    let idx = repo_index();
    assert_no_violations(
        "Every module `src/spec.rs` Direct-FFI spec is discovered by `nv codegen abi` with zero `nativeview-codegen` deps",
        &direct_ffi_guard::check_direct_ffi_specs_discovered(idx),
    );
}

/// Enforces [INV:desktop-zero-gtk3-muda-tray-icon]: zero direct or transitive dependency on
/// `gtk`, `gtk-sys`, `gdk`, `muda`, `tray-icon`, `libappindicator`, or `libappindicator-sys`
/// across all workspace crates & hosts.
#[test]
fn desktop_zero_gtk3_muda_tray_icon() {
    let idx = repo_index();
    assert_no_violations(
        "Zero direct or transitive GTK3 / muda / tray-icon / libappindicator dependencies workspace-wide",
        &dag::check_desktop_zero_gtk3_muda_tray_icon(&idx.graph),
    );
}

/// Enforces [INV:direct-batch-zero-alloc-and-parity]: Phase 5 `#[batchable]` command-buffer ABI
/// constants, Rust/C11 layout-lock parity on batchable specs, zero `submit_batch` overhead on
/// non-batchable specs, non-overlap with `FlatOpStreamDesc`, and positive-controlled
/// `CountingAlloc` batch guards.
#[test]
fn direct_batch_zero_alloc_and_parity() {
    let idx = repo_index();
    assert_no_violations(
        "Direct-First Phase 5 #[batchable] zero-alloc guards, ABI constants, non-overlap, and Rust/C11 layout-lock parity",
        &direct_ffi_guard::check_direct_batch_zero_alloc_and_parity(idx),
    );
}
