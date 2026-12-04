#!/usr/bin/env bash
set -euo pipefail

# Package the unified NativeView SDK into deterministic .tar.gz and .tar.zst archives
# (with .sha256 sidecars, generated-files.sha256, and sdk-manifest.json per §4.2).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEFAULT_REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

VERSION=""
OUT_DIR=""
REPO_ROOT="${DEFAULT_REPO_ROOT}"
SKIP_CODEGEN=0
ABI_VERSION=""
GIT_SHA=""
CHECKSUMS_FILE=""
ARTIFACTS_DIR="${NV_RELEASE_ARTIFACTS_DIR:-}"
RELEASE_BASE_URL="https://github.com/nativeview/nativeview/releases/download"
ZSTD_LEVEL="${NV_ZSTD_LEVEL:-9}"

usage() {
  cat <<'EOF'
Usage: package-sdk.sh --version <X.Y.Z> --out <dir> [OPTIONS]

Package the unified NativeView SDK into deterministic nativeview-sdk-v<VER>.tar.gz
and nativeview-sdk-v<VER>.tar.zst archives (plus .sha256 sidecars).

Required arguments:
  --version <X.Y.Z>        Release version (strict semver, e.g. 0.1.0 or 0.1.0-rc.1)
  --out <dir>              Output directory for archives and checksum sidecars

Options:
  --skip-codegen           Skip running `cargo xtask codegen abi` before staging
  --repo-root <dir>        Repository root (default: auto-detected from script path)
  --abi-version <N>        Override runtime ABI version in sdk-manifest.json
  --git-sha <sha>          Override git commit SHA in sdk-manifest.json
  --checksums <file>       Optional SHA256SUMS.txt to populate artifact sha256 fields
  --artifacts-dir <dir>    Directory of prebuilt release artifacts to hash into sdk-manifest.json
                           (defaults to NV_RELEASE_ARTIFACTS_DIR when set)
  --base-url <url>         Override GitHub Releases base download URL
  -h, --help               Show this help message and exit
EOF
}

die() {
  printf 'package-sdk.sh: error: %s\n' "$*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || die "--version requires an argument"
      VERSION="$2"
      shift 2
      ;;
    --out)
      [ "$#" -ge 2 ] || die "--out requires an argument"
      OUT_DIR="$2"
      shift 2
      ;;
    --skip-codegen)
      SKIP_CODEGEN=1
      shift
      ;;
    --repo-root)
      [ "$#" -ge 2 ] || die "--repo-root requires an argument"
      REPO_ROOT="$2"
      shift 2
      ;;
    --abi-version)
      [ "$#" -ge 2 ] || die "--abi-version requires an argument"
      ABI_VERSION="$2"
      shift 2
      ;;
    --git-sha)
      [ "$#" -ge 2 ] || die "--git-sha requires an argument"
      GIT_SHA="$2"
      shift 2
      ;;
    --checksums)
      [ "$#" -ge 2 ] || die "--checksums requires an argument"
      CHECKSUMS_FILE="$2"
      shift 2
      ;;
    --artifacts-dir)
      [ "$#" -ge 2 ] || die "--artifacts-dir requires an argument"
      ARTIFACTS_DIR="$2"
      shift 2
      ;;
    --base-url)
      [ "$#" -ge 2 ] || die "--base-url requires an argument"
      RELEASE_BASE_URL="${2%/}"
      shift 2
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

[ -n "${VERSION}" ] || die "--version is required"
[ -n "${OUT_DIR}" ] || die "--out is required"

# Strip optional leading 'v' only if user mistakenly passed it? Reject for strictness.
SEMVER_RE='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$'
if [[ ! "${VERSION}" =~ ${SEMVER_RE} ]]; then
  die "invalid semver --version '${VERSION}' (expected X.Y.Z or X.Y.Z-rc.N without leading 'v')"
fi

[ -d "${REPO_ROOT}" ] || die "--repo-root does not exist: ${REPO_ROOT}"
REPO_ROOT="$(cd "${REPO_ROOT}" && pwd)"

if [ -n "${CHECKSUMS_FILE}" ] && [ ! -f "${CHECKSUMS_FILE}" ]; then
  die "--checksums file does not exist: ${CHECKSUMS_FILE}"
fi

if [ -n "${ARTIFACTS_DIR}" ]; then
  [ -d "${ARTIFACTS_DIR}" ] || die "--artifacts-dir does not exist: ${ARTIFACTS_DIR}"
  ARTIFACTS_DIR="$(cd "${ARTIFACTS_DIR}" && pwd)"
fi

command -v python3 >/dev/null 2>&1 || die "python3 is required"
command -v gzip >/dev/null 2>&1 || die "gzip is required"
command -v zstd >/dev/null 2>&1 || die "zstd is required to emit nativeview-sdk-v${VERSION}.tar.zst"

# Select deterministic tar implementation (prefer GNU tar; fallback to BSD tar).
TAR_BIN=""
TAR_IS_GNU=0
if command -v gtar >/dev/null 2>&1 && gtar --version 2>/dev/null | grep -q 'GNU tar'; then
  TAR_BIN="gtar"
  TAR_IS_GNU=1
elif command -v tar >/dev/null 2>&1 && tar --version 2>/dev/null | grep -q 'GNU tar'; then
  TAR_BIN="tar"
  TAR_IS_GNU=1
elif command -v tar >/dev/null 2>&1; then
  TAR_BIN="tar"
  TAR_IS_GNU=0
else
  die "tar is required"
fi

compute_sha256() {
  local target="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${target}" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "${target}" | awk '{print $1}'
  else
    python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "${target}"
  fi
}

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-package-sdk.XXXXXX")"
cleanup() {
  rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

if [ "${SKIP_CODEGEN}" -eq 0 ]; then
  command -v cargo >/dev/null 2>&1 || die "cargo is required unless --skip-codegen is specified"
  printf 'Running cargo xtask codegen abi in %s...\n' "${REPO_ROOT}" >&2
  (cd "${REPO_ROOT}" && cargo xtask codegen abi)
fi

if [ -z "${ABI_VERSION}" ]; then
  ABI_VERSION="$(python3 - "${REPO_ROOT}" <<'PY'
import re
import sys
from pathlib import Path

repo = Path(sys.argv[1])
candidates = [
    repo / "packages/core/abi/src/runtime/mod.rs",
    repo / "packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h",
]
for path in candidates:
    if path.is_file():
        text = path.read_text(encoding="utf-8", errors="ignore")
        m = re.search(r"RUNTIME_ABI_VERSION\b[^0-9]*([0-9]+)", text)
        if m:
            print(m.group(1))
            sys.exit(0)
print("15")
PY
)"
fi

if [[ ! "${ABI_VERSION}" =~ ^[0-9]+$ ]]; then
  die "invalid --abi-version '${ABI_VERSION}' (expected non-negative integer)"
fi

if [ -z "${GIT_SHA}" ]; then
  if command -v git >/dev/null 2>&1 && git -C "${REPO_ROOT}" rev-parse --verify HEAD >/dev/null 2>&1; then
    GIT_SHA="$(git -C "${REPO_ROOT}" rev-parse HEAD)"
  else
    GIT_SHA="unknown"
  fi
fi

ARCHIVE_STEM="nativeview-sdk-v${VERSION}"
STAGE_ROOT="${TMP_DIR}/${ARCHIVE_STEM}"
mkdir -p "${STAGE_ROOT}"

# Stage SDK trees, compute deterministic generated-files.sha256, and write sdk-manifest.json.
python3 - \
  "${REPO_ROOT}" \
  "${STAGE_ROOT}" \
  "${VERSION}" \
  "${ABI_VERSION}" \
  "${GIT_SHA}" \
  "${RELEASE_BASE_URL}" \
  "${CHECKSUMS_FILE}" \
  "${ARTIFACTS_DIR}" <<'PY'
import hashlib
import json
import os
import re
import shutil
import sys
from pathlib import Path

repo_root = Path(sys.argv[1])
stage_root = Path(sys.argv[2])
version = sys.argv[3]
abi_version = int(sys.argv[4])
git_sha = sys.argv[5]
base_url = sys.argv[6].rstrip("/")
checksums_path = sys.argv[7]
artifacts_dir = sys.argv[8]

EXCLUDED_L1_MODULES = frozenset({
    "canvas",
    "video",
    "webview",
    "blur",
    "storage",
    "web-element",
    "layout-yoga",
    "nitro-bridge",
})

EXCLUDED_DIR_NAMES = frozenset({
    "e2e",
    "target",
    "build",
    "node_modules",
    ".git",
    ".dart_tool",
    ".gradle",
    ".build",
    ".swiftpm",
    "__pycache__",
    ".nv-cache",
    "dist",
})

EXCLUDED_FILE_NAMES = frozenset({
    ".DS_Store",
})


def ignore_entries(_dir: str, names: list[str]) -> set[str]:
    ignored: set[str] = set()
    for name in names:
        if name in EXCLUDED_DIR_NAMES or name in EXCLUDED_FILE_NAMES:
            ignored.add(name)
        elif name.endswith(".pyc"):
            ignored.add(name)
    return ignored


def copy_tree(rel_path: str, required: bool = False) -> None:
    src = repo_root / rel_path
    if not src.exists():
        if required:
            raise SystemExit(f"package-sdk.sh: error: required SDK path missing: {rel_path}")
        return
    dst = stage_root / rel_path
    dst.parent.mkdir(parents=True, exist_ok=True)
    if src.is_dir():
        shutil.copytree(src, dst, ignore=ignore_entries, symlinks=True)
    else:
        shutil.copy2(src, dst, follow_symlinks=False)


# 1. Optional root metadata and CMake entry point.
for root_file in ("CMakeLists.txt", "LICENSE", "LICENSE.md", "README.md"):
    copy_tree(root_file, required=False)

# 2. Thin native host shells (exact 6 per §4.2).
for shell in (
    "android-shell",
    "gtk-shell",
    "ios-shell",
    "macos-shell",
    "qt-shell",
    "windows-shell",
):
    copy_tree(f"hosts/{shell}", required=False)

# 3. C/C++ CMake modules and core host-cxx ABI headers.
copy_tree("cxx", required=True)
copy_tree("packages/core/host-cxx", required=True)

# 4. Native platform backends.
for backend in ("apple", "android", "compose", "gtk", "qt", "windows"):
    copy_tree(f"packages/backends/{backend}", required=False)

# 5. Wave 1 module leaves (excluding L1 modules and build/e2e directories).
modules_root = repo_root / "packages/modules"
if modules_root.is_dir():
    for entry in sorted(modules_root.iterdir(), key=lambda p: p.name):
        if not entry.is_dir():
            continue
        if entry.name in EXCLUDED_L1_MODULES or entry.name.startswith("."):
            continue
        copy_tree(f"packages/modules/{entry.name}", required=False)

# 6. Compute deterministic generated-files.sha256 across all materialized *.generated.* files.
generated_files: list[str] = []
for root, dirs, files in os.walk(stage_root):
    dirs.sort()
    for fname in sorted(files):
        if ".generated." in fname:
            full = Path(root) / fname
            rel = full.relative_to(stage_root).as_posix()
            generated_files.append(rel)

generated_files.sort()
sha_lines: list[str] = []
for rel in generated_files:
    digest = hashlib.sha256((stage_root / rel).read_bytes()).hexdigest()
    sha_lines.append(f"{digest}  {rel}\n")

(stage_root / "generated-files.sha256").write_text("".join(sha_lines), encoding="utf-8")

# 7. Populate artifact sha256 lookup table from --artifacts-dir and/or --checksums.
checksums: dict[str, str] = {}
if artifacts_dir:
    art_root = Path(artifacts_dir)
    for art_path in sorted(art_root.rglob("*")):
        if not art_path.is_file():
            continue
        if art_path.name.endswith(".sha256") or art_path.name == "SHA256SUMS.txt":
            continue
        h = hashlib.sha256()
        with art_path.open("rb") as fh:
            for chunk in iter(lambda: fh.read(65536), b""):
                h.update(chunk)
        checksums[art_path.name] = h.hexdigest().lower()

if checksums_path:
    for line in Path(checksums_path).read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        m = re.match(r"^([0-9a-fA-F]{64})\s+\*?(.+)$", stripped)
        if m:
            checksums[Path(m.group(2).strip()).name] = m.group(1).lower()

require_checksums = bool(checksums_path or artifacts_dir)
missing_checksums: list[str] = []


def artifact(filename: str) -> dict[str, str]:
    digest = checksums.get(filename, "")
    if require_checksums and not digest:
        missing_checksums.append(filename)
    return {
        "url": f"{base_url}/v{version}/{filename}",
        "sha256": digest,
    }


manifest = {
    "schema_version": 1,
    "version": version,
    "abi_version": abi_version,
    "git_sha": git_sha,
    "prebuilt_codegen": True,
    "generated_files_manifest": "generated-files.sha256",
    "generated_sha256_file": "generated-files.sha256",
    "cmake_config": "cxx/cmake/nativeviewConfig.cmake",
    "artifacts": {
        "xcframework": artifact("NvRuntime.xcframework.zip"),
        "runtime": {
            "aarch64-apple-darwin": artifact(f"libnv_runtime-v{version}-aarch64-apple-darwin.tar.zst"),
            "x86_64-apple-darwin": artifact(f"libnv_runtime-v{version}-x86_64-apple-darwin.tar.zst"),
            "x86_64-unknown-linux-gnu": artifact(f"libnv_runtime-v{version}-x86_64-unknown-linux-gnu.tar.zst"),
            "aarch64-unknown-linux-gnu": artifact(f"libnv_runtime-v{version}-aarch64-unknown-linux-gnu.tar.zst"),
            "x86_64-pc-windows-msvc": artifact(f"libnv_runtime-v{version}-x86_64-pc-windows-msvc.zip"),
            "android-all": artifact(f"libnv_runtime-v{version}-android-all.tar.zst"),
        },
        "win_a11y": {
            "x86_64-pc-windows-msvc": artifact(f"nv_accessibility_windows-v{version}-x86_64-pc-windows-msvc.zip"),
        },
        "skia_shell": {
            "aarch64-apple-darwin": artifact(f"nv-skia-shell-v{version}-aarch64-apple-darwin.tar.zst"),
            "x86_64-apple-darwin": artifact(f"nv-skia-shell-v{version}-x86_64-apple-darwin.tar.zst"),
            "x86_64-unknown-linux-gnu": artifact(f"nv-skia-shell-v{version}-x86_64-unknown-linux-gnu.tar.zst"),
            "aarch64-unknown-linux-gnu": artifact(f"nv-skia-shell-v{version}-aarch64-unknown-linux-gnu.tar.zst"),
            "x86_64-pc-windows-msvc": artifact(f"nv-skia-shell-v{version}-x86_64-pc-windows-msvc.zip"),
        },
    },
}

if missing_checksums:
    raise SystemExit(
        "package-sdk.sh: error: missing required prebuilt artifact checksum(s): "
        + ", ".join(missing_checksums)
    )

(stage_root / "sdk-manifest.json").write_text(
    json.dumps(manifest, indent=2) + "\n",
    encoding="utf-8",
)
PY

mkdir -p "${OUT_DIR}"
OUT_DIR="$(cd "${OUT_DIR}" && pwd)"

TAR_TMP="${TMP_DIR}/${ARCHIVE_STEM}.tar"
if [ "${TAR_IS_GNU}" -eq 1 ]; then
  "${TAR_BIN}" \
    --sort=name \
    --mtime='UTC 2020-01-01' \
    --owner=0 \
    --group=0 \
    --numeric-owner \
    -C "${TMP_DIR}" \
    -cf "${TAR_TMP}" \
    "${ARCHIVE_STEM}"
else
  # BSD tar fallback: normalize mtimes and strip AppleDouble extended attributes.
  TZ=UTC find "${STAGE_ROOT}" -exec touch -h -t 202001010000 {} +
  COPYFILE_DISABLE=1 "${TAR_BIN}" \
    -C "${TMP_DIR}" \
    -cf "${TAR_TMP}" \
    "${ARCHIVE_STEM}"
fi

GZ_OUT="${OUT_DIR}/${ARCHIVE_STEM}.tar.gz"
ZST_OUT="${OUT_DIR}/${ARCHIVE_STEM}.tar.zst"

gzip -n -9 -c "${TAR_TMP}" > "${TMP_DIR}/${ARCHIVE_STEM}.tar.gz"
mv -f "${TMP_DIR}/${ARCHIVE_STEM}.tar.gz" "${GZ_OUT}"

zstd -q -T0 --no-progress "-${ZSTD_LEVEL}" -f -o "${TMP_DIR}/${ARCHIVE_STEM}.tar.zst" "${TAR_TMP}"
mv -f "${TMP_DIR}/${ARCHIVE_STEM}.tar.zst" "${ZST_OUT}"

GZ_SHA="$(compute_sha256 "${GZ_OUT}")"
ZST_SHA="$(compute_sha256 "${ZST_OUT}")"

printf '%s  %s\n' "${GZ_SHA}" "$(basename "${GZ_OUT}")" > "${GZ_OUT}.sha256"
printf '%s  %s\n' "${ZST_SHA}" "$(basename "${ZST_OUT}")" > "${ZST_OUT}.sha256"

printf 'Packaged NativeView SDK v%s:\n' "${VERSION}"
printf '  %s (%s)\n' "${GZ_OUT}" "${GZ_SHA}"
printf '  %s (%s)\n' "${ZST_OUT}" "${ZST_SHA}"
