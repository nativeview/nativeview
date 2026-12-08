# `nativeview-abi-codegen`

Lean workspace-internal ABI, module table, `nv_policy!`, Direct-FFI, CMake catalog, and conformance vector generator (`cargo run --locked -q -p nativeview-abi-codegen --`).

Split out from `nativeview-xtask` so regenerating host ABI headers never depends on or rebuilds `nativeview-cli`, `nativeview-backend-skia`, `nativeview-backend-web`, `nativeview-backend-headless`, `tokio`, `quinn`, or `rustls`. `cargo xtask codegen abi` delegates directly to this crate.
