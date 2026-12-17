# nativeview-workspace-hack

Internal `cargo-hakari` workspace-hack crate (`publish = false`) that unifies
third-party Cargo feature sets across native workspace test and clippy builds.

## How it works

- Configuration lives in [`.config/hakari.toml`](../../../.config/hakari.toml).
- Dependencies between `### BEGIN HAKARI SECTION` and `### END HAKARI SECTION`
  in `Cargo.toml` are maintained by `cargo hakari generate`.
- Every other workspace crate wires `nativeview-workspace-hack = { workspace = true }`
  strictly under `[target.'cfg(not(target_arch = "wasm32"))'.dev-dependencies]`
  with no `version` requirement so `cargo package` / `cargo publish` strips it,
  runtime `[INV:crate-dag]` graphs remain untouched, and `wasm32` builds pay
  zero size cost.
- Do **not** run `cargo hakari manage-deps` (it moves dev-dependencies into
  `[dependencies]`); use `cargo hakari generate` after dependency updates.
- Run `cargo hakari generate` in the same commit as any dependency or feature change.
  `cargo hakari generate --diff` fails on drift: the `hakari` suite of `scripts/check-all.sh`,
  the CI lint step, and the `.pi/land.json` rule for `Cargo.toml` / `Cargo.lock` changes run it.
