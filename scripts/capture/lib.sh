# shellcheck shell=bash
# Shared helpers for `scripts/capture-demo-screenshots.sh`:
#   - logging, ABI codegen & standalone Cargo.lock seeding
#   - PNG scanline-unfiltered blank-frame verification (Node.js primary + Python3 fallback)
#   - WebP/PNG encoding with strict `--format webp` enforcement
#   - shared demo cdylib / WASM / native host shell builders (parent-shell state, no subshells)

CAPTURE_SHELL_MODULES="camera;canvas;svg;text_input;button;checkbox;slider;select;date_picker;segmented_control;color_picker;stepper;time_picker;toggle;progress;blur;charts;gauge;image"

BUILT_CDYLIBS=()
BUILT_DYLIB_PATH=""
BUILT_SHELL_BIN=""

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

# Validate PNG has valid header, non-zero dimensions, and real unfiltered pixel variance
# (properly reconstructs None/Sub/Up/Average/Paeth PNG scanline filters).
verify_png_non_blank() {
  local png_path="$1"
  if [ ! -s "$png_path" ]; then
    echo "error: captured PNG is missing or empty: $png_path" >&2
    return 1
  fi
  if command -v node >/dev/null 2>&1; then
    node - "$png_path" <<'JS'
const fs = require("node:fs");
const zlib = require("node:zlib");

const path = process.argv[2];
const data = fs.readFileSync(path);
const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
if (data.length < 64 || !data.subarray(0, 8).equals(sig)) {
  console.error(`invalid PNG header in ${path} (${data.length} bytes)`);
  process.exit(1);
}

let w = 0, h = 0, bitDepth = 0, colorType = 0, interlace = 0;
let sawIhdr = false;
const idatChunks = [];
let off = 8;
while (off + 12 <= data.length) {
  const len = data.readUInt32BE(off);
  const type = data.toString("ascii", off + 4, off + 8);
  const end = off + 8 + len;
  if (end + 4 > data.length) {
    console.error(`truncated PNG chunk '${type}' in ${path}`);
    process.exit(1);
  }
  if (type === "IHDR" && len >= 13) {
    w = data.readUInt32BE(off + 8);
    h = data.readUInt32BE(off + 12);
    bitDepth = data[off + 16];
    colorType = data[off + 17];
    interlace = data[off + 20];
    sawIhdr = true;
  } else if (type === "IDAT") {
    idatChunks.push(data.subarray(off + 8, end));
  } else if (type === "IEND") {
    break;
  }
  off = end + 4;
}
if (!sawIhdr || w < 100 || h < 100) {
  console.error(`PNG dimensions too small (${w}x${h}) in ${path}`);
  process.exit(1);
}

const channelsMap = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
const channels = channelsMap[colorType];
if (!channels || bitDepth === 0) {
  console.error(`unsupported PNG colorType=${colorType} bitDepth=${bitDepth} in ${path}`);
  process.exit(1);
}
const bpp = Math.max(1, Math.floor((channels * bitDepth + 7) / 8));
const raw = zlib.inflateSync(Buffer.concat(idatChunks));
const seen = new Set();

function unfilterPass(pw, ph, startOff) {
  const stride = Math.floor((pw * channels * bitDepth + 7) / 8);
  const needed = startOff + ph * (1 + stride);
  if (raw.length < needed) {
    console.error(`truncated PNG IDAT stream in ${path} (have ${raw.length}, need ${needed})`);
    process.exit(1);
  }
  let prev = new Uint8Array(stride);
  let cur = new Uint8Array(stride);
  const colStep = Math.max(1, Math.floor(pw / 128));
  let pos = startOff;
  for (let y = 0; y < ph; y++) {
    const ftype = raw[pos++];
    if (ftype === 0) {
      cur.set(raw.subarray(pos, pos + stride));
    } else if (ftype === 1) {
      for (let i = 0; i < stride; i++) {
        cur[i] = (raw[pos + i] + (i >= bpp ? cur[i - bpp] : 0)) & 0xff;
      }
    } else if (ftype === 2) {
      for (let i = 0; i < stride; i++) {
        cur[i] = (raw[pos + i] + prev[i]) & 0xff;
      }
    } else if (ftype === 3) {
      for (let i = 0; i < stride; i++) {
        const a = i >= bpp ? cur[i - bpp] : 0;
        cur[i] = (raw[pos + i] + ((a + prev[i]) >> 1)) & 0xff;
      }
    } else if (ftype === 4) {
      for (let i = 0; i < stride; i++) {
        const a = i >= bpp ? cur[i - bpp] : 0;
        const b = prev[i];
        const c = i >= bpp ? prev[i - bpp] : 0;
        const p = a + b - c;
        const pa = p >= a ? p - a : a - p;
        const pb = p >= b ? p - b : b - p;
        const pc = p >= c ? p - c : c - p;
        const pr = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
        cur[i] = (raw[pos + i] + pr) & 0xff;
      }
    } else {
      console.error(`invalid PNG filter type ${ftype} at row ${y} in ${path}`);
      process.exit(1);
    }
    pos += stride;

    if (seen.size < 32) {
      for (let x = 0; x < pw; x += colStep) {
        if (bitDepth === 8) {
          const idx = x * bpp;
          let key = 0;
          for (let k = 0; k < bpp; k++) key = (key * 256) + cur[idx + k];
          seen.add(key);
        } else if (bitDepth === 16) {
          const idx = x * bpp;
          let key = 0;
          for (let k = 0; k < bpp; k += 2) key = (key * 256) + cur[idx + k];
          seen.add(key);
        } else {
          const byteIdx = Math.floor((x * channels * bitDepth) / 8);
          seen.add(cur[byteIdx]);
        }
        if (seen.size >= 32) break;
      }
    }
    const tmp = prev; prev = cur; cur = tmp;
  }
  return pos;
}

if (interlace === 0) {
  unfilterPass(w, h, 0);
} else if (interlace === 1) {
  const adam7 = [[0,0,8,8],[4,0,8,8],[0,4,4,8],[2,0,4,4],[0,2,2,4],[1,0,2,2],[0,1,1,2]];
  let pos = 0;
  for (const [x0, y0, dx, dy] of adam7) {
    const pw = Math.floor((w - x0 + dx - 1) / dx);
    const ph = Math.floor((h - y0 + dy - 1) / dy);
    if (pw > 0 && ph > 0) pos = unfilterPass(pw, ph, pos);
  }
} else {
  console.error(`unsupported PNG interlace=${interlace} in ${path}`);
  process.exit(1);
}

if (seen.size < 6) {
  console.error(`captured PNG appears blank/solid (only ${seen.size} distinct unfiltered pixels): ${path}`);
  process.exit(1);
}
console.log(`  verified PNG ${w}x${h} (${Math.floor(data.length / 1024)} KiB, ${seen.size}+ unique pixels)`);
JS
  elif command -v python3 >/dev/null 2>&1; then
    python3 - "$png_path" <<'PY'
import struct, sys, zlib

path = sys.argv[1]
data = open(path, "rb").read()
if len(data) < 64 or data[:8] != b"\x89PNG\r\n\x1a\n":
    raise SystemExit(f"invalid PNG header in {path} ({len(data)} bytes)")

w = h = bit_depth = color_type = interlace = 0
saw_ihdr = False
idat = bytearray()
off = 8
while off + 12 <= len(data):
    length, ctype = struct.unpack(">I4s", data[off:off+8])
    end = off + 8 + length
    if end + 4 > len(data):
        raise SystemExit(f"truncated PNG chunk {ctype!r} in {path}")
    if ctype == b"IHDR" and length >= 13:
        w, h, bit_depth, color_type, _comp, _flt, interlace = struct.unpack(">IIBBBBB", data[off+8:off+21])
        saw_ihdr = True
    elif ctype == b"IDAT":
        idat.extend(data[off+8:end])
    elif ctype == b"IEND":
        break
    off = end + 4

if not saw_ihdr or w < 100 or h < 100:
    raise SystemExit(f"PNG dimensions too small ({w}x{h}) in {path}")

channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(color_type)
if not channels or bit_depth == 0:
    raise SystemExit(f"unsupported PNG color_type={color_type} bit_depth={bit_depth} in {path}")

bpp = max(1, (channels * bit_depth + 7) // 8)
raw = zlib.decompress(bytes(idat))
seen = set()

def unfilter_pass(pw, ph, start_off):
    stride = (pw * channels * bit_depth + 7) // 8
    needed = start_off + ph * (1 + stride)
    if len(raw) < needed:
        raise SystemExit(f"truncated PNG IDAT stream in {path}")
    prev = bytearray(stride)
    cur = bytearray(stride)
    col_step = max(1, pw // 128)
    pos = start_off
    for y in range(ph):
        ftype = raw[pos]
        pos += 1
        row_end = pos + stride
        if ftype == 0:
            cur[:] = raw[pos:row_end]
        elif ftype == 1:
            for i in range(stride):
                a = cur[i - bpp] if i >= bpp else 0
                cur[i] = (raw[pos + i] + a) & 0xFF
        elif ftype == 2:
            for i in range(stride):
                cur[i] = (raw[pos + i] + prev[i]) & 0xFF
        elif ftype == 3:
            for i in range(stride):
                a = cur[i - bpp] if i >= bpp else 0
                cur[i] = (raw[pos + i] + ((a + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:
            for i in range(stride):
                a = cur[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                cur[i] = (raw[pos + i] + pr) & 0xFF
        else:
            raise SystemExit(f"invalid PNG filter type {ftype} at row {y} in {path}")
        pos = row_end

        for x in range(0, pw, col_step):
            if bit_depth >= 8:
                idx = x * bpp
                seen.add(bytes(cur[idx:idx + bpp]))
            else:
                seen.add(cur[(x * channels * bit_depth) // 8])
            if len(seen) >= 16:
                return needed
        prev, cur = cur, prev
    return pos

if interlace == 0:
    unfilter_pass(w, h, 0)
elif interlace == 1:
    pos = 0
    for x0, y0, dx, dy in ((0,0,8,8),(4,0,8,8),(0,4,4,8),(2,0,4,4),(0,2,2,4),(1,0,2,2),(0,1,1,2)):
        pw = (w - x0 + dx - 1) // dx
        ph = (h - y0 + dy - 1) // dy
        if pw > 0 and ph > 0:
            pos = unfilter_pass(pw, ph, pos)
            if len(seen) >= 16:
                break
else:
    raise SystemExit(f"unsupported PNG interlace={interlace} in {path}")

if len(seen) < 6:
    raise SystemExit(f"captured PNG appears blank/solid (only {len(seen)} distinct unfiltered pixels): {path}")
print(f"  verified PNG {w}x{h} ({len(data)//1024} KiB, {len(seen)}+ unique pixels)")
PY
  else
    echo "error: need node or python3 to verify captured PNG ($png_path)" >&2
    return 1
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
      if cwebp -quiet -q 88 "$png_path" -o "${base}.webp"; then
        rm -f "${base}.png"
        log "  wrote ${base}.webp ($(du -h "${base}.webp" | awk '{print $1}'))"
        return 0
      fi
    fi
    if command -v ffmpeg >/dev/null 2>&1; then
      if ffmpeg -loglevel error -y -i "$png_path" -c:v libwebp -quality 88 "${base}.webp" 2>/dev/null; then
        rm -f "${base}.png"
        log "  wrote ${base}.webp ($(du -h "${base}.webp" | awk '{print $1}'))"
        return 0
      fi
    fi
    if [ "$FORMAT" = "webp" ]; then
      echo "error: --format webp requested, but neither cwebp nor ffmpeg (with libwebp) succeeded" >&2
      return 1
    fi
  fi

  cp "$png_path" "${base}.png"
  rm -f "${base}.webp"
  log "  wrote ${base}.png ($(du -h "${base}.png" | awk '{print $1}'))"
}

# ---------------------------------------------------------------------------
# Demo cdylib builder (runs in parent shell; returns path via BUILT_DYLIB_PATH)
# ---------------------------------------------------------------------------
build_demo_cdylib() {
  local demo="$1"
  BUILT_DYLIB_PATH=""
  local entry key val
  for entry in ${BUILT_CDYLIBS[@]+"${BUILT_CDYLIBS[@]}"}; do
    key="${entry%%=*}"
    val="${entry#*=}"
    if [ "$key" = "$demo" ] && [ -f "$val" ]; then
      BUILT_DYLIB_PATH="$val"
      return 0
    fi
  done

  local dylib_path=""
  case "$demo" in
    studio)
      log "Building studio cdylib (nativeview-studio-workspace, $PROFILE)..."
      nv_cargo build --locked -p nativeview-studio-workspace ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
      dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_studio_workspace.${DYLIB_EXT}"
      ;;
    kitchen-sink)
      log "Building kitchen-sink cdylib (nativeview-example-kitchen-sink, $PROFILE)..."
      nv_cargo build --locked -p nativeview-example-kitchen-sink ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
      dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_example_kitchen_sink.${DYLIB_EXT}"
      ;;
    camera)
      log "Building camera demo cdylib (packages/modules/camera/example, $PROFILE)..."
      seed_standalone_lock "$ROOT/packages/modules/camera/example"
      nv_cargo build --manifest-path "$ROOT/packages/modules/camera/example/Cargo.toml" \
        --lib --target-dir "$MODULE_EXAMPLES_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
      dylib_path="$MODULE_EXAMPLES_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_camera_demo.${DYLIB_EXT}"
      ;;
    motion)
      log "Building motion showcase cdylib (packages/modules/motion/example/cdylib, $PROFILE)..."
      seed_standalone_lock "$ROOT/packages/modules/motion/example/cdylib"
      nv_cargo build --manifest-path "$ROOT/packages/modules/motion/example/cdylib/Cargo.toml" \
        --lib --target-dir "$MODULE_EXAMPLES_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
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
  # shellcheck disable=SC2034
  BUILT_DYLIB_PATH="$dylib_path"
}

# ---------------------------------------------------------------------------
# Web WASM & SVG rasterization helpers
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

# ---------------------------------------------------------------------------
# Native desktop shell builders (return path via BUILT_SHELL_BIN)
# ---------------------------------------------------------------------------
build_macos_shell() {
  BUILT_SHELL_BIN=""
  if [ -n "${NV_MACOS_SHELL_BIN:-}" ] && [ -x "$NV_MACOS_SHELL_BIN" ]; then
    BUILT_SHELL_BIN="$NV_MACOS_SHELL_BIN"
    return 0
  fi
  [ "$OS_NAME" = "Darwin" ] || {
    warn "macos capture requires macOS (current OS: $OS_NAME)"
    return 1
  }
  command -v cmake >/dev/null 2>&1 || { warn "cmake is required to build hosts/macos-shell"; return 1; }
  ensure_abi_codegen
  log "Building nativeview-runtime + nv_macos_shell..."
  nv_cargo build --locked -p nativeview-runtime --lib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local build_dir="$CARGO_TARGET/capture-hosts/macos-shell"
  local gen=()
  command -v ninja >/dev/null 2>&1 && gen=(-G Ninja)
  local build_type="Release"
  [ "$PROFILE" != "release" ] && build_type="Debug"
  cmake -S "$ROOT/hosts/macos-shell" -B "$build_dir" ${gen[@]+"${gen[@]}"} \
    -DCMAKE_BUILD_TYPE="$build_type" \
    -DNV_SKIP_CODEGEN=ON \
    -DNV_MODULES="$CAPTURE_SHELL_MODULES"
  cmake --build "$build_dir" --target nv_macos_shell
  local bin="$build_dir/nv_macos_shell"
  [ -x "$bin" ] || { echo "error: nv_macos_shell binary not found at $bin" >&2; return 1; }
  BUILT_SHELL_BIN="$bin"
}

build_gtk_shell() {
  BUILT_SHELL_BIN=""
  if [ -n "${NV_GTK_SHELL_BIN:-}" ] && [ -x "$NV_GTK_SHELL_BIN" ]; then
    BUILT_SHELL_BIN="$NV_GTK_SHELL_BIN"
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
  log "Building nativeview-runtime + nv_gtk_shell..."
  nv_cargo build --locked -p nativeview-runtime --lib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local build_dir="$CARGO_TARGET/capture-hosts/gtk-shell"
  local gen=()
  command -v ninja >/dev/null 2>&1 && gen=(-G Ninja)
  local build_type="Release"
  [ "$PROFILE" != "release" ] && build_type="Debug"
  cmake -S "$ROOT/hosts/gtk-shell" -B "$build_dir" ${gen[@]+"${gen[@]}"} \
    -DCMAKE_BUILD_TYPE="$build_type" \
    -DNV_SKIP_CODEGEN=ON \
    -DNV_MODULES="$CAPTURE_SHELL_MODULES"
  cmake --build "$build_dir" --target nv_gtk_shell
  local bin="$build_dir/nv_gtk_shell"
  [ -x "$bin" ] || { echo "error: nv_gtk_shell binary not found at $bin" >&2; return 1; }
  BUILT_SHELL_BIN="$bin"
}

build_windows_shell() {
  BUILT_SHELL_BIN=""
  if [ -n "${NV_WINDOWS_SHELL_BIN:-}" ] && [ -x "$NV_WINDOWS_SHELL_BIN" ]; then
    BUILT_SHELL_BIN="$NV_WINDOWS_SHELL_BIN"
    return 0
  fi
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*) ;;
    *) warn "windows native shell capture requires Windows (current OS: $OS_NAME)"; return 1 ;;
  esac
  command -v cmake >/dev/null 2>&1 || { warn "cmake is required to build hosts/windows-shell"; return 1; }
  ensure_abi_codegen
  log "Building nativeview-runtime + nv_windows_shell..."
  nv_cargo build --locked -p nativeview-runtime --lib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local build_dir="$CARGO_TARGET/capture-hosts/windows-shell"
  local build_type="Release"
  [ "$PROFILE" != "release" ] && build_type="Debug"
  cmake -S "$ROOT/hosts/windows-shell" -B "$build_dir" \
    -DCMAKE_BUILD_TYPE="$build_type" \
    -DNV_SKIP_CODEGEN=ON \
    -DNV_MODULES="$CAPTURE_SHELL_MODULES"
  cmake --build "$build_dir" --config "$build_type" --target nv_windows_shell
  local bin
  for bin in \
    "$build_dir/$build_type/nv_windows_shell.exe" \
    "$build_dir/nv_windows_shell.exe"; do
    if [ -x "$bin" ]; then
      # shellcheck disable=SC2034
      BUILT_SHELL_BIN="$bin"
      return 0
    fi
  done
  echo "error: nv_windows_shell.exe not found under $build_dir" >&2
  return 1
}
