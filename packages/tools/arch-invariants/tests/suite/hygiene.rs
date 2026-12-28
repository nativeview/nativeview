//! Repo hygiene, benchmark / `CountingAlloc` coverage, spec-invariant guard registry, and UI focus
//! hygiene invariants.

use nativeview_arch_invariants::{
    apple_platforms_guard, assert_no_violations, assert_staged_ratchet, ast_layout, bench, dag,
    docs_site_ui_guard, dom_readback, dup_functions, hot_path, hygiene, inline_style_keys,
    is_self_invariant_file, langtabs_guard, progress_guard, purity, repo_index, scene_abi_guard,
    showcase_docs_guard, spec_registry, theme_hygiene, ui_focus_guard, ui_primitives_guard,
    ui_silos_guard,
    viewport_meta_guard, Stage, Violation,
};

// ============================================================================
// Repo hygiene & benchmark / CountingAlloc coverage
// ============================================================================

/// Enforces [INV:generated-table-values].
#[test]
fn no_hand_written_nv_table_value_mirrors() {
    assert_no_violations(
        "No hand-written struct mirroring an NvTable's fields (use the generated `<Table>Value`)",
        &hygiene::table_values::check_no_hand_written_table_values(repo_index()),
    );
}

/// Enforces [INV:backlog-open-only], [INV:generated-files-hygiene], and [INV:max-650-lines].
#[test]
fn repo_hygiene_backlog_artifacts_buzzwords_personal_paths_readmes_and_650_line_ratchet() {
    let idx = repo_index();
    assert_no_violations("Open-only docs/BACKLOG.md", &hygiene::check_backlog_open_only(idx));
    assert_no_violations(
        "Generated-file naming & zero tracked generated/build/trace artifacts",
        &hygiene::check_generated_files_and_artifacts(idx),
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
        "Production source file size <= 650 lines across all languages in packages/, hosts/ and examples/ (monotonic ratchet)",
        &hygiene::check_production_file_sizes(idx),
    );
    assert_no_violations(
        "Zero author-facing view! `style:` attributes and zero `style: Option<String>` component props (zero runtime CSS parser)",
        &inline_style_keys::check_no_inline_css_style_attrs(idx),
    );

    let mut v_hashes = Vec::new();
    for rel in &idx.tracked {
        if is_self_invariant_file(rel) {
            continue;
        }
        if rel.ends_with(".rs") {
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

/// Enforces [INV:max-650-lines] across every production language in `packages/`, `hosts/`, and `examples/`.
#[test]
fn production_file_sizes_all_languages_under_650_lines() {
    assert_no_violations(
        "Production source file size <= 650 lines across all languages in packages/, hosts/ and examples/ ([INV:max-650-lines])",
        &hygiene::check_production_file_sizes(repo_index()),
    );
}

/// Enforces [INV:single-scene-abi].
#[test]
fn one_scene_abi_and_no_cxx_fabric_bridge() {
    assert_no_violations(
        "Zero retired legacy scene records / readers (NvRenderNode, NvSceneTable, NvSceneBuffer, NvRuntimeSceneView, RuntimeSceneReader, ...) and zero cxx/nv-fabric-bridge references",
        &scene_abi_guard::check_single_scene_abi(repo_index()),
    );
}

/// Enforces [INV:no-reloc-mmap-snapshot].
#[test]
fn no_retired_reloc_mmap_snapshot_paths_symbols_or_memmap2_deps() {
    let idx = repo_index();
    assert_no_violations(
        "Zero retired legacy persistence paths (mmap_arena / reloc_scene / nv_snapshot / instant_boot / mmap_snapshot / reloc/)",
        &hygiene::check_banned_legacy_persistence_paths(idx),
    );
    assert_no_violations(
        "Zero retired legacy persistence symbols (MmapOffsetArena / RelocSceneNode / RelocSceneRoot / RelocatableStateArena)",
        &hygiene::check_banned_legacy_persistence_symbols(idx),
    );
    assert_no_violations(
        "Zero direct memmap2 dependencies workspace-wide and zero transitive memmap2 in core / headless / web",
        &dag::check_no_memmap2_dep(&idx.graph),
    );
}

/// Enforces [INV:island-attr-single-source].
#[test]
fn island_vocabulary_is_single_sourced() {
    assert_no_violations(
        "The island DOM vocabulary is spelled only in `nativeview_island::attr`",
        &hygiene::island_attrs::check_island_attr_single_source(repo_index()),
    );
}

/// Enforces [INV:zero-python].
#[test]
fn zero_python_sources_or_invocations() {
    assert_no_violations(
        "Zero tracked Python sources and zero Python interpreter invocations (scripts, CI, docs)",
        &hygiene::zero_python::check_zero_python(repo_index()),
    );
}

/// Enforces [INV:no-silent-tests].
#[test]
fn every_native_test_program_is_registered() {
    assert_no_violations(
        "Every native test file with a `main` is named by a build",
        &hygiene::native_tests::check_native_tests_are_registered(repo_index()),
    );
}

/// Enforces [INV:no-silent-test-skips].
#[test]
fn no_silent_rust_test_skips() {
    assert_no_violations(
        "Rust tests must use `nativeview_test_support::skip` (or `skip_required_in_ci`), never raw `eprintln!(\"SKIP|skipping|skipped|...\")` ([INV:no-silent-test-skips])",
        &hygiene::silent_skips::check_no_silent_test_skips(repo_index()),
    );
}

/// Enforces [INV:canonical-viewport-meta].
#[test]
fn web_pages_declare_the_canonical_viewport_and_color_scheme() {
    assert_no_violations(
        "Every web page carries nativeview_abi::document_head's viewport and color-scheme meta",
        &viewport_meta_guard::check_canonical_viewport_meta(repo_index()),
    );
}

/// Enforces [INV:web-no-dom-readback] and [INV:web-plugin-dom-ownership].
#[test]
fn web_live_dom_sync_never_reads_dom_back() {
    assert_no_violations(
        "Web backend and module systems read no DOM state back and modules write no core-owned element state",
        &dom_readback::check_web_dom_access(repo_index()),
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
        if idx.is_test_tooling(&rel) || is_self_invariant_file(&rel) {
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
        "NvTable field hygiene (#[bits], sentinels, split bools), Unset variants, SET_* masks, Tier-1 encode/decode_bytes",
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
        "Zero retired legacy 4-letter format acronyms (NVT1/NVD1/NVC1/NV_RELOC/NV_MET1/NVH1/NVW1/NK1/NV01/NWS1/NVN1/NVS2/NVNP/NVNC/NVK2/NKCM/NVWS1/NVB1/NVP1) outside DOC_EXCLUDES",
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
        "nativeview-store ships colocated bench & nativeview-store + nativeview-backend-headless ship CountingAlloc",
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
        "All packages/{core,backends,framework}/* crates ship allocation guards",
        &report.alloc_guards,
    );
    assert_no_violations(
        "One counting allocator: nativeview_test_support::CountingAlloc ([INV:bench-and-alloc-guards])",
        &bench::check_single_counting_allocator(idx),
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
        1,
        &ratcheted_violations,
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

/// Enforces [INV:progress-ssot-synced].
#[test]
fn progress_ssot_is_synced_with_tracked_repo() {
    let idx = repo_index();
    assert_no_violations(
        "docs/progress.json & docs/progress-history.jsonl stay synced with tracked repo tree ([INV:progress-ssot-synced])",
        &progress_guard::check_progress_ssot_synced(idx),
    );
}

/// Enforces [INV:no-flat-dir-clutter].
#[test]
fn no_flat_dir_clutter_in_rust_src_trees() {
    let idx = repo_index();
    assert_no_violations(
        "No hybrid `<name>.rs` + `<name>/`, `<prefix>_*.rs` beside `<prefix>/`, or >= 3 flat `<prefix>` siblings in `src/**`, and <= 16 `.rs` files in any `src/**` or `tests/**` directory ([INV:no-flat-dir-clutter])",
        &hygiene::dir_clutter::check_no_flat_dir_clutter(idx),
    );
}

/// Enforces [INV:no-stutter-names].
#[test]
fn no_stutter_names_repo_wide() {
    let idx = repo_index();
    assert_no_violations(
        "No file name repeats words of its directory path or owning package, a `nv_` prefix, a `test(s)` suffix below a tests directory, or a flat `include/` header ([INV:no-stutter-names])",
        &hygiene::stutter_names::check_no_stutter_names(idx),
    );
}

/// Enforces [INV:namespaced-includes].
#[test]
fn namespaced_includes_repo_wide() {
    let idx = repo_index();
    assert_no_violations(
        "Every include of a repository header is relative within its module or `nv/…` below an `include/` directory, never a module-root / platform-dir search ([INV:namespaced-includes])",
        &hygiene::namespaced_includes::check_namespaced_includes(idx),
    );
}

/// Enforces [INV:zero-legacy-prefix].
#[test]
fn zero_legacy_prefix_repo_wide() {
    let idx = repo_index();
    assert_no_violations(
        "Zero occurrences of the retired three-letter legacy prefix in tracked paths, tracked text files, or generated ABI outputs ([INV:zero-legacy-prefix])",
        &hygiene::legacy_prefix::check_zero_legacy_prefix(idx),
    );
}

/// Enforces [INV:publish-closure-clean].
#[test]
fn publish_closure_clean() {
    let idx = repo_index();
    assert_no_violations(
        "Wave 1 crates.io publish closure is clean: complete metadata, zero publish->unpublished normal/build/optional edges, zero versioned dev-deps on unpublished crates, zero out-of-crate build/include/bench escapes, and slim pure-Rust nativeview-cli ([INV:publish-closure-clean])",
        &hygiene::publish_closure::check_publish_closure_clean(idx),
    );
}

/// Enforces [INV:workspace-hack-clean].
#[test]
fn workspace_hack_feature_unification_is_clean_and_wired() {
    let idx = repo_index();
    assert_no_violations(
        "`packages/tools/workspace-hack` (`nativeview-workspace-hack`) is `publish = false`, `.config/hakari.toml` keeps banned/platform crates in `[final-excludes]`, its transitive closure is clean, and every other workspace crate wires it strictly as a path-only non-wasm32 dev-dependency ([INV:workspace-hack-clean])",
        &hygiene::workspace_hack::check_workspace_hack_clean(idx),
    );
}

/// Enforces `cargo xtask docs sync --check --require-all` parity across all publishable crates.
#[test]
fn crate_docs_sync_parity() {
    let ws_root = repo_index().graph.workspace().root().as_std_path();
    if let Err(err) = nativeview_xtask::docs_sync::run_docs_sync(ws_root, true, true, None) {
        panic!("Crate README.md parity check failed:\n{err}");
    }
}

#[test]
fn theme_token_and_solid_fill_hygiene() {
    let idx = repo_index();
    assert_no_violations("Themed UI sources use Theme tokens only", &theme_hygiene::check_theme_token_hygiene(idx));
    assert_no_violations("Tone::solid is only a fill (WCAG 1.4.11)", &theme_hygiene::check_solid_only_as_fill(idx));
    assert_no_violations("No theme mode scraped from the rendered tree", &theme_hygiene::check_no_theme_tree_scraping(idx));
}

/// Enforces [INV:honest-user-docs].
#[test]
fn user_facing_docs_honesty_hygiene() {
    let idx = repo_index();
    assert_no_violations(
        "User-facing docs use factual prose without promotional adjectives, L0-L4 marketing badges, or raw internal hex service IDs ([INV:honest-user-docs])",
        &hygiene::docs_prose::check_user_facing_docs_honesty(idx),
    );
}

/// Enforces [INV:docs-site-visual-guidelines].
#[test]
fn docs_site_visual_guidelines() {
    let idx = repo_index();
    assert_no_violations(
        "Docs site landing, routes, and playground metadata follow docs/design/guidelines.md ([INV:docs-site-visual-guidelines])",
        &docs_site_ui_guard::check_docs_site_visual_guidelines(idx),
    );
}

/// Enforces [INV:ui-showcase-and-docs-parity].
#[test]
fn ui_showcase_and_docs_parity() {
    let idx = repo_index();
    assert_no_violations(
        "Every public primitive widget, core design-system entrypoint, and capability module stays dogfooded in examples/kitchen-sink, documented in docs/content/ & packages/modules/*/docs/, and backed by live docs-site playgrounds ([INV:ui-showcase-and-docs-parity])",
        &showcase_docs_guard::check_ui_showcase_and_docs_parity(idx),
    );
}

/// Enforces [INV:apple-five-os-manifests].
#[test]
fn apple_five_os_manifests() {
    let idx = repo_index();
    assert_no_violations(
        "Every Package.swift under packages/ (excluding example/ harnesses and codegen templates/) declares all 5 Apple OS platforms (.macOS, .iOS, .tvOS, .watchOS, .visionOS) ([INV:apple-five-os-manifests])",
        &apple_platforms_guard::check_apple_five_os_manifests(idx),
    );
}

/// Enforces [INV:langtabs-complete].
#[test]
fn spec_module_getting_started_langtabs_cover_all_six_sdks() {
    let idx = repo_index();
    assert_no_violations(
        "Every non-Rust-only colocated crate ships 6-language <LangTabs> on docs/index.mdx and docs/getting-started.mdx, and every colocated docs/*.mdx and docs/content/**/*.mdx page has zero unwrapped rust/rs/non-nativeview.toml fences and complete <LangTabs> ([INV:langtabs-complete])",
        &langtabs_guard::check_langtabs_complete(idx),
    );
}

/// Enforces [INV:spec-docs-language-neutral].
#[test]
fn spec_module_docs_avoid_rust_only_idioms() {
    let idx = repo_index();
    assert_no_violations(
        "Spec `///` doc comments under packages/modules/<cap>/src/spec.rs stay language-neutral across all SDK targets ([INV:spec-docs-language-neutral])",
        &langtabs_guard::check_spec_docs_language_neutral(idx),
    );
}

/// Enforces [INV:ui-composes-primitives].
#[test]
fn ui_components_compose_headless_primitives() {
    let report = ui_primitives_guard::check_ui_composes_primitives(repo_index());
    assert!(
        report.widgets >= 20 && report.matched >= 20,
        "the UI scan must find the headless widgets and the components of their kind so it cannot pass vacuously ({} widgets, {} files)",
        report.widgets,
        report.matched
    );
    assert_no_violations(
        "Styled UI components compose the headless widget they are a kind of, and `packages/framework/docs/src/primitives/` holds no shadow primitives ([INV:ui-composes-primitives])",
        &report.violations,
    );
}

/// Enforces [INV:ui-components-public-imports].
#[test]
fn ui_components_use_only_public_imports() {
    let report = ui_silos_guard::check_ui_components_public_imports(repo_index());
    assert!(
        report.component_files >= 40,
        "UI public-imports scan must visit the component files so it cannot pass vacuously (got {})",
        report.component_files
    );
    assert_no_violations(
        "nativeview-ui components under packages/framework/ui/src/components/ only reference public items outside their own file ([INV:ui-components-public-imports])",
        &report.violations,
    );
}

/// Enforces [INV:zero-embedded-component-templates].
#[test]
fn cli_add_has_zero_embedded_component_templates() {
    assert_no_violations(
        "packages/tools/cli/src/add/ contains zero embedded Rust component template strings (`#[component]` / `view!`) ([INV:zero-embedded-component-templates])",
        &ui_silos_guard::check_zero_embedded_component_templates(repo_index()),
    );
}

/// Enforces [INV:no-near-duplicate-functions].
#[test]
fn no_near_duplicate_functions_workspace_wide() {
    let idx = repo_index();
    let report = dup_functions::check_near_duplicate_functions(idx);
    assert!(
        report.functions > 5_000,
        "the near-duplicate function scan must extract the workspace's functions of >= 60 tokens so it cannot pass vacuously (got {})",
        report.functions
    );
    assert_no_violations(
        "Zero unbaselined Type-3 near-duplicate functions (>= 60 tokens, 5-token window Jaccard >= 0.80, size ratio >= 0.70) ([INV:no-near-duplicate-functions])",
        &report.violations,
    );
}
