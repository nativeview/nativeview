#!/usr/bin/env bash
# Validate .pubignore hygiene and idempotently publish the 68 Wave 1 nativeview_*
# Dart/Flutter packages to pub.dev in strict 5-layer topological order via OIDC.
# Uses `flutter pub publish` for Flutter SDK packages (`sdk: flutter`) and `dart pub publish`
# for pure-Dart packages.
#
# Usage:
#   scripts/publish-pub.sh --version <X.Y.Z> [--dry-run] [--max-wait-seconds <N>] [--skip-codegen]

set -euo pipefail

VERSION=""
DRY_RUN="false"
MAX_WAIT_SECONDS=300
SKIP_CODEGEN="false"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=lib/repo-tool.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/repo-tool.sh"

usage() {
  cat <<'EOF'
Usage: scripts/publish-pub.sh --version <X.Y.Z> [options]

Options:
  --version <X.Y.Z>         Release version to verify and publish (required)
  --dry-run                 Validate manifests, .pubignore, and run dart/flutter pub publish --dry-run only
  --max-wait-seconds <N>    Max seconds to wait for pub.dev API visibility per layer (default: 300)
  --skip-codegen            Skip invoking `cargo xtask codegen abi` before publishing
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

pub_version_exists() {
  curl -fsSL "https://pub.dev/api/packages/$1" 2>/dev/null | repo_tool pub has-version "$2"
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

    repo_tool pub check-pubspec "$pkg_dir" --name "$pkg_name" --version "$VERSION"
    repo_tool pub check-pubignore "$pkg_dir"

    if [ "$DRY_RUN" != "true" ] && pub_version_exists "$pkg_name" "$VERSION"; then
      echo "  [skip] ${pkg_name}@${VERSION} already published on pub.dev."
      continue
    fi

    if [ "$DRY_RUN" != "true" ] && [ "${GITHUB_ACTIONS:-}" = "true" ] && ! pub_package_exists "$pkg_name"; then
      echo "::error::${pkg_name} does not exist on pub.dev yet; CI (OIDC) cannot create it. Publish it locally first, then transfer it to nativeview.org and enable automated publishing, and re-run." >&2
      exit 1
    fi

    local pub_tool
    pub_tool="$(repo_tool pub tool "$pkg_dir")"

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
  repo_tool pub stage-camera-vendor --repo-root "$REPO_ROOT" "$CAMERA_VENDOR_DIR"
}

if [ "$SKIP_CODEGEN" != "true" ]; then
  echo "Materializing generated Dart bindings via cargo xtask codegen abi + specs..."
  (cd "$REPO_ROOT" && cargo xtask codegen abi && cargo xtask codegen specs)
fi

stage_camera_flutter_darwin

echo "Starting Wave 1 pub.dev pipeline (68 packages across 5 layers, version=${VERSION}, dry_run=${DRY_RUN})"

# Layer 0 (the pure-Dart host runtime, without internal dependencies)
publish_layer 0 \
  "nativeview_host:packages/core/host-dart"

# Layer 1 (34 packages: Flutter backend + 33 pure-Dart modules)
publish_layer 1 \
  "nativeview_flutter:packages/backends/flutter" \
  "nativeview_glass_dart:packages/modules/glass/dart" \
  "nativeview_button_dart:packages/modules/button/dart" \
  "nativeview_canvas_dart:packages/modules/canvas/dart" \
  "nativeview_charts_dart:packages/modules/charts/dart" \
  "nativeview_checkbox_dart:packages/modules/checkbox/dart" \
  "nativeview_clipboard_dart:packages/modules/clipboard/dart" \
  "nativeview_color_picker_dart:packages/modules/color-picker/dart" \
  "nativeview_date_picker_dart:packages/modules/date-picker/dart" \
  "nativeview_date_text_dart:packages/modules/date-text/dart" \
  "nativeview_filesystem_dart:packages/modules/filesystem/dart" \
  "nativeview_gauge_dart:packages/modules/gauge/dart" \
  "nativeview_haptics_dart:packages/modules/haptics/dart" \
  "nativeview_linking_dart:packages/modules/linking/dart" \
  "nativeview_lottie_dart:packages/modules/lottie/dart" \
  "nativeview_media_fit_dart:packages/modules/media-fit/dart" \
  "nativeview_native_component_dart:packages/modules/native-component/dart" \
  "nativeview_notifications_dart:packages/modules/notifications/dart" \
  "nativeview_particles_dart:packages/modules/particles/dart" \
  "nativeview_progress_dart:packages/modules/progress/dart" \
  "nativeview_secure_store_dart:packages/modules/secure-store/dart" \
  "nativeview_segmented_control_dart:packages/modules/segmented-control/dart" \
  "nativeview_select_dart:packages/modules/select/dart" \
  "nativeview_shader_dart:packages/modules/shader/dart" \
  "nativeview_share_dart:packages/modules/share/dart" \
  "nativeview_slider_dart:packages/modules/slider/dart" \
  "nativeview_splash_dart:packages/modules/splash/dart" \
  "nativeview_stepper_dart:packages/modules/stepper/dart" \
  "nativeview_svg_dart:packages/modules/svg/dart" \
  "nativeview_system_env_dart:packages/modules/system-env/dart" \
  "nativeview_text_input_dart:packages/modules/text-input/dart" \
  "nativeview_time_picker_dart:packages/modules/time-picker/dart" \
  "nativeview_toggle_dart:packages/modules/toggle/dart" \
  "nativeview_webview_dart:packages/modules/webview/dart"

# Layer 2 (the pure-Dart modules on top of media-fit, and the test support the Flutter modules' dev_dependencies name)
publish_layer 2 \
  "nativeview_camera_dart:packages/modules/camera/dart" \
  "nativeview_image_dart:packages/modules/image/dart" \
  "nativeview_video_dart:packages/modules/video/dart" \
  "nativeview_flutter_test_support:packages/tools/test-support/flutter"

# Layer 3 (28 Flutter module leaves)
publish_layer 3 \
  "nativeview_glass_flutter:packages/modules/glass/flutter" \
  "nativeview_button_flutter:packages/modules/button/flutter" \
  "nativeview_camera_flutter:packages/modules/camera/flutter" \
  "nativeview_canvas_flutter:packages/modules/canvas/flutter" \
  "nativeview_charts_flutter:packages/modules/charts/flutter" \
  "nativeview_checkbox_flutter:packages/modules/checkbox/flutter" \
  "nativeview_clipboard_flutter:packages/modules/clipboard/flutter" \
  "nativeview_color_picker_flutter:packages/modules/color-picker/flutter" \
  "nativeview_date_picker_flutter:packages/modules/date-picker/flutter" \
  "nativeview_date_text_flutter:packages/modules/date-text/flutter" \
  "nativeview_gauge_flutter:packages/modules/gauge/flutter" \
  "nativeview_image_flutter:packages/modules/image/flutter" \
  "nativeview_lottie_flutter:packages/modules/lottie/flutter" \
  "nativeview_native_component_flutter:packages/modules/native-component/flutter" \
  "nativeview_particles_flutter:packages/modules/particles/flutter" \
  "nativeview_progress_flutter:packages/modules/progress/flutter" \
  "nativeview_segmented_control_flutter:packages/modules/segmented-control/flutter" \
  "nativeview_select_flutter:packages/modules/select/flutter" \
  "nativeview_shader_flutter:packages/modules/shader/flutter" \
  "nativeview_slider_flutter:packages/modules/slider/flutter" \
  "nativeview_splash_flutter:packages/modules/splash/flutter" \
  "nativeview_stepper_flutter:packages/modules/stepper/flutter" \
  "nativeview_svg_flutter:packages/modules/svg/flutter" \
  "nativeview_text_input_flutter:packages/modules/text-input/flutter" \
  "nativeview_time_picker_flutter:packages/modules/time-picker/flutter" \
  "nativeview_toggle_flutter:packages/modules/toggle/flutter" \
  "nativeview_video_flutter:packages/modules/video/flutter" \
  "nativeview_webview_flutter:packages/modules/webview/flutter"

# Layer 4 (1 Flutter umbrella pack)
publish_layer 4 \
  "nativeview_standard_flutter:packages/packs/standard-flutter"

echo "pub.dev publish pipeline complete for version ${VERSION} (dry_run=${DRY_RUN})."
