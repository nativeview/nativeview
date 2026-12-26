# `nativeview-abi-codegen`

Workspace-internal generator for host C ABI headers, module table mirrors, `nv_policy!` constants, Direct-FFI wrappers, CMake catalogs, and host conformance vectors.

The standalone binary and `cargo xtask codegen abi` use the same generator. Building the standalone binary avoids compiling the CLI, Skia and web backends used by other xtask commands.

## Usage

Run `cargo run --locked -p nativeview-abi-codegen --` for the core ABI pass. Add `--with-specs` to also run `cargo xtask codegen specs`'s per-crate pass in the same process, as CMake does. Both passes must succeed. Use a checkout root for `--with-specs` because bindings live inside their owning crates. An ABI-only run can write to a separate `--out` directory.

`--check` verifies each selected pass. When invoking through Cargo, also set `NV_CODEGEN_CHECK=1` so the crates' build scripts check for drift before the binary starts. `--quiet` suppresses the successful file summary.

