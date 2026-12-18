//! Permanent Direct-First Hybrid FFI invariants enforced at zero tolerance (`GuardStrength::Enforced`):
//! - `[INV:no-legacy-os-service-ids]`: bans re-introduction of retired `SERVICE_CLIPBOARD`..
//!   `SERVICE_HAPTICS` & `SERVICE_NOTIFICATIONS` legacy OS service IDs.
//! - `[INV:no-oversized-retry-cache]`: bans re-introduction of the retired 4 KiB
//!   `OversizedRetryCache` / `dispatch_ffi_invoke_with_cache` / `HostServiceByteTransport` /
//!   `CallbackRetryIds` / `dispatch_wire_to_reply` retry plumbing and `wire_transport.rs`.
//! - `[INV:direct-ffi-specs-discovered]`: zero legacy `*.nv.rs` files exist; every
//!   `#[nativeview_hybrid_spec]` under `packages/modules` lives at `packages/modules/<cap>/src/spec.rs`
//!   and is found by `nv codegen abi`'s own discovery (`nativeview_codegen::discover_direct_specs`, no
//!   registration list) with its module's `[package.metadata.nativeview] swift_target`; and zero crates
//!   under `packages/modules/` depend on `nativeview-codegen`.
//! - `[INV:direct-batch-zero-alloc-and-parity]`: enforces Phase 5 `#[batchable]` ABI constants,
//!   Rust/C11 layout-lock parity on batchable specs, zero `submit_batch` overhead on non-batchable
//!   specs, non-overlap with `FlatOpStreamDesc`, and positive-controlled `CountingAlloc` batch guards.

use std::collections::BTreeSet;

use guppy::graph::PackageGraph;
use nativeview_codegen::direct_specs::source_has_hybrid_spec_attr;

use crate::persistence_guard::contains_ident_word;
use crate::{DOC_EXCLUDES, RepoIndex, Violation, is_binary_ext, is_self_invariant_file};

pub use crate::native::service_ids::workspace_spec_crates_from_graph;

/// Retired legacy OS service IDs replaced by generated `NV_MOD_<CAP>_SERVICE_ID` Direct-FFI specs.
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
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        let hits = crate::source::memo::memo_file_scan("no_legacy_os_service_ids", rel, &content, |r, text| {
            if !text.contains("SERVICE_") {
                return Vec::new();
            }
            let mut out = Vec::new();
            for (i, line) in text.lines().enumerate() {
                if let Some(sym) = detect_legacy_os_service_id(line) {
                    out.push(Violation::new(
                        r,
                        i + 1,
                        line,
                        format!(
                            "Retired legacy OS service ID `{sym}` is permanently banned ([INV:no-legacy-os-service-ids]); use Direct-First `NV_MOD_<CAP>_SERVICE_ID`"
                        ),
                    ));
                }
            }
            out
        });
        violations.extend(hits.iter().cloned());
    }
    violations
}

/// Scans tracked non-binary repository files and disk layout for re-introduced legacy 4 KiB retry
/// cache plumbing (`[INV:no-oversized-retry-cache]`).
pub fn check_no_oversized_retry_cache(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    if idx.exists(RETIRED_WIRE_TRANSPORT_PATH) {
        violations.push(Violation::new(
            RETIRED_WIRE_TRANSPORT_PATH,
            1,
            RETIRED_WIRE_TRANSPORT_PATH,
            "Retired legacy `wire_transport.rs` is permanently banned ([INV:no-oversized-retry-cache]); use Direct-First `NvMod<Name>HostOps` and `nativeview-codec` `ByteTransport`",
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
        let Some(content) = idx.read_text_arc(rel) else {
            continue;
        };
        let hits = crate::source::memo::memo_file_scan("no_oversized_retry_cache", rel, &content, |r, text| {
            if !BANNED_OVERSIZED_RETRY_SYMBOLS.iter().any(|s| text.contains(s)) {
                return Vec::new();
            }
            let mut out = Vec::new();
            for (i, line) in text.lines().enumerate() {
                if let Some(sym) = detect_oversized_retry_symbol(line) {
                    out.push(Violation::new(
                        r,
                        i + 1,
                        line,
                        format!(
                            "Retired legacy 4 KiB retry symbol `{sym}` is permanently banned ([INV:no-oversized-retry-cache]); use zero-retry `NvBytesSink` / Direct-First FFI"
                        ),
                    ));
                }
            }
            out
        });
        violations.extend(hits.iter().cloned());
    }
    violations
}

/// Compares the `#[nativeview_hybrid_spec]` files on disk (`disk`) with the workspace spec crates
/// enumerated from Cargo metadata (`discovered`): any stray spec file outside a registered spec
/// crate or invalid metadata fails (`[INV:direct-ffi-specs-discovered]`).
pub fn check_discovered_direct_specs(
    disk: &BTreeSet<String>,
    discovered: Result<Vec<nativeview_codegen::SpecCrate>, nativeview_codegen::CodegenError>,
) -> Vec<Violation> {
    let discovered = match discovered {
        Ok(specs) => specs,
        Err(e) => {
            return vec![Violation::new(
                "Cargo.toml",
                0,
                "workspace_spec_crates",
                format!("workspace spec crate enumeration failed: {e} ([INV:direct-ffi-specs-discovered])"),
            )];
        }
    };
    let found: BTreeSet<&str> = discovered.iter().map(|s| s.spec_rel.as_str()).collect();
    let mut violations = Vec::new();
    for spec in disk.iter().filter(|s| !found.contains(s.as_str())) {
        violations.push(Violation::new(
            spec,
            1,
            spec,
            "`#[nativeview_hybrid_spec]` file is not declared via `[package.metadata.nativeview] spec` + `[build-dependencies] nativeview-codegen`: per-crate `build.rs` codegen never discovers it ([INV:direct-ffi-specs-discovered])",
        ));
    }
    for &spec in found.iter().filter(|s| !disk.contains(**s)) {
        violations.push(Violation::new(spec, 1, spec, "discovered spec is not a file on disk ([INV:direct-ffi-specs-discovered])"));
    }
    violations
}

/// Enforces zero direct or transitive **normal** `nativeview-codegen` dependencies across all crates
/// under `packages/modules/` (`[INV:direct-ffi-specs-discovered]`).
///
/// Spec crates are expected to depend on `nativeview-codegen` in `[build-dependencies]` to run
/// `nativeview_codegen::build::emit_spec_bindings()`, never in runtime `[dependencies]`.
fn modules_zero_codegen_dep(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    for pkg in graph.workspace().iter() {
        let Some(dir) = crate::dag::workspace_rel_dir(&pkg) else {
            continue;
        };
        if !dir.starts_with("packages/modules/") {
            continue;
        }
        let manifest = crate::dag::rel_manifest(&pkg);
        let mut reported = false;
        for link in pkg.direct_links() {
            if link.to().name() == "nativeview-codegen" && link.normal().is_present() {
                violations.push(Violation::new(
                    &manifest,
                    0,
                    format!("{} -> nativeview-codegen", pkg.name()),
                    "Capability modules must use `nativeview-codegen` only in `[build-dependencies]` and must not depend on `nativeview-codegen` at runtime ([INV:direct-ffi-specs-discovered])",
                ));
                reported = true;
            }
        }
        if reported {
            continue;
        }
        // BFS over normal-dependency edges only so `[build-dependencies] nativeview-codegen`
        // (required by per-crate `build.rs` codegen) is permitted while any transitive runtime
        // dependency on `nativeview-codegen` is still rejected.
        let mut visited: BTreeSet<&guppy::PackageId> = BTreeSet::new();
        let mut queue: std::collections::VecDeque<(&guppy::PackageId, Vec<String>)> =
            std::collections::VecDeque::new();
        visited.insert(pkg.id());
        queue.push_back((pkg.id(), vec![pkg.name().to_string()]));
        while let Some((curr_id, chain)) = queue.pop_front() {
            let Ok(curr) = graph.metadata(curr_id) else {
                continue;
            };
            for link in curr.direct_links() {
                if !link.normal().is_present() {
                    continue;
                }
                let next = link.to();
                if next.name() == "nativeview-codegen" {
                    let mut full_chain = chain.clone();
                    full_chain.push(next.name().to_string());
                    violations.push(Violation::new(
                        &manifest,
                        0,
                        full_chain.join(" -> "),
                        "Capability modules must not transitively depend on `nativeview-codegen` at runtime ([INV:direct-ffi-specs-discovered])",
                    ));
                    visited.insert(next.id());
                    continue;
                }
                if visited.insert(next.id()) {
                    let mut next_chain = chain.clone();
                    next_chain.push(next.name().to_string());
                    queue.push_back((next.id(), next_chain));
                }
            }
        }
    }
    violations
}

/// Enforces `[INV:direct-ffi-specs-discovered]`:
/// 1. Zero legacy `*.nv.rs` files exist anywhere in the repository.
/// 2. Every `#[nativeview_hybrid_spec]` file under `packages/modules/` or `packages/framework/` is
///    declared in its crate's `[package.metadata.nativeview] spec`, depends on `nativeview-codegen`
///    in `[build-dependencies]`, and calls `emit_spec_bindings` in `build.rs`.
/// 3. Zero crates under `packages/modules/` depend on `nativeview-codegen` at runtime (`[dependencies]`).
pub fn check_direct_ffi_specs_discovered(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in idx.live_files(&["packages", "hosts", "examples"]) {
        if rel.ends_with(".nv.rs") {
            violations.push(Violation::new(
                &rel,
                1,
                &rel,
                "Legacy `.nv.rs` spec files are retired; use `#[nativeview_hybrid_macros::nativeview_hybrid_spec]` in `src/spec.rs` ([INV:direct-ffi-specs-discovered])",
            ));
        }
    }

    let mut disk = BTreeSet::new();
    for rel in idx.live_files(&["packages/modules", "packages/framework"]) {
        if !(rel.starts_with("packages/modules/") || rel.starts_with("packages/framework/"))
            || !rel.ends_with(".rs")
        {
            continue;
        }
        let Some(src) = idx.read_text(&rel) else {
            continue;
        };
        if source_has_hybrid_spec_attr(&src) {
            disk.insert(rel);
        }
    }
    assert!(!disk.is_empty(), "direct-ffi spec scanner must find >= 1 spec file");

    let discovered = workspace_spec_crates_from_graph(idx);
    if let Ok(ref specs) = discovered {
        for spec in specs {
            let build_rel = format!("{}/build.rs", spec.crate_rel);
            match idx.read_text(&build_rel) {
                Some(src) if src.contains("emit_spec_bindings") => {}
                Some(_) => violations.push(Violation::new(
                    &build_rel,
                    1,
                    "emit_spec_bindings",
                    format!(
                        "spec crate `{}` `build.rs` must call `nativeview_codegen::build::emit_spec_bindings()` ([INV:direct-ffi-specs-discovered])",
                        spec.package_name
                    ),
                )),
                None => violations.push(Violation::new(
                    &build_rel,
                    1,
                    &build_rel,
                    format!(
                        "spec crate `{}` is missing `build.rs` calling `nativeview_codegen::build::emit_spec_bindings()` ([INV:direct-ffi-specs-discovered])",
                        spec.package_name
                    ),
                )),
            }
            if let Some(pkg) = idx.graph.workspace().iter().find(|p| p.name() == spec.package_name) {
                let has_bdep = pkg
                    .direct_links()
                    .any(|l| l.build().is_present() && l.to().name() == "nativeview-codegen");
                if !has_bdep {
                    violations.push(Violation::new(
                        format!("{}/Cargo.toml", spec.crate_rel),
                        1,
                        "[build-dependencies]",
                        format!(
                            "spec crate `{}` must depend on `nativeview-codegen` in `[build-dependencies]` ([INV:direct-ffi-specs-discovered])",
                            spec.package_name
                        ),
                    ));
                }
            }
        }
    }
    violations.extend(check_discovered_direct_specs(&disk, discovered));
    violations.extend(modules_zero_codegen_dep(&idx.graph));
    violations
}

/// Phase 5 `#[batchable]` ABI constants required in `nativeview_abi::CORE_CONSTS`.
pub const REQUIRED_BATCH_ABI_CONSTS: &[&str] = &[
    "NV_DIRECT_BATCH_VERSION",
    "NV_DIRECT_BATCH_HEADER_SIZE",
    "NV_DIRECT_BATCH_MAX_OPS",
    "NV_DIRECT_BATCH_MAX_BYTES",
    "NV_DIRECT_BATCH_NO_OP_INDEX",
    "NV_DIRECT_METHOD_SUBMIT_BATCH",
];

/// Verifies generated Rust and C11 outputs for a single parsed `src/spec.rs` spec match
/// `[INV:direct-batch-zero-alloc-and-parity]`: batchable modules carry compile-time `submit_batch`
/// layout locks / exports, while non-batchable modules incur zero `submit_batch` tokens.
pub fn verify_batch_spec_codegen_parity(
    rel: &str,
    spec: &nativeview_codegen::HybridFileSpec,
    rust_src: &str,
    c_header_src: &str,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let any_batchable = spec
        .modules
        .iter()
        .any(|m| m.methods.iter().any(|mt| mt.batchable));
    if !any_batchable {
        if rust_src.contains("submit_batch") {
            violations.push(Violation::new(
                rel,
                1,
                "submit_batch",
                "Non-batchable spec emitted `submit_batch` into Rust output ([INV:direct-batch-zero-alloc-and-parity])",
            ));
        }
        if c_header_src.contains("submit_batch") {
            violations.push(Violation::new(
                rel,
                1,
                "submit_batch",
                "Non-batchable spec emitted `submit_batch` into C11 header ([INV:direct-batch-zero-alloc-and-parity])",
            ));
        }
        return violations;
    }

    for m in &spec.modules {
        if !m.methods.iter().any(|mt| mt.batchable) {
            continue;
        }
        let pascal = nativeview_codegen::naming::to_pascal_case(&m.name);
        let snake = nativeview_codegen::naming::to_snake_case(&m.name);
        match m.implementation {
            nativeview_codegen::HybridImpl::Host => {
                let rust_lock = format!("offset_of!(NvMod{pascal}HostOps, submit_batch)");
                if !rust_src.contains(&rust_lock) {
                    violations.push(Violation::new(
                        rel,
                        1,
                        &rust_lock,
                        "Batchable host module missing Rust `offset_of!(..., submit_batch)` lock ([INV:direct-batch-zero-alloc-and-parity])",
                    ));
                }
                let c_lock = format!("offsetof(NvMod{pascal}HostOps, submit_batch)");
                if !c_header_src.contains(&c_lock) || !c_header_src.contains("NV_STATIC_ASSERT") {
                    violations.push(Violation::new(
                        rel,
                        1,
                        &c_lock,
                        "Batchable host module missing C11 `NV_STATIC_ASSERT(offsetof(..., submit_batch))` lock ([INV:direct-batch-zero-alloc-and-parity])",
                    ));
                }
            }
            nativeview_codegen::HybridImpl::Rust => {
                let c_sym = format!("nv_mod_{snake}_submit_batch");
                if !rust_src.contains(&c_sym) || !rust_src.contains("fn execute_batch") {
                    violations.push(Violation::new(
                        rel,
                        1,
                        &c_sym,
                        "Batchable rust module missing `nv_mod_<snake>_submit_batch` / `execute_batch` ([INV:direct-batch-zero-alloc-and-parity])",
                    ));
                }
                if !c_header_src.contains(&c_sym) {
                    violations.push(Violation::new(
                        rel,
                        1,
                        &c_sym,
                        "Batchable rust module missing C11 `nv_mod_<snake>_submit_batch` prototype ([INV:direct-batch-zero-alloc-and-parity])",
                    ));
                }
            }
        }
    }
    violations
}

/// Enforces `[INV:direct-batch-zero-alloc-and-parity]` across `nativeview-abi`, `nativeview-codegen`, all
/// module `src/spec.rs` specs, and positive-controlled `CountingAlloc` batch guard suites.
pub fn check_direct_batch_zero_alloc_and_parity(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    // 1. All 6 batch ABI constants must exist in `nativeview_abi::schema::core_abi_descriptor().consts`.
    let present: BTreeSet<&str> = nativeview_abi::schema::core_abi_descriptor()
        .consts
        .iter()
        .map(|c| c.name)
        .collect();
    for &name in REQUIRED_BATCH_ABI_CONSTS {
        if !present.contains(name) {
            violations.push(Violation::new(
                "packages/core/abi/src/sink/batch/mod.rs",
                1,
                name,
                format!("Missing required Phase 5 batch ABI constant `{name}` in `CORE_CONSTS` ([INV:direct-batch-zero-alloc-and-parity])"),
            ));
        }
    }

    // 2. Shared `DirectBatchSpec` lowering exists and never overlaps `FlatOpStreamDesc`.
    let batch_model_rel = "packages/core/hybrid-spec/src/model/batch.rs";
    match idx.read_text(batch_model_rel) {
        Some(src) if src.contains("pub struct DirectBatchSpec") => {}
        _ => violations.push(Violation::new(
            batch_model_rel,
            1,
            "pub struct DirectBatchSpec",
            "Missing shared `DirectBatchSpec` lowering model ([INV:direct-batch-zero-alloc-and-parity])",
        )),
    }
    for prefix in [
        "packages/core/hybrid-spec/src",
        "packages/core/codegen/src",
        "packages/core/abi/src/sink",
    ] {
        for rel in idx.rs_files_under(prefix) {
            if !rel.contains("batch") {
                continue;
            }
            if let Some(src) = idx.read_text(&rel) {
                for (i, line) in src.lines().enumerate() {
                    if contains_ident_word(line, "FlatOpStreamDesc") {
                        violations.push(Violation::new(
                            &rel,
                            i + 1,
                            line,
                            "Batch command-buffer codegen/ABI must not overlap `FlatOpStreamDesc` ([INV:direct-batch-zero-alloc-and-parity])",
                        ));
                    }
                }
            }
        }
    }

    // 3. Parse and generate Rust + C11 for every workspace spec crate enumerated from Cargo metadata.
    let spec_paths: Vec<String> = match workspace_spec_crates_from_graph(idx) {
        Ok(specs) => specs.into_iter().map(|s| s.spec_rel).collect(),
        Err(e) => {
            violations.push(Violation::new(
                "Cargo.toml",
                0,
                "workspace_spec_crates_from_graph",
                format!("workspace spec enumeration failed: {e}"),
            ));
            Vec::new()
        }
    };
    let mut batchable_specs = 0usize;
    let mut non_batchable_specs = 0usize;
    for rel in &spec_paths {
        let full_path = idx.fs_root.join(rel);
        let spec = match nativeview_codegen::parse_hybrid_rust_spec_file(&full_path) {
            Ok(s) => s,
            Err(e) => {
                violations.push(Violation::new(rel, 1, rel, format!("parse spec failed: {e}")));
                continue;
            }
        };
        let is_batch = spec
            .modules
            .iter()
            .any(|m| m.methods.iter().any(|mt| mt.batchable));
        if is_batch {
            batchable_specs += 1;
        } else {
            non_batchable_specs += 1;
        }
        let rust_src = match nativeview_hybrid_spec::generate_hybrid_rust_body(&spec) {
            Ok(s) => s,
            Err(e) => {
                violations.push(Violation::new(rel, 1, rel, format!("rust expansion failed: {e}")));
                continue;
            }
        };
        let cpp_out = match nativeview_codegen::generate_hybrid_target(&spec, nativeview_codegen::HybridTarget::Cpp) {
            Ok(o) => o,
            Err(e) => {
                violations.push(Violation::new(rel, 1, rel, format!("c/c++ codegen failed: {e}")));
                continue;
            }
        };
        let c_hdr_src = cpp_out
            .files
            .iter()
            .find(|f| f.relative_path.ends_with(".h"))
            .map(|f| f.content.as_str())
            .unwrap_or("");
        violations.extend(verify_batch_spec_codegen_parity(rel, &spec, &rust_src, c_hdr_src));
        // TypeScript batches only `impl = "rust"` modules (`<Pascal>Client.submitBatch`):
        // `impl = "host"` modules bind to browser JS through generated wasm-bindgen glue (ADR-018).
        let is_rust_batch = spec.modules.iter().any(|m| {
            m.implementation == nativeview_codegen::HybridImpl::Rust && m.methods.iter().any(|mt| mt.batchable)
        });
        for target in [
            nativeview_codegen::HybridTarget::Swift,
            nativeview_codegen::HybridTarget::Kotlin,
            nativeview_codegen::HybridTarget::TypeScript,
            nativeview_codegen::HybridTarget::Dart,
        ] {
            let out = match nativeview_codegen::generate_hybrid_target(&spec, target) {
                Ok(o) => o,
                Err(e) => {
                    violations.push(Violation::new(
                        rel,
                        1,
                        rel,
                        format!("{target:?} codegen failed: {e}"),
                    ));
                    continue;
                }
            };
            let joined: String = out.files.iter().map(|f| f.content.as_str()).collect();
            let has_tok = joined.contains("submitBatch") || joined.contains("submit_batch");
            let is_batch = if target == nativeview_codegen::HybridTarget::TypeScript { is_rust_batch } else { is_batch };
            if !is_batch && has_tok {
                violations.push(Violation::new(
                    rel,
                    1,
                    "submitBatch",
                    format!(
                        "Non-batchable spec emitted batch tokens into {target:?} output ([INV:direct-batch-zero-alloc-and-parity])"
                    ),
                ));
            } else if is_batch && !has_tok {
                violations.push(Violation::new(
                    rel,
                    1,
                    "submitBatch",
                    format!(
                        "Batchable spec missing batch dispatch/client in {target:?} output ([INV:direct-batch-zero-alloc-and-parity])"
                    ),
                ));
            }
        }
    }
    assert!(
        batchable_specs >= 2 && non_batchable_specs >= 5,
        "expected >= 2 batchable specs (haptics, storage) and >= 5 non-batchable specs; got batchable={batchable_specs}, non_batchable={non_batchable_specs}"
    );

    // 4. Positive-controlled CountingAlloc batch guards must stay active.
    for (rel, required_tokens) in [
        (
            "packages/core/codegen/tests/suite/direct_alloc_guards.rs",
            &["install_counting_allocator", "Box::new", "direct_batch_hot_paths_are_zero_alloc_with_exact_spill"][..],
        ),
        (
            "packages/modules/haptics/tests/zero_alloc.rs",
            &["install_counting_allocator", "Box::new", "batch"][..],
        ),
        (
            "packages/modules/storage/tests/zero_alloc.rs",
            &["install_counting_allocator", "Box::new", "batch"][..],
        ),
    ] {
        match idx.read_text(rel) {
            Some(src) => {
                for &tok in required_tokens {
                    if !src.contains(tok) {
                        violations.push(Violation::new(
                            rel,
                            1,
                            tok,
                            format!("Positive-controlled CountingAlloc batch guard `{rel}` missing `{tok}` ([INV:direct-batch-zero-alloc-and-parity])"),
                        ));
                    }
                }
            }
            None => violations.push(Violation::new(
                rel,
                1,
                rel,
                "Missing required CountingAlloc batch guard test file ([INV:direct-batch-zero-alloc-and-parity])",
            )),
        }
    }

    violations
}
