#!/usr/bin/env bash
set -euo pipefail

# Verify crates.io upstream Dioxus 0.7.10 compatibility by copying the workspace to a
# throwaway temp directory (never mutating the working tree), stripping the
# `[patch.crates-io]` Dioxus git-fork block, regenerating a clean Cargo.lock with zero
# git-fork Dioxus entries, and running `cargo check --locked`.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEFAULT_REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

REPO_ROOT="${DEFAULT_REPO_ROOT}"
FULL_CHECK=0
KEEP_TEMP=0

usage() {
  cat <<'EOF'
Usage: check-upstream-dioxus.sh [OPTIONS]

Verify that workspace crates compile cleanly against upstream crates.io dioxus-core
0.7.10 without the `[patch.crates-io]` git fork, without mutating the working tree.

Options:
  --repo-root <dir>    Workspace root (default: auto-detected from script path)
  --full               Also run `cargo check --locked -p nativeview --all-features`
                       and `cargo check --locked -p nativeview-cli`
  --keep-temp          Preserve the temporary stripped workspace for inspection
  -h, --help           Show this help message and exit
EOF
}

die() {
  printf 'check-upstream-dioxus.sh: error: %s\n' "$*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --repo-root)
      [ "$#" -ge 2 ] || die "--repo-root requires an argument"
      REPO_ROOT="$2"
      shift 2
      ;;
    --full)
      FULL_CHECK=1
      shift
      ;;
    --keep-temp)
      KEEP_TEMP=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1 (use --help for usage)"
      ;;
  esac
done

[ -d "${REPO_ROOT}" ] || die "--repo-root does not exist: ${REPO_ROOT}"
REPO_ROOT="$(cd "${REPO_ROOT}" && pwd)"
[ -f "${REPO_ROOT}/Cargo.toml" ] || die "Cargo.toml not found in ${REPO_ROOT}"

command -v python3 >/dev/null 2>&1 || die "python3 is required"
command -v cargo >/dev/null 2>&1 || die "cargo is required"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-upstream-dioxus.XXXXXX")"
cleanup() {
  if [ "${KEEP_TEMP}" -eq 0 ]; then
    rm -rf "${TMP_DIR}"
  else
    printf 'Preserved temp workspace at: %s\n' "${TMP_DIR}" >&2
  fi
}
trap cleanup EXIT

WORK_DIR="${TMP_DIR}/workspace"
TARGET_DIR="${TMP_DIR}/target"

printf 'Staging isolated workspace copy in %s...\n' "${WORK_DIR}" >&2
python3 - "${REPO_ROOT}" "${WORK_DIR}" <<'PY'
import shutil
import sys
from pathlib import Path

src = Path(sys.argv[1])
dst = Path(sys.argv[2])

EXCLUDED_DIRS = frozenset({
    ".git",
    "target",
    "build",
    "node_modules",
    ".nv-cache",
    ".dart_tool",
    ".gradle",
    ".build",
    ".swiftpm",
    "__pycache__",
    "dist",
})


def ignore(_dir: str, names: list[str]) -> set[str]:
    parent_name = Path(_dir).name
    return {
        n
        for n in names
        if n in EXCLUDED_DIRS and not (n == "build" and parent_name == "src")
    }


shutil.copytree(src, dst, ignore=ignore, symlinks=True)
PY

# Strip Dioxus entries from `[patch.crates-io]` in the temporary Cargo.toml only.
python3 - "${WORK_DIR}/Cargo.toml" <<'PY'
import re
import sys
from pathlib import Path

manifest_path = Path(sys.argv[1])
lines = manifest_path.read_text(encoding="utf-8").splitlines(keepends=True)

DIOXUS_PATCH_KEYS = frozenset({
    "dioxus-core",
    "dioxus-core-macro",
    "dioxus-core-types",
    "dioxus-rsx",
    "dioxus-signals",
    "generational-box",
    "subsecond",
    "subsecond-types",
})

out: list[str] = []
in_patch_section = False
patch_section_lines: list[str] = []
stripped_count = 0


def flush_patch_section() -> None:
    if not patch_section_lines:
        return
    # Keep the [patch.crates-io] section only if non-comment, non-blank keys remain.
    body = patch_section_lines[1:]
    has_remaining_key = any(
        line.strip() and not line.lstrip().startswith("#") for line in body
    )
    if has_remaining_key:
        out.extend(patch_section_lines)
    patch_section_lines.clear()


for line in lines:
    stripped = line.strip()
    if stripped.startswith("[") and not stripped.startswith("[["):
        if in_patch_section:
            flush_patch_section()
            in_patch_section = False
        if stripped == "[patch.crates-io]":
            in_patch_section = True
            patch_section_lines.append(line)
            continue
        out.append(line)
        continue

    if in_patch_section:
        key_match = re.match(r"^\s*([A-Za-z0-9_-]+)\s*=", line)
        if key_match and key_match.group(1) in DIOXUS_PATCH_KEYS:
            stripped_count += 1
            continue
        patch_section_lines.append(line)
    else:
        out.append(line)

if in_patch_section:
    flush_patch_section()

manifest_path.write_text("".join(out), encoding="utf-8")
print(f"Stripped {stripped_count} Dioxus [patch.crates-io] entries from temp Cargo.toml", file=sys.stderr)
PY

# Regenerate a throwaway Cargo.lock resolved purely against crates.io (zero git Dioxus fork).
rm -f "${WORK_DIR}/Cargo.lock"
(
  cd "${WORK_DIR}"
  CARGO_TARGET_DIR="${TARGET_DIR}" cargo generate-lockfile
)

if grep -q 'github\.com/nativeview/dioxus' "${WORK_DIR}/Cargo.lock"; then
  die "regenerated Cargo.lock still references github.com/nativeview/dioxus"
fi

printf 'Checking nativeview-dioxus and nativeview-ui against upstream crates.io dioxus-core...\n' >&2
(
  cd "${WORK_DIR}"
  CARGO_TARGET_DIR="${TARGET_DIR}" cargo check --locked -p nativeview-dioxus -p nativeview-ui
  if [ "${FULL_CHECK}" -eq 1 ]; then
    CARGO_TARGET_DIR="${TARGET_DIR}" cargo check --locked -p nativeview --all-features
    CARGO_TARGET_DIR="${TARGET_DIR}" cargo check --locked -p nativeview-cli
  fi
)

printf 'Upstream crates.io dioxus-core check passed.\n'
