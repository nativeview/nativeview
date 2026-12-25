#!/usr/bin/env bash
# Stage, verify, and idempotently publish all 61 @nativeview/* npm packages
# (56 on-disk manifests + 5 staged CLI platform binaries) in strict dependency
# order via OIDC Trusted Publishing + Sigstore provenance.
#
# Usage:
#   scripts/publish-npm.sh --version <X.Y.Z> [--dry-run] [--tag <latest|next>]
#                          [--cli-artifacts-dir <dir>] [--out-dir <dir>]

set -euo pipefail

VERSION=""
DRY_RUN="false"
DIST_TAG=""
CLI_ARTIFACTS_DIR=""
OUT_DIR=""
XCFRAMEWORK_SHA256="${NV_XCFRAMEWORK_SHA256:-}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=lib/repo-tool.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/repo-tool.sh"
REGISTRY_URL="https://registry.npmjs.org"
# A first publish of a new package can take minutes to appear (npm processes it before indexing;
# @nativeview/host@0.1.0-rc.1 took ~4 min), so wait up to 15 min per package.
MAX_WAIT_SECONDS="${NV_NPM_MAX_WAIT_SECONDS:-900}"

usage() {
  cat <<'EOF'
Usage: scripts/publish-npm.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>                Release version (required)
  --dry-run                        Build, stage, pack, and verify tarballs without publishing
  --tag <latest|next>              npm dist-tag (default: 'next' for prereleases, else 'latest')
  --cli-artifacts-dir <dir>        Directory containing <triple>/nv(.exe) binaries for @nativeview/cli-*
  --xcframework-sha256 <64-hex>    SHA-256 of NvRuntime.xcframework.zip (defaults to NV_XCFRAMEWORK_SHA256)
  --out-dir <dir>                  Optional directory to retain packed .tgz tarballs
  --repo-root <dir>                Override repository root (default: parent of scripts/)
  -h, --help                       Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      VERSION="${2:-}"
      shift 2
      ;;
    --dry-run)
      DRY_RUN="true"
      shift
      ;;
    --tag)
      DIST_TAG="${2:-}"
      shift 2
      ;;
    --cli-artifacts-dir)
      CLI_ARTIFACTS_DIR="${2:-}"
      shift 2
      ;;
    --out-dir)
      OUT_DIR="${2:-}"
      shift 2
      ;;
    --xcframework-sha256)
      XCFRAMEWORK_SHA256="${2:-}"
      shift 2
      ;;
    --repo-root)
      REPO_ROOT="$(cd "${2:-}" && pwd)"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

# Packed-tarball hygiene: version, declared entry points, dist/ or bin/, zero `../../` monorepo
# escapes outside `nativeviewLocalDev` Gradle guards, zero unstamped checksum placeholders.
verify_tarball_hygiene() {
  repo_tool npm verify-tarball "$1" --version "$2" --kind "${3:-js}" # js | cli-bin | cli-launcher
}

resolve_and_validate_xcframework_sha() {
  local raw="${XCFRAMEWORK_SHA256}"
  raw="$(printf '%s' "$raw" | tr '[:upper:]' '[:lower:]')"
  if [ -n "$raw" ]; then
    if ! [[ "$raw" =~ ^[0-9a-f]{64}$ ]]; then
      echo "error: invalid NV_XCFRAMEWORK_SHA256 '${XCFRAMEWORK_SHA256}' (expected 64 lowercase hex characters)" >&2
      return 1
    fi
    XCFRAMEWORK_SHA256="$raw"
    return 0
  fi

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [warn] NV_XCFRAMEWORK_SHA256 is unset in --dry-run mode; using 64-zero placeholder for staging." >&2
    XCFRAMEWORK_SHA256="0000000000000000000000000000000000000000000000000000000000000000"
    return 0
  fi

  echo "error: NV_XCFRAMEWORK_SHA256 (64-hex SHA-256 of NvRuntime.xcframework.zip) is required for live npm publish" >&2
  return 1
}

# A publishable copy of a native kit (ios/nv-host sources, stamped XCFramework checksum); the
# source tree stays untouched.
stage_native_kit_copy() {
  repo_tool npm stage-kit --repo-root "$REPO_ROOT" --name "$1" --src "$2" --dst "$3" \
    --version "$VERSION" --xcframework-sha256 "$XCFRAMEWORK_SHA256"
}

if [ -z "$VERSION" ]; then
  echo "error: --version is required" >&2
  usage >&2
  exit 2
fi

if ! [[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid SemVer version '$VERSION'" >&2
  exit 2
fi

resolve_and_validate_xcframework_sha

if [ -z "$DIST_TAG" ]; then
  if [[ "$VERSION" == *-* ]]; then
    DIST_TAG="next"
  else
    DIST_TAG="latest"
  fi
fi

if [ "$DRY_RUN" != "true" ]; then
  # Verify npm CLI >= 11.5.1 for OIDC Trusted Publishing
  NPM_VER="$(npm --version)"
  if ! node -e '
    const [major, minor, patch] = process.argv[1].split("-")[0].split(".").map(Number);
    process.exit(major * 1e6 + minor * 1e3 + patch >= 11005001 ? 0 : 1);' "$NPM_VER"; then
    echo "error: npm >= 11.5.1 is required for OIDC Trusted Publishing (found ${NPM_VER})" >&2
    exit 1
  fi
fi

WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/nv-npm-publish.XXXXXX")"
cleanup() {
  rm -rf "$WORK_TMP"
}
trap cleanup EXIT

PACK_DIR="${OUT_DIR:-$WORK_TMP/tarballs}"
mkdir -p "$PACK_DIR"
PACK_DIR="$(cd "$PACK_DIR" && pwd)"
if [ -n "$CLI_ARTIFACTS_DIR" ]; then
  CLI_ARTIFACTS_DIR="$(cd "$CLI_ARTIFACTS_DIR" && pwd)"
fi
CLI_STAGE_ROOT="$WORK_TMP/cli-platforms"
mkdir -p "$CLI_STAGE_ROOT"

npm_version_exists() {
  local pkg="$1"
  local ver="$2"
  local found
  found="$(npm view "${pkg}@${ver}" version --registry "$REGISTRY_URL" 2>/dev/null || true)"
  [ "$found" = "$ver" ]
}

wait_for_npm_visibility() {
  local pkg="$1"
  local ver="$2"
  local start_ts now elapsed
  start_ts="$(date +%s)"
  while true; do
    if npm_version_exists "$pkg" "$ver"; then
      echo "  [indexed] ${pkg}@${ver} visible on npm."
      return 0
    fi
    now="$(date +%s)"
    elapsed=$(( now - start_ts ))
    if [ "$elapsed" -ge "$MAX_WAIT_SECONDS" ]; then
      echo "error: timed out after ${elapsed}s waiting for ${pkg}@${ver} on npm" >&2
      return 1
    fi
    echo "  [wait] ${pkg}@${ver} not yet visible on npm (${elapsed}s/${MAX_WAIT_SECONDS}s)..."
    sleep 5
  done
}

stage_cli_platform_package() {
  local pkg_name="$1"
  local triple="$2"
  local os_name="$3"
  local cpu_name="$4"
  local bin_name="$5"
  local stage_dir="${CLI_STAGE_ROOT}/${pkg_name#@nativeview/}"

  mkdir -p "${stage_dir}/bin"
  if [ -n "$CLI_ARTIFACTS_DIR" ] && [ -f "${CLI_ARTIFACTS_DIR}/${triple}/${bin_name}" ]; then
    cp "${CLI_ARTIFACTS_DIR}/${triple}/${bin_name}" "${stage_dir}/bin/${bin_name}"
    chmod +x "${stage_dir}/bin/${bin_name}"
  elif [ "$DRY_RUN" = "true" ]; then
    # Stage 1 dry-run runs before Stage 2 cross-compiles platform binaries.
    printf '#!/bin/sh\necho "dry-run placeholder for %s (%s)"\n' "$pkg_name" "$triple" > "${stage_dir}/bin/${bin_name}"
    chmod +x "${stage_dir}/bin/${bin_name}"
  else
    echo "error: missing CLI binary ${CLI_ARTIFACTS_DIR}/${triple}/${bin_name} for ${pkg_name}" >&2
    return 1
  fi

  cat > "$stage_dir/package.json" <<EOF
{
  "name": "${pkg_name}",
  "version": "${VERSION}",
  "description": "Prebuilt NativeView CLI binary for ${os_name}-${cpu_name}",
  "license": "MIT OR Apache-2.0",
  "repository": {
    "type": "git",
    "url": "https://github.com/nativeview/nativeview.git",
    "directory": "packages/tools/cli-npm"
  },
  "os": [
    "${os_name}"
  ],
  "cpu": [
    "${cpu_name}"
  ],
  "files": [
    "bin"
  ],
  "bin": {
    "nv": "./bin/${bin_name}"
  }
}
EOF
  echo "$stage_dir"
}

TSC_CMD=()

resolve_tsc_cmd() {
  if [ "${#TSC_CMD[@]}" -gt 0 ]; then
    return 0
  fi
  if command -v tsc >/dev/null 2>&1; then
    TSC_CMD=(tsc)
    return 0
  fi
  if npx --no-install tsc --version >/dev/null 2>&1; then
    TSC_CMD=(npx --no-install tsc)
    return 0
  fi
  local tsc_bin
  tsc_bin="$(npx --yes -p typescript@5.8 sh -c 'command -v tsc' 2>/dev/null || true)"
  if [ -n "$tsc_bin" ] && [ -x "$tsc_bin" ]; then
    TSC_CMD=("$tsc_bin")
  else
    TSC_CMD=(npx --yes -p typescript@5.8 tsc)
  fi
}

build_pack_and_publish() {
  local pkg_name="$1"
  local pkg_dir="$2"
  local kind="$3" # js | cli-bin | cli-launcher

  if [ ! -d "$pkg_dir" ] || [ ! -f "${pkg_dir}/package.json" ]; then
    echo "error: package directory missing for ${pkg_name}: ${pkg_dir}" >&2
    return 1
  fi

  echo "=== Processing ${pkg_name} (${pkg_dir}) ==="

  if [ "$kind" = "js" ]; then
    local parent_crate
    parent_crate="$(dirname "$pkg_dir")"
    if [ -f "${parent_crate}/Cargo.toml" ] && [ -f "${REPO_ROOT}/scripts/lib/verify-spec-stamp.mjs" ]; then
      node "${REPO_ROOT}/scripts/lib/verify-spec-stamp.mjs" --leaf web "$parent_crate"
    fi
    if [ -f "${pkg_dir}/tsconfig.build.json" ]; then
      resolve_tsc_cmd
      (cd "$pkg_dir" && "${TSC_CMD[@]}" -p tsconfig.build.json)
    elif node -e 'process.exit("build" in (require(process.argv[1]).scripts || {}) ? 0 : 1)' "${pkg_dir}/package.json"; then
      (cd "$pkg_dir" && npm run build)
    fi
  fi

  local pack_source_dir="$pkg_dir"
  if [ "$pkg_name" = "@nativeview/nitro-ui" ] || [ "$pkg_name" = "@nativeview/rn" ]; then
    local staged_kit_dir="${WORK_TMP}/staged/${pkg_name#@nativeview/}"
    stage_native_kit_copy "$pkg_name" "$pkg_dir" "$staged_kit_dir"
    pack_source_dir="$staged_kit_dir"
  fi

  # Dry-run pack preview + real tarball creation for archive inspection.
  (cd "$pack_source_dir" && npm pack --dry-run >/dev/null)
  local tgz_filename
  tgz_filename="$(cd "$pack_source_dir" && npm pack --silent --pack-destination "$PACK_DIR" | tail -n 1)"
  local tgz_path="${PACK_DIR}/${tgz_filename}"
  if [ ! -f "$tgz_path" ]; then
    echo "error: npm pack did not produce expected tarball ${tgz_path}" >&2
    return 1
  fi

  verify_tarball_hygiene "$tgz_path" "$VERSION" "$kind"

  if [ "$DRY_RUN" = "true" ]; then
    echo "  [dry-run] would publish ${pkg_name}@${VERSION} with --provenance --access public --tag ${DIST_TAG}"
    return 0
  fi

  if npm_version_exists "$pkg_name" "$VERSION"; then
    echo "  [skip] ${pkg_name}@${VERSION} already published on npm."
    return 0
  fi

  echo "  [publish] npm publish ${tgz_path} --provenance --access public --tag ${DIST_TAG}"
  npm publish "$tgz_path" --provenance --access public --tag "$DIST_TAG" --registry "$REGISTRY_URL"
}

echo "Starting full npm pipeline (61 @nativeview/* packages, version=${VERSION}, tag=${DIST_TAG}, dry_run=${DRY_RUN})"

# Build nv-repo once when not pre-supplied so 61 verify-tarball calls do not re-enter cargo.
if [ -z "${NV_REPO_TOOL:-}" ]; then
  nv_cargo build --locked --quiet --manifest-path "$NV_REPO_TOOL_MANIFEST" -p nativeview-repo-tools --bin nv-repo
  NV_REPO_TOOL="${CARGO_TARGET_DIR:-${NV_REPO_TOOL_ROOT}/target}/debug/nv-repo"
fi

# Layer 0: @nativeview/host
build_pack_and_publish "@nativeview/host" "${REPO_ROOT}/packages/core/host-ts" "js"
if [ "$DRY_RUN" != "true" ]; then
  wait_for_npm_visibility "@nativeview/host" "$VERSION"
fi

# Layer 1a: 5 CLI platform packages (must exist before @nativeview/cli)
CLI_PLATFORM_SPECS=(
  "@nativeview/cli-darwin-arm64:aarch64-apple-darwin:darwin:arm64:nv"
  "@nativeview/cli-darwin-x64:x86_64-apple-darwin:darwin:x64:nv"
  "@nativeview/cli-linux-x64:x86_64-unknown-linux-gnu:linux:x64:nv"
  "@nativeview/cli-linux-arm64:aarch64-unknown-linux-gnu:linux:arm64:nv"
  "@nativeview/cli-win32-x64:x86_64-pc-windows-msvc:win32:x64:nv.exe"
)

for spec in "${CLI_PLATFORM_SPECS[@]}"; do
  IFS=':' read -r pkg_name triple os_name cpu_name bin_name <<< "$spec"
  stage_dir="$(stage_cli_platform_package "$pkg_name" "$triple" "$os_name" "$cpu_name" "$bin_name")"
  build_pack_and_publish "$pkg_name" "$stage_dir" "cli-bin"
done

# Layer 1b: @nativeview/web + 7 framework JS packages + 44 module JS/TS packages (52 packages)
LAYER1_JS_SPECS=(
  "@nativeview/web:${REPO_ROOT}/hosts/web-kit"
  "@nativeview/i18n:${REPO_ROOT}/packages/framework/i18n/js"
  "@nativeview/math:${REPO_ROOT}/packages/framework/math/js"
  "@nativeview/mdx:${REPO_ROOT}/packages/framework/mdx/js"
  "@nativeview/query:${REPO_ROOT}/packages/framework/query/js"
  "@nativeview/router:${REPO_ROOT}/packages/framework/router/js"
  "@nativeview/sync:${REPO_ROOT}/packages/framework/sync/js"
  "@nativeview/vault:${REPO_ROOT}/packages/framework/vault/js"
  "@nativeview/ai:${REPO_ROOT}/packages/modules/ai/js"
  "@nativeview/app-scene:${REPO_ROOT}/packages/modules/app-scene/js"
  "@nativeview/assets:${REPO_ROOT}/packages/modules/assets/js"
  "@nativeview/camera:${REPO_ROOT}/packages/modules/camera/js"
  "@nativeview/canvas:${REPO_ROOT}/packages/modules/canvas/js"
  "@nativeview/charts:${REPO_ROOT}/packages/modules/charts/js"
  "@nativeview/clipboard:${REPO_ROOT}/packages/modules/clipboard/js"
  "@nativeview/color-picker:${REPO_ROOT}/packages/modules/color-picker/ts"
  "@nativeview/date-text:${REPO_ROOT}/packages/modules/date-text/js"
  "@nativeview/desktop-menu:${REPO_ROOT}/packages/modules/desktop-menu/js"
  "@nativeview/document-extract:${REPO_ROOT}/packages/modules/document-extract/js"
  "@nativeview/filesystem:${REPO_ROOT}/packages/modules/filesystem/js"
  "@nativeview/gauge:${REPO_ROOT}/packages/modules/gauge/js"
  "@nativeview/gestures:${REPO_ROOT}/packages/modules/gestures/js"
  "@nativeview/glass:${REPO_ROOT}/packages/modules/glass/js"
  "@nativeview/gpu-canvas:${REPO_ROOT}/packages/modules/gpu-canvas/js"
  "@nativeview/graph-layout:${REPO_ROOT}/packages/modules/graph-layout/js"
  "@nativeview/haptics:${REPO_ROOT}/packages/modules/haptics/js"
  "@nativeview/http:${REPO_ROOT}/packages/modules/http/js"
  "@nativeview/icons:${REPO_ROOT}/packages/modules/icons/js"
  "@nativeview/image:${REPO_ROOT}/packages/modules/image/js"
  "@nativeview/linking:${REPO_ROOT}/packages/modules/linking/js"
  "@nativeview/lottie:${REPO_ROOT}/packages/modules/lottie/js"
  "@nativeview/media-fit:${REPO_ROOT}/packages/modules/media-fit/js"
  "@nativeview/media-picker:${REPO_ROOT}/packages/modules/media-picker/js"
  "@nativeview/motion:${REPO_ROOT}/packages/modules/motion/js"
  "@nativeview/notifications:${REPO_ROOT}/packages/modules/notifications/js"
  "@nativeview/particles:${REPO_ROOT}/packages/modules/particles/js"
  "@nativeview/secure-store:${REPO_ROOT}/packages/modules/secure-store/js"
  "@nativeview/segmented-control:${REPO_ROOT}/packages/modules/segmented-control/ts"
  "@nativeview/shader:${REPO_ROOT}/packages/modules/shader/js"
  "@nativeview/share:${REPO_ROOT}/packages/modules/share/js"
  "@nativeview/shortcuts:${REPO_ROOT}/packages/modules/shortcuts/js"
  "@nativeview/splash:${REPO_ROOT}/packages/modules/splash/js"
  "@nativeview/stepper:${REPO_ROOT}/packages/modules/stepper/ts"
  "@nativeview/storage:${REPO_ROOT}/packages/modules/storage/js"
  "@nativeview/svg:${REPO_ROOT}/packages/modules/svg/js"
  "@nativeview/system-env:${REPO_ROOT}/packages/modules/system-env/js"
  "@nativeview/time-picker:${REPO_ROOT}/packages/modules/time-picker/ts"
  "@nativeview/tv:${REPO_ROOT}/packages/modules/tv/js"
  "@nativeview/video:${REPO_ROOT}/packages/modules/video/js"
  "@nativeview/web-auth:${REPO_ROOT}/packages/modules/web-auth/js"
  "@nativeview/webview:${REPO_ROOT}/packages/modules/webview/js"
  "@nativeview/widgets:${REPO_ROOT}/packages/modules/widgets/js"
)

for spec in "${LAYER1_JS_SPECS[@]}"; do
  IFS=':' read -r pkg_name pkg_dir <<< "$spec"
  build_pack_and_publish "$pkg_name" "$pkg_dir" "js"
done

if [ "$DRY_RUN" != "true" ]; then
  for spec in "${CLI_PLATFORM_SPECS[@]}"; do
    IFS=':' read -r pkg_name _ _ _ _ <<< "$spec"
    wait_for_npm_visibility "$pkg_name" "$VERSION"
  done
fi

# Layer 2: @nativeview/cli, @nativeview/rn, @nativeview/nitro-ui
build_pack_and_publish "@nativeview/cli" "${REPO_ROOT}/packages/tools/cli-npm" "cli-launcher"
build_pack_and_publish "@nativeview/rn" "${REPO_ROOT}/hosts/rn-kit" "js"
build_pack_and_publish "@nativeview/nitro-ui" "${REPO_ROOT}/hosts/nitro-ui-kit" "js"

if [ "$DRY_RUN" != "true" ]; then
  for pkg_name in "@nativeview/cli" "@nativeview/rn" "@nativeview/nitro-ui"; do
    wait_for_npm_visibility "$pkg_name" "$VERSION"
  done
fi

echo "npm publish pipeline complete for version ${VERSION} (tag=${DIST_TAG}, dry_run=${DRY_RUN})."
