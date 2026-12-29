//! Phase 5 `#[batchable]` ABI constant, Rust/C11 layout-lock parity, foreign-target parity,
//! and positive-controlled `CountingAlloc` batch guards (`[INV:direct-batch-zero-alloc-and-parity]`).

use std::collections::BTreeSet;

use crate::native::service_ids::workspace_spec_crates_from_graph;
use crate::persistence_guard::contains_ident_word;
use crate::{RepoIndex, Violation};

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
