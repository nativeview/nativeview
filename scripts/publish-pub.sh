#!/usr/bin/env bash
# Validate .pubignore hygiene and idempotently publish the 29 Wave 1 nativeview_*
# Dart/Flutter packages to pub.dev in strict 5-layer topological order via OIDC.
# Uses `flutter pub publish` for Flutter SDK packages (`sdk: flutter`) and `dart pub publish`
# for pure-Dart packages.
#
# Usage:
#   scripts/publish-pub.sh --version <X.Y.Z> [--dry-run] [--max-wait-seconds <N>] [--skip-codegen]
#   scripts/publish-pub.sh --check-pubignore <pkg-dir>
#   scripts/publish-pub.sh --pub-tool <pkg-dir>

set -euo pipefail

VERSION=""
DRY_RUN="false"
MAX_WAIT_SECONDS=300
SKIP_CODEGEN="false"
CHECK_PUBIGNORE_DIR=""
PUB_TOOL_DIR=""
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
  cat <<'EOF'
Usage: scripts/publish-pub.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>         Release version to verify and publish (required)
  --dry-run                 Validate manifests, .pubignore, and run dart/flutter pub publish --dry-run only
  --max-wait-seconds <N>    Max seconds to wait for pub.dev API visibility per layer (default: 300)
  --skip-codegen            Skip invoking `cargo xtask codegen abi` before publishing
  --check-pubignore <dir>   Internal/test helper: validate .pubignore inside <dir>
  --pub-tool <dir>          Internal/test helper: print 'flutter' or 'dart' for <dir>/pubspec.yaml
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
    --pub-tool)
      PUB_TOOL_DIR="${2:-}"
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

pub_tool_for_package() {
  local pkg_dir="$1"
  local pubspec="${pkg_dir}/pubspec.yaml"
  if [ ! -f "$pubspec" ]; then
    echo "error: missing pubspec.yaml in ${pkg_dir}" >&2
    return 1
  fi
  python3 - "$pubspec" <<'PY'
import re
import sys

text = open(sys.argv[1], encoding="utf-8").read()
# Detect Flutter SDK dependency (`sdk: flutter`) or Flutter environment constraint (`flutter:` under `environment:`).
if re.search(r"^\s+sdk:\s*flutter\b", text, re.MULTILINE):
    print("flutter")
    sys.exit(0)
in_env = False
for raw in text.splitlines():
    if not raw.startswith((" ", "\t")):
        in_env = raw.strip() == "environment:"
        continue
    if in_env and re.match(r"^\s+flutter:\s*", raw):
        print("flutter")
        sys.exit(0)
print("dart")
PY
}

if [ -n "$CHECK_PUBIGNORE_DIR" ]; then
  validate_pubignore "$CHECK_PUBIGNORE_DIR"
  echo "OK: ${CHECK_PUBIGNORE_DIR}/.pubignore"
  exit 0
fi

if [ -n "$PUB_TOOL_DIR" ]; then
  pub_tool_for_package "$PUB_TOOL_DIR"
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

# `dart pub publish` in GitHub Actions authenticates via OIDC, which pub.dev accepts only for an
# existing package with automated publishing enabled. For a package that does not exist yet it falls
# back to an interactive browser login and blocks until the job times out, so first publishes must
# be done locally (`scripts/publish-pub.sh --version <v>` with a `dart pub login` session).
pub_package_exists() {
  local code
  code="$(curl -sS -o /dev/null -w '%{http_code}' "https://pub.dev/api/packages/$1" 2>/dev/null || true)"
  [ "$code" != "404" ]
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

# pub.dev limits first publishes ("package-created": observed 4 per few minutes, 12 per day; see
# dart-lang/pub-dev#9388). Short-window refusals are retried after PUB_RATE_LIMIT_WAIT_SECONDS; a
# daily refusal exits 75 (EX_TEMPFAIL) so a re-run the next day resumes (published versions skip).
PUB_RATE_LIMIT_WAIT_SECONDS="${NV_PUB_RATE_LIMIT_WAIT_SECONDS:-240}"
PUB_RATE_LIMIT_MAX_ATTEMPTS=6

publish_with_rate_limit() {
  local pub_tool="$1" pkg_dir="$2" pkg_name="$3"
  local attempt=1 log
  log="$(mktemp)"
  while true; do
    echo "  [publish] ${pub_tool} pub publish --force (${pkg_name}@${VERSION}, attempt ${attempt}/${PUB_RATE_LIMIT_MAX_ATTEMPTS})"
    if (cd "$pkg_dir" && "$pub_tool" pub publish --force) 2>&1 | tee "$log"; then
      rm -f "$log"
      return 0
    fi
    if grep -q 'rate limit has been reached (.* in the last day)' "$log"; then
      rm -f "$log"
      echo "::error::pub.dev daily new-package limit reached at ${pkg_name}; re-run after it resets (published versions are skipped)." >&2
      exit 75
    fi
    if ! grep -q 'rate limit has been reached' "$log" || [ "$attempt" -ge "$PUB_RATE_LIMIT_MAX_ATTEMPTS" ]; then
      rm -f "$log"
      return 1
    fi
    echo "  [rate-limit] pub.dev refused ${pkg_name}; sleeping ${PUB_RATE_LIMIT_WAIT_SECONDS}s before retry..." >&2
    sleep "$PUB_RATE_LIMIT_WAIT_SECONDS"
    attempt=$(( attempt + 1 ))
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

    if [ "$DRY_RUN" != "true" ] && [ "${GITHUB_ACTIONS:-}" = "true" ] && ! pub_package_exists "$pkg_name"; then
      echo "::error::${pkg_name} does not exist on pub.dev yet; CI (OIDC) cannot create it. Publish it locally first, then transfer it to nativeview.org and enable automated publishing, and re-run." >&2
      exit 1
    fi

    local pub_tool
    pub_tool="$(pub_tool_for_package "$pkg_dir")"

    echo "  [dry-run] ${pub_tool} pub publish --dry-run (${pkg_name})"
    (cd "$pkg_dir" && "$pub_tool" pub publish --dry-run)

    if [ "$DRY_RUN" = "true" ]; then
      continue
    fi

    publish_with_rate_limit "$pub_tool" "$pkg_dir" "$pkg_name"
    published+=("$pkg_name")
  done

  if [ "$DRY_RUN" != "true" ] && [ "${#published[@]}" -gt 0 ]; then
    echo "Waiting for Layer ${layer_num} packages to appear on pub.dev API..."
    for pkg_name in "${published[@]}"; do
      wait_for_pub_visibility "$pkg_name" "$VERSION"
    done
  fi
}

CAMERA_VENDOR_DIR="${REPO_ROOT}/packages/modules/camera/flutter/darwin/nv_camera_vendor"
cleanup_staged_vendor() {
  rm -rf "$CAMERA_VENDOR_DIR"
}
trap cleanup_staged_vendor EXIT

stage_camera_flutter_darwin() {
  echo "Staging self-contained Darwin camera sources & ABI headers into ${CAMERA_VENDOR_DIR}..."
  rm -rf "$CAMERA_VENDOR_DIR"
  python3 - "$REPO_ROOT" "$CAMERA_VENDOR_DIR" <<'PY'
import shutil
import sys
from pathlib import Path

repo_root = Path(sys.argv[1])
vendor_dir = Path(sys.argv[2])

core_src = repo_root / "packages/modules/camera/apple/Sources/NativeViewCameraAppleCore"
core_dst = vendor_dir / "core"
if not core_src.is_dir():
    sys.stderr.write(f"error: missing NativeViewCameraAppleCore sources at {core_src}\n")
    sys.exit(1)

for item in sorted(core_src.rglob("*")):
    if item.is_dir():
        continue
    if item.suffix not in (".h", ".m"):
        continue
    rel = item.relative_to(core_src)
    out = core_dst / rel
    out.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(item, out)

required_headers = [
    ("packages/modules/camera/cxx/include", "nv/camera/CameraHybridAbi.generated.h"),
    ("packages/modules/camera/cxx/include", "nv/camera/CameraHybridWire.generated.h"),
    ("packages/modules/camera/cxx/include", "nv/camera/nv_camera_policy.generated.h"),
    ("packages/core/host-cxx/include", "nv/generated/nv_abi.generated.h"),
    ("packages/core/host-cxx/include", "nv/generated/nv_wire_c11.generated.h"),
    ("packages/core/host-cxx/include", "nv/host/api.h"),
]
inc_dst = vendor_dir / "include"
missing = []
for src_base, rel_hdr in required_headers:
    src_file = repo_root / src_base / rel_hdr
    if not src_file.is_file():
        missing.append(str(src_file))
        continue
    out_file = inc_dst / rel_hdr
    out_file.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src_file, out_file)

if missing:
    sys.stderr.write(
        "error: missing required materialized camera/ABI header(s) for nativeview_camera_flutter "
        "(run `cargo xtask codegen abi` first):\n  " + "\n  ".join(missing) + "\n"
    )
    sys.exit(1)
PY
}

if [ "$SKIP_CODEGEN" != "true" ]; then
  echo "Materializing generated Dart bindings via cargo xtask codegen abi..."
  (cd "$REPO_ROOT" && cargo xtask codegen abi)
fi

stage_camera_flutter_darwin

echo "Starting Wave 1 pub.dev pipeline (29 packages across 5 layers, version=${VERSION}, dry_run=${DRY_RUN})"

# Layer 0 (2 pure-Dart packages with zero internal dependencies)
publish_layer 0 \
  "nativeview_host:packages/core/host-dart" \
  "nativeview_media_fit_dart:packages/modules/media-fit/dart"

# Layer 1 (16 packages: Flutter backend + 15 pure-Dart modules)
publish_layer 1 \
  "nativeview_flutter:packages/backends/flutter" \
  "nativeview_camera_dart:packages/modules/camera/dart" \
  "nativeview_charts_dart:packages/modules/charts/dart" \
  "nativeview_clipboard_dart:packages/modules/clipboard/dart" \
  "nativeview_date_text_dart:packages/modules/date-text/dart" \
  "nativeview_filesystem_dart:packages/modules/filesystem/dart" \
  "nativeview_gauge_dart:packages/modules/gauge/dart" \
  "nativeview_haptics_dart:packages/modules/haptics/dart" \
  "nativeview_image_dart:packages/modules/image/dart" \
  "nativeview_linking_dart:packages/modules/linking/dart" \
  "nativeview_progress_dart:packages/modules/progress/dart" \
  "nativeview_secure_store_dart:packages/modules/secure-store/dart" \
  "nativeview_svg_dart:packages/modules/svg/dart" \
  "nativeview_system_env_dart:packages/modules/system-env/dart" \
  "nativeview_text_input_dart:packages/modules/text-input/dart" \
  "nativeview_toggle_dart:packages/modules/toggle/dart"

# Layer 2 (1 shared Flutter test-support package depended on by Flutter module dev_dependencies)
publish_layer 2 \
  "nativeview_flutter_test_support:packages/tools/test-support/flutter"

# Layer 3 (9 Flutter module leaves)
publish_layer 3 \
  "nativeview_camera_flutter:packages/modules/camera/flutter" \
  "nativeview_charts_flutter:packages/modules/charts/flutter" \
  "nativeview_date_text_flutter:packages/modules/date-text/flutter" \
  "nativeview_gauge_flutter:packages/modules/gauge/flutter" \
  "nativeview_image_flutter:packages/modules/image/flutter" \
  "nativeview_progress_flutter:packages/modules/progress/flutter" \
  "nativeview_svg_flutter:packages/modules/svg/flutter" \
  "nativeview_text_input_flutter:packages/modules/text-input/flutter" \
  "nativeview_toggle_flutter:packages/modules/toggle/flutter"

# Layer 4 (1 Flutter umbrella pack)
publish_layer 4 \
  "nativeview_standard_flutter:packages/packs/standard-flutter"

echo "pub.dev publish pipeline complete for version ${VERSION} (dry_run=${DRY_RUN})."
