# nativeview-import-rn-tests

Compile and runtime tests of the `view!` components `nv codegen import-rn` generates.

`build.rs` runs `nativeview_codegen::import_rn_file` over the React Native Fabric specs in
`fixtures/` (Flow and TypeScript: a `ViewProps` container, a leaf with required / enum / keyword /
reserved-name props, a component named after a Rust keyword) into `$OUT_DIR/*.generated.rs`, and
`src/lib.rs` `include!`s them. `tests/view_bindings.rs` mounts each generated component inside
`view!`, checks the `nv.native_component` row and its `NvBinValue` props, re-encoding on signal
changes, typed event callbacks, and children only where the spec spreads `ViewProps`.
`benches/import_rn_bench.rs` measures mounting and re-encoding a generated component.
