# `nativeview-abi-codegen`

Workspace-internal generator for host C ABI headers, module table mirrors, `nv_policy!` constants, Direct-FFI wrappers, CMake catalogs, and host conformance vectors.

Split out from `nativeview-xtask` so regenerating host ABI artifacts never depends on or rebuilds `nativeview-cli`, `nativeview-backend-skia`, `nativeview-backend-web`, `nativeview-backend-headless`, `tokio`, `quinn`, or `rustls`. `cargo xtask codegen abi` delegates directly to this crate.

## Usage

- Regenerate all gitignored `*.generated.*` outputs: `cargo run --locked -q -p nativeview-abi-codegen --`
- Verify generated outputs are up to date: `cargo run --locked -q -p nativeview-abi-codegen -- --check`

