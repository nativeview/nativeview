# `nativeview-cli`

Developer CLI binary `nv` (`packages/tools/cli`, **Tools layer**) providing `doctor`, `inspect`, `bench`, `dev`, `pair`, `build`, `run`, `xcframework`, `codegen`, `docs`, `new`, and generic `prerender`.

## Key Entry Points

- Binary `nv` (`src/main.rs`) subcommands: `doctor`, `inspect`, `bench`, `dev`, `pair`, `build`, `run`, `xcframework`, `codegen abi [--check]`, `docs`, `new`, `prerender`
- Declarative `nativeview.toml` schema & platform manifest emitters (`src/manifest.rs`, `src/manifest_emit.rs`)
- Shared Cargo metadata / `AppContext` / `cdylib` resolver (`src/cargo_env/`) honoring `CARGO_TARGET_DIR` and external app projects
- Portable cross-platform Rust `nativeview-web-shell` dev WASM builder (`src/web_shell.rs`)
- Integration tests: `tests/prerender_cli_tests.rs`, `tests/docs_cli_tests.rs`, `tests/pair_live_ws.rs` (workspace architectural invariants live in `packages/tools/arch-invariants`)

```bash
cargo run --locked -p nativeview-cli -- codegen abi --check
cargo run --locked -p nativeview-cli -- prerender --package nativeview-example-kitchen-sink --out /tmp/frame0.nv02
cargo run --locked -p nativeview-cli -- doctor
```

## Dependency Invariants

- **Depends on**: core, backend, `nativeview-canvas` (ABI table codegen), and `nativeview-mdx` crates to drive codegen, benchmarks, generic `cdylib` prerendering, standalone MDX validation, and live dev/pairing workflows.
- **Must NOT depend on**: any `examples/*` crate (`nativeview-example-kitchen-sink`, `nativeview-studio-workspace`, `nativeview-docs-site`), `nativeview-docs`, `nativeview-ui`, or `hosts/*` (enforced mechanically by `nativeview-arch-invariants`).
- **Must NOT be depended on by**: any library crate under `packages/{core,backends,framework,modules}/`.

## Verification

```bash
cargo test --locked -p nativeview-arch-invariants
cargo test --locked -p nativeview-cli
CARGO_TARGET_DIR=/tmp/nv-cli-custom-target cargo test --locked -p nativeview-cli
```
