#!/usr/bin/env bash
# Cross-platform real-app demo screenshot capture harness for `nativeview.org` (`PlatformShowcase --demos-dir`).
#
# Output contract:
#   <out-dir>/<demo-id>/<platform>-<theme>.webp   (quality 88 via cwebp/ffmpeg; clean .png fallback)
#
# Usage:
#   ./scripts/capture-demo-screenshots.sh \
#     --platform <skia|web|macos|linux|windows|tui|ios|android|all> \
#     --out <dir> \
#     [--demos studio,camera,motion] \
#     [--themes dark,light] \
#     [--width 1280] [--height 800] [--scale 2] \
#     [--format auto|webp|png]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# shellcheck source=scripts/lib/cargo.sh
source "$ROOT/scripts/lib/cargo.sh"
# shellcheck source=scripts/capture/lib.sh
source "$ROOT/scripts/capture/lib.sh"
# shellcheck source=scripts/capture/demos.sh
source "$ROOT/scripts/capture/demos.sh"

DEFAULT_THEMES="dark,light"

PLATFORM=""
OUT_DIR=""
DEMOS_CSV="$DEFAULT_DEMOS"
THEMES_CSV="$DEFAULT_THEMES"
WIDTH=1280
HEIGHT=800
EXPLICIT_WIDTH=0
EXPLICIT_HEIGHT=0
SCALE=2
FORMAT="auto"
ALLOW_MISSING=0
PROFILE="${NV_CAPTURE_PROFILE:-release}"

usage() {
  cat <<'EOF'
Usage:
  ./scripts/capture-demo-screenshots.sh \
    --platform <skia|web|macos|linux|windows|tui|ios|android|all> \
    --out <dir> \
    [--demos studio,camera,motion] \
    [--themes dark,light] \
    [--width 1280] [--height 800] [--scale 2] \
    [--format auto|webp|png] \
    [--profile debug|release] \
    [--allow-missing]

Environment overrides:
  NV_CAPTURE_PROFILE   Cargo profile for host/demo builds (default: release; use debug for faster local runs)
  NV_CHROME_BIN        Path to Chrome/Chromium binary for web & tui SVG rasterization
  NV_MACOS_SHELL_BIN   Prebuilt nv_macos_shell binary path
  NV_GTK_SHELL_BIN     Prebuilt nv_gtk_shell binary path
  NV_WINDOWS_SHELL_BIN Prebuilt nv_windows_shell.exe binary path
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --platform) PLATFORM="${2:?--platform requires a value}"; shift 2 ;;
    --out) OUT_DIR="${2:?--out requires a value}"; shift 2 ;;
    --demos) DEMOS_CSV="${2:?--demos requires a value}"; shift 2 ;;
    --themes) THEMES_CSV="${2:?--themes requires a value}"; shift 2 ;;
    --width) WIDTH="${2:?--width requires a value}"; EXPLICIT_WIDTH=1; shift 2 ;;
    --height) HEIGHT="${2:?--height requires a value}"; EXPLICIT_HEIGHT=1; shift 2 ;;
    --scale) SCALE="${2:?--scale requires a value}"; shift 2 ;;
    --format) FORMAT="${2:?--format requires a value}"; shift 2 ;;
    --profile) PROFILE="${2:?--profile requires a value}"; shift 2 ;;
    --allow-missing) ALLOW_MISSING=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown argument '$1'" >&2; usage >&2; exit 2 ;;
  esac
done

[ -n "$PLATFORM" ] || { echo "error: --platform is required" >&2; usage >&2; exit 2; }
[ -n "$OUT_DIR" ] || { echo "error: --out is required" >&2; usage >&2; exit 2; }

case "$FORMAT" in
  auto|webp|png) ;;
  *) echo "error: --format must be auto, webp, or png (got '$FORMAT')" >&2; exit 2 ;;
esac

IFS=',' read -r -a DEMOS <<< "$DEMOS_CSV"
IFS=',' read -r -a THEMES <<< "$THEMES_CSV"

for d in "${DEMOS[@]}"; do
  case " $SUPPORTED_DEMOS " in
    *" $d "*) ;;
    *) echo "error: unsupported demo '$d' (supported: $SUPPORTED_DEMOS)" >&2; exit 2 ;;
  esac
done
for t in "${THEMES[@]}"; do
  case "$t" in
    dark|light) ;;
    *) echo "error: unsupported theme '$t' (expected dark or light)" >&2; exit 2 ;;
  esac
done

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-demo-capture.XXXXXX")"
TMP_LOCKS=()
CLEANED_UP=0
cleanup() {
  [ "$CLEANED_UP" -eq 1 ] && return 0
  CLEANED_UP=1
  rm -rf "$TMP_DIR"
  for lock in ${TMP_LOCKS[@]+"${TMP_LOCKS[@]}"}; do
    rm -f "$lock"
  done
}
on_signal() {
  local sig="$1"
  cleanup
  trap - "$sig" EXIT
  kill -s "$sig" "$$"
}
trap cleanup EXIT
trap 'on_signal INT' INT
trap 'on_signal TERM' TERM

OS_NAME="$(uname -s)"
case "$OS_NAME" in
  Darwin) DYLIB_PREFIX="lib"; DYLIB_EXT="dylib"; EXE_EXT="" ;;
  MINGW*|MSYS*|CYGWIN*) DYLIB_PREFIX=""; DYLIB_EXT="dll"; EXE_EXT=".exe" ;;
  *) DYLIB_PREFIX="lib"; DYLIB_EXT="so"; EXE_EXT="" ;;
esac

CARGO_TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
MODULE_EXAMPLES_TARGET="$CARGO_TARGET/module-examples"
if [ "$PROFILE" = "release" ]; then
  CARGO_PROFILE_ARGS=(--release)
  PROFILE_SUBDIR="release"
else
  CARGO_PROFILE_ARGS=()
  PROFILE_SUBDIR="debug"
fi

# ---------------------------------------------------------------------------
# Driver 1: Skia (Linux, macOS, Windows — headless CPU raster @ 2x Retina)
# ---------------------------------------------------------------------------
capture_skia() {
  log "=== Capturing platform: skia (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  ensure_abi_codegen
  nv_cargo build --locked -p nativeview-skia-shell ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local shell_bin="$CARGO_TARGET/$PROFILE_SUBDIR/nativeview-skia-shell${EXE_EXT}"

  local demo theme dylib tmp_png
  local demo_args=()
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    build_demo_cdylib "$demo"
    dylib="$BUILT_DYLIB_PATH"
    demo_args=()
    [ -n "$DEMO_PROP_SLUG" ] && demo_args=(--demo "$DEMO_PROP_SLUG")
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/skia-${demo}-${theme}.png"
      log "  skia: capturing $demo ($theme, ${DEMO_WIDTH}x${DEMO_HEIGHT} @ ${SCALE}x)..."
      NV_COLOR_SCHEME="$theme" NV_DEMO="$DEMO_PROP_SLUG" "$shell_bin" "$dylib" \
        --screenshot "$tmp_png" \
        --width "$DEMO_WIDTH" \
        --height "$DEMO_HEIGHT" \
        --scale "$SCALE" \
        --theme "$theme" \
        ${demo_args[@]+"${demo_args[@]}"} \
        --backend cpu \
        --no-ws \
        --no-hud
      finalize_capture "$tmp_png" "$demo" "skia" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 2: Web (headless Chrome CDP via scripts/capture/web-capture.mjs)
# ---------------------------------------------------------------------------
capture_web() {
  log "=== Capturing platform: web (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  ensure_abi_codegen
  command -v node >/dev/null 2>&1 || { echo "error: node (22+) is required for web captures" >&2; return 1; }

  local demo theme tmp_png root_dir url_path hide_sel wait_expr
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    if [ "$DEMO_SKIP_WEB" -eq 1 ]; then
      log "  web: skipping $demo (rendered live in InteractiveStage)"
      continue
    fi
    hide_sel=""
    wait_expr=""
    case "$demo" in
      studio)
        ensure_web_shell_bundle "studio"
        root_dir="$ROOT/hosts/web-shell"
        url_path="/index.html?app=studio&reset=1"
        hide_sel=".topbar"
        wait_expr='Boolean(window.__nvController && document.querySelectorAll("#app [data-nv-node], #app [data-nv-id]").length > 10)'
        ;;
      kitchen-sink)
        ensure_web_shell_bundle "kitchen-sink"
        root_dir="$ROOT/hosts/web-shell"
        url_path="/index.html?app=kitchen-sink&reset=1"
        hide_sel=".topbar"
        wait_expr='Boolean(window.__nvController && document.querySelectorAll("#app [data-nv-node], #app [data-nv-id]").length > 10)'
        ;;
      camera)
        build_standalone_wasm_pkg "$ROOT/packages/modules/camera/example" "nativeview_camera_demo"
        root_dir="$ROOT/packages/modules/camera/example/web"
        url_path="/index.html"
        hide_sel=".bar"
        wait_expr='Boolean(window.__nvCameraDemo && document.querySelectorAll("#app *").length > 10)'
        ;;
      motion)
        build_standalone_wasm_pkg "$ROOT/packages/modules/motion/example" "nativeview_motion_showcase"
        root_dir="$ROOT/packages/modules/motion/example/web"
        url_path="/index.html"
        hide_sel="header"
        wait_expr='Boolean(window.__nvMotionHandle && document.querySelectorAll("#motion-root *").length > 10)'
        ;;
    esac

    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/web-${demo}-${theme}.png"
      log "  web: capturing $demo ($theme)..."
      local args=(
        --mode web
        --root "$root_dir"
        --url-path "$url_path"
        --theme "$theme"
        --width "$WIDTH"
        --height "$HEIGHT"
        --scale "$SCALE"
        --out "$tmp_png"
      )
      [ -n "$hide_sel" ] && args+=(--hide-selector "$hide_sel")
      [ -n "$wait_expr" ] && args+=(--wait-expr "$wait_expr")
      node "$ROOT/scripts/capture/web-capture.mjs" "${args[@]}"
      finalize_capture "$tmp_png" "$demo" "web" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 3: TUI (nativeview-tui-shell truecolor SVG -> 2x Retina PNG/WebP)
# ---------------------------------------------------------------------------
capture_tui() {
  log "=== Capturing platform: tui (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  ensure_abi_codegen
  nv_cargo build --locked -p nativeview-tui-shell ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local shell_bin="$CARGO_TARGET/$PROFILE_SUBDIR/nativeview-tui-shell${EXE_EXT}"

  local demo theme dylib tmp_svg tmp_png
  local demo_args=()
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    build_demo_cdylib "$demo"
    dylib="$BUILT_DYLIB_PATH"
    demo_args=()
    [ -n "$DEMO_PROP_SLUG" ] && demo_args=(--demo "$DEMO_PROP_SLUG")
    for theme in "${THEMES[@]}"; do
      tmp_svg="$TMP_DIR/tui-${demo}-${theme}.svg"
      tmp_png="$TMP_DIR/tui-${demo}-${theme}.png"
      log "  tui: capturing $demo ($theme, ${DEMO_TUI_COLS}x${DEMO_TUI_ROWS} cells -> ${DEMO_WIDTH}x${DEMO_HEIGHT})..."
      NV_COLOR_SCHEME="$theme" NV_DEMO="$DEMO_PROP_SLUG" "$shell_bin" "$dylib" \
        --width "$DEMO_TUI_COLS" \
        --height "$DEMO_TUI_ROWS" \
        --theme "$theme" \
        ${demo_args[@]+"${demo_args[@]}"} \
        --screenshot "$tmp_svg"
      rasterize_svg_to_png "$tmp_svg" "$tmp_png" "$theme" "$DEMO_WIDTH" "$DEMO_HEIGHT"
      finalize_capture "$tmp_png" "$demo" "tui" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 4: macOS native AppKit shell (`hosts/macos-shell`)
# ---------------------------------------------------------------------------
capture_macos() {
  log "=== Capturing platform: macos (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  if ! build_macos_shell; then
    [ "$ALLOW_MISSING" -eq 1 ] && { warn "skipping macos capture (prerequisites unavailable)"; return 0; }
    return 1
  fi
  local shell_bin="$BUILT_SHELL_BIN"

  local demo theme dylib tmp_png
  local demo_args=()
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    build_demo_cdylib "$demo"
    dylib="$BUILT_DYLIB_PATH"
    demo_args=()
    [ -n "$DEMO_PROP_SLUG" ] && demo_args=(--demo "$DEMO_PROP_SLUG")
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/macos-${demo}-${theme}.png"
      log "  macos: capturing $demo ($theme, ${DEMO_WIDTH}x${DEMO_HEIGHT} @ ${SCALE}x)..."
      NV_COLOR_SCHEME="$theme" NV_DEMO="$DEMO_PROP_SLUG" "$shell_bin" \
        --dylib "$dylib" \
        --width "$DEMO_WIDTH" \
        --height "$DEMO_HEIGHT" \
        --scale "$SCALE" \
        --theme "$theme" \
        ${demo_args[@]+"${demo_args[@]}"} \
        --screenshot "$tmp_png"
      finalize_capture "$tmp_png" "$demo" "macos" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 5: Linux native GTK4 shell (`hosts/gtk-shell` under xvfb-run)
# ---------------------------------------------------------------------------
capture_linux() {
  log "=== Capturing platform: linux (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  if ! build_gtk_shell; then
    [ "$ALLOW_MISSING" -eq 1 ] && { warn "skipping linux capture (prerequisites unavailable)"; return 0; }
    return 1
  fi
  local shell_bin="$BUILT_SHELL_BIN"

  local runner=()
  if [ -z "${DISPLAY:-}" ]; then
    if command -v xvfb-run >/dev/null 2>&1; then
      runner=(xvfb-run -a -s "-screen 0 $((WIDTH * SCALE))x$((HEIGHT * SCALE))x24")
    else
      warn "DISPLAY is unset and xvfb-run is missing; install xvfb for headless Linux GTK4 capture"
      [ "$ALLOW_MISSING" -eq 1 ] && return 0
      return 1
    fi
  fi

  local demo theme dylib tmp_png gtk_theme
  local demo_args=()
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    build_demo_cdylib "$demo"
    dylib="$BUILT_DYLIB_PATH"
    demo_args=()
    [ -n "$DEMO_PROP_SLUG" ] && demo_args=(--demo "$DEMO_PROP_SLUG")
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/linux-${demo}-${theme}.png"
      gtk_theme="Adwaita"
      [ "$theme" = "dark" ] && gtk_theme="Adwaita:dark"
      log "  linux (GTK4): capturing $demo ($theme, ${DEMO_WIDTH}x${DEMO_HEIGHT} @ ${SCALE}x)..."
      NV_COLOR_SCHEME="$theme" NV_DEMO="$DEMO_PROP_SLUG" GTK_THEME="$gtk_theme" \
        ${runner[@]+"${runner[@]}"} "$shell_bin" \
        --dylib "$dylib" \
        --width "$DEMO_WIDTH" \
        --height "$DEMO_HEIGHT" \
        --scale "$SCALE" \
        --theme "$theme" \
        ${demo_args[@]+"${demo_args[@]}"} \
        --screenshot "$tmp_png"
      finalize_capture "$tmp_png" "$demo" "linux" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 6: Windows native Win32/Direct2D shell (`hosts/windows-shell`)
# ---------------------------------------------------------------------------
capture_windows() {
  log "=== Capturing platform: windows (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  if ! build_windows_shell; then
    [ "$ALLOW_MISSING" -eq 1 ] && { warn "skipping windows capture (prerequisites unavailable)"; return 0; }
    return 1
  fi
  local shell_bin="$BUILT_SHELL_BIN"

  local demo theme dylib tmp_png
  local demo_args=()
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    build_demo_cdylib "$demo"
    dylib="$BUILT_DYLIB_PATH"
    demo_args=()
    [ -n "$DEMO_PROP_SLUG" ] && demo_args=(--demo "$DEMO_PROP_SLUG")
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/windows-${demo}-${theme}.png"
      log "  windows: capturing $demo ($theme, ${DEMO_WIDTH}x${DEMO_HEIGHT} @ ${SCALE}x)..."
      NV_COLOR_SCHEME="$theme" NV_DEMO="$DEMO_PROP_SLUG" "$shell_bin" \
        --dylib "$dylib" \
        --width "$DEMO_WIDTH" \
        --height "$DEMO_HEIGHT" \
        --scale "$SCALE" \
        --theme "$theme" \
        ${demo_args[@]+"${demo_args[@]}"} \
        --screenshot "$tmp_png"
      finalize_capture "$tmp_png" "$demo" "windows" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 7: iOS Simulator hook (macOS + Xcode Simulator)
# ---------------------------------------------------------------------------
capture_ios() {
  log "=== Capturing platform: ios ==="
  if [ "$OS_NAME" != "Darwin" ] || ! command -v xcrun >/dev/null 2>&1; then
    warn "ios capture requires macOS with Xcode command-line tools (xcrun simctl)"
    [ "$ALLOW_MISSING" -eq 1 ] && return 0
    return 1
  fi
  local udid="${NV_IOS_SIM_UDID:-}"
  if [ -z "$udid" ]; then
    udid="$(xcrun simctl list devices booted -j 2>/dev/null | python3 -c '
import json, sys
d = json.load(sys.stdin).get("devices", {})
for rt, devs in d.items():
    for dev in devs:
        if dev.get("state") == "Booted" and dev.get("isAvailable", True):
            print(dev["udid"]); sys.exit(0)
' || true)"
  fi
  if [ -z "$udid" ]; then
    warn "No booted iOS Simulator found. Boot one (or set NV_IOS_SIM_UDID) and re-run with --platform ios."
    [ "$ALLOW_MISSING" -eq 1 ] && return 0
    return 1
  fi

  local demo theme tmp_png app_bundle bundle_id
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    if [ "$DEMO_SKIP_MOBILE" -eq 1 ]; then
      log "  ios: skipping $demo (desktop/stage cdylib only)"
      continue
    fi
    case "$demo" in
      studio)
        app_bundle="${NV_IOS_STUDIO_APP:-}"
        bundle_id="${NV_IOS_STUDIO_BUNDLE_ID:-io.github.nativeview.studio}"
        ;;
      camera)
        app_bundle="${NV_IOS_CAMERA_APP:-}"
        bundle_id="${NV_IOS_CAMERA_BUNDLE_ID:-io.github.nativeview.camera.demo}"
        ;;
      motion)
        app_bundle="${NV_IOS_MOTION_APP:-}"
        bundle_id="${NV_IOS_MOTION_BUNDLE_ID:-io.github.nativeview.motion.showcase}"
        ;;
      kitchen-sink)
        app_bundle="${NV_IOS_KITCHEN_SINK_APP:-}"
        bundle_id="${NV_IOS_KITCHEN_SINK_BUNDLE_ID:-io.github.nativeview.kitchensink}"
        ;;
    esac
    if [ -n "$app_bundle" ] && [ -d "$app_bundle" ]; then
      xcrun simctl install "$udid" "$app_bundle"
    fi
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/ios-${demo}-${theme}.png"
      log "  ios ($udid): capturing $demo ($theme)..."
      xcrun simctl ui "$udid" appearance "$theme"
      xcrun simctl terminate "$udid" "$bundle_id" 2>/dev/null || true
      xcrun simctl launch "$udid" "$bundle_id" >/dev/null
      sleep 2
      xcrun simctl io "$udid" screenshot "$tmp_png" >/dev/null
      finalize_capture "$tmp_png" "$demo" "ios" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 8: Android Emulator hook (`adb`)
# ---------------------------------------------------------------------------
capture_android() {
  log "=== Capturing platform: android ==="
  if ! command -v adb >/dev/null 2>&1; then
    warn "android capture requires adb on PATH and a running Android Emulator/device"
    [ "$ALLOW_MISSING" -eq 1 ] && return 0
    return 1
  fi
  local serial="${ANDROID_SERIAL:-}"
  if [ -z "$serial" ]; then
    serial="$(adb devices | awk 'NR>1 && $2=="device"{print $1; exit}')"
  fi
  if [ -z "$serial" ]; then
    warn "No connected Android Emulator/device found. Start an emulator (or set ANDROID_SERIAL) and re-run."
    [ "$ALLOW_MISSING" -eq 1 ] && return 0
    return 1
  fi

  local demo theme tmp_png apk_path pkg_activity night_val
  for demo in "${DEMOS[@]}"; do
    resolve_demo_spec "$demo"
    if [ "$DEMO_SKIP_MOBILE" -eq 1 ]; then
      log "  android: skipping $demo (desktop/stage cdylib only)"
      continue
    fi
    case "$demo" in
      studio)
        apk_path="${NV_ANDROID_STUDIO_APK:-}"
        pkg_activity="${NV_ANDROID_STUDIO_ACTIVITY:-io.github.nativeview.studio/.MainActivity}"
        ;;
      camera)
        apk_path="${NV_ANDROID_CAMERA_APK:-}"
        pkg_activity="${NV_ANDROID_CAMERA_ACTIVITY:-io.github.nativeview.camera.demo/.MainActivity}"
        ;;
      motion)
        apk_path="${NV_ANDROID_MOTION_APK:-}"
        pkg_activity="${NV_ANDROID_MOTION_ACTIVITY:-io.github.nativeview.motion.showcase/.MainActivity}"
        ;;
      kitchen-sink)
        apk_path="${NV_ANDROID_KITCHEN_SINK_APK:-}"
        pkg_activity="${NV_ANDROID_KITCHEN_SINK_ACTIVITY:-io.github.nativeview.kitchensink/.MainActivity}"
        ;;
    esac
    if [ -n "$apk_path" ] && [ -f "$apk_path" ]; then
      adb -s "$serial" install -r "$apk_path" >/dev/null
    fi
    local pkg="${pkg_activity%%/*}"
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/android-${demo}-${theme}.png"
      night_val="no"
      [ "$theme" = "dark" ] && night_val="yes"
      log "  android ($serial): capturing $demo ($theme)..."
      adb -s "$serial" shell "cmd uimode night $night_val" >/dev/null
      adb -s "$serial" shell "am force-stop $pkg" >/dev/null 2>&1 || true
      adb -s "$serial" shell "am start -n $pkg_activity" >/dev/null
      sleep 2
      adb -s "$serial" exec-out screencap -p > "$tmp_png"
      finalize_capture "$tmp_png" "$demo" "android" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Dispatch
# ---------------------------------------------------------------------------
case "$PLATFORM" in
  skia) capture_skia ;;
  web) capture_web ;;
  tui) capture_tui ;;
  macos) capture_macos ;;
  linux) capture_linux ;;
  windows) capture_windows ;;
  ios) capture_ios ;;
  android) capture_android ;;
  all)
    ALLOW_MISSING=1
    capture_skia
    capture_web
    capture_tui
    case "$OS_NAME" in
      Darwin) capture_macos ;;
      Linux) capture_linux ;;
      MINGW*|MSYS*|CYGWIN*) capture_windows ;;
    esac
    ;;
  *)
    echo "error: unknown --platform '$PLATFORM' (expected: skia|web|macos|linux|windows|tui|ios|android|all)" >&2
    exit 2
    ;;
esac

log "Done! Output written to $OUT_DIR"
