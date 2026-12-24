//! Positive & negative unit tests for `nativeview-arch-invariants` scanners (`guppy` DAG, `syn` AST,
//! `#[cfg(test)]` soundness, per-node `downcast_ref`, Dart/TypeScript 53-bit, and multi-file benches).
//! Split by topic into the files below, each under `[INV:max-650-lines]`.

use guppy::graph::PackageGraph;
use nativeview_arch_invariants::{
    ast_enums, ast_layout, bench, codegen_53bit, dag, dom_readback, examples_dag, hot_path, hygiene,
    is_cfg_test_attr, native_build, purity,
};

mod anti_slop;
mod app_export;
mod ast;
mod dup_functions;
mod example_deps;
mod file_sizes;
mod graph;
mod layout_and_specs;
mod manifest_boundaries;
mod near_duplicates;
mod repr_enums;
mod scanners;
mod tracked_files;

fn lib_target(name: &str, dir: &str) -> String {
    format!(
        r#"[{{"kind":["lib"],"crate_types":["lib"],"name":"{name}","src_path":"{dir}/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true}}]"#
    )
}

fn proc_macro_target(name: &str, dir: &str) -> String {
    format!(
        r#"[{{"kind":["proc-macro"],"crate_types":["proc-macro"],"name":"{name}","src_path":"{dir}/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true}}]"#
    )
}

