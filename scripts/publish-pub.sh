#!/usr/bin/env bash
# Validate .pubignore hygiene and idempotently publish the 13 Wave 1 nativeview_*
# Dart/Flutter packages to pub.dev in strict 4-layer topological order via OIDC.
#
# Usage:
#   scripts/publish-pub.sh --version <X.Y.Z> [--dry-run] [--max-wait-seconds <N>] [--skip-codegen]
#   scripts/publish-pub.sh --check-pubignore <pkg-dir>

set -euo pipefail

VERSION=""
DRY_RUN="false"
MAX_WAIT_SECONDS=300
SKIP_CODEGEN="false"
CHECK_PUBIGNORE_DIR=""
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
  cat <<'EOF'
Usage: scripts/publish-pub.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>         Release version to verify and publish (required)
  --dry-run                 Validate manifests, .pubignore, and run dart pub publish --dry-run only
  --max-wait-seconds <N>    Max seconds to wait for pub.dev API visibility per layer (default: 300)
  --skip-codegen            Skip invoking `cargo xtask codegen abi` before publishing
  --check-pubignore <dir>   Internal/test helper: validate .pubignore inside <dir>
  -h, --help                Show this help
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
    --max-wait-seconds)
      MAX_WAIT_SECONDS="${2:-}"
      shift 2
      ;;
    --skip-codegen)
      SKIP_CODEGEN="true"
      shift
      ;;
    --check-pubignore)
      CHECK_PUBIGNORE_DIR="${2:-}"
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

validate_pubignore() {
  local pkg_dir="$1"
  local pubignore="${pkg_dir}/.pubignore"
  if [ ! -f "$pubignore" ]; then
    echo "error: missing .pubignore in ${pkg_dir} (required so generated Dart files are shipped instead of gitignored)" >&2
    return 1
  fi

  python3 - "$pubignore" <<'PY'
import re
import sys

path = sys.argv[1]
bad_patterns = []

# Any top-level or lib-scoped pattern ignoring *.generated.* breaks pub.dev consumers.
# Test-scoped ignores (e.g. test/**/*.generated.dart) are explicitly allowed.
FORBIDDEN_RE = re.compile(
    r"^(?:\*\*/)?(?:\*\.generated\.\*|\*\.generated\.dart|lib/.*generated.*|lib/src/generated/?)$"
)

with open(path, encoding="utf-8") as fh:
    for lineno, raw in enumerate(fh, 1):
        line = raw.strip()
        if not line or line.startswith("#") or line.startswith("!"):
            continue
        if line.startswith("test/"):
            continue
        if FORBIDDEN_RE.match(line) or (
            ".generated." in line and not line.startswith("test/")
        ):
            bad_patterns.append((lineno, line))

if bad_patterns:
    sys.stderr.write(
        f"error: {path} ignores generated Dart files outside test/:\n"
    )
    for lineno, line in bad_patterns:
        sys.stderr.write(f"  - line {lineno}: {line}\n")
    sys.exit(1)
PY
}

if [ -n "$CHECK_PUBIGNORE_DIR" ]; then
  validate_pubignore "$CHECK_PUBIGNORE_DIR"
  echo "OK: ${CHECK_PUBIGNORE_DIR}/.pubignore"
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

if ! [[ "$MAX_WAIT_SECONDS" =~ ^[0-9]+$ ]]; then
  echo "error: --max-wait-seconds must be a non-negative integer" >&2
  exit 2
fi

validate_pubspec() {
  local pkg_name="$1"
  local pkg_dir="$2"
  local expected_ver="$3"
  local pubspec="${pkg_dir}/pubspec.yaml"

  if [ ! -f "$pubspec" ]; then
    echo "error: missing pubspec.yaml for ${pkg_name} at ${pubspec}" >&2
    return 1
  fi

  python3 - "$pubspec" "$pkg_name" "$expected_ver" <<'PY'
import re
import sys

path, expected_name, expected_ver = sys.argv[1:4]
name = None
version = None
publish_to = None

with open(path, encoding="utf-8") as fh:
    for raw in fh:
        if raw.startswith((" ", "\t", "#")):
            continue
        line = raw.strip()
        m_name = re.match(r"^name:\s*([^\s#]+)", line)
        if m_name:
            name = m_name.group(1).strip("'\"")
        m_ver = re.match(r"^version:\s*([^\s#]+)", line)
        if m_ver:
            version = m_ver.group(1).strip("'\"")
        m_pub = re.match(r"^publish_to:\s*([^\s#]+)", line)
        if m_pub:
            publish_to = m_pub.group(1).strip("'\"")

if name != expected_name:
    sys.stderr.write(f"error: {path}: expected name '{expected_name}', found '{name}'\n")
    sys.exit(1)
if version != expected_ver:
    sys.stderr.write(f"error: {path}: expected version '{expected_ver}', found '{version}'\n")
    sys.exit(1)
if publish_to == "none":
    sys.stderr.write(f"error: {path}: Wave 1 package must not set publish_to: none\n")
    sys.exit(1)
PY
}

pub_version_exists() {
  local pkg="$1"
  local ver="$2"
  local body
  body="$(curl -fsSL "https://pub.dev/api/packages/${pkg}" 2>/dev/null || true)"
  if [ -z "$body" ]; then
    return 1
  fi
  python3 -c '
import json
import sys

target = sys.argv[1]
try:
    data = json.load(sys.stdin)
except json.JSONDecodeError:
    sys.exit(1)

for entry in data.get("versions", []):
    if isinstance(entry, dict) and entry.get("version") == target:
        sys.exit(0)
sys.exit(1)
' "$ver" <<<"$body"
}

wait_for_pub_visibility() {
  local pkg="$1"
  local ver="$2"
  local start_ts now elapsed delay
  start_ts="$(date +%s)"
  delay=5

  while true; do
    if pub_version_exists "$pkg" "$ver"; then
      echo "  [indexed] ${pkg}@${ver} is visible on pub.dev."
      return 0
    fi
    now="$(date +%s)"
    elapsed=$(( now - start_ts ))
    if [ "$elapsed" -ge "$MAX_WAIT_SECONDS" ]; then
      echo "error: timed out after ${elapsed}s waiting for ${pkg}@${ver} on pub.dev" >&2
      return 1
    fi
    echo "  [wait] ${pkg}@${ver} not yet visible on pub.dev (${elapsed}s/${MAX_WAIT_SECONDS}s); retrying in ${delay}s..."
    sleep "$delay"
    if [ "$delay" -lt 30 ]; then
      delay=$(( delay * 2 ))
      [ "$delay" -gt 30 ] && delay=30
    fi
  done
}

publish_layer() {
  local layer_num="$1"
  shift
  local specs=("$@")
  local published=()

  echo "=== Layer ${layer_num} (${#specs[@]} package(s)) ==="

  for spec in "${specs[@]}"; do
    IFS=':' read -r pkg_name rel_dir <<< "$spec"
    local pkg_dir="${REPO_ROOT}/${rel_dir}"

    validate_pubspec "$pkg_name" "$pkg_dir" "$VERSION"
    validate_pubignore "$pkg_dir"

    if [ "$DRY_RUN" != "true" ] && pub_version_exists "$pkg_name" "$VERSION"; then
      echo "  [skip] ${pkg_name}@${VERSION} already published on pub.dev."
      continue
    fi

    echo "  [dry-run] dart pub publish --dry-run (${pkg_name})"
    (cd "$pkg_dir" && dart pub publish --dry-run)

    if [ "$DRY_RUN" = "true" ]; then
      continue
    fi

    echo "  [publish] dart pub publish --force (${pkg_name}@${VERSION})"
    (cd "$pkg_dir" && dart pub publish --force)
    published+=("$pkg_name")
  done

  if [ "$DRY_RUN" != "true" ] && [ "${#published[@]}" -gt 0 ] && [ "$layer_num" -lt 3 ]; then
    echo "Waiting for Layer ${layer_num} packages to appear on pub.dev API..."
    for pkg_name in "${published[@]}"; do
      wait_for_pub_visibility "$pkg_name" "$VERSION"
    done
  fi
}

if [ "$SKIP_CODEGEN" != "true" ]; then
  echo "Materializing generated Dart bindings via cargo xtask codegen abi..."
  (cd "$REPO_ROOT" && cargo xtask codegen abi)
fi

echo "Starting Wave 1 pub.dev pipeline (13 packages across 4 layers, version=${VERSION}, dry_run=${DRY_RUN})"

# Layer 0 (1 package)
publish_layer 0 \
  "nativeview_host:packages/core/host-dart"

# Layer 1 (9 packages)
publish_layer 1 \
  "nativeview_flutter:packages/backends/flutter" \
  "nativeview_camera_dart:packages/modules/camera/dart" \
  "nativeview_clipboard_dart:packages/modules/clipboard/dart" \
  "nativeview_filesystem_dart:packages/modules/filesystem/dart" \
  "nativeview_haptics_dart:packages/modules/haptics/dart" \
  "nativeview_linking_dart:packages/modules/linking/dart" \
  "nativeview_secure_store_dart:packages/modules/secure-store/dart" \
  "nativeview_svg_dart:packages/modules/svg/dart" \
  "nativeview_system_env_dart:packages/modules/system-env/dart"

# Layer 2 (2 packages)
publish_layer 2 \
  "nativeview_camera_flutter:packages/modules/camera/flutter" \
  "nativeview_svg_flutter:packages/modules/svg/flutter"

# Layer 3 (1 package)
publish_layer 3 \
  "nativeview_standard_flutter:packages/packs/standard-flutter"

echo "pub.dev publish pipeline complete for version ${VERSION} (dry_run=${DRY_RUN})."
