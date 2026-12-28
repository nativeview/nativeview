//! Every repository guard, as one registry over a [`RepoIndex`].
//!
//! The invariant tests call the guards one by one with their own labels and ratchets; the
//! registry runs all of them on any index, so a check over planned files (the `nv new module`
//! round trip, `[INV:module-scaffold-roundtrip]`, on [`RepoIndex::overlaid`]) covers each guard
//! automatically. A unit test keeps it complete: every `pub fn check_*` taking a `&RepoIndex` or a
//! `&PackageGraph` must be registered.

use nativeview_abi::policy::Policy;

pub mod apple_platforms;
pub mod close_request;
pub mod core_controls;
pub mod docs_site_ui;
pub mod drag_drop;
pub mod dynamic_type;
pub mod effective_display;
pub mod eviction;
pub mod langtabs;
pub mod motion;
pub mod origins;
pub mod persistence;
pub mod progress;
pub mod showcase_docs;
pub mod state_border;
pub mod ui_focus;
pub mod ui_primitives;
pub mod ui_silos;
pub mod viewport_meta;

use crate::{
    ast_enums, dag, dup_functions, guards, host_runtimes, hygiene, inline_style_keys,
    manifest_boundaries, native, placement, scene, single_source_abi_guard, spec_registry,
    RepoIndex, Violation,
};

/// Registry inputs the guard crate cannot name itself (the `nv_policy!` registry lives in
/// `nativeview-cli`, above every module).
pub struct GuardInputs<'a> {
    pub policies: &'a [&'a Policy],
}

pub struct RepoGuard {
    /// The guard function's path, e.g. `hygiene::check_backlog_open_only`.
    pub name: &'static str,
    pub check: fn(&RepoIndex, &GuardInputs) -> Vec<Violation>,
}

/// A guard result flattened to violations.
pub trait IntoViolations {
    fn into_violations(self) -> Vec<Violation>;
}

impl IntoViolations for Vec<Violation> {
    fn into_violations(self) -> Vec<Violation> {
        self
    }
}

impl IntoViolations for (Vec<Violation>, Vec<Violation>) {
    fn into_violations(self) -> Vec<Violation> {
        let (mut a, b) = self;
        a.extend(b);
        a
    }
}

impl IntoViolations for hygiene::bench::BenchAllocReport {
    fn into_violations(self) -> Vec<Violation> {
        // `active_nodestore` and `core_backend_benches` are subsets of the other two.
        let mut v = self.all_crate_benches;
        v.extend(self.alloc_guards);
        v
    }
}

/// Reports that carry their violations next to scan counts.
macro_rules! report_violations {
    ($($report:path),* $(,)?) => {
        $(impl IntoViolations for $report {
            fn into_violations(self) -> Vec<Violation> {
                self.violations
            }
        })*
    };
}

report_violations![
    spec_registry::SpecCoverageReport,
    dup_functions::DuplicateFunctionReport,
    dup_functions::near::NearDuplicateReport,
    guards::ui_primitives::UiPrimitivesReport,
    guards::ui_silos::PublicImportsReport,
];

macro_rules! repo_guards {
    ($($input:ident $path:path),* $(,)?) => {
        &[$(RepoGuard { name: stringify!($path), check: repo_guards!(@$input $path) }),*]
    };
    (@idx $path:path) => { |idx, _| IntoViolations::into_violations($path(idx)) };
    (@graph $path:path) => { |idx, _| IntoViolations::into_violations($path(&idx.graph)) };
    (@policies $path:path) => { |idx, inputs| IntoViolations::into_violations($path(idx, inputs.policies)) };
}

pub const REPO_GUARDS: &[RepoGuard] = repo_guards![
    idx hygiene::bench::check_existing_benchmarks_not_stubs,
    idx hygiene::bench::check_single_counting_allocator,
    idx hygiene::bench::check_crate_benchmarks_and_alloc_guards,
    idx ast_enums::check_duplicate_enum_match_arms,
    idx dag::check_os_native_features_opt_in,
    idx dag::check_web_backend_new_auto_reg,
    idx guards::apple_platforms::check_apple_five_os_manifests,
    idx guards::close_request::check_close_request_single_path,
    idx guards::close_request::check_close_request_forwarding,
    idx guards::close_request::check_host_close_sends,
    idx guards::close_request::check_host_close_key_literals,
    idx guards::core_controls::check_slider_no_text_input,
    idx guards::core_controls::check_no_handrolled_ui_controls,
    idx guards::core_controls::check_tooltip_focusable_describedby,
    idx guards::core_controls::check_controls_form_draft_safe,
    idx native::direct_ffi::check_no_legacy_os_service_ids,
    idx native::service_ids::check_no_literal_service_ids,
    idx native::direct_ffi::check_no_oversized_retry_cache,
    idx native::direct_ffi::check_direct_ffi_specs_discovered,
    idx native::origin_proxy::check_origin_proxy_covers_all_direct_modules,
    idx native::direct_ffi::check_direct_batch_zero_alloc_and_parity,
    idx guards::drag_drop::check_drag_drop_zero_idle_listeners,
    idx guards::motion::check_motion_web_zero_raf,
    idx guards::motion::check_motion_single_engine,
    idx guards::origins::check_origins_reach_the_app,
    idx dup_functions::check_duplicate_functions,
    idx dup_functions::near::check_near_duplicate_functions,
    idx guards::dynamic_type::check_dynamic_type_no_fixed_text_height,
    idx guards::effective_display::check_host_raw_display_reads,
    idx guards::eviction::image::check_no_image_in_core_or_backends,
    idx guards::eviction::link::check_no_link_in_core_or_backends,
    idx guards::eviction::table_semantics::check_no_table_semantics_in_core_or_backends,
    idx guards::eviction::text_input::check_no_text_input_in_core_or_backends,
    idx hygiene::extension_points::check_repo_extension_points,
    idx hygiene::extension_points::check_compositor_table_system_subtraits,
    idx native::gpu_drop_order::check_gpu_context_loss_drop_order,
    idx host_runtimes::check_host_runtime_mirrors,
    idx host_runtimes::check_in_place_validators,
    idx host_runtimes::duplicates::check_no_duplicate_host_runtime,
    idx hygiene::hot_path::check_hot_path_perf_and_utf8,
    idx hygiene::hot_path::check_zero_fnv1a_repo_wide,
    idx hygiene::zero_python::check_zero_python,
    idx hygiene::native_tests::check_native_tests_are_registered,
    idx guards::viewport_meta::check_canonical_viewport_meta,
    idx hygiene::dom_readback::check_web_dom_access,
    idx hygiene::hot_path::check_zero_per_node_downcast_ref,
    idx hygiene::hot_path::check_zero_overhead_component_dispatch,
    idx hygiene::check_backlog_open_only,
    idx hygiene::check_generated_files_and_artifacts,
    idx hygiene::check_zero_json_buzzword,
    idx hygiene::check_personal_endpoints_or_paths,
    idx hygiene::check_crate_readmes_and_doctest_hooks,
    idx hygiene::docs_prose::check_user_facing_docs_honesty,
    idx guards::docs_site_ui::check_docs_site_visual_guidelines,
    idx hygiene::check_production_file_sizes,
    idx hygiene::dir_clutter::check_no_flat_dir_clutter,
    idx hygiene::stutter_names::check_no_stutter_names,
    idx hygiene::namespaced_includes::check_namespaced_includes,
    idx hygiene::table_values::check_no_hand_written_table_values,
    idx hygiene::island_attrs::check_island_attr_single_source,
    idx hygiene::legacy_prefix::check_zero_legacy_prefix,
    idx hygiene::publish_closure::check_publish_closure_clean,
    idx hygiene::silent_skips::check_no_silent_test_skips,
    idx hygiene::workspace_hack::check_workspace_hack_clean,
    idx inline_style_keys::check_no_inline_css_style_attrs,
    idx manifest_boundaries::check_multi_language_module_and_host_boundaries,
    idx manifest_boundaries::packs::check_pack_manifest_sync,
    idx manifest_boundaries::test_settings::check_android_gradle_test_settings_sync,
    idx native::build::check_core_zero_native_cxx,
    idx native::os_unification::check_os_module_single_source,
    idx guards::persistence::check_banned_legacy_persistence_symbols,
    idx guards::persistence::check_banned_legacy_persistence_paths,
    idx guards::progress::check_progress_ssot_synced,
    idx guards::showcase_docs::check_ui_showcase_and_docs_parity,
    idx guards::langtabs::check_langtabs_complete,
    idx guards::langtabs::check_spec_docs_language_neutral,
    idx hygiene::purity::check_retired_zero_tolerance_acronyms,
    idx hygiene::purity::check_codegen_hygiene_and_dart_53bit,
    idx scene::abi_guard::check_no_legacy_single_run_text_abi,
    idx scene::core_tables::check_core_tables_minimal_box_set,
    idx scene::schema_only::check_core_tables_schema_only,
    idx scene::facts_guard::check_scene_facts_registered,
    idx scene::abi_guard::check_single_scene_abi,
    idx single_source_abi_guard::check_single_source_generated_abi,
    idx native::skia::check_plugins_native_skia,
    idx native::skia::check_skia_only_rasterizer,
    idx spec_registry::check_repo_spec_invariants,
    idx guards::state_border::check_ui_state_invariant_border_width,
    idx native::svg::check_svg_native_every_host,
    idx native::tui::check_tui_leaf_parity,
    idx native::box_shape::check_shape_single_source_geometry,
    idx hygiene::theme::check_theme_token_hygiene,
    idx hygiene::theme::check_solid_only_as_fill,
    idx hygiene::theme::check_no_theme_tree_scraping,
    idx guards::ui_focus::check_ui_controls_no_focus_signal_hack,
    idx guards::ui_primitives::check_ui_composes_primitives,
    idx guards::ui_silos::check_ui_components_public_imports,
    idx guards::ui_silos::check_zero_embedded_component_templates,
    idx native::widgets::check_widgets_no_static_init_registry,
    idx dag::check_zero_dioxus,
    idx dag::app_export::check_app_export_leaf_only,
    idx placement::live::check_backend_allowlist,
    idx placement::live::check_backend_capability_names,
    idx placement::live::check_backend_prod_loc,
    idx placement::live::check_host_prod_loc,
    idx placement::module_leaves::check_module_foreign_leaf_thin,
    idx placement::live::check_host_policy_families,
    policies placement::live::check_host_policy_constants,
    policies placement::live::check_host_policy_reads,
    graph dag::check_packages_to_hosts_deps,
    graph dag::check_no_memmap2_dep,
    graph dag::check_desktop_zero_gtk3_muda_tray_icon,
    graph dag::check_core_zero_platform_crates,
    graph dag::check_companion_runtime_zero_wasm,
    graph dag::check_core_backend_module_deps,
    graph dag::check_module_root_spec_and_wasm32_dev_deps,
    graph dag::examples::check_packages_zero_example_deps,
    graph native::build::check_core_zero_native_cxx_graph,
    graph dag::rpc::check_framework_rpc_server_purity,
    graph dag::rpc::check_zero_fnv_crate_dep,
    graph dag::style_syntax::check_zero_runtime_class_parsing,
    graph dag::wasm_guest::check_wasm_guest_zero_web_sys,
    graph dag::web::no_taffy::check_web_no_taffy,
    graph dag::web::slim::check_web_client_no_ssr,
    graph dag::web::slim::check_core_view_minimal_deps,
    graph dag::web::slim::check_ui_minimal_deps,
    graph native::widgets::check_widgets_appex_lean_dag,
];

/// Every registered guard's violations on `idx`, tagged with the guard's name. Guards run on a
/// bounded work-stealing pool (they only read the index), with results returned in registry order.
pub fn run_repo_guards(idx: &RepoIndex, inputs: &GuardInputs) -> Vec<(&'static str, Violation)> {
    use std::num::NonZero;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    let profile = std::env::var_os("NV_PROFILE_GUARDS").is_some();
    let t_kinds = profile.then(Instant::now);
    let _ = idx.rust_file_kinds();
    let kinds_dt = t_kinds.map(|t| t.elapsed());

    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, NonZero::get).min(REPO_GUARDS.len()).max(1);
    let mut indexed: Vec<(usize, &'static str, Vec<Violation>, Duration)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(g) = REPO_GUARDS.get(i) else { break };
                        let started = profile.then(Instant::now);
                        let v = (g.check)(idx, inputs);
                        let dt = started.map_or(Duration::ZERO, |t| t.elapsed());
                        local.push((i, g.name, v, dt));
                    }
                    local
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    if profile {
        let mut by_time: Vec<(&'static str, Duration)> = indexed.iter().map(|(_, n, _, d)| (*n, *d)).collect();
        by_time.sort_by_key(|a| std::cmp::Reverse(a.1));
        eprintln!("[NV_PROFILE_GUARDS] rust_file_kinds: {:.2?}", kinds_dt.unwrap_or_default());
        for (name, dt) in by_time.into_iter().take(12) {
            eprintln!("  {dt:>8.2?}  {name}");
        }
    }
    indexed.sort_by_key(|(i, _, _, _)| *i);
    indexed
        .into_iter()
        .flat_map(|(_, name, v, _)| v.into_iter().map(move |viol| (name, viol)))
        .collect()
}

#[cfg(test)]
mod tests;
