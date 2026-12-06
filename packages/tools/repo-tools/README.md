# nativeview-repo-tools

`nv-repo` (alias `cargo repo`): the repository's scripting in Rust, replacing the former Python scripts.
It stays light (no engine, codegen or Skia dependencies) so release jobs and `scripts/worktree-setup.sh` can build it first.

- `release` — version parity (`check-versions`), version bumps (`bump`), Homebrew formula, SwiftPM mirror and SDK staging.
- `npm` / `pub` / `crates` — registry helpers that `scripts/publish-*.sh` call through `scripts/lib/repo-tool.sh`.
- `json get` — one value from JSON on stdin (shell glue).

Release jobs build it once in `verify-and-codegen` and install it with `.github/actions/repo-tools` (`NV_REPO_TOOL`).
Tests in `tests/` run the binary and the shell scripts against synthetic fixtures: `cargo test -p nativeview-repo-tools`.
