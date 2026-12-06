# Sourced by scripts that call the repository tool (`packages/tools/repo-tools`, binary `nv-repo`).
# `repo_tool <args>` runs `$NV_REPO_TOOL` when set (release jobs download the binary that
# `verify-and-codegen` built; tests point it at their build), else builds and runs it with cargo.

NV_REPO_TOOL_MANIFEST="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)/Cargo.toml"

repo_tool() {
  if [ -n "${NV_REPO_TOOL:-}" ]; then
    "$NV_REPO_TOOL" "$@"
  else
    cargo run --locked --quiet --manifest-path "$NV_REPO_TOOL_MANIFEST" -p nativeview-repo-tools -- "$@"
  fi
}
