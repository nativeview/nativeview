//! Permanent Direct-First Hybrid FFI invariants enforced at zero tolerance (`GuardStrength::Enforced`):
//! - `[INV:no-legacy-os-service-ids]`: bans re-introduction of retired `SERVICE_CLIPBOARD`..
//!   `SERVICE_HAPTICS` & `SERVICE_NOTIFICATIONS` legacy OS service IDs.
//! - `[INV:no-oversized-retry-cache]`: bans re-introduction of the retired 4 KiB
//!   `OversizedRetryCache` / `dispatch_ffi_invoke_with_cache` / `HostServiceByteTransport` /
//!   `CallbackRetryIds` / `dispatch_wire_to_reply` retry plumbing and `wire_transport.rs`.
//! - `[INV:direct-ffi-specs-registered-in-codegen]`: parses `BUILTIN_DIRECT_SPECS` in
//!   `packages/tools/cli/src/codegen.rs` via `syn` and requires every
//!   `packages/modules/*/spec/*.nve.rs` spec to be registered in `nve codegen abi`.

use std::collections::BTreeSet;

use syn::{Expr, Item, Lit};

use crate::persistence_guard::contains_ident_word;
use crate::{
    DOC_EXCLUDES, RepoIndex, Violation, is_binary_ext, is_self_invariant_file, rel_path,
    walk_files_no_symlinks,
};

/// Retired legacy OS service IDs replaced by generated `NVE_MOD_<CAP>_SERVICE_ID` Direct-FFI specs.
pub const BANNED_LEGACY_OS_SERVICE_IDS: &[&str] = &[
    "SERVICE_CLIPBOARD",
    "SERVICE_FILESYSTEM",
    "SERVICE_SECURE_STORE",
    "SERVICE_LINKING",
    "SERVICE_SYSTEM_ENV",
    "SERVICE_HAPTICS",
    "SERVICE_NOTIFICATIONS",
];

/// Retired legacy 4 KiB retry-cache & wire-adapter symbols deleted in Direct-First Phase 4A.
pub const BANNED_OVERSIZED_RETRY_SYMBOLS: &[&str] = &[
    "OversizedRetryCache",
    "dispatch_ffi_invoke_with_cache",
    "HostServiceByteTransport",
    "CallbackRetryIds",
    "dispatch_wire_to_reply",
];

const RETIRED_WIRE_TRANSPORT_PATH: &str = "packages/core/host-services/src/wire_transport.rs";
const CLI_CODEGEN_PATH: &str = "packages/tools/cli/src/codegen.rs";

/// Returns the first matched retired OS service ID appearing as an identifier word in `line`.
pub fn detect_legacy_os_service_id(line: &str) -> Option<&'static str> {
    BANNED_LEGACY_OS_SERVICE_IDS
        .iter()
        .copied()
        .find(|&sym| contains_ident_word(line, sym))
}

/// Returns the first matched retired 4 KiB retry symbol appearing as an identifier word in `line`.
pub fn detect_oversized_retry_symbol(line: &str) -> Option<&'static str> {
    BANNED_OVERSIZED_RETRY_SYMBOLS
        .iter()
        .copied()
        .find(|&sym| contains_ident_word(line, sym))
}

/// Scans tracked non-binary repository files (excluding historical changelog/backlog/audit docs and
/// self-invariant code) for any retired `SERVICE_CLIPBOARD..SERVICE_HAPTICS` / `SERVICE_NOTIFICATIONS`
/// legacy OS service IDs (`[INV:no-legacy-os-service-ids]`).
pub fn check_no_legacy_os_service_ids(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in &idx.tracked {
        if is_binary_ext(rel)
            || rel == "Cargo.lock"
            || DOC_EXCLUDES.contains(&rel.as_str())
            || is_self_invariant_file(rel)
        {
            continue;
        }
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            if let Some(sym) = detect_legacy_os_service_id(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    format!(
                        "Retired legacy OS service ID `{sym}` is permanently banned ([INV:no-legacy-os-service-ids]); use Direct-First `NVE_MOD_<CAP>_SERVICE_ID`"
                    ),
                ));
            }
        }
    }
    violations
}

/// Scans tracked non-binary repository files and disk layout for re-introduced legacy 4 KiB retry
/// cache plumbing (`[INV:no-oversized-retry-cache]`).
pub fn check_no_oversized_retry_cache(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    if idx.root.join(RETIRED_WIRE_TRANSPORT_PATH).exists() {
        violations.push(Violation::new(
            RETIRED_WIRE_TRANSPORT_PATH,
            1,
            RETIRED_WIRE_TRANSPORT_PATH,
            "Retired legacy `wire_transport.rs` is permanently banned ([INV:no-oversized-retry-cache]); use Direct-First `NveMod<Name>HostOps` and `nve-codec` `ByteTransport`",
        ));
    }
    for rel in &idx.tracked {
        if is_binary_ext(rel)
            || rel == "Cargo.lock"
            || DOC_EXCLUDES.contains(&rel.as_str())
            || is_self_invariant_file(rel)
        {
            continue;
        }
        let Some(content) = idx.read_text(rel) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            if let Some(sym) = detect_oversized_retry_symbol(line) {
                violations.push(Violation::new(
                    rel,
                    i + 1,
                    line,
                    format!(
                        "Retired legacy 4 KiB retry symbol `{sym}` is permanently banned ([INV:no-oversized-retry-cache]); use zero-retry `NveBytesSink` / Direct-First FFI"
                    ),
                ));
            }
        }
    }
    violations
}

/// Extracts every `spec_rel: "..."` string literal from `const BUILTIN_DIRECT_SPECS` via `syn`.
pub fn extract_registered_direct_specs(codegen_src: &str) -> Result<BTreeSet<String>, String> {
    let ast = syn::parse_file(codegen_src).map_err(|e| format!("parse codegen.rs: {e}"))?;
    for item in ast.items {
        let Item::Const(c) = item else {
            continue;
        };
        if c.ident != "BUILTIN_DIRECT_SPECS" {
            continue;
        }
        let inner = match c.expr.as_ref() {
            Expr::Reference(r) => r.expr.as_ref(),
            other => other,
        };
        let Expr::Array(arr) = inner else {
            return Err("BUILTIN_DIRECT_SPECS must be a slice/array literal".to_owned());
        };
        let mut specs = BTreeSet::new();
        for elem in &arr.elems {
            let Expr::Struct(st) = elem else {
                return Err("BUILTIN_DIRECT_SPECS element must be a struct literal".to_owned());
            };
            let mut found = None;
            for field in &st.fields {
                let syn::Member::Named(ident) = &field.member else {
                    continue;
                };
                if ident == "spec_rel"
                    && let Expr::Lit(lit) = &field.expr
                    && let Lit::Str(s) = &lit.lit
                {
                    found = Some(s.value());
                }
            }
            let Some(path) = found else {
                return Err(
                    "BUILTIN_DIRECT_SPECS entry missing string literal `spec_rel`".to_owned(),
                );
            };
            specs.insert(path);
        }
        return Ok(specs);
    }
    Err("missing `const BUILTIN_DIRECT_SPECS` in packages/tools/cli/src/codegen.rs".to_owned())
}

/// Verifies every `packages/modules/*/spec/*.nve.rs` spec on disk is registered in
/// `BUILTIN_DIRECT_SPECS` inside `packages/tools/cli/src/codegen.rs` and vice versa
/// (`[INV:direct-ffi-specs-registered-in-codegen]`).
pub fn check_direct_ffi_specs_registered_in_codegen(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let Some(codegen_src) = idx.read_text(CLI_CODEGEN_PATH) else {
        violations.push(Violation::new(
            CLI_CODEGEN_PATH,
            1,
            CLI_CODEGEN_PATH,
            "missing CLI codegen file containing BUILTIN_DIRECT_SPECS",
        ));
        return violations;
    };
    let registered = match extract_registered_direct_specs(&codegen_src) {
        Ok(set) => set,
        Err(reason) => {
            violations.push(Violation::new(CLI_CODEGEN_PATH, 1, "BUILTIN_DIRECT_SPECS", reason));
            return violations;
        }
    };

    let modules_dir = idx.root.join("packages/modules");
    let mut disk_specs = BTreeSet::new();
    if modules_dir.exists() {
        let mut all = Vec::new();
        walk_files_no_symlinks(&modules_dir, &mut all);
        for p in all {
            let rel = rel_path(&idx.root, &p);
            if rel.ends_with(".nve.rs") && rel.contains("/spec/") {
                disk_specs.insert(rel);
            }
        }
    }
    assert!(
        !disk_specs.is_empty(),
        "direct-ffi spec scanner must discover >= 1 packages/modules/*/spec/*.nve.rs file"
    );

    for spec in &disk_specs {
        if !registered.contains(spec) {
            violations.push(Violation::new(
                spec,
                1,
                spec,
                "Module `.nve.rs` spec is missing from `BUILTIN_DIRECT_SPECS` in `packages/tools/cli/src/codegen.rs` ([INV:direct-ffi-specs-registered-in-codegen])",
            ));
        }
    }
    for spec in &registered {
        if !disk_specs.contains(spec) {
            violations.push(Violation::new(
                CLI_CODEGEN_PATH,
                1,
                spec,
                format!(
                    "`BUILTIN_DIRECT_SPECS` references non-existent module spec `{spec}` ([INV:direct-ffi-specs-registered-in-codegen])"
                ),
            ));
        }
    }
    violations
}
