#!/usr/bin/env bash
set -euo pipefail

# Build static libnv_runtime.a slices for iOS device, iOS simulator (universal), and macOS
# (universal), package them into NvRuntime.xcframework with ZERO embedded CNvAbi modulemap,
# and emit deterministic NvRuntime.xcframework.zip + NvRuntime.xcframework.zip.sha256.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEFAULT_REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

OUT_DIR=""
VERSION=""
SKIP_BUILD=0
PREBUILT_DIR=""
REPO_ROOT="${DEFAULT_REPO_ROOT}"

APPLE_TARGETS=(
  "aarch64-apple-ios"
  "aarch64-apple-ios-sim"
  "x86_64-apple-ios"
  "aarch64-apple-darwin"
  "x86_64-apple-darwin"
)

usage() {
  cat <<'EOF'
Usage: build-xcframework.sh --out <dir> [OPTIONS]

Compile libnv_runtime.a across Apple targets (iOS arm64, iOS Simulator arm64+x86_64,
macOS arm64+x86_64), create NvRuntime.xcframework containing static library slices only
(no conflicting CNvAbi module.modulemap), and emit deterministic NvRuntime.xcframework.zip
plus NvRuntime.xcframework.zip.sha256.

Required arguments:
  --out <dir>              Output directory for NvRuntime.xcframework.zip and .sha256

Options:
  --version <X.Y.Z>        Optional release version label (validated if provided)
  --skip-build             Skip cargo builds and consume prebuilt archives from --prebuilt-dir
  --prebuilt-dir <dir>     Directory containing <triple>/libnv_runtime.a (or <triple>/release/libnv_runtime.a)
  --repo-root <dir>        Repository root (default: auto-detected from script path)
  -h, --help               Show this help message and exit
EOF
}

die() {
  printf 'build-xcframework.sh: error: %s\n' "$*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --out)
      [ "$#" -ge 2 ] || die "--out requires an argument"
      OUT_DIR="$2"
      shift 2
      ;;
    --version)
      [ "$#" -ge 2 ] || die "--version requires an argument"
      VERSION="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --prebuilt-dir)
      [ "$#" -ge 2 ] || die "--prebuilt-dir requires an argument"
      PREBUILT_DIR="$2"
      shift 2
      ;;
    --repo-root)
      [ "$#" -ge 2 ] || die "--repo-root requires an argument"
      REPO_ROOT="$2"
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

[ -n "${OUT_DIR}" ] || die "--out is required"

if [ -n "${VERSION}" ]; then
  SEMVER_RE='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$'
  if [[ ! "${VERSION}" =~ ${SEMVER_RE} ]]; then
    die "invalid semver --version '${VERSION}'"
  fi
fi

if [ "${SKIP_BUILD}" -eq 1 ]; then
  [ -n "${PREBUILT_DIR}" ] || die "--skip-build requires --prebuilt-dir <dir>"
  [ -d "${PREBUILT_DIR}" ] || die "--prebuilt-dir does not exist: ${PREBUILT_DIR}"
  PREBUILT_DIR="$(cd "${PREBUILT_DIR}" && pwd)"
else
  [ -z "${PREBUILT_DIR}" ] || die "--prebuilt-dir can only be used together with --skip-build"
  [ -d "${REPO_ROOT}" ] || die "--repo-root does not exist: ${REPO_ROOT}"
  REPO_ROOT="$(cd "${REPO_ROOT}" && pwd)"
  command -v cargo >/dev/null 2>&1 || die "cargo is required when building from source"
fi

command -v lipo >/dev/null 2>&1 || die "lipo is required (macOS Xcode Command Line Tools)"
command -v xcodebuild >/dev/null 2>&1 || die "xcodebuild is required (macOS Xcode)"
command -v zip >/dev/null 2>&1 || die "zip is required"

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

resolve_lib_for_triple() {
  local base_dir="$1"
  local triple="$2"
  local candidate_direct="${base_dir}/${triple}/libnv_runtime.a"
  local candidate_cargo="${base_dir}/${triple}/release/libnv_runtime.a"
  if [ -f "${candidate_direct}" ]; then
    printf '%s\n' "${candidate_direct}"
  elif [ -f "${candidate_cargo}" ]; then
    printf '%s\n' "${candidate_cargo}"
  else
    die "missing libnv_runtime.a for ${triple} (checked ${candidate_direct} and ${candidate_cargo})"
  fi
}

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-xcframework.XXXXXX")"
cleanup() {
  rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

if [ "${SKIP_BUILD}" -eq 0 ]; then
  TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
  for triple in "${APPLE_TARGETS[@]}"; do
    printf 'Building nativeview-runtime (%s)...\n' "${triple}" >&2
    case "${triple}" in
      *-apple-ios|*-apple-ios-sim)
        (
          cd "${REPO_ROOT}"
          IPHONEOS_DEPLOYMENT_TARGET=16.0 \
            cargo rustc --locked --release -p nativeview-runtime --target "${triple}" --crate-type staticlib
        )
        ;;
      *-apple-darwin)
        (
          cd "${REPO_ROOT}"
          MACOSX_DEPLOYMENT_TARGET=13.0 \
            cargo rustc --locked --release -p nativeview-runtime --target "${triple}" --crate-type staticlib
        )
        ;;
      *)
        die "unexpected Apple target triple: ${triple}"
        ;;
    esac
  done
  LIB_SOURCE_DIR="${TARGET_DIR}"
else
  LIB_SOURCE_DIR="${PREBUILT_DIR}"
fi

LIB_IOS_ARM64="$(resolve_lib_for_triple "${LIB_SOURCE_DIR}" "aarch64-apple-ios")"
LIB_IOS_SIM_ARM64="$(resolve_lib_for_triple "${LIB_SOURCE_DIR}" "aarch64-apple-ios-sim")"
LIB_IOS_SIM_X64="$(resolve_lib_for_triple "${LIB_SOURCE_DIR}" "x86_64-apple-ios")"
LIB_MACOS_ARM64="$(resolve_lib_for_triple "${LIB_SOURCE_DIR}" "aarch64-apple-darwin")"
LIB_MACOS_X64="$(resolve_lib_for_triple "${LIB_SOURCE_DIR}" "x86_64-apple-darwin")"

SLICE_IOS="${TMP_DIR}/slices/ios-arm64"
SLICE_IOS_SIM="${TMP_DIR}/slices/ios-sim"
SLICE_MACOS="${TMP_DIR}/slices/macos"
mkdir -p "${SLICE_IOS}" "${SLICE_IOS_SIM}" "${SLICE_MACOS}"

cp "${LIB_IOS_ARM64}" "${SLICE_IOS}/libnv_runtime.a"
lipo -create "${LIB_IOS_SIM_ARM64}" "${LIB_IOS_SIM_X64}" -output "${SLICE_IOS_SIM}/libnv_runtime.a"
lipo -create "${LIB_MACOS_ARM64}" "${LIB_MACOS_X64}" -output "${SLICE_MACOS}/libnv_runtime.a"

XCF_DIR="${TMP_DIR}/NvRuntime.xcframework"
# Static library slices ONLY: intentionally omit -headers so no conflicting CNvAbi
# module.modulemap is embedded inside the XCFramework (owned solely by Sources/CNvAbi).
xcodebuild -create-xcframework \
  -library "${SLICE_IOS}/libnv_runtime.a" \
  -library "${SLICE_IOS_SIM}/libnv_runtime.a" \
  -library "${SLICE_MACOS}/libnv_runtime.a" \
  -output "${XCF_DIR}"

if [ -n "$(find "${XCF_DIR}" -name 'module.modulemap' -print -quit)" ]; then
  die "unexpected module.modulemap found inside NvRuntime.xcframework"
fi

# Normalize mtimes and archive entries in sorted order for deterministic SHA-256 checksums.
TZ=UTC find "${XCF_DIR}" -exec touch -h -t 202001010000 {} +

mkdir -p "${OUT_DIR}"
OUT_DIR="$(cd "${OUT_DIR}" && pwd)"

ZIP_TMP="${TMP_DIR}/NvRuntime.xcframework.zip"
ZIP_OUT="${OUT_DIR}/NvRuntime.xcframework.zip"

(
  cd "${TMP_DIR}"
  LC_ALL=C find "NvRuntime.xcframework" -print | LC_ALL=C sort | zip -X -y -q -@ "${ZIP_TMP}"
)

mv -f "${ZIP_TMP}" "${ZIP_OUT}"

ZIP_SHA="$(compute_sha256 "${ZIP_OUT}")"
printf '%s  NvRuntime.xcframework.zip\n' "${ZIP_SHA}" > "${ZIP_OUT}.sha256"

if [ -n "${VERSION}" ]; then
  printf 'Built NvRuntime.xcframework (v%s):\n' "${VERSION}"
else
  printf 'Built NvRuntime.xcframework:\n'
fi
printf '  %s (%s)\n' "${ZIP_OUT}" "${ZIP_SHA}"
