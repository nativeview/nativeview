# `nve-cli`

Developer CLI binary `nve` (`packages/tools/cli`, **Tools layer**) providing `doctor`, `inspect`, `bench`, `dev`, `pair`, `build`, `codegen`, `docs`, and generic `prerender`.

## Key Entry Points

- Binary `nve` (`src/main.rs`) subcommands: `doctor`, `inspect`, `bench`, `dev`, `pair`, `build`, `codegen abi [--check]`, `docs`, `prerender`
- Shared Cargo metadata / `cdylib` resolver (`src/cargo_env.rs`) honoring `CARGO_TARGET_DIR` and external `--manifest-path` projects
- Portable cross-platform Rust `nve-web-shell` dev WASM builder (`src/web_shell.rs`)
- Integration tests: `tests/prerender_cli_tests.rs`, `tests/docs_cli_tests.rs`, `tests/pair_live_ws.rs` (workspace architectural invariants live in `packages/tools/arch-invariants`)

```bash
cargo run --locked -p nve-cli -- codegen abi --check
cargo run --locked -p nve-cli -- prerender --package nve-example-kitchen-sink --out /tmp/frame0.nve2
cargo run --locked -p nve-cli -- doctor
```

## Dependency Invariants

- **Depends on**: core, backend, `nve-canvas` (ABI table codegen), and `nve-mdx` crates to drive codegen, benchmarks, generic `cdylib` prerendering, standalone MDX validation, and live dev/pairing workflows.
- **Must NOT depend on**: any `examples/*` crate (`nve-example-kitchen-sink`, `nve-studio-workspace`, `nve-docs-site`), `nve-docs`, `nve-ui`, or `hosts/*` (enforced mechanically by `nve-arch-invariants`).
- **Must NOT be depended on by**: any library crate under `packages/{core,backends,framework,modules}/`.

## Verification

```bash
cargo test --locked -p nve-arch-invariants
cargo test --locked -p nve-cli
CARGO_TARGET_DIR=/tmp/nve-cli-custom-target cargo test --locked -p nve-cli
```
