# `nve-example-issues-wasip2`

Real `wasm32-wasip2` HTTP Component Model (`wasi:http/incoming-handler`) fixture wiring `nve-example-issues-api`, sans-I/O `nve-server`, and `nve-http-wasip2` via `export_nve_wasip2_handler!` with zero Tokio/Hyper/Axum/WSTD dependencies.

## Build & Validate

```bash
cargo build --locked -p nve-example-issues-wasip2 --target wasm32-wasip2
wasm-tools validate --features all target/wasm32-wasip2/debug/nve_example_issues_wasip2.wasm
wasm-tools component wit target/wasm32-wasip2/debug/nve_example_issues_wasip2.wasm
```

To run locally with Wasmtime (when installed):

```bash
wasmtime serve -S common target/wasm32-wasip2/debug/nve_example_issues_wasip2.wasm
```
