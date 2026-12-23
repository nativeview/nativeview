//! Mechanical `[INV:no-literal-service-ids]` guard.
//!
//! Enforces Decision 5 (automatic XXH64 interface IDs):
//! 1. No spec declares a hand-written `interface_id = ...` attribute.
//! 2. No non-generated source file under `packages/`, `hosts/`, or `cxx/` defines or asserts a
//!    hand-copied literal service ID constant (`SVC_* = 0x...`, `NV_MOD_*_SERVICE_ID = 0x...`,
//!    `#define NV_MOD_*_SERVICE_ID 0x...`, or `== 0x001X`/`0x002X` against a generated service ID).
//! 3. Across every workspace spec crate, every derived XXH64 `interface_id` is strictly
//!    `>= NV_HYBRID_INTERFACE_ID_BASE` (`0x1000_0000`, never overlapping reserved core ranges)
//!    and globally collision-free across all spec names.

use std::collections::BTreeMap;

use nativeview_codegen::NV_HYBRID_INTERFACE_ID_BASE;

use crate::{DOC_EXCLUDES, RepoIndex, Violation, is_binary_ext, is_self_invariant_file};

/// Enumerates every workspace spec crate directly from `idx.graph` (Cargo metadata loaded by
/// `guppy`): any workspace member declaring `[package.metadata.nativeview] spec` or depending on
/// `nativeview-codegen` in `[build-dependencies]`. Zero directory globs.
pub fn workspace_spec_crates_from_graph(
    idx: &RepoIndex,
) -> Result<Vec<nativeview_codegen::SpecCrate>, nativeview_codegen::CodegenError> {
    let mut specs = Vec::new();
    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = crate::dag::workspace_rel_dir(&pkg) else {
            continue;
        };
        let has_spec_meta = pkg
            .metadata_table()
            .get("nativeview")
            .and_then(|nv| nv.get("spec"))
            .is_some();
        if !has_spec_meta {
            continue;
        }
        specs.push(nativeview_codegen::load_spec_crate(
            &idx.fs_root,
            &idx.fs_root.join(&dir),
        )?);
    }
    specs.sort_by(|a, b| a.spec_rel.cmp(&b.spec_rel));
    nativeview_codegen::validate_unique_spec_stems(&specs)?;
    Ok(specs)
}

const CODE_EXTS: &[&str] = &[
    ".rs", ".c", ".h", ".cc", ".cpp", ".hpp", ".m", ".mm", ".swift", ".kt", ".java", ".dart",
    ".ts", ".tsx", ".js", ".mjs",
];

fn is_code_file(rel: &str) -> bool {
    CODE_EXTS.iter().any(|ext| rel.ends_with(ext))
}

fn is_generated_path(rel: &str) -> bool {
    rel.contains(".generated.") || rel.contains("/generated/")
}

fn is_core_synthetic_test_or_bench(rel: &str) -> bool {
    rel.starts_with("packages/core/")
        && (rel.contains("/tests/")
            || rel.contains("/benches/")
            || rel.contains("/bench/")
            || rel.contains("/test/")
            || rel.ends_with("/tests.rs"))
}

/// Detects hand-copied literal service ID definitions or assertions on a single source line.
pub fn detect_literal_service_id(line: &str) -> Option<&'static str> {
    detect_literal_service_id_in(line, false)
}

fn detect_literal_service_id_in(line: &str, allow_synthetic_svc_const: bool) -> Option<&'static str> {
    let trimmed = line.trim();
    if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
        return None;
    }
    // Strip trailing line comment so comments never trigger false positives.
    let code = trimmed.split("//").next().unwrap_or(trimmed);

    // Allow explicit lower-bound range checks against `NV_HYBRID_INTERFACE_ID_BASE` (`>= 0x1000_0000`).
    if code.contains(">= 0x1000")
        || code.contains("NV_HYBRID_INTERFACE_ID_BASE")
        || ((code.contains("GreaterThanOrEqual") || code.contains("greaterThanOrEqualTo"))
            && (code.contains("0x1000_0000") || code.contains("0x10000000")))
    {
        return None;
    }

    // 1. Hand-copied `const SVC_<NAME> ... = 0x...` or `NV_MOD_<NAME>_SERVICE_ID ... = 0x...`
    if let Some((lhs, rhs)) = code.split_once('=') {
        let is_ordering = lhs.ends_with('>') || lhs.ends_with('<') || lhs.ends_with('!');
        let rhs_trim = rhs.trim_start().trim_start_matches('=').trim_start();
        let rhs_is_hex = rhs_trim.starts_with("0x") || rhs_trim.starts_with("0X");
        if !is_ordering && rhs_is_hex {
            if lhs.contains("NV_MOD_") && lhs.contains("_SERVICE_ID") {
                return Some("hand-copied hex literal NV_MOD_*_SERVICE_ID");
            }
            if lhs.contains("DirectConstants.serviceId")
                || lhs.contains("DirectConstants.SERVICE_ID")
                || lhs.contains("HostRegistration.serviceId")
            {
                return Some("hand-copied hex literal service ID");
            }
            if !allow_synthetic_svc_const
                && (lhs.contains("SVC_") || lhs.contains("_SERVICE_ID"))
            {
                return Some("hand-copied hex literal service ID");
            }
        }
        // Assertions like `assert_eq!(NV_MOD_FOO_SERVICE_ID.0, 0x001E)` or `assertEquals(0x0018, ...SERVICE_ID)`
        if code.contains("_SERVICE_ID") && (code.contains("== 0x") || code.contains(", 0x")) {
            return Some("literal hex service ID comparison");
        }
    }
    // 2. `#define NV_MOD_<NAME>_SERVICE_ID ... 0x...`
    if trimmed.starts_with("#define") && code.contains("_SERVICE_ID") && code.contains("0x") {
        return Some("#define literal NV_MOD_*_SERVICE_ID");
    }
    // 3. Swift/Kotlin/Dart test assertions comparing generated `serviceId`/`SERVICE_ID` to a hex literal
    if (code.contains("DirectConstants.serviceId")
        || code.contains("DirectConstants.SERVICE_ID")
        || code.contains("HostRegistration.serviceId"))
        && code.contains("0x")
    {
        return Some("literal hex assertion against generated serviceId");
    }
    None
}

/// Enforces `[INV:no-literal-service-ids]` across tracked code and all workspace spec crates.
pub fn check_no_literal_service_ids(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    // 1. Scan tracked non-generated code files for hand-copied literal service IDs.
    for rel in &idx.tracked {
        if !(rel.starts_with("packages/") || rel.starts_with("hosts/") || rel.starts_with("cxx/")) {
            continue;
        }
        if is_binary_ext(rel)
            || !is_code_file(rel)
            || is_generated_path(rel)
            || DOC_EXCLUDES.contains(&rel.as_str())
            || is_self_invariant_file(rel)
        {
            continue;
        }
        // Synthetic test fixtures in repo-tools write mock generated headers to temp dirs.
        if rel.starts_with("packages/tools/repo-tools/tests/") {
            continue;
        }
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        if !(content.contains("SERVICE_ID")
            || content.contains("SVC_")
            || content.contains("serviceId"))
        {
            continue;
        }
        let hits = crate::source::memo::memo_file_scan("no_literal_service_ids", rel, &content, |r, text| {
            let allow_synthetic = is_core_synthetic_test_or_bench(r);
            let mut out = Vec::new();
            for (i, line) in text.lines().enumerate() {
                if let Some(reason) = detect_literal_service_id_in(line, allow_synthetic) {
                    out.push(Violation::new(
                        r,
                        i + 1,
                        line,
                        format!(
                            "Literal service ID ({reason}) is banned ([INV:no-literal-service-ids]); read IDs only from generated `NV_MOD_*_SERVICE_ID` / `*DirectConstants` constants"
                        ),
                    ));
                }
            }
            out
        });
        violations.extend(hits.iter().cloned());
    }

    // 2. Verify all workspace specs (enumerated from Cargo metadata via `idx.graph`) derive
    //    non-overlapping, collision-free automatic XXH64 IDs strictly outside the reserved core
    //    range (`< NV_HYBRID_INTERFACE_ID_BASE`).
    let discovered = match crate::native::direct_ffi::workspace_spec_crates_from_graph(idx) {
        Ok(specs) => specs,
        Err(e) => {
            violations.push(Violation::new(
                "Cargo.toml",
                0,
                "workspace_spec_crates_from_graph",
                format!("workspace spec enumeration failed: {e} ([INV:no-literal-service-ids])"),
            ));
            return violations;
        }
    };
    assert!(
        !discovered.is_empty(),
        "expected >= 1 spec crate for [INV:no-literal-service-ids] collision check"
    );

    let mut seen_ids: BTreeMap<u32, String> = BTreeMap::new();
    for spec in &discovered {
        let full = idx.fs_root.join(&spec.spec_rel);
        let parsed = match nativeview_codegen::parse_hybrid_rust_spec_file(&full) {
            Ok(p) => p,
            Err(e) => {
                violations.push(Violation::new(
                    &spec.spec_rel,
                    1,
                    &spec.spec_rel,
                    format!("failed to parse spec: {e} ([INV:no-literal-service-ids])"),
                ));
                continue;
            }
        };
        for m in &parsed.modules {
            let id = m.interface_id().raw();
            if id < NV_HYBRID_INTERFACE_ID_BASE {
                violations.push(Violation::new(
                    &spec.spec_rel,
                    1,
                    format!("{} -> 0x{id:08X}", m.name),
                    format!(
                        "module `{}` interface_id 0x{id:08X} overlaps reserved core range (< 0x{NV_HYBRID_INTERFACE_ID_BASE:08X}) ([INV:no-literal-service-ids])",
                        m.name
                    ),
                ));
            }
            let owner = format!("{} (module `{}`)", spec.spec_rel, m.name);
            if let Some(prev) = seen_ids.insert(id, owner.clone()) {
                violations.push(Violation::new(
                    &spec.spec_rel,
                    1,
                    format!("0x{id:08X}"),
                    format!(
                        "automatic XXH64 interface_id collision 0x{id:08X} between {prev} and {owner} ([INV:no-literal-service-ids])"
                    ),
                ));
            }
        }
        for v in &parsed.views {
            let id = v.interface_id().raw();
            if id < NV_HYBRID_INTERFACE_ID_BASE {
                violations.push(Violation::new(
                    &spec.spec_rel,
                    1,
                    format!("{} -> 0x{id:08X}", v.name),
                    format!(
                        "view `{}` interface_id 0x{id:08X} overlaps reserved core range (< 0x{NV_HYBRID_INTERFACE_ID_BASE:08X}) ([INV:no-literal-service-ids])",
                        v.name
                    ),
                ));
            }
            let owner = format!("{} (view `{}`)", spec.spec_rel, v.name);
            if let Some(prev) = seen_ids.insert(id, owner.clone()) {
                violations.push(Violation::new(
                    &spec.spec_rel,
                    1,
                    format!("0x{id:08X}"),
                    format!(
                        "automatic XXH64 interface_id collision 0x{id:08X} between {prev} and {owner} ([INV:no-literal-service-ids])"
                    ),
                ));
            }
        }
    }

    violations
}
