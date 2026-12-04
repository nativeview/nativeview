#!/usr/bin/env bash
# Stage, verify, and idempotently publish the 16 Wave 1 @nativeview/* npm packages
# in strict dependency order via OIDC Trusted Publishing + Sigstore provenance.
#
# Usage:
#   scripts/publish-npm.sh --version <X.Y.Z> [--dry-run] [--tag <latest|next>]
#                          [--cli-artifacts-dir <dir>] [--out-dir <dir>]
#   scripts/publish-npm.sh --verify-tarball <file.tgz> --version <X.Y.Z>

set -euo pipefail

VERSION=""
DRY_RUN="false"
DIST_TAG=""
CLI_ARTIFACTS_DIR=""
OUT_DIR=""
VERIFY_TARBALL=""
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REGISTRY_URL="https://registry.npmjs.org"
MAX_WAIT_SECONDS=180

usage() {
  cat <<'EOF'
Usage: scripts/publish-npm.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>          Release version (required)
  --dry-run                  Build, stage, pack, and verify tarballs without publishing
  --tag <latest|next>        npm dist-tag (default: 'next' for prereleases, else 'latest')
  --cli-artifacts-dir <dir>  Directory containing <triple>/nv(.exe) binaries for @nativeview/cli-*
  --out-dir <dir>            Optional directory to retain packed .tgz tarballs
  --verify-tarball <tgz>     Internal/test helper: inspect one .tgz for relative-import/dist hygiene
  -h, --help                 Show this help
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
    --verify-tarball)
      VERIFY_TARBALL="${2:-}"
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

verify_tarball_hygiene() {
  local tgz_path="$1"
  local expected_ver="$2"
  local kind="${3:-js}" # js | cli-bin | cli-launcher

  python3 - "$tgz_path" "$expected_ver" "$kind" <<'PY'
import json
import re
import sys
import tarfile

tgz_path, expected_ver, kind = sys.argv[1], sys.argv[2], sys.argv[3]

TEXT_EXTS = (".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".d.ts", ".gradle", ".podspec", ".swift")
ESCAPE_RE = re.compile(r"""(?:from\s+|import\s*\(|require\s*\(|export\s+[^'"]*from\s+|['"])\s*['"]?\.\./\.\./""")
RAW_PARENT_ESCAPE_RE = re.compile(r"\.\./\.\./")

with tarfile.open(tgz_path, "r:gz") as tf:
    members = {m.name.lstrip("./"): m for m in tf.getmembers() if m.isfile()}

    pkg_key = "package/package.json"
    if pkg_key not in members:
        sys.stderr.write(f"error: {tgz_path}: missing package/package.json\n")
        sys.exit(1)

    pkg = json.loads(tf.extractfile(members[pkg_key]).read().decode("utf-8"))
    pkg_name = pkg.get("name", "<unknown>")

    if pkg.get("private") is True:
        sys.stderr.write(f"error: {pkg_name} ({tgz_path}) has private=true\n")
        sys.exit(1)

    actual_ver = pkg.get("version")
    if expected_ver and actual_ver != expected_ver:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) version mismatch: expected {expected_ver}, got {actual_ver}\n"
        )
        sys.exit(1)

    # Check declared exports / main / types / bin targets exist inside the tarball.
    declared_paths = []
    for key in ("main", "module", "types", "typings"):
        val = pkg.get(key)
        if isinstance(val, str):
            declared_paths.append(val)

    def collect_exports(node):
        if isinstance(node, str):
            declared_paths.append(node)
        elif isinstance(node, dict):
            for v in node.values():
                collect_exports(v)

    if "exports" in pkg:
        collect_exports(pkg["exports"])

    bin_field = pkg.get("bin")
    if isinstance(bin_field, str):
        declared_paths.append(bin_field)
    elif isinstance(bin_field, dict):
        for v in bin_field.values():
            if isinstance(v, str):
                declared_paths.append(v)

    missing_targets = []
    for rel in declared_paths:
        norm = rel.lstrip("./")
        if not norm or "*" in norm:
            continue
        tar_member = f"package/{norm}"
        if tar_member not in members:
            missing_targets.append(rel)

    if missing_targets:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) missing declared entrypoints in tarball: {missing_targets}\n"
        )
        sys.exit(1)

    if kind == "js":
        has_dist = any(name.startswith("package/dist/") for name in members)
        if not has_dist:
            sys.stderr.write(
                f"error: {pkg_name} ({tgz_path}) contains no dist/ build artifacts\n"
            )
            sys.exit(1)
    elif kind == "cli-bin":
        has_bin = any(name in ("package/bin/nv", "package/bin/nv.exe") for name in members)
        if not has_bin:
            sys.stderr.write(
                f"error: {pkg_name} ({tgz_path}) missing bin/nv or bin/nv.exe\n"
            )
            sys.exit(1)

    # Scan packed source/build files for forbidden '../../' relative monorepo escapes.
    violations = []
    for name, member in sorted(members.items()):
        if not name.endswith(TEXT_EXTS):
            continue
        raw = tf.extractfile(member).read().decode("utf-8", errors="replace")
        for lineno, line in enumerate(raw.splitlines(), 1):
            if ESCAPE_RE.search(line) or (
                RAW_PARENT_ESCAPE_RE.search(line)
                and any(tok in line for tok in ("import", "export", "require", "packages/", "hosts/"))
            ):
                violations.append((name, lineno, line.strip()[:120]))

    if violations:
        sys.stderr.write(
            f"error: {pkg_name} ({tgz_path}) contains forbidden '../../' relative escape reference(s):\n"
        )
        for fname, lineno, snippet in violations[:20]:
            sys.stderr.write(f"  - {fname}:{lineno}: {snippet}\n")
        sys.exit(1)

print(f"  [verified] {pkg_name}@{actual_ver} ({len(members)} file(s) in tarball, 0 escape imports)")
PY
}

if [ -n "$VERIFY_TARBALL" ]; then
  verify_tarball_hygiene "$VERIFY_TARBALL" "$VERSION" "js"
  exit 0
fi

if [ -z "$VERSION" ]; then
  echo "error: --version is required" >&2
  usage >&2
  exit 2
fi

if ! [[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid SemVer version '$VERSION'" >&2
  exit 2
fi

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
  python3 - "$NPM_VER" <<'PY'
import sys

ver = sys.argv[1].strip().split("-")[0]
parts = tuple(int(p) for p in ver.split(".")[:3])
if parts < (11, 5, 1):
    sys.stderr.write(
        f"error: npm >= 11.5.1 is required for OIDC Trusted Publishing (found {sys.argv[1]})\n"
    )
    sys.exit(1)
PY
fi

WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/nv-npm-publish.XXXXXX")"
cleanup() {
  rm -rf "$WORK_TMP"
}
trap cleanup EXIT

PACK_DIR="${OUT_DIR:-$WORK_TMP/tarballs}"
mkdir -p "$PACK_DIR"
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

  python3 - "$stage_dir/package.json" "$pkg_name" "$VERSION" "$os_name" "$cpu_name" "$bin_name" <<'PY'
import json
import sys

out_path, name, version, os_name, cpu_name, bin_name = sys.argv[1:7]
manifest = {
    "name": name,
    "version": version,
    "description": f"Prebuilt NativeView CLI binary for {os_name}-{cpu_name}",
    "license": "MIT",
    "repository": {
        "type": "git",
        "url": "https://github.com/nativeview/nativeview.git",
        "directory": "packages/tools/cli-npm",
    },
    "os": [os_name],
    "cpu": [cpu_name],
    "files": ["bin"],
    "bin": {"nv": f"./bin/{bin_name}"},
}
with open(out_path, "w", encoding="utf-8") as fh:
    json.dump(manifest, fh, indent=2)
    fh.write("\n")
PY
  echo "$stage_dir"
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
    if [ -f "${pkg_dir}/tsconfig.build.json" ]; then
      if ! (cd "$pkg_dir" && npx --no-install tsc -p tsconfig.build.json 2>/dev/null); then
        (cd "$pkg_dir" && npx tsc -p tsconfig.build.json)
      fi
    elif python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); sys.exit(0 if "build" in d.get("scripts", {}) else 1)' "${pkg_dir}/package.json"; then
      (cd "$pkg_dir" && npm run build)
    fi
  fi

  # Dry-run pack preview + real tarball creation for archive inspection.
  (cd "$pkg_dir" && npm pack --dry-run >/dev/null)
  local tgz_filename
  tgz_filename="$(cd "$pkg_dir" && npm pack --silent --pack-destination "$PACK_DIR" | tail -n 1)"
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

echo "Starting Wave 1 npm pipeline (16 @nativeview/* packages, version=${VERSION}, tag=${DIST_TAG}, dry_run=${DRY_RUN})"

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

# Layer 1b: @nativeview/web + 6 Wave 1 browser/WASM modules
LAYER1_JS_SPECS=(
  "@nativeview/web:${REPO_ROOT}/hosts/web-kit"
  "@nativeview/app-scene:${REPO_ROOT}/packages/modules/app-scene/js"
  "@nativeview/camera:${REPO_ROOT}/packages/modules/camera/js"
  "@nativeview/clipboard:${REPO_ROOT}/packages/modules/clipboard/js"
  "@nativeview/haptics:${REPO_ROOT}/packages/modules/haptics/js"
  "@nativeview/linking:${REPO_ROOT}/packages/modules/linking/js"
  "@nativeview/system-env:${REPO_ROOT}/packages/modules/system-env/js"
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

echo "npm publish pipeline complete for version ${VERSION} (tag=${DIST_TAG}, dry_run=${DRY_RUN})."
