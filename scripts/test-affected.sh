#!/usr/bin/env bash
# The workspace tests a change affects (`nv-repo affected`, packages/tools/repo-tools/src/dev/affected/mod.rs:
# the owners of the changed files, their reverse dependencies and the packages reading them) through
# nextest, which runs test binaries in parallel, then the doctests of those packages through rustdoc.
#
# A change to a core crate affects a hundred packages. Beyond $NV_TEST_AFFECTED_MAX_PKGS (24) only the
# packages that own the changed files are tested, and the output says how many were left out.
#
# Only the selected packages are built. Every stage runs even when an earlier one fails, and the end
# lists each failed stage (exit 1): one red must not hide the others.
#
#   scripts/test-affected.sh --files <path>...       the paths a change touched
#   scripts/test-affected.sh --all                   every package: a full run, not for a single change
set -euo pipefail
caller_pwd="$PWD"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# shellcheck source=scripts/lib/repo-tool.sh
source "$root/scripts/lib/repo-tool.sh"
usage() { echo "usage: scripts/test-affected.sh --files <path>... | --all" >&2; exit 2; }
files=()
case "${1:-}" in
  --files) [ "$#" -gt 1 ] || usage; shift; files=("$@"); since="the given paths"; affected="$(repo_tool affected "$@")" ;;
  --all) [ "$#" -eq 1 ] || usage; affected=ALL ;;
  *) usage ;;
esac
failed=()
owned_skip_report=0
if [ -z "${NV_SKIP_REPORT:-}" ]; then
  skip_tmp_dir="${TMPDIR:-/tmp}"
  case "$skip_tmp_dir" in
    /*|[A-Za-z]:/*|[A-Za-z]:\\*) ;;
    *) skip_tmp_dir="$caller_pwd/$skip_tmp_dir" ;;
  esac
  mkdir -p "$skip_tmp_dir"
  NV_SKIP_REPORT="$(mktemp "$skip_tmp_dir/nv-test-skips.XXXXXX")"
  owned_skip_report=1
else
  case "$NV_SKIP_REPORT" in
    /*|[A-Za-z]:/*|[A-Za-z]:\\*) ;;
    *) NV_SKIP_REPORT="$caller_pwd/$NV_SKIP_REPORT" ;;
  esac
  mkdir -p "$(dirname "$NV_SKIP_REPORT")"
fi
export NV_SKIP_REPORT
cleanup_skip_report() {
  [ "$owned_skip_report" -eq 1 ] && rm -f "$NV_SKIP_REPORT" || true
}
trap cleanup_skip_report EXIT
# `stage <name> <command>...`: runs it, records a failure and goes on; its exit code is in `$stage_code`.
stage() {
  local name="$1"; shift
  stage_code=0
  "$@" || stage_code=$?
  [ "$stage_code" -eq 0 ] || failed+=("$name (exit $stage_code): $*")
}
finish() {
  if [ -s "$NV_SKIP_REPORT" ]; then
    local skip_total skip_unique _entry _trimmed _count _rest _test _env _loc _reason
    skip_total="$(wc -l < "$NV_SKIP_REPORT" | tr -d ' ')"
    skip_unique="$(sort -u "$NV_SKIP_REPORT" | wc -l | tr -d ' ')"
    printf '[affected] %s skipped Rust test record(s) (%s unique) via NV_SKIP_REPORT=%s:\n' \
      "$skip_total" "$skip_unique" "$NV_SKIP_REPORT" >&2
    sort "$NV_SKIP_REPORT" | uniq -c | while IFS= read -r _entry; do
      _trimmed="${_entry#"${_entry%%[![:space:]]*}"}"
      _count="${_trimmed%% *}"
      _rest="${_trimmed#* }"
      IFS=$'\t' read -r _test _env _loc _reason <<< "$_rest"
      if [ "$_count" -gt 1 ]; then
        printf '  - %s [%s] (%s): %s (x%s)\n' "$_test" "$_env" "$_loc" "$_reason" "$_count" >&2
      else
        printf '  - %s [%s] (%s): %s\n' "$_test" "$_env" "$_loc" "$_reason" >&2
      fi
    done
  fi
  [ "${#failed[@]}" -gt 0 ] || exit 0
  printf '[affected] %d failed stage(s):\n' "${#failed[@]}" >&2
  printf '  - %s\n' "${failed[@]}" >&2
  exit 1
}
# The cdylibs the native-host tests load: their leaves have `test = false`, only a build links them.
stage "host cdylibs" nv_cargo build --locked -p nativeview-example-kitchen-sink -p nativeview-studio-workspace
# Standalone `packages/modules/<cap>/example/Cargo.toml` crates are excluded from the root
# workspace; check any touched module's example with one shared target dir so examples never rot.
if [ "${#files[@]}" -gt 0 ]; then
  stage "affected module examples" bash "$root/scripts/check-module-examples.sh" --files "${files[@]}"
  stage "affected module SDK tests" bash "$root/scripts/module-sdk-tests.sh" --files "${files[@]}"
fi
if [ "${#files[@]}" -eq 0 ]; then
  echo "[affected] workspace tests: all packages"
  # Apart from the others: the CLI needs the feature `origins`, and Cargo would turn it on for the whole workspace.
  stage "workspace tests" nv_cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --exclude nativeview-cli --no-fail-fast
  stage "CLI tests" nv_cargo nextest run --locked -p nativeview-cli --no-fail-fast
  stage "workspace doctests" nv_cargo test --locked --workspace --exclude nativeview-arch-invariants --doc
  finish
fi
max="${NV_TEST_AFFECTED_MAX_PKGS:-24}"
if [ "$affected" = ALL ] || [ "$(printf '%s\n' "$affected" | wc -l)" -gt "$max" ]; then
  if [ "$affected" = ALL ]; then reach="every package"; else reach="$(printf '%s\n' "$affected" | wc -l | tr -d ' ') packages"; fi
  affected="$(repo_tool affected --owners "${files[@]}")"
  if [ -z "$affected" ]; then
    echo "[affected] $since affect $reach and belong to none: nothing was tested. Run a suite that covers them (docs/iteration-speed.md), or --all." >&2
    failed+=("no package selected")
    finish
  fi
  echo "[affected] $since affect $reach: testing only the packages that own them; --all tests everything"
fi
pkgs=() doc_pkgs=() count=0
while IFS="$(printf '\t')" read -r name doctests; do
  [ -n "$name" ] && [ "$name" != nativeview-arch-invariants ] || continue
  pkgs+=(-p "$name")
  count=$((count + 1))
  [ "$doctests" != 1 ] || doc_pkgs+=(-p "$name")
done <<LIST
$affected
LIST
if [ "$count" -eq 0 ]; then
  echo "[affected] no package to test for $since"
  finish
fi
printf '[affected] testing %d packages for %s\n' "$count" "$since"
stage "affected tests" nv_cargo nextest run --locked --no-fail-fast --no-tests=pass "${pkgs[@]}"
# `--doc` on a package without a doctest-capable lib target is an error, not a no-op.
[ "${#doc_pkgs[@]}" -eq 0 ] || stage "affected doctests" nv_cargo test --locked --doc "${doc_pkgs[@]}"
finish
