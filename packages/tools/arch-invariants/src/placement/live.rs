//! The placement guards over a repository index (the live tree, or an overlay of it), composed
//! from the scanners and tables of the sibling modules. The placement tests and the guard registry
//! ([`crate::guards`]) both run these.

use nativeview_abi::policy::Policy;

use super::backend_allowlist::{check_backend_submodules, BACKEND_SUBMODULES};
use super::backend_tree::{scan_backend_tree, BackendTree};
use super::capability_names::{capability_tokens, check_capability_names, module_dirs, scan_backend_name_hits, CAPABILITY_NAME_EXCEPTIONS};
use super::host_policy::{
    check_policy_families, scan_policy_sources, validate_no_ffi_targets, NO_FFI_TARGETS,
    POLICY_FAMILIES, POLICY_FAMILY_BASELINE,
};
use super::loc_ratchet::{
    backend_units, check_loc_ceilings, unknown_unit_extensions, host_units, measure_units, LocCeiling, BACKEND_PROD_LOC, HOST_PROD_LOC,
};
use super::policy_constants::{check_policy_constants, scan_host_language_sources, POLICY_CONSTANT_EXCEPTIONS};
use super::policy_reads::{check_policy_reads, scan_policy_consumer_sources, POLICY_READ_GAPS};
use crate::{RepoIndex, Violation};

pub fn backend_tree(idx: &RepoIndex) -> BackendTree {
    scan_backend_tree(idx, idx.rust_file_kinds())
}

/// Identifier words of every capability: module directories plus the static tokens.
pub fn live_tokens(idx: &RepoIndex) -> Vec<Vec<String>> {
    capability_tokens(&module_dirs(idx))
}

/// `[INV:backend-submodule-allowlist]`.
pub fn check_backend_allowlist(idx: &RepoIndex) -> Vec<Violation> {
    check_backend_submodules(BACKEND_SUBMODULES, &backend_tree(idx), &live_tokens(idx))
}

/// `[INV:backend-no-capability-names]`.
pub fn check_backend_capability_names(idx: &RepoIndex) -> Vec<Violation> {
    let hits = scan_backend_name_hits(idx, &backend_tree(idx), &live_tokens(idx));
    check_capability_names(&hits, BACKEND_SUBMODULES, CAPABILITY_NAME_EXCEPTIONS)
}

fn loc_ratchet(idx: &RepoIndex, table: &str, ceilings: &[LocCeiling], units: &[String]) -> Vec<Violation> {
    let mut v = check_loc_ceilings(table, ceilings, &measure_units(idx, units));
    v.extend(unknown_unit_extensions(idx, units));
    v
}

/// `[INV:backend-prod-loc-ratchet]`.
pub fn check_backend_prod_loc(idx: &RepoIndex) -> Vec<Violation> {
    loc_ratchet(idx, "BACKEND_PROD_LOC", BACKEND_PROD_LOC, &backend_units(idx))
}

/// `[INV:host-prod-loc-ratchet]`.
pub fn check_host_prod_loc(idx: &RepoIndex) -> Vec<Violation> {
    loc_ratchet(idx, "HOST_PROD_LOC", HOST_PROD_LOC, &host_units(idx))
}

/// `[INV:host-policy-single-source]` families.
pub fn check_host_policy_families(idx: &RepoIndex) -> Vec<Violation> {
    let mut v = check_policy_families(
        POLICY_FAMILIES,
        POLICY_FAMILY_BASELINE,
        NO_FFI_TARGETS,
        &scan_policy_sources(idx),
    );
    v.extend(validate_no_ffi_targets(idx, NO_FFI_TARGETS));
    v
}

/// `[INV:host-policy-single-source]` constants: `policies` is the `nv_policy!` registry.
pub fn check_host_policy_constants(idx: &RepoIndex, policies: &[&Policy]) -> Vec<Violation> {
    check_policy_constants(policies, POLICY_CONSTANT_EXCEPTIONS, &scan_host_language_sources(idx))
}

/// `[INV:host-policy-single-source]` consumer reads.
pub fn check_host_policy_reads(idx: &RepoIndex, policies: &[&Policy]) -> Vec<Violation> {
    check_policy_reads(policies, POLICY_READ_GAPS, &scan_policy_consumer_sources(idx, policies))
}
