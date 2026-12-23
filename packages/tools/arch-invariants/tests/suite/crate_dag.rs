//! Workspace architectural invariant suite: crate DAG boundaries and cross-file `syn` AST checks
//! (see `tests/suite/unit_tests/` for synthetic positive/negative unit tests).

use nativeview_arch_invariants::{
    assert_no_violations, assert_staged_ratchet, ast_enums, ast_layout, core_tables_guard, dag,
    dup_functions, examples_dag, hot_path, image_eviction_guard, is_self_invariant_file,
    link_eviction_guard, manifest_boundaries, native_build, repo_index, rpc_dag,
    single_source_abi_guard, table_semantics_eviction_guard, text_input_eviction_guard, Stage,
};

// ============================================================================
// Workspace DAG invariants (`guppy` + `target-spec`)
// ============================================================================

/// Enforces [INV:module-and-host-boundaries].
#[test]
fn no_sdk_library_crates_in_hosts_and_zero_packages_to_hosts_deps() {
    let idx = repo_index();
    let mut violations = manifest_boundaries::check_multi_language_module_and_host_boundaries(idx);
    violations.extend(dag::check_packages_to_hosts_deps(&idx.graph));
    violations.extend(examples_dag::check_packages_zero_example_deps(&idx.graph));
    assert_no_violations(
        "No SDK library targets in hosts/, no packages/** -> hosts/**, no packages/backends/** -> packages/modules/** (all languages), and no packages/** -> examples/**",
        &violations,
    );
}

/// Enforces [INV:app-export-leaf-only].
#[test]
fn nv_get_interface_exported_only_from_leaf_packages() {
    assert_no_violations(
        "export_nv_app!(App) (nv_get_interface) only in packages without [[bin]] targets or workspace dependents",
        &dag::app_export::check_app_export_leaf_only(repo_index()),
    );
}

/// Enforces [INV:zero-dioxus].
#[test]
fn repository_has_zero_dioxus() {
    assert_no_violations(
        "Zero Dioxus manifests, lockfile entries, imports, or rsx! invocations",
        &dag::check_zero_dioxus(repo_index()),
    );
}

/// Enforces [INV:core-zero-platform-crates].
#[test]
fn core_crates_zero_platform_dependencies() {
    let idx = repo_index();
    assert_no_violations(
        "Platform-agnostic packages/core/*",
        &dag::check_core_zero_platform_crates(&idx.graph),
    );
}

/// Enforces [INV:core-zero-native-cxx].
#[test]
fn core_crates_compile_zero_native_cxx() {
    let idx = repo_index();
    assert_no_violations(
        "packages/core/* Rust crates compile zero native C/C++",
        &native_build::check_core_zero_native_cxx(idx),
    );
}

/// Enforces [INV:zero-runtime-serde-json] and [INV:module-and-host-boundaries].
#[test]
fn core_backends_modules_zero_serde_json_and_zero_module_deps() {
    let idx = repo_index();
    let mut violations = dag::check_zero_serde_json(&idx.graph);
    violations.extend(dag::check_core_backend_module_deps(&idx.graph));
    violations.extend(dag::check_web_backend_new_auto_reg(idx));
    assert_no_violations(
        "Zero runtime serde_json, zero core/backend -> modules deps, zero WebBackend::new auto-reg",
        &violations,
    );
}

/// Enforces [INV:companion-runtime-zero-wasm].
#[test]
fn companion_runtime_has_zero_wasm_dependencies() {
    let idx = repo_index();
    assert_no_violations(
        "packages/core/runtime must never depend directly or transitively on wasmi, wasmtime, nativeview-guest-wasm, or nativeview-companion",
        &dag::check_companion_runtime_zero_wasm(&idx.graph),
    );
}

/// Enforces [INV:module-and-host-boundaries].
#[test]
fn module_root_spec_purity_and_wasm32_dev_dep_gating() {
    let idx = repo_index();
    let violations = dag::check_module_root_spec_and_wasm32_dev_deps(&idx.graph);
    assert_no_violations(
        "Module root spec purity, no web+skia feature mix, and real target-spec wasm32 dev-dep gating",
        &violations,
    );
}

/// Enforces [INV:zero-fnv1a].
#[test]
fn zero_fnv_crate_dependency_workspace_wide() {
    let idx = repo_index();
    let violations = rpc_dag::check_zero_fnv_crate_dep(&idx.graph);
    assert_no_violations("Zero `fnv` crate dependency across workspace", &violations);
}

/// Enforces [INV:zero-runtime-serde-json] and [INV:sync-sans-io-purity].
#[test]
fn framework_rpc_and_server_layer_purity() {
    let idx = repo_index();
    assert!(
        rpc_dag::workspace_has_sync_crate(&idx.graph),
        "expected `packages/framework/sync` to be registered and scanned by [INV:sync-sans-io-purity]"
    );
    assert!(
        rpc_dag::workspace_has_sync_view_and_web_crates(&idx.graph),
        "expected `packages/framework/sync-view` and `packages/framework/sync-web` to be registered and scanned by purity guards"
    );
    assert!(
        rpc_dag::workspace_has_sync_server_crate(&idx.graph),
        "expected `packages/framework/sync-server` to be registered and scanned by purity guards (zero axum + zero serde_json)"
    );
    let violations = rpc_dag::check_framework_rpc_server_purity(&idx.graph);
    assert_no_violations(
        "Framework RPC/server/sync layer purity (zero serde_json; zero tokio/hyper/axum/wasip2/smol/tungstenite/web-sys in sans-I/O crates; zero core -> framework deps)",
        &violations,
    );
}

/// Enforces [INV:no-image-in-core-or-backends].
#[test]
fn no_image_in_core_or_backends() {
    let idx = repo_index();
    let violations = image_eviction_guard::check_no_image_in_core_or_backends(idx);
    assert_no_violations(
        "Zero NV Image/ImageFit/ImageSampling/ImageSrc/ImageCache/ImageDestRect definitions or references in packages/core/* and packages/backends/* ([INV:no-image-in-core-or-backends])",
        &violations,
    );
}

/// Enforces [INV:no-link-in-core-or-backends].
#[test]
fn no_link_in_core_or_backends() {
    let idx = repo_index();
    let violations = link_eviction_guard::check_no_link_in_core_or_backends(idx);
    assert_no_violations(
        "Zero NV Link/LinkTarget/LinkRel/LinkValue/NV_TEXT_RUN_FLAG_LINK/NodeKind::Link/openable_link definitions or references in packages/core/* and packages/backends/* ([INV:no-link-in-core-or-backends])",
        &violations,
    );
}

/// Enforces [INV:no-text-input-in-core-or-backends].
#[test]
fn no_text_input_in_core_or_backends() {
    let idx = repo_index();
    let violations = text_input_eviction_guard::check_no_text_input_in_core_or_backends(idx);
    assert_no_violations(
        "Zero NV TextInput/InputKind/InputMode/AutofillHint/TextInputEvent/ValueGeneration/ControlledText definitions or references in packages/core/* and packages/backends/* ([INV:no-text-input-in-core-or-backends])",
        &violations,
    );
}

/// Enforces [INV:no-table-semantics-in-core-or-backends].
#[test]
fn no_table_semantics_in_core_or_backends() {
    let idx = repo_index();
    let violations = table_semantics_eviction_guard::check_no_table_semantics_in_core_or_backends(idx);
    assert_no_violations(
        "Zero NV TableSemantics/AriaSortDirection/nv.table_semantics definitions or references in packages/core/* and packages/backends/* ([INV:no-table-semantics-in-core-or-backends])",
        &violations,
    );
}

/// Enforces [INV:core-tables-minimal-box-set].
#[test]
fn core_tables_minimal_box_set() {
    let idx = repo_index();
    let violations = core_tables_guard::check_core_tables_minimal_box_set(idx);
    assert_no_violations(
        "CORE_TABLE_DESCS must contain the exact 15 universal box/style/interaction/a11y/scroll/overlay/shared-transition core tables ([INV:core-tables-minimal-box-set])",
        &violations,
    );
}

/// Enforces [INV:core-tables-schema-only].
#[test]
fn core_tables_schema_only() {
    let idx = repo_index();
    let violations = nativeview_arch_invariants::scene::schema_only::check_core_tables_schema_only(idx);
    assert_no_violations(
        "packages/core/tables/src/ must contain only allowlisted core table schemas, direct field codecs, RowPatch builders, and cascade predicates ([INV:core-tables-schema-only])",
        &violations,
    );
}

/// Enforces [INV:interaction-zero-word-growth].
#[test]
fn interaction_table_zero_word_growth() {
    let violations = core_tables_guard::check_interaction_zero_word_growth();
    assert_no_violations(
        "Interaction table must remain exactly 5 words (Interaction::DESC.defaults.len() == 5) and InteractionState must remain 4 bytes ([INV:interaction-zero-word-growth])",
        &violations,
    );
}

/// Enforces [INV:zero-runtime-class-parsing].
#[test]
fn zero_runtime_class_parsing_in_core_ui_and_backends() {
    let idx = repo_index();
    let ws_names: std::collections::BTreeSet<&str> = idx
        .graph
        .workspace()
        .iter()
        .map(|p| p.name())
        .collect();
    assert!(
        ws_names.contains(dag::STYLE_SYNTAX_CRATE),
        "expected `{}` in workspace so [INV:zero-runtime-class-parsing] cannot pass vacuously",
        dag::STYLE_SYNTAX_CRATE
    );
    for &crate_name in dag::FORBIDDEN_STYLE_SYNTAX_RUNTIME_CRATES {
        assert!(
            ws_names.contains(crate_name),
            "expected forbidden runtime crate `{crate_name}` in workspace so [INV:zero-runtime-class-parsing] cannot pass vacuously"
        );
    }
    let violations = dag::check_zero_runtime_class_parsing(&idx.graph);
    assert_no_violations(
        "nativeview-style-syntax must never be a normal runtime dependency of core, UI, or backend crates ([INV:zero-runtime-class-parsing])",
        &violations,
    );
}

/// Enforces [INV:wasm-guest-zero-web-sys].
#[test]
fn wasm_guest_framework_crates_zero_web_sys() {
    let idx = repo_index();
    let ws_names: std::collections::BTreeSet<&str> = idx
        .graph
        .workspace()
        .iter()
        .map(|p| p.name())
        .collect();
    for &crate_name in dag::WASM_GUEST_CLEAN_CRATES {
        assert!(
            ws_names.contains(crate_name),
            "expected `{crate_name}` in workspace so [INV:wasm-guest-zero-web-sys] cannot pass vacuously"
        );
    }
    let violations = dag::check_wasm_guest_zero_web_sys(&idx.graph);
    assert_no_violations(
        "Non-browser wasm32 framework crates (`--no-default-features` and non-browser feature sets) must have zero `wasm-bindgen`/`web-sys`/`js-sys` edges ([INV:wasm-guest-zero-web-sys])",
        &violations,
    );
}

/// Enforces [INV:web-no-taffy].
#[test]
fn web_crates_zero_taffy_on_wasm32() {
    let idx = repo_index();
    let ws_names: std::collections::BTreeSet<&str> = idx
        .graph
        .workspace()
        .iter()
        .map(|p| p.name())
        .collect();
    for &crate_name in dag::WEB_NO_TAFFY_CRATES {
        assert!(
            ws_names.contains(crate_name),
            "expected `{crate_name}` in workspace so [INV:web-no-taffy] cannot pass vacuously"
        );
    }
    let violations = dag::check_web_no_taffy(&idx.graph);
    assert_no_violations(
        "Web wasm32 builds (`nativeview-layout` default, `nativeview-backend-web`, `nativeview-primitives`, `nativeview-ui`, `nativeview-web-shell`, `nativeview-docs-site`, `nativeview-inspector-web`) must never pull `taffy` ([INV:web-no-taffy])",
        &violations,
    );
}

/// Enforces [INV:web-client-no-ssr].
#[test]
fn web_clients_zero_ssr_and_base64_on_wasm32() {
    let idx = repo_index();
    let ws_names: std::collections::BTreeSet<&str> = idx
        .graph
        .workspace()
        .iter()
        .map(|p| p.name())
        .collect();
    for &crate_name in dag::WEB_ZERO_BASE64_AND_SSR_CRATES
        .iter()
        .chain(dag::WEB_CLIENT_NO_SSR_CRATES.iter())
    {
        assert!(
            ws_names.contains(crate_name),
            "expected `{crate_name}` in workspace so [INV:web-client-no-ssr] cannot pass vacuously"
        );
    }
    let violations = dag::check_web_client_no_ssr(&idx.graph);
    assert_no_violations(
        "Web backend/runtime default & hydrate builds (`nativeview-backend-web`, `nativeview-backend-web-runtime`, `nativeview` web-core/web-hydrate) must pull zero `base64`/`ssr`, and hydrating/CSR web clients must never enable `nativeview-backend-web/ssr` on wasm32 ([INV:web-client-no-ssr])",
        &violations,
    );
}

/// Enforces [INV:core-view-minimal-deps].
#[test]
fn core_view_minimal_deps_on_wasm32() {
    let idx = repo_index();
    let ws_names: std::collections::BTreeSet<&str> = idx
        .graph
        .workspace()
        .iter()
        .map(|p| p.name())
        .collect();
    for &crate_name in dag::CORE_VIEW_MINIMAL_CRATES {
        assert!(
            ws_names.contains(crate_name),
            "expected `{crate_name}` in workspace so [INV:core-view-minimal-deps] cannot pass vacuously"
        );
    }
    let violations = dag::check_core_view_minimal_deps(&idx.graph);
    assert_no_violations(
        "Minimal `nativeview-view` and foundational core crates (`nativeview-{view,reactive,store,tables,interop,style,engine}`) must have zero `serde`, `unicode-segmentation`, or `nativeview-physics` in normal wasm32 builds ([INV:core-view-minimal-deps])",
        &violations,
    );
}

/// Enforces [INV:ui-minimal-deps].
#[test]
fn ui_and_markdown_minimal_deps_on_wasm32() {
    let idx = repo_index();
    let ws_names: std::collections::BTreeSet<&str> = idx
        .graph
        .workspace()
        .iter()
        .map(|p| p.name())
        .collect();
    for &crate_name in dag::UI_MINIMAL_CRATES {
        assert!(
            ws_names.contains(crate_name),
            "expected `{crate_name}` in workspace so [INV:ui-minimal-deps] cannot pass vacuously"
        );
    }
    let violations = dag::check_ui_minimal_deps(&idx.graph);
    assert_no_violations(
        "`nativeview-ui` (`--no-default-features` and default), `nativeview-primitives` (`--no-default-features`), and `nativeview-markdown` (default) must keep optional widget crates opt-in on wasm32 ([INV:ui-minimal-deps])",
        &violations,
    );
}

/// Enforces [INV:pack-manifest-sync].
#[test]
fn pack_manifest_sync() {
    let idx = repo_index();
    let violations = manifest_boundaries::packs::check_pack_manifest_sync(idx);
    assert_no_violations(
        "Standard component packs (standard-{swift,android,flutter}) manifests and registration entrypoints must stay in sync with module leaves ([INV:pack-manifest-sync])",
        &violations,
    );
}

/// Enforces [INV:android-test-settings-sync].
#[test]
fn android_gradle_test_settings_sync() {
    let idx = repo_index();
    let violations = manifest_boundaries::test_settings::check_android_gradle_test_settings_sync(idx);
    assert_no_violations(
        "Every Android library leaf under packages/modules/*/{android,compose}, standalone-tested flutter/android, framework/*/{android,compose}, backends, and packs must be registered in gradle/test-settings.gradle.kts ([INV:android-test-settings-sync])",
        &violations,
    );
}

/// Enforces [INV:zero-overhead-component-dispatch].
#[test]
fn zero_overhead_component_dispatch_in_backends() {
    let idx = repo_index();
    let violations = hot_path::check_zero_overhead_component_dispatch(idx);
    assert_no_violations(
        "Zero linear registry.iter().any scans, zero HashMap<(NodeId, TableSlot), ...>, and zero string-literal evicted component table names in packages/backends/* ([INV:zero-overhead-component-dispatch])",
        &violations,
    );
}

// ============================================================================
// Cross-file `syn` AST invariants
// ============================================================================

/// Enforces [INV:no-duplicate-enum-match-arms].
#[test]
fn no_duplicate_enum_match_arms_workspace_wide() {
    let idx = repo_index();
    let violations = ast_enums::check_duplicate_enum_match_arms(idx);
    assert_no_violations(
        "Zero duplicated enum match/assignment tables (same-file & cross-file, same-direction & mirrored)",
        &violations,
    );
}

/// Enforces [INV:no-duplicate-functions].
#[test]
fn no_duplicate_functions_workspace_wide() {
    let idx = repo_index();
    let report = dup_functions::check_duplicate_functions(idx);
    assert!(
        report.functions > 10_000,
        "the duplicate function scan must extract the workspace's functions so it cannot pass vacuously (got {})",
        report.functions
    );
    assert_no_violations(
        "Zero duplicate functions (R1: identical alpha-renamed bodies >= 30 tokens; R2: same-name free functions >= 10 tokens across files)",
        &report.violations,
    );
}

/// Enforces [INV:no-manual-repr-enum-converters].
#[test]
fn no_manual_repr_enum_converters() {
    let idx = repo_index();
    let all_owned = ast_enums::collect_workspace_prod_rs(idx);
    let all_refs: Vec<_> = all_owned
        .iter()
        .map(|f| {
            let crate_key = f
                .crate_name
                .clone()
                .unwrap_or_else(|| f.rel.clone());
            (f.rel.clone(), crate_key, f.parsed.raw.as_str(), &f.parsed.ast)
        })
        .collect();
    assert!(!all_refs.is_empty());
    let mut violations = Vec::new();
    ast_enums::scan_manual_repr_enum_converters_with_crates(&all_refs, &mut violations);
    assert_no_violations(
        "Zero hand-written integer-to-enum converters for #[repr(<int>)] unit enums (derive ReprEnum / WordEnum / NvCodec)",
        &violations,
    );
}

#[test]
fn cross_file_enums_converters_and_match_tables() {
    let idx = repo_index();
    let all_owned = ast_enums::collect_workspace_prod_rs(idx);
    let mut violations = Vec::new();

    for f in &all_owned {
        if f.rel.starts_with("packages/") {
            ast_enums::scan_match_tables(&f.rel, &f.parsed.raw, &f.parsed.ast, &mut violations);
        }
    }

    let all_refs: Vec<_> = all_owned
        .iter()
        .map(|f| (f.rel.clone(), f.parsed.raw.as_str(), &f.parsed.ast))
        .collect();
    assert!(!all_refs.is_empty());
    ast_enums::scan_duplicate_enums_and_converters(&all_refs, &mut violations);

    assert_staged_ratchet(
        Stage::Post1B1D,
        "Cross-file duplicate enums, redundant NV->NV converters, discriminant matches, core str tables",
        56,
        &violations,
    );
}

/// Enforces [INV:abi-repr-c-locks].
#[test]
fn cross_file_repr_c_abi_layout_asserts_and_cache_line_locks() {
    let idx = repo_index();
    let collect = |prefix: &str| {
        idx.rs_files_under(prefix)
            .into_iter()
            .filter(|r| !idx.is_test_tooling(r))
            .filter_map(|r| idx.parse_rust(&r).map(|p| (r, p)))
            .collect::<Vec<_>>()
    };
    let abi_owned = collect("packages/core/abi/src");
    let store_owned = collect("packages/core/store/src");
    assert!(!abi_owned.is_empty() && !store_owned.is_empty());

    let abi_refs: Vec<_> = abi_owned.iter().map(|(r, p)| (r.clone(), &p.ast)).collect();
    let store_refs: Vec<_> = store_owned.iter().map(|(r, p)| (r.clone(), &p.ast)).collect();
    let violations = ast_layout::scan_repr_c_abi_locks(&abi_refs, &store_refs);

    assert_no_violations(
        "Cross-file #[repr(C)] ABI layout asserts & cache-line locks (NodeRow=32, NvNodeRow=32, NvEvent=64)",
        &violations,
    );
}

/// Enforces [INV:single-source-generated-abi].
#[test]
fn single_source_generated_abi_no_hand_written_mirrors_or_ad_hoc_offset_of() {
    let idx = repo_index();
    let violations = single_source_abi_guard::check_single_source_generated_abi(idx);
    assert_no_violations(
        "Single-source generated C ABI ([INV:single-source-generated-abi]): zero new hand-written C/C++ offsetof locks, zero duplicate Nv* definitions, zero ad-hoc Rust offset_of! outside packages/core/abi, and zero stale baseline entries",
        &violations,
    );
}

/// Enforces [INV:sync-layout-locks].
#[test]
fn sync_repr_c_layout_and_cache_line_locks() {
    let idx = repo_index();
    let sync_owned: Vec<_> = idx
        .rs_files_under("packages/framework/sync/src")
        .into_iter()
        .filter(|r| !idx.is_test_tooling(r))
        .filter_map(|r| idx.parse_rust(&r).map(|p| (r, p)))
        .collect();
    assert!(
        !sync_owned.is_empty(),
        "packages/framework/sync/src must contain Rust sources so [INV:sync-layout-locks] cannot pass vacuously"
    );
    let sync_refs: Vec<_> = sync_owned
        .iter()
        .map(|(r, p)| (r.clone(), &p.ast))
        .collect();
    let violations = ast_layout::scan_sync_layout_locks(&sync_refs);
    assert_no_violations(
        "nativeview-sync #[repr(C)] cache-line & wire header locks (SyncSlotMeta=64/align64, PresenceSlotMeta=48, PresenceFrameHeader=16, PresenceEntryHeader=24)",
        &violations,
    );
}

/// Enforces [INV:typed-domain-handles].
#[test]
fn bare_primitive_domain_fields_in_core_and_module_roots() {
    let idx = repo_index();
    let mut v_store = Vec::new();
    let mut v_1b1d = Vec::new();

    let mut v_handle_hygiene = Vec::new();
    let mut v_handle_params = Vec::new();
    let mut saw_abi_id_file = false;
    for root in ["packages", "hosts", "examples"] {
        for rel in idx.rs_files_under(root) {
            if is_self_invariant_file(&rel)
                || rel.starts_with("packages/tools/rustc-codegen-js/patches/")
            {
                continue;
            }
            if let Some(parsed) = idx.parse_rust(&rel) {
                if rel == "packages/core/abi/src/id.rs" {
                    saw_abi_id_file = true;
                }
                ast_layout::scan_handle_hygiene(&rel, &parsed.raw, &parsed.ast, &mut v_handle_hygiene);
            }
        }
    }
    assert!(
        saw_abi_id_file,
        "handle hygiene scan must visit and parse `packages/core/abi/src/id.rs` so it cannot pass vacuously"
    );
    assert_no_violations(
        "Unified NodeId/SurfaceId privacy, zero raw tuple constructors outside id.rs, and zero StoreNodeId aliases",
        &v_handle_hygiene,
    );

    let mut core_crates_scanned = 0usize;
    let mut core_files_scanned = 0usize;
    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = pkg.source().workspace_path().map(|p| p.as_str().replace('\\', "/")) else {
            continue;
        };
        if dir.starts_with("packages/core/") {
            core_crates_scanned += 1;
            for rel in idx.rs_files_under(&format!("{dir}/src")) {
                if idx.is_test_tooling(&rel) {
                    continue;
                }
                if let Some(parsed) = idx.parse_rust(&rel) {
                    core_files_scanned += 1;
                    let target = if dir == "packages/core/store"
                        && rel != "packages/core/store/src/events.rs"
                    {
                        &mut v_store
                    } else {
                        &mut v_1b1d
                    };
                    ast_layout::scan_bare_primitive_domain_fields(
                        &rel,
                        &parsed.raw,
                        &parsed.ast,
                        target,
                    );
                    ast_layout::scan_bare_handle_params(
                        &rel,
                        &parsed.raw,
                        &parsed.ast,
                        &mut v_handle_params,
                    );
                }
            }
        }
    }
    assert!(
        core_crates_scanned > 0 && core_files_scanned > 0,
        "bare handle parameter scan must visit and parse packages/core/* source files so it cannot pass vacuously"
    );
    assert_no_violations(
        "Zero bare primitive surface_id/node_id/frame_id/interface_id parameters in core Rust APIs",
        &v_handle_params,
    );
    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = pkg.source().workspace_path().map(|p| p.as_str().replace('\\', "/")) else {
            continue;
        };
        if dir.starts_with("packages/modules/") && dir.matches('/').count() == 2 {
            for rel in idx.rs_files_under(&format!("{dir}/src")) {
                if !idx.is_test_tooling(&rel)
                    && let Some(parsed) = idx.parse_rust(&rel)
                {
                    ast_layout::scan_bare_primitive_domain_fields(
                        &rel,
                        &parsed.raw,
                        &parsed.ast,
                        &mut v_1b1d,
                    );
                }
            }
        }
    }

    assert_no_violations("Zero bare primitive domain fields in packages/core/store", &v_store);
    assert_staged_ratchet(
        Stage::Post1B1D,
        "Zero bare primitive domain fields in core/{abi,engine,tables,codec} & modules/<cap>",
        58,
        &v_1b1d,
    );
}
