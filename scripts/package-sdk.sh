#!/usr/bin/env bash
set -euo pipefail

# Package the unified NativeView SDK into deterministic .tar.gz and .tar.zst archives
# (with .sha256 sidecars, generated-files.sha256, and sdk-manifest.json per §4.2).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEFAULT_REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/repo-tool.sh
. "${SCRIPT_DIR}/lib/repo-tool.sh"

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
  --skip-codegen           Skip running `cargo xtask codegen abi` + `specs` before staging
  --repo-root <dir>        Repository root (default: auto-detected from script path)
  --abi-version <N>        Override runtime ABI version in sdk-manifest.json
                           (default: NV_RUNTIME_ABI_VERSION of packages/core/abi)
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
  else
    shasum -a 256 "${target}" | awk '{print $1}'
  fi
}

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-package-sdk.XXXXXX")"
cleanup() {
  rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

if [ "${SKIP_CODEGEN}" -eq 0 ]; then
  command -v cargo >/dev/null 2>&1 || die "cargo is required unless --skip-codegen is specified"
  printf 'Running cargo xtask codegen abi + specs in %s...\n' "${REPO_ROOT}" >&2
  (cd "${REPO_ROOT}" && cargo xtask codegen abi && cargo xtask codegen specs)
fi

if [ -n "${ABI_VERSION}" ] && [[ ! "${ABI_VERSION}" =~ ^[0-9]+$ ]]; then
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
SDK_STAGE_ARGS=(--repo-root "${REPO_ROOT}" --stage "${STAGE_ROOT}" --version "${VERSION}"
  --git-sha "${GIT_SHA}" --base-url "${RELEASE_BASE_URL}")
[ -z "${ABI_VERSION}" ] || SDK_STAGE_ARGS+=(--abi-version "${ABI_VERSION}")
[ -z "${CHECKSUMS_FILE}" ] || SDK_STAGE_ARGS+=(--checksums "${CHECKSUMS_FILE}")
[ -z "${ARTIFACTS_DIR}" ] || SDK_STAGE_ARGS+=(--artifacts-dir "${ARTIFACTS_DIR}")
repo_tool release sdk-stage "${SDK_STAGE_ARGS[@]}"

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
