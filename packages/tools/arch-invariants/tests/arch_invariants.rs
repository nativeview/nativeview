//! Workspace architectural invariant suite (see `tests/unit_tests.rs` for synthetic positive/negative unit tests).

use std::collections::BTreeSet;

use nve_arch_invariants::{
    assert_no_violations, assert_staged_ratchet, ast_enums, ast_layout, bench, close_request_guard, dag,
    direct_ffi_guard, examples_dag, find_files_named, host_runtimes, hot_path, hygiene,
    inline_style_keys, is_self_invariant_file, is_test_or_bench_rs, native_build, purity,
    rel_path, repo_index, rpc_dag, scene_abi_guard, spec_registry, theme_hygiene, ui_focus_guard,
    Stage, Violation,
};

// ============================================================================
// Workspace DAG invariants (`guppy` + `target-spec`)
// ============================================================================

/// Enforces [INV:module-and-host-boundaries].
#[test]
fn no_sdk_library_crates_in_hosts_and_zero_packages_to_hosts_deps() {
    let idx = repo_index();
    let approved: BTreeSet<&str> = dag::APPROVED_HOST_CARGO_TOMLS.iter().copied().collect();
    let mut violations: Vec<Violation> = find_files_named(&idx.root.join("hosts"), "Cargo.toml")
        .into_iter()
        .map(|p| rel_path(&idx.root, &p))
        .filter(|rel| !approved.contains(rel.as_str()))
        .map(|rel| {
            Violation::new(
                &rel,
                1,
                &rel,
                "hosts/ must not contain SDK library crates outside approved host shell entry points",
            )
        })
        .collect();
    violations.extend(dag::check_packages_to_hosts_deps(&idx.graph));
    violations.extend(examples_dag::check_packages_zero_example_deps(&idx.graph));
    assert_no_violations(
        "No SDK library crates in hosts/, no packages/** -> hosts/**, and no packages/** -> examples/** (or nve-cli -> nve-docs/nve-ui)",
        &violations,
    );
}

/// Enforces [INV:core-zero-dioxus].
#[test]
fn core_crates_zero_dioxus_and_platform_dependencies() {
    let idx = repo_index();
    let mut violations = dag::check_core_zero_dioxus(&idx.graph);
    violations.extend(dag::check_core_zero_platform_crates(&idx.graph));
    assert_no_violations("Framework- & platform-agnostic packages/core/*", &violations);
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
    violations.extend(dag::scan_web_backend_new_auto_reg(idx));
    assert_no_violations(
        "Zero runtime serde_json, zero core/backend -> modules deps, zero WebBackend::new auto-reg",
        &violations,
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
        rpc_dag::workspace_has_sync_dioxus_and_web_crates(&idx.graph),
        "expected `packages/framework/sync-dioxus` and `packages/framework/sync-web` to be registered and scanned by purity guards"
    );
    assert!(
        rpc_dag::workspace_has_sync_server_crate(&idx.graph),
        "expected `packages/framework/sync-server` to be registered and scanned by purity guards (zero axum + zero serde_json)"
    );
    let violations = rpc_dag::check_framework_rpc_server_purity(&idx.graph);
    assert_no_violations(
        "Framework RPC/server/sync layer purity (zero serde_json; zero tokio/hyper/axum/wasip2/smol/tungstenite/dioxus/web-sys in sans-I/O crates; zero core -> framework deps)",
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
    let report = ast_enums::check_duplicate_enum_match_arms(idx);
    assert_no_violations(
        "Zero new duplicated enum match/assignment tables (same-file & cross-file, same-direction & mirrored) and zero stale baseline entries",
        &report.active_violations,
    );
    assert_staged_ratchet(
        Stage::Post1B1D,
        "Pre-existing allowlisted duplicate enum match/assignment tables",
        8,
        &report.allowlisted_violations,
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
        "Zero hand-written integer-to-enum converters for #[repr(<int>)] unit enums (derive ReprEnum / WordEnum / NveCodec)",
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
        "Cross-file duplicate enums, redundant NVE->NVE converters, discriminant matches, core str tables",
        60,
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
            .filter(|r| !is_test_or_bench_rs(r))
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
        "Cross-file #[repr(C)] ABI layout asserts & cache-line locks (NodeRow=32, NveNodeRow=32, NveEvent=64)",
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
        .filter(|r| !is_test_or_bench_rs(r))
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
        "nve-sync #[repr(C)] cache-line & wire header locks (SyncSlotMeta=64/align64, PresenceSlotMeta=48, PresenceFrameHeader=16, PresenceEntryHeader=24)",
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
            if is_self_invariant_file(&rel) {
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
                if is_test_or_bench_rs(&rel) {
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
                if !is_test_or_bench_rs(&rel)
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
        59,
        &v_1b1d,
    );
}

// ============================================================================
// Repo hygiene & benchmark / CountingAlloc coverage
// ============================================================================

/// Enforces [INV:backlog-open-only], [INV:generated-files-hygiene], and [INV:max-650-lines].
#[test]
fn repo_hygiene_backlog_artifacts_buzzwords_personal_paths_readmes_and_650_line_ratchet() {
    let idx = repo_index();
    assert_no_violations("Open-only docs/BACKLOG.md", &hygiene::check_backlog_open_only(idx));
    assert_no_violations(
        "Generated-file naming & zero tracked generated/build/trace artifacts",
        &hygiene::check_generated_files_and_artifacts(idx),
    );
    assert_no_violations(
        "Declarative `.nve.rs` specs live strictly under `spec/` or `packages/core/codegen/tests/fixtures/`",
        &hygiene::check_nve_spec_rs_locations(idx),
    );
    assert_no_violations("Zero marketing buzzword `Zero-JSON`", &hygiene::check_zero_json_buzzword(idx));
    assert_no_violations(
        "No hardcoded personal endpoints, hosts, or home paths",
        &hygiene::check_personal_endpoints_or_paths(idx),
    );
    let (v_readme, v_doctest) = hygiene::check_crate_readmes_and_doctest_hooks(idx);
    assert_no_violations("Every packages/** crate has non-empty README.md (>= 5 lines)", &v_readme);
    assert_no_violations(
        "Every packages/** library crate wires README.md into rustdoc doctests",
        &v_doctest,
    );
    assert_no_violations(
        "Production Rust file size <= 650 lines across packages/, hosts/ and examples/ (monotonic ratchet)",
        &hygiene::check_production_file_sizes(idx),
    );
    assert_no_violations("Themed UI sources use Theme tokens only", &theme_hygiene::check_theme_token_hygiene(idx));
    assert_no_violations("Tone::solid is only a fill (WCAG 1.4.11)", &theme_hygiene::check_solid_only_as_fill(idx));
    assert_no_violations("No theme mode scraped from the rendered tree", &theme_hygiene::check_no_theme_tree_scraping(idx));
    assert_no_violations(
        "Zero author-facing RSX `style:` attributes and zero `style: Option<String>` component props (zero runtime CSS parser)",
        &inline_style_keys::check_no_inline_css_style_attrs(idx),
    );

    let mut v_hashes = Vec::new();
    for rel in &idx.tracked {
        if is_self_invariant_file(rel) {
            continue;
        }
        if rel.ends_with(".rs") && !nve_arch_invariants::is_nve_spec_rs(rel) {
            if let Some(parsed) = idx.parse_rust_if_contains(rel, "SCHEMA_HASH") {
                ast_layout::scan_hardcoded_schema_hashes(rel, &parsed.raw, &parsed.ast, &mut v_hashes);
            }
        } else if rel.starts_with("docs/content/")
            && rel.ends_with(".mdx")
            && let Some(content) = idx.read_text(rel)
        {
            for (i, line) in content.lines().enumerate() {
                if hygiene::has_16_hex_literal(line) {
                    v_hashes.push(Violation::new(
                        rel,
                        i + 1,
                        line,
                        "Raw 16-hex schema hash in MDX docs goes stale; reference symbol name instead",
                    ));
                }
            }
        }
    }
    assert_no_violations("Zero hardcoded *_SCHEMA_HASH hex literals", &v_hashes);
}

/// Enforces [INV:single-scene-abi].
#[test]
fn one_scene_abi_and_no_cxx_fabric_bridge() {
    assert_no_violations(
        "Zero retired legacy scene records / readers (NveRenderNode, NveSceneTable, NveSceneBuffer, NveRuntimeSceneView, RuntimeSceneReader, ...) and zero cxx/nve-fabric-bridge references",
        &scene_abi_guard::check_single_scene_abi(repo_index()),
    );
}

/// Enforces [INV:no-reloc-mmap-snapshot].
#[test]
fn no_retired_reloc_mmap_snapshot_paths_symbols_or_memmap2_deps() {
    let idx = repo_index();
    assert_no_violations(
        "Zero retired legacy persistence paths (mmap_arena / reloc_scene / nve_snapshot / instant_boot / mmap_snapshot / reloc/)",
        &hygiene::check_banned_legacy_persistence_paths(idx),
    );
    assert_no_violations(
        "Zero retired legacy persistence symbols (MmapOffsetArena / RelocSceneNode / RelocSceneRoot / RelocatableStateArena)",
        &hygiene::check_banned_legacy_persistence_symbols(idx),
    );
    assert_no_violations(
        "Zero direct memmap2 dependencies workspace-wide and zero transitive memmap2 in core (non-dioxus) / headless / web",
        &dag::check_no_memmap2_dep(&idx.graph),
    );
}

/// Enforces [INV:zero-fnv1a].
#[test]
fn active_hot_path_utf8_alloc_guards_and_zero_fnv1a_repo_wide() {
    let idx = repo_index();
    assert_no_violations(
        "Zero hot-path allocations or UTF-8 re-validation in packages/core/store & EXISTING_HOT_PATH_FILES",
        &hot_path::check_hot_path_perf_and_utf8(idx),
    );
    assert_no_violations(
        "Zero per-node Any::downcast_ref across backends, core/{abi,tables}, engine/layout, and hot store",
        &hot_path::check_zero_per_node_downcast_ref(idx),
    );
    assert_no_violations(
        "Zero FNV-1a identifiers or offset/prime constants repo-wide (code, docs, scripts)",
        &hot_path::check_zero_fnv1a_repo_wide(idx),
    );
}

#[test]
fn table_hygiene_platform_purity_and_codegen_53bit() {
    let idx = repo_index();
    let mut v_table = Vec::new();
    let mut v_purity = Vec::new();

    for rel in idx.rs_files_under("packages") {
        if is_test_or_bench_rs(&rel) || is_self_invariant_file(&rel) {
            continue;
        }
        let Some(parsed) = idx.parse_rust(&rel) else {
            continue;
        };
        purity::scan_table_and_codec_hygiene(&rel, &parsed.raw, &parsed.ast, &mut v_table);
        if rel.starts_with("packages/core/") {
            purity::scan_platform_purity(&rel, &parsed.raw, &parsed.ast, &mut v_purity);
        }
    }

    assert_no_violations(
        "NveTable field hygiene (#[bits], sentinels, split bools), Unset variants, SET_* masks, Tier-1 encode/decode_bytes, dioxus numeric->String",
        &v_table,
    );
    assert_no_violations(
        "Platform purity: zero CSS/HTML formatters in packages/core/* and zero motion/MotionClock in core",
        &v_purity,
    );
    assert_no_violations(
        "Codegen Dart/TypeScript 53-bit integer safety & legacy wire/reloc/hybrid_rust/scene_abi path bans",
        &purity::check_codegen_hygiene_and_dart_53bit(idx),
    );
}

/// Enforces [INV:no-legacy-acronyms] at hard zero tolerance across all tracked files outside `DOC_EXCLUDES`.
#[test]
fn no_banned_legacy_4_letter_acronyms() {
    let idx = repo_index();
    assert_no_violations(
        "Zero retired legacy 4-letter format acronyms (NVT1/NVD1/NVC1/NVERELOC/NVE_MET1/NVH1/NVW1/NK1/NVE1/NWS1/NVN1/NVS2/NVNP/NVNC/NVK2/NKCM/NVWS1/NVB1/NVP1) outside DOC_EXCLUDES",
        &purity::check_retired_zero_tolerance_acronyms(idx),
    );
}

/// Enforces [INV:bench-and-alloc-guards].
#[test]
fn benchmarks_and_counting_alloc_coverage() {
    let idx = repo_index();
    assert_no_violations(
        "All existing benches/ targets are non-stub benchmarks",
        &bench::check_existing_benchmarks_not_stubs(idx),
    );
    let report = bench::check_crate_benchmarks_and_alloc_guards(idx);
    assert_no_violations(
        "nve-store ships colocated bench & nve-store + nve-backend-headless ship CountingAlloc",
        &report.active_nodestore,
    );
    assert_no_violations(
        "Core & backend crates ship colocated benchmarks",
        &report.core_backend_benches,
    );
    assert_no_violations(
        "All non-proc-macro packages/* crates ship colocated benchmarks",
        &report.all_crate_benches,
    );
    assert_no_violations(
        "All packages/{core,backends,framework}/* crates ship GlobalAlloc/CountingAlloc guards",
        &report.alloc_guards,
    );
}

#[test]
fn spec_invariant_ids_have_mechanical_guards() {
    let idx = repo_index();
    let report = spec_registry::check_repo_spec_invariants(idx);
    assert!(
        report.spec_count > 0 && report.enforced_count() > 0,
        "expected enforced `[INV:<id>]` guards in SPEC_DOCS (found {} spec tags, {} enforced, {} ratcheted)",
        report.spec_count,
        report.enforced_count(),
        report.ratcheted_count(),
    );
    assert_no_violations(
        "Every promised `[INV:<id>]` in AGENTS.md / docs/BACKLOG.md / docs/architecture.md has a backing mechanical guard",
        &report.violations,
    );
    assert_eq!(
        report.enforced_count() + report.ratcheted_count(),
        report.spec_count,
        "every covered spec invariant must be classified honestly as Enforced or Ratcheted",
    );
    let ratcheted_violations: Vec<Violation> = report
        .covered
        .iter()
        .filter(|(_, strength)| **strength == spec_registry::GuardStrength::Ratcheted)
        .map(|(id, _)| {
            Violation::new(
                "AGENTS.md",
                0,
                format!("[INV:{id}]"),
                format!("Spec invariant `[INV:{id}]` is backed by a staged ratchet rather than zero-tolerance Enforced"),
            )
        })
        .collect();
    assert_staged_ratchet(
        Stage::Post1B1D,
        "Spec invariants backed by a staged ratchet instead of zero-tolerance Enforced",
        2,
        &ratcheted_violations,
    );
}

/// The static host runtimes (`packages/core/host-*`) mirror status codes, `FieldKind`, value tags,
/// limits, and `Length` tags by hand: every copy must match the Rust source. (Golden XXH64 vectors
/// are generated from `nve_hash` by `nve codegen abi`.)
#[test]
fn host_runtime_mirrors_match_rust_sources() {
    let idx = repo_index();
    assert_no_violations(
        "Host runtime mirrors match nve_abi / nve_store",
        &host_runtimes::check_host_runtime_mirrors(idx),
    );
}

/// Enforces [INV:close-request-single-path]: `nve-ui` components never handle `Escape` / `Esc` /
/// `GoBack` themselves (outside the audited widget-internal key policies); overlays close through
/// the runtime close request and their `onclose`.
#[test]
fn ui_components_close_only_through_the_runtime_close_request() {
    let idx = repo_index();
    for policy in close_request_guard::WIDGET_KEY_POLICY_FILES {
        assert!(idx.read_text(policy).is_some(), "widget key policy file {policy} must exist");
    }
    assert_no_violations(
        "Zero component-level close-key handlers in `packages/framework/ui/src` ([INV:close-request-single-path])",
        &close_request_guard::check_close_request_single_path(idx),
    );
    assert_no_violations(
        "Every app wrapper forwards `take_close_request` ([INV:close-request-single-path])",
        &close_request_guard::check_close_request_forwarding(idx),
    );
}

/// Enforces [INV:ui-controls-no-focus-signal-hack].
#[test]
fn ui_controls_zero_focus_signal_hacks() {
    let idx = repo_index();
    assert_no_violations(
        "Zero `use_signal(|| false)` focus-ring state hacks in `packages/framework/ui/src/components/`",
        &ui_focus_guard::check_ui_controls_no_focus_signal_hack(idx),
    );
}

/// The `NveBinValue` validators of every managed host runtime check strings and skip bytes in place:
/// no view, slice, copy, or decoded string (allocation-free validation, enforced mechanically).
#[test]
fn host_runtime_validators_stay_in_place() {
    let idx = repo_index();
    assert_no_violations(
        "Host runtime BinReader validators never view, copy, or decode",
        &host_runtimes::check_in_place_validators(idx),
    );
}

/// Enforces [INV:service-slots-single-binary]: `ServiceSlots` and `ServiceHandle` rely on
/// Rust-only `TypeId` + `Arc<dyn Trait>` and MUST NEVER cross the C ABI or `dlopen` loader
/// boundary (`packages/core/abi`, `packages/core/engine/src/loader.rs`,
/// `packages/core/runtime/src/app.rs`).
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
                    nve_arch_invariants::line_at(self.raw, ln),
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
    files.push("packages/core/engine/src/loader.rs".to_owned());
    files.push("packages/core/runtime/src/app.rs".to_owned());
    let mut scanned = 0usize;
    let mut violations = Vec::new();
    for rel in files {
        if is_test_or_bench_rs(&rel) {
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
/// `SERVICE_WINDOW` remain on `NVE_IFACE_HOST = 5`).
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

/// Enforces [INV:direct-ffi-specs-registered-in-codegen]: every `packages/modules/*/spec/*.nve.rs`
/// capability spec must be registered in `BUILTIN_DIRECT_SPECS` inside `nve codegen abi`.
#[test]
fn direct_ffi_specs_registered_in_codegen() {
    let idx = repo_index();
    assert_no_violations(
        "Every module `.nve.rs` spec is registered in `BUILTIN_DIRECT_SPECS` (`nve codegen abi`)",
        &direct_ffi_guard::check_direct_ffi_specs_registered_in_codegen(idx),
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
