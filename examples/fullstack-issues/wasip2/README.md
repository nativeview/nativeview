# `nativeview-example-issues-wasip2`

Real `wasm32-wasip2` HTTP Component Model (`wasi:http/incoming-handler`) fixture wiring `nativeview-example-issues-api` (including shared `CoreIssueStore`), sans-I/O `nativeview-server`, and `nativeview-http-wasip2` via `export_nv_wasip2_handler!` with zero Tokio/Hyper/Axum/WSTD dependencies.

## World Imports Note

`nativeview-http-wasip2` itself imports only `wasi:http/types`, `wasi:io/{poll,streams,error}`, and `wasi:clocks/monotonic-clock`. Because this fixture links Rust `std` on `wasm32-wasip2`, the emitted `.wasm` component additionally imports `wasi:cli/*` and `wasi:random/insecure-seed` from `libstd` (so run under Wasmtime with `-S common`).

## Build & Validate

```bash
cargo build --locked -p nativeview-example-issues-wasip2 --target wasm32-wasip2
wasm-tools validate --features all target/wasm32-wasip2/debug/nativeview_example_issues_wasip2.wasm
wasm-tools component wit target/wasm32-wasip2/debug/nativeview_example_issues_wasip2.wasm
```

To run locally with Wasmtime (when installed):

```bash
wasmtime serve -S common target/wasm32-wasip2/debug/nativeview_example_issues_wasip2.wasm
```
