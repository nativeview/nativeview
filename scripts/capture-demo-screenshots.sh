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

# ---------------------------------------------------------------------------
# Declarative demo registry (extensible: add any future demo slug here)
# ---------------------------------------------------------------------------
# Each demo id maps to:
#   - cdylib build strategy (`demo_build_cdylib <demo>` -> prints built dylib path)
#   - web build & capture config (`demo_web_config <demo>`)
SUPPORTED_DEMOS="studio camera motion kitchen-sink"
DEFAULT_DEMOS="studio,camera,motion"
DEFAULT_THEMES="dark,light"

PLATFORM=""
OUT_DIR=""
DEMOS_CSV="$DEFAULT_DEMOS"
THEMES_CSV="$DEFAULT_THEMES"
WIDTH=1280
HEIGHT=800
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
    --width) WIDTH="${2:?--width requires a value}"; shift 2 ;;
    --height) HEIGHT="${2:?--height requires a value}"; shift 2 ;;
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
cleanup() {
  rm -rf "$TMP_DIR"
  for lock in ${TMP_LOCKS[@]+"${TMP_LOCKS[@]}"}; do
    rm -f "$lock"
  done
}
trap cleanup EXIT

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

log() { printf '[capture] %s\n' "$*"; }
warn() { printf '[capture] WARN: %s\n' "$*" >&2; }

ensure_abi_codegen() {
  if [ ! -f "$ROOT/packages/core/host-cxx/include/nv/generated/nv_abi.generated.h" ]; then
    log "Generating NV ABI & policy bindings (cargo xtask codegen abi)..."
    nv_cargo run --locked -q -p nativeview-xtask -- codegen abi >/dev/null
  fi
}

seed_standalone_lock() {
  local manifest_dir="$1"
  local lock_file="$manifest_dir/Cargo.lock"
  if [ ! -f "$lock_file" ] && [ -f "$ROOT/Cargo.lock" ]; then
    if ( set -C; cat "$ROOT/Cargo.lock" > "$lock_file" ) 2>/dev/null; then
      TMP_LOCKS+=("$lock_file")
    fi
  fi
}

# Validate PNG has valid header, non-zero dimensions, and real visual variance (not a blank solid frame).
verify_png_non_blank() {
  local png_path="$1"
  if [ ! -s "$png_path" ]; then
    echo "error: captured PNG is missing or empty: $png_path" >&2
    return 1
  fi
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$png_path" <<'PY'
import struct, sys, zlib
path = sys.argv[1]
data = open(path, "rb").read()
if len(data) < 64 or data[:8] != b"\x89PNG\r\n\x1a\n":
    raise SystemExit(f"invalid PNG header in {path} ({len(data)} bytes)")
w, h = struct.unpack(">II", data[16:24])
if w < 100 or h < 100:
    raise SystemExit(f"PNG dimensions too small ({w}x{h}) in {path}")
# Decompress IDAT stream and sample bytes to ensure the frame is not a single flat color.
idat = bytearray()
off = 8
while off + 8 <= len(data):
    length, ctype = struct.unpack(">I4s", data[off:off+8])
    chunk = data[off+8:off+8+length]
    if ctype == b"IDAT":
        idat.extend(chunk)
    elif ctype == b"IEND":
        break
    off += 12 + length
raw = zlib.decompress(bytes(idat))
step = max(1, len(raw) // 8192)
sample = raw[::step]
unique = len(set(sample))
if unique < 6:
    raise SystemExit(f"captured PNG appears blank/solid (only {unique} distinct byte values in sample): {path}")
print(f"  verified PNG {w}x{h} ({len(data)//1024} KiB, {unique} unique sample levels)")
PY
  fi
}

# Encode validated PNG to `<out-dir>/<demo>/<platform>-<theme>.{webp,png}`.
finalize_capture() {
  local png_path="$1"
  local demo="$2"
  local platform="$3"
  local theme="$4"

  verify_png_non_blank "$png_path"

  local dest_dir="$OUT_DIR/$demo"
  mkdir -p "$dest_dir"
  local base="$dest_dir/${platform}-${theme}"

  if [ "$FORMAT" != "png" ]; then
    if command -v cwebp >/dev/null 2>&1; then
      cwebp -quiet -q 88 "$png_path" -o "${base}.webp"
      rm -f "${base}.png"
      log "  wrote ${base}.webp ($(du -h "${base}.webp" | awk '{print $1}'))"
      return 0
    elif command -v ffmpeg >/dev/null 2>&1; then
      if ffmpeg -loglevel error -y -i "$png_path" -c:v libwebp -quality 88 "${base}.webp" 2>/dev/null; then
        rm -f "${base}.png"
        log "  wrote ${base}.webp ($(du -h "${base}.webp" | awk '{print $1}'))"
        return 0
      fi
    elif [ "$FORMAT" = "webp" ]; then
      echo "error: --format webp requested, but neither cwebp nor ffmpeg is installed" >&2
      return 1
    fi
  fi

  cp "$png_path" "${base}.png"
  rm -f "${base}.webp"
  log "  wrote ${base}.png ($(du -h "${base}.png" | awk '{print $1}'))"
}

# ---------------------------------------------------------------------------
# Demo cdylib builder (shared by skia, tui, macos, linux, windows)
# ---------------------------------------------------------------------------
BUILT_CDYLIBS=()

build_demo_cdylib() {
  local demo="$1"
  local entry key val
  for entry in ${BUILT_CDYLIBS[@]+"${BUILT_CDYLIBS[@]}"}; do
    key="${entry%%=*}"
    val="${entry#*=}"
    if [ "$key" = "$demo" ] && [ -f "$val" ]; then
      printf '%s\n' "$val"
      return 0
    fi
  done

  local dylib_path=""
  case "$demo" in
    studio)
      log "Building studio cdylib (nativeview-studio-workspace, $PROFILE)..." >&2
      nv_cargo build --locked -p nativeview-studio-workspace ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
      dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_studio_workspace.${DYLIB_EXT}"
      ;;
    kitchen-sink)
      log "Building kitchen-sink cdylib (nativeview-example-kitchen-sink, $PROFILE)..." >&2
      nv_cargo build --locked -p nativeview-example-kitchen-sink ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
      dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_example_kitchen_sink.${DYLIB_EXT}"
      ;;
    camera)
      log "Building camera demo cdylib (packages/modules/camera/example, $PROFILE)..." >&2
      seed_standalone_lock "$ROOT/packages/modules/camera/example"
      nv_cargo build --manifest-path "$ROOT/packages/modules/camera/example/Cargo.toml" \
        --lib --target-dir "$MODULE_EXAMPLES_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
      dylib_path="$MODULE_EXAMPLES_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_camera_demo.${DYLIB_EXT}"
      ;;
    motion)
      log "Building motion showcase cdylib (packages/modules/motion/example/cdylib, $PROFILE)..." >&2
      seed_standalone_lock "$ROOT/packages/modules/motion/example/cdylib"
      nv_cargo build --manifest-path "$ROOT/packages/modules/motion/example/cdylib/Cargo.toml" \
        --lib --target-dir "$MODULE_EXAMPLES_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
      dylib_path="$MODULE_EXAMPLES_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_motion_showcase_cdylib.${DYLIB_EXT}"
      ;;
    *)
      echo "error: no cdylib recipe for demo '$demo'" >&2
      return 1
      ;;
  esac

  if [ ! -f "$dylib_path" ]; then
    echo "error: expected cdylib not found at $dylib_path" >&2
    return 1
  fi
  BUILT_CDYLIBS+=("${demo}=${dylib_path}")
  printf '%s\n' "$dylib_path"
}

# ---------------------------------------------------------------------------
# Driver 1: Skia (Linux, macOS, Windows — headless CPU raster @ 2x Retina)
# ---------------------------------------------------------------------------
capture_skia() {
  log "=== Capturing platform: skia (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  ensure_abi_codegen
  nv_cargo build --locked -p nativeview-skia-shell ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local shell_bin="$CARGO_TARGET/$PROFILE_SUBDIR/nativeview-skia-shell${EXE_EXT}"

  local demo theme dylib tmp_png
  for demo in "${DEMOS[@]}"; do
    dylib="$(build_demo_cdylib "$demo")"
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/skia-${demo}-${theme}.png"
      log "  skia: capturing $demo ($theme)..."
      NV_COLOR_SCHEME="$theme" "$shell_bin" "$dylib" \
        --screenshot "$tmp_png" \
        --width "$WIDTH" \
        --height "$HEIGHT" \
        --scale "$SCALE" \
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
build_standalone_wasm_pkg() {
  local example_dir="$1"
  local lib_stem="$2"
  local pkg_dir="$example_dir/web/pkg"

  if [ -f "$pkg_dir/${lib_stem}.js" ] && [ -f "$pkg_dir/${lib_stem}_bg.wasm" ] && [ "${NV_CAPTURE_REBUILD_WASM:-0}" != "1" ]; then
    return 0
  fi
  command -v wasm-bindgen >/dev/null 2>&1 || {
    echo "error: wasm-bindgen CLI is required to build $example_dir web bundle" >&2
    return 1
  }
  log "Building WASM bundle for $example_dir..."
  seed_standalone_lock "$example_dir"
  nv_cargo build --manifest-path "$example_dir/Cargo.toml" \
    --lib --target wasm32-unknown-unknown --features web \
    --target-dir "$MODULE_EXAMPLES_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local wasm_in="$MODULE_EXAMPLES_TARGET/wasm32-unknown-unknown/$PROFILE_SUBDIR/${lib_stem}.wasm"
  mkdir -p "$pkg_dir"
  wasm-bindgen --target web --out-dir "$pkg_dir" --no-typescript "$wasm_in"
}

ensure_web_shell_bundle() {
  local slug="$1"
  if [ -f "$ROOT/hosts/web-shell/pkg/$slug/manifest.json" ]; then
    return 0
  fi
  log "Building hosts/web-shell WASM bundle '$slug'..."
  local dev_flag=()
  if [ "$PROFILE" != "release" ]; then
    dev_flag=(--dev)
  fi
  NV_SKIP_CODEGEN=1 "$ROOT/hosts/web-shell/build.sh" ${dev_flag[@]+"${dev_flag[@]}"} "$slug"
}

capture_web() {
  log "=== Capturing platform: web (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  ensure_abi_codegen
  command -v node >/dev/null 2>&1 || { echo "error: node (22+) is required for web captures" >&2; return 1; }

  local demo theme tmp_png root_dir url_path hide_sel wait_expr
  for demo in "${DEMOS[@]}"; do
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
rasterize_svg_to_png() {
  local svg_path="$1"
  local png_path="$2"
  local theme="$3"

  if command -v node >/dev/null 2>&1; then
    if node "$ROOT/scripts/capture/web-capture.mjs" \
      --mode svg \
      --input "$svg_path" \
      --theme "$theme" \
      --width "$WIDTH" \
      --height "$HEIGHT" \
      --scale "$SCALE" \
      --out "$png_path"; then
      return 0
    fi
  fi
  if command -v rsvg-convert >/dev/null 2>&1; then
    local phys_w=$((WIDTH * SCALE))
    local phys_h=$((HEIGHT * SCALE))
    rsvg-convert -w "$phys_w" -h "$phys_h" "$svg_path" -o "$png_path"
    return 0
  fi
  echo "error: need Chrome+Node or rsvg-convert to rasterize TUI SVG ($svg_path)" >&2
  return 1
}

capture_tui() {
  log "=== Capturing platform: tui (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  ensure_abi_codegen
  nv_cargo build --locked -p nativeview-tui-shell ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local shell_bin="$CARGO_TARGET/$PROFILE_SUBDIR/nativeview-tui-shell${EXE_EXT}"

  local cols="${NV_TUI_COLS:-144}"
  local rows="${NV_TUI_ROWS:-42}"
  local demo theme dylib tmp_svg tmp_png
  for demo in "${DEMOS[@]}"; do
    dylib="$(build_demo_cdylib "$demo")"
    for theme in "${THEMES[@]}"; do
      tmp_svg="$TMP_DIR/tui-${demo}-${theme}.svg"
      tmp_png="$TMP_DIR/tui-${demo}-${theme}.png"
      log "  tui: capturing $demo ($theme, ${cols}x${rows} cells)..."
      NV_COLOR_SCHEME="$theme" "$shell_bin" "$dylib" \
        --width "$cols" \
        --height "$rows" \
        --screenshot "$tmp_svg"
      rasterize_svg_to_png "$tmp_svg" "$tmp_png" "$theme"
      finalize_capture "$tmp_png" "$demo" "tui" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 4: macOS native AppKit shell (`hosts/macos-shell`)
# ---------------------------------------------------------------------------
build_macos_shell() {
  if [ -n "${NV_MACOS_SHELL_BIN:-}" ] && [ -x "$NV_MACOS_SHELL_BIN" ]; then
    printf '%s\n' "$NV_MACOS_SHELL_BIN"
    return 0
  fi
  [ "$OS_NAME" = "Darwin" ] || {
    warn "macos capture requires macOS (current OS: $OS_NAME)"
    return 1
  }
  command -v cmake >/dev/null 2>&1 || { warn "cmake is required to build hosts/macos-shell"; return 1; }
  ensure_abi_codegen
  log "Building nativeview-runtime + nv_macos_shell..." >&2
  nv_cargo build --locked -p nativeview-runtime --lib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
  local build_dir="$CARGO_TARGET/capture-hosts/macos-shell"
  local gen=()
  command -v ninja >/dev/null 2>&1 && gen=(-G Ninja)
  local build_type="Release"
  [ "$PROFILE" != "release" ] && build_type="Debug"
  cmake -S "$ROOT/hosts/macos-shell" -B "$build_dir" ${gen[@]+"${gen[@]}"} \
    -DCMAKE_BUILD_TYPE="$build_type" \
    -DNV_MODULES="camera;canvas;svg;text_input;button;checkbox;slider;select;date_picker;segmented_control;color_picker;stepper;time_picker;toggle;progress;blur;charts;gauge;image" >&2
  cmake --build "$build_dir" --target nv_macos_shell >&2
  local bin="$build_dir/nv_macos_shell"
  [ -x "$bin" ] || { echo "error: nv_macos_shell binary not found at $bin" >&2; return 1; }
  printf '%s\n' "$bin"
}

capture_macos() {
  log "=== Capturing platform: macos (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  local shell_bin
  if ! shell_bin="$(build_macos_shell)"; then
    [ "$ALLOW_MISSING" -eq 1 ] && { warn "skipping macos capture (prerequisites unavailable)"; return 0; }
    return 1
  fi

  local demo theme dylib tmp_png
  for demo in "${DEMOS[@]}"; do
    dylib="$(build_demo_cdylib "$demo")"
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/macos-${demo}-${theme}.png"
      log "  macos: capturing $demo ($theme)..."
      NV_COLOR_SCHEME="$theme" "$shell_bin" \
        --dylib "$dylib" \
        --width "$WIDTH" \
        --height "$HEIGHT" \
        --scale "$SCALE" \
        --screenshot "$tmp_png"
      finalize_capture "$tmp_png" "$demo" "macos" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 5: Linux native GTK4 shell (`hosts/gtk-shell` under xvfb-run)
# ---------------------------------------------------------------------------
build_gtk_shell() {
  if [ -n "${NV_GTK_SHELL_BIN:-}" ] && [ -x "$NV_GTK_SHELL_BIN" ]; then
    printf '%s\n' "$NV_GTK_SHELL_BIN"
    return 0
  fi
  [ "$OS_NAME" = "Linux" ] || {
    warn "linux GTK4 capture requires Linux (current OS: $OS_NAME)"
    return 1
  }
  if ! command -v cmake >/dev/null 2>&1 || ! pkg-config --exists gtk4 2>/dev/null; then
    warn "linux GTK4 capture requires cmake + gtk4 dev libraries (e.g. apt-get install libgtk-4-dev xvfb cmake ninja-build)"
    return 1
  fi
  ensure_abi_codegen
  log "Building nativeview-runtime + nv_gtk_shell..." >&2
  nv_cargo build --locked -p nativeview-runtime --lib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
  local build_dir="$CARGO_TARGET/capture-hosts/gtk-shell"
  local gen=()
  command -v ninja >/dev/null 2>&1 && gen=(-G Ninja)
  local build_type="Release"
  [ "$PROFILE" != "release" ] && build_type="Debug"
  cmake -S "$ROOT/hosts/gtk-shell" -B "$build_dir" ${gen[@]+"${gen[@]}"} \
    -DCMAKE_BUILD_TYPE="$build_type" >&2
  cmake --build "$build_dir" --target nv_gtk_shell >&2
  local bin="$build_dir/nv_gtk_shell"
  [ -x "$bin" ] || { echo "error: nv_gtk_shell binary not found at $bin" >&2; return 1; }
  printf '%s\n' "$bin"
}

capture_linux() {
  log "=== Capturing platform: linux (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  local shell_bin
  if ! shell_bin="$(build_gtk_shell)"; then
    [ "$ALLOW_MISSING" -eq 1 ] && { warn "skipping linux capture (prerequisites unavailable)"; return 0; }
    return 1
  fi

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
  for demo in "${DEMOS[@]}"; do
    dylib="$(build_demo_cdylib "$demo")"
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/linux-${demo}-${theme}.png"
      gtk_theme="Adwaita"
      [ "$theme" = "dark" ] && gtk_theme="Adwaita:dark"
      log "  linux (GTK4): capturing $demo ($theme)..."
      NV_COLOR_SCHEME="$theme" GTK_THEME="$gtk_theme" \
        ${runner[@]+"${runner[@]}"} "$shell_bin" \
        --dylib "$dylib" \
        --width "$WIDTH" \
        --height "$HEIGHT" \
        --scale "$SCALE" \
        --screenshot "$tmp_png"
      finalize_capture "$tmp_png" "$demo" "linux" "$theme"
    done
  done
}

# ---------------------------------------------------------------------------
# Driver 6: Windows native Win32/Direct2D shell (`hosts/windows-shell`)
# ---------------------------------------------------------------------------
build_windows_shell() {
  if [ -n "${NV_WINDOWS_SHELL_BIN:-}" ] && [ -x "$NV_WINDOWS_SHELL_BIN" ]; then
    printf '%s\n' "$NV_WINDOWS_SHELL_BIN"
    return 0
  fi
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*) ;;
    *) warn "windows native shell capture requires Windows (current OS: $OS_NAME)"; return 1 ;;
  esac
  command -v cmake >/dev/null 2>&1 || { warn "cmake is required to build hosts/windows-shell"; return 1; }
  ensure_abi_codegen
  log "Building nativeview-runtime + nv_windows_shell..." >&2
  nv_cargo build --locked -p nativeview-runtime --lib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"} >&2
  local build_dir="$CARGO_TARGET/capture-hosts/windows-shell"
  local build_type="Release"
  [ "$PROFILE" != "release" ] && build_type="Debug"
  cmake -S "$ROOT/hosts/windows-shell" -B "$build_dir" -DCMAKE_BUILD_TYPE="$build_type" >&2
  cmake --build "$build_dir" --config "$build_type" --target nv_windows_shell >&2
  local bin
  for bin in \
    "$build_dir/$build_type/nv_windows_shell.exe" \
    "$build_dir/nv_windows_shell.exe"; do
    if [ -x "$bin" ]; then
      printf '%s\n' "$bin"
      return 0
    fi
  done
  echo "error: nv_windows_shell.exe not found under $build_dir" >&2
  return 1
}

capture_windows() {
  log "=== Capturing platform: windows (${WIDTH}x${HEIGHT} @ ${SCALE}x) ==="
  local shell_bin
  if ! shell_bin="$(build_windows_shell)"; then
    [ "$ALLOW_MISSING" -eq 1 ] && { warn "skipping windows capture (prerequisites unavailable)"; return 0; }
    return 1
  fi

  local demo theme dylib tmp_png
  for demo in "${DEMOS[@]}"; do
    dylib="$(build_demo_cdylib "$demo")"
    for theme in "${THEMES[@]}"; do
      tmp_png="$TMP_DIR/windows-${demo}-${theme}.png"
      log "  windows: capturing $demo ($theme)..."
      NV_COLOR_SCHEME="$theme" "$shell_bin" \
        --dylib "$dylib" \
        --width "$WIDTH" \
        --height "$HEIGHT" \
        --scale "$SCALE" \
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
