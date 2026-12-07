//! Consolidated integration test suite for `nativeview-codegen`.
//!
//! `hybrid_web_host_glue` and `web_host_js_typecheck` stay standalone binaries because
//! `.pi/land.json` and module docs invoke them directly with `--test`.

nativeview_test_support::install_counting_allocator!();

#[path = "../common/mod.rs"]
mod common;

mod abi;
mod abi_data_model;
mod abi_flat_op_positive;
mod abi_js_safety;
mod alloc_guard;
mod direct_alloc_guards;
mod export;
mod export_native_compile;
mod flat_op_codec;
mod flat_op_str_slice;
mod hybrid;
mod hybrid_batch_dart_runtime;
mod hybrid_batch_kotlin_runtime;
mod hybrid_batch_runtime;
mod hybrid_batch_six_lang_parity;
mod hybrid_batch_swift_runtime;
mod hybrid_batch_ts_runtime;
mod hybrid_batch_validation;
mod hybrid_c11_wire_edge;
mod hybrid_c11_wire_runtime;
mod hybrid_dart_runtime;
mod hybrid_direct_cpp_runtime;
mod hybrid_direct_dart_runtime;
mod hybrid_direct_kotlin_runtime;
mod hybrid_direct_rust_runtime;
mod hybrid_direct_swift_runtime;
mod hybrid_direct_ts_runtime;
mod hybrid_fixed_array_runtime;
mod hybrid_kotlin_runtime;
mod hybrid_rust_runtime;
mod hybrid_spec_parser;
mod hybrid_spec_parser_limits;
mod hybrid_swift_runtime;
mod hybrid_ts_runtime;
mod hybrid_ts_wasm_bench;
mod option2_schema;
mod rn_spec;
mod runtime_signature;
mod security_fuzz;
mod surface_scoped;
mod table_values;
