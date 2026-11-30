//! Every repository guard, as one registry over a [`RepoIndex`].
//!
//! The invariant tests call the guards one by one with their own labels and ratchets; the
//! registry runs all of them on any index, so a check over planned files (the `nve new module`
//! round trip, `[INV:module-scaffold-roundtrip]`, on [`RepoIndex::overlaid`]) covers each guard
//! automatically. A unit test keeps it complete: every `pub fn check_*` taking a `&RepoIndex` or a
//! `&PackageGraph` must be registered.

use nve_abi::policy::Policy;

use crate::placement::live;
use crate::{
    ast_enums, bench, close_request_guard, core_controls_guard, dag, direct_ffi_guard, drag_drop_guard, dynamic_type_guard,
    effective_display_guard, examples_dag, extension_points, gpu_drop_order_guard, host_runtimes, hot_path, hygiene, inline_style_keys,
    native_build, persistence_guard, purity, rpc_dag, scene_abi_guard, scene_facts_guard, skia_native_guard, spec_registry, state_border_guard,
    svg_native_guard, theme_hygiene, ui_focus_guard, RepoIndex, Violation,
};

/// Registry inputs the guard crate cannot name itself (the `nve_policy!` registry lives in
/// `nve-cli`, above every module).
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

impl IntoViolations for bench::BenchAllocReport {
    fn into_violations(self) -> Vec<Violation> {
        // `active_nodestore` and `core_backend_benches` are subsets of the other two.
        let mut v = self.all_crate_benches;
        v.extend(self.alloc_guards);
        v
    }
}

impl IntoViolations for spec_registry::SpecCoverageReport {
    fn into_violations(self) -> Vec<Violation> {
        self.violations
    }
}

impl IntoViolations for ast_enums::DuplicateMatchReport {
    fn into_violations(self) -> Vec<Violation> {
        let mut v = self.active_violations;
        v.extend(self.allowlisted_violations);
        v
    }
}

macro_rules! repo_guards {
    ($($input:ident $path:path),* $(,)?) => {
        &[$(RepoGuard { name: stringify!($path), check: repo_guards!(@$input $path) }),*]
    };
    (@idx $path:path) => { |idx, _| IntoViolations::into_violations($path(idx)) };
    (@graph $path:path) => { |idx, _| IntoViolations::into_violations($path(&idx.graph)) };
    (@policies $path:path) => { |idx, inputs| IntoViolations::into_violations($path(idx, inputs.policies)) };
}

pub const REPO_GUARDS: &[RepoGuard] = repo_guards![
    idx bench::check_existing_benchmarks_not_stubs,
    idx bench::check_single_counting_allocator,
    idx bench::check_crate_benchmarks_and_alloc_guards,
    idx ast_enums::check_duplicate_enum_match_arms,
    idx dag::check_web_backend_new_auto_reg,
    idx close_request_guard::check_close_request_single_path,
    idx close_request_guard::check_close_request_forwarding,
    idx close_request_guard::check_host_close_sends,
    idx close_request_guard::check_host_close_key_literals,
    idx core_controls_guard::check_slider_no_text_input,
    idx core_controls_guard::check_tooltip_focusable_describedby,
    idx core_controls_guard::check_controls_form_draft_safe,
    idx direct_ffi_guard::check_no_legacy_os_service_ids,
    idx direct_ffi_guard::check_no_oversized_retry_cache,
    idx direct_ffi_guard::check_direct_ffi_specs_discovered,
    idx direct_ffi_guard::check_direct_batch_zero_alloc_and_parity,
    idx drag_drop_guard::check_drag_drop_zero_idle_listeners,
    idx dynamic_type_guard::check_dynamic_type_no_fixed_text_height,
    idx effective_display_guard::check_host_raw_display_reads,
    idx extension_points::check_repo_extension_points,
    idx gpu_drop_order_guard::check_gpu_context_loss_drop_order,
    idx host_runtimes::check_host_runtime_mirrors,
    idx host_runtimes::check_in_place_validators,
    idx hot_path::check_hot_path_perf_and_utf8,
    idx hot_path::check_zero_fnv1a_repo_wide,
    idx hot_path::check_zero_per_node_downcast_ref,
    idx hygiene::check_backlog_open_only,
    idx hygiene::check_generated_files_and_artifacts,
    idx hygiene::check_nve_spec_rs_locations,
    idx hygiene::check_zero_json_buzzword,
    idx hygiene::check_personal_endpoints_or_paths,
    idx hygiene::check_crate_readmes_and_doctest_hooks,
    idx hygiene::check_production_file_sizes,
    idx inline_style_keys::check_no_inline_css_style_attrs,
    idx native_build::check_core_zero_native_cxx,
    idx persistence_guard::check_banned_legacy_persistence_symbols,
    idx persistence_guard::check_banned_legacy_persistence_paths,
    idx purity::check_retired_zero_tolerance_acronyms,
    idx purity::check_codegen_hygiene_and_dart_53bit,
    idx scene_abi_guard::check_no_legacy_single_run_text_abi,
    idx scene_facts_guard::check_scene_facts_registered,
    idx scene_abi_guard::check_single_scene_abi,
    idx skia_native_guard::check_plugins_native_skia,
    idx skia_native_guard::check_skia_only_rasterizer,
    idx spec_registry::check_repo_spec_invariants,
    idx state_border_guard::check_ui_state_invariant_border_width,
    idx svg_native_guard::check_svg_native_every_host,
    idx theme_hygiene::check_theme_token_hygiene,
    idx theme_hygiene::check_solid_only_as_fill,
    idx theme_hygiene::check_no_theme_tree_scraping,
    idx ui_focus_guard::check_ui_controls_no_focus_signal_hack,
    idx live::check_backend_allowlist,
    idx live::check_backend_capability_names,
    idx live::check_backend_prod_loc,
    idx live::check_host_prod_loc,
    idx live::check_host_policy_families,
    policies live::check_host_policy_constants,
    policies live::check_host_policy_reads,
    graph dag::check_packages_to_hosts_deps,
    graph dag::check_no_memmap2_dep,
    graph dag::check_desktop_zero_gtk3_muda_tray_icon,
    graph dag::check_core_zero_dioxus,
    graph dag::check_core_zero_platform_crates,
    graph dag::check_zero_serde_json,
    graph dag::check_core_backend_module_deps,
    graph dag::check_module_root_spec_and_wasm32_dev_deps,
    graph examples_dag::check_packages_zero_example_deps,
    graph native_build::check_core_zero_native_cxx_graph,
    graph rpc_dag::check_framework_rpc_server_purity,
    graph rpc_dag::check_zero_fnv_crate_dep,
];

/// Every registered guard's violations on `idx`, tagged with the guard's name. Guards run in
/// parallel (they only read the index), results in registry order.
pub fn run_repo_guards(idx: &RepoIndex, inputs: &GuardInputs) -> Vec<(&'static str, Violation)> {
    let _ = idx.rust_file_kinds();
    std::thread::scope(|s| {
        let runs: Vec<_> = REPO_GUARDS.iter().map(|g| (g.name, s.spawn(move || (g.check)(idx, inputs)))).collect();
        runs.into_iter()
            .flat_map(|(name, run)| run.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)).into_iter().map(move |v| (name, v)))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::REPO_GUARDS;

    /// Every `pub fn check_*(… &RepoIndex …)` or `(… &PackageGraph)` guard is registered, so a new
    /// guard reaches the scaffold round trip without anyone remembering to add it.
    #[test]
    fn every_repo_guard_is_registered() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        crate::walk_files_no_symlinks(&src, &mut files);
        let guard_fn = regex::Regex::new(
            r"pub fn (check_\w+)\s*\(\s*\w+\s*:\s*&(?:RepoIndex|PackageGraph)\s*(?:,\s*\w+\s*:\s*&\[&Policy\]\s*)?,?\s*\)",
        )
        .expect("regex");
        let defined: BTreeSet<String> = files
            .iter()
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .flat_map(|text| guard_fn.captures_iter(&text).map(|c| c[1].to_string()).collect::<Vec<_>>())
            .collect();
        let registered: BTreeSet<String> =
            REPO_GUARDS.iter().map(|g| g.name.rsplit("::").next().unwrap_or(g.name).trim().to_string()).collect();
        let missing: Vec<&String> = defined.difference(&registered).collect();
        assert!(missing.is_empty(), "register these guards in REPO_GUARDS (src/guards.rs): {missing:?}");
        assert!(defined.len() >= 60, "guard scan found only {} guards: is the pattern stale?", defined.len());
    }
}
