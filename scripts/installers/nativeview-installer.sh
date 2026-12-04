#!/usr/bin/env sh
# NativeView CLI (`nv`) POSIX sh/bash installer for macOS and Linux.
#
# Usage:
#   curl -fsSL https://github.com/nativeview/nativeview/releases/latest/download/nativeview-installer.sh | sh
#   NV_VERSION=0.1.0 NV_INSTALL_DIR="$HOME/.local/bin" sh nativeview-installer.sh

set -eu
# Enable pipefail on shells that support it (bash, zsh, mksh, modern POSIX sh) without
# failing on strict dash /bin/sh when invoked via curl | sh.
# shellcheck disable=SC3040
if (set -o pipefail 2>/dev/null); then
  set -o pipefail
fi

NV_VERSION="${NV_VERSION:-}"
NV_INSTALL_DIR="${NV_INSTALL_DIR:-${HOME}/.local/bin}"
NV_BASE_URL="${NV_BASE_URL:-https://github.com/nativeview/nativeview/releases/download}"
NV_GITHUB_API_URL="${NV_GITHUB_API_URL:-https://api.github.com/repos/nativeview/nativeview/releases/latest}"
NV_ARCHIVE_EXT="${NV_ARCHIVE_EXT:-}"

usage() {
  cat <<'EOF'
Usage: nativeview-installer.sh [OPTIONS]

Install the NativeView CLI (`nv`) for macOS (arm64/x64) or Linux (x64/arm64)
with SHA-256 verification against SHA256SUMS.txt.

Options:
  --version <X.Y.Z>      Version to install (default: NV_VERSION or latest GitHub Release)
  --install-dir <dir>    Installation directory (default: NV_INSTALL_DIR or $HOME/.local/bin)
  --base-url <url>       Override release asset base URL (default: GitHub Releases)
  -h, --help             Show this help message and exit

Environment variables:
  NV_VERSION             Release version (e.g. 0.1.0; leading 'v' optional)
  NV_INSTALL_DIR         Target directory for the `nv` binary (default: $HOME/.local/bin)
  NV_BASE_URL            Base download URL (default: https://github.com/nativeview/nativeview/releases/download)
  NV_GITHUB_API_URL      GitHub latest release API endpoint
EOF
}

die() {
  printf 'nativeview-installer: error: %s\n' "$*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || die "--version requires an argument"
      NV_VERSION="$2"
      shift 2
      ;;
    --install-dir)
      [ "$#" -ge 2 ] || die "--install-dir requires an argument"
      NV_INSTALL_DIR="$2"
      shift 2
      ;;
    --base-url)
      [ "$#" -ge 2 ] || die "--base-url requires an argument"
      NV_BASE_URL="$2"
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

NV_BASE_URL="${NV_BASE_URL%/}"

download_file() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 --retry-delay 1 -o "${dest}" "${url}"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "${dest}" "${url}"
  else
    die "either curl or wget is required to download release artifacts"
  fi
}

compute_sha256() {
  target="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${target}" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "${target}" | awk '{print $1}'
  else
    die "either sha256sum or shasum is required for SHA-256 verification"
  fi
}

detect_target_triple() {
  os_name="$(uname -s)"
  arch_name="$(uname -m)"

  case "${os_name}" in
    Darwin)
      case "${arch_name}" in
        arm64|aarch64) printf 'aarch64-apple-darwin\n' ;;
        x86_64|amd64) printf 'x86_64-apple-darwin\n' ;;
        *) die "unsupported macOS architecture: ${arch_name}" ;;
      esac
      ;;
    Linux)
      case "${arch_name}" in
        x86_64|amd64) printf 'x86_64-unknown-linux-gnu\n' ;;
        aarch64|arm64) printf 'aarch64-unknown-linux-gnu\n' ;;
        *) die "unsupported Linux architecture: ${arch_name}" ;;
      esac
      ;;
    *)
      die "unsupported operating system: ${os_name} (use nativeview-installer.ps1 on Windows)"
      ;;
  esac
}

resolve_latest_version() {
  api_json="$1"
  download_file "${NV_GITHUB_API_URL}" "${api_json}"
  tag="$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "${api_json}" | head -n 1)"
  [ -n "${tag}" ] || die "could not parse tag_name from ${NV_GITHUB_API_URL}"
  printf '%s\n' "${tag}"
}

lookup_checksum() {
  sums_file="$1"
  asset_name="$2"
  awk -v target="${asset_name}" '
    /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
    {
      sum = $1
      file = $2
      sub(/^\*/, "", file)
      sub(/^.*\//, "", file)
      if (file == target) {
        print tolower(sum)
        exit 0
      }
    }
  ' "${sums_file}"
}

command -v tar >/dev/null 2>&1 || die "tar is required to extract the CLI archive"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-installer.XXXXXX")"
cleanup() {
  rm -rf "${TMP_DIR}"
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM

if [ -z "${NV_VERSION}" ]; then
  printf 'Resolving latest NativeView release...\n' >&2
  NV_VERSION="$(resolve_latest_version "${TMP_DIR}/latest.json")"
fi

# Accept either "0.1.0" or "v0.1.0".
NV_VERSION="${NV_VERSION#v}"
case "${NV_VERSION}" in
  *[!0-9A-Za-z._-]*|""|*/*)
    die "invalid version string: '${NV_VERSION}'"
    ;;
esac

TRIPLE="$(detect_target_triple)"
RELEASE_URL="${NV_BASE_URL}/v${NV_VERSION}"
SUMS_PATH="${TMP_DIR}/SHA256SUMS.txt"

printf 'Downloading SHA256SUMS.txt for v%s...\n' "${NV_VERSION}" >&2
download_file "${RELEASE_URL}/SHA256SUMS.txt" "${SUMS_PATH}"

ARCHIVE_NAME=""
EXPECTED_SHA=""
if [ -n "${NV_ARCHIVE_EXT}" ]; then
  candidate="nv-v${NV_VERSION}-${TRIPLE}.${NV_ARCHIVE_EXT#.}"
  EXPECTED_SHA="$(lookup_checksum "${SUMS_PATH}" "${candidate}")"
  [ -n "${EXPECTED_SHA}" ] || die "checksum for ${candidate} not found in SHA256SUMS.txt"
  ARCHIVE_NAME="${candidate}"
else
  for ext in tar.gz tar.xz; do
    candidate="nv-v${NV_VERSION}-${TRIPLE}.${ext}"
    found="$(lookup_checksum "${SUMS_PATH}" "${candidate}")"
    if [ -n "${found}" ]; then
      ARCHIVE_NAME="${candidate}"
      EXPECTED_SHA="${found}"
      break
    fi
  done
  [ -n "${ARCHIVE_NAME}" ] || die "no checksum entry found in SHA256SUMS.txt for nv-v${NV_VERSION}-${TRIPLE}.tar.{gz,xz}"
fi

ARCHIVE_PATH="${TMP_DIR}/${ARCHIVE_NAME}"
printf 'Downloading %s...\n' "${ARCHIVE_NAME}" >&2
download_file "${RELEASE_URL}/${ARCHIVE_NAME}" "${ARCHIVE_PATH}"

ACTUAL_SHA="$(compute_sha256 "${ARCHIVE_PATH}" | tr '[:upper:]' '[:lower:]')"
if [ "${ACTUAL_SHA}" != "${EXPECTED_SHA}" ]; then
  die "SHA-256 verification failed for ${ARCHIVE_NAME}: expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}"
fi
printf 'Verified SHA-256 (%s)\n' "${ACTUAL_SHA}" >&2

EXTRACT_DIR="${TMP_DIR}/extract"
mkdir -p "${EXTRACT_DIR}"
case "${ARCHIVE_NAME}" in
  *.tar.gz)
    tar -xzf "${ARCHIVE_PATH}" -C "${EXTRACT_DIR}"
    ;;
  *.tar.xz)
    tar -xJf "${ARCHIVE_PATH}" -C "${EXTRACT_DIR}"
    ;;
  *)
    die "unsupported archive format: ${ARCHIVE_NAME}"
    ;;
esac

NV_BIN=""
if [ -f "${EXTRACT_DIR}/nv" ]; then
  NV_BIN="${EXTRACT_DIR}/nv"
else
  NV_BIN="$(find "${EXTRACT_DIR}" -maxdepth 3 -type f -name 'nv' | head -n 1)"
fi
[ -n "${NV_BIN}" ] && [ -f "${NV_BIN}" ] || die "extracted archive ${ARCHIVE_NAME} does not contain an 'nv' binary"

mkdir -p "${NV_INSTALL_DIR}"
DEST_BIN="${NV_INSTALL_DIR}/nv"
STAGE_BIN="${NV_INSTALL_DIR}/.nv.tmp.$$"
cp "${NV_BIN}" "${STAGE_BIN}"
chmod 0755 "${STAGE_BIN}"
mv -f "${STAGE_BIN}" "${DEST_BIN}"

printf 'Installed nv v%s to %s\n' "${NV_VERSION}" "${DEST_BIN}"
case ":${PATH:-}:" in
  *":${NV_INSTALL_DIR}:"*) ;;
  *)
    # shellcheck disable=SC2016
    printf 'Note: add %s to your PATH, e.g.:\n  export PATH="%s:$PATH"\n' "${NV_INSTALL_DIR}" "${NV_INSTALL_DIR}"
    ;;
esac
