# nativeview-repo-tools

`nv-repo` (alias `cargo repo`): the repository's scripting in Rust ([INV:zero-python]).
It stays light (no engine, codegen or Skia dependencies) so release jobs and `scripts/worktree-setup.sh` can build it first.

- `release` — version parity (`check-versions`), version bumps (`bump`), Homebrew formula, SwiftPM mirror and SDK staging.
- `npm` / `pub` / `crates` — registry helpers that `scripts/publish-*.sh` call through `scripts/lib/repo-tool.sh`.
- `seed save|restore|sync` — seed a worktree's cargo target dir from a saved build (`scripts/worktree-setup.sh`).
- `wasm bindgen` / `wasm pack` (`web-pack` feature) — JS glue, optimization and packing of a wasm bundle (`hosts/web-shell/build.sh`).
- `wasip2-e2e` — `wasmtime serve` HTTP checks of the WASI P2 component (`check-all.sh --only wasip2`).
- `affected <files>` — the workspace packages a change affects: owners, reverse dependencies and cross-package readers (`scripts/test-affected.sh`).
- `lock-fd` — non-blocking `flock(2)` on an inherited descriptor (`check-all.sh` build-root lock).
- `json get` — one value from JSON on stdin (shell glue).

Tests also cover the gate scripts themselves (`check-select.sh`, `test-affected.sh`, `cmake-configure.sh`, `host-runtimes.sh`).

Release jobs build it once in `verify-and-codegen` and install it with `.github/actions/repo-tools` (`NV_REPO_TOOL`).
Tests in `tests/` run the binary and the shell scripts against synthetic fixtures: `cargo test -p nativeview-repo-tools`.
