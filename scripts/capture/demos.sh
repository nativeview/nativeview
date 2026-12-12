# shellcheck shell=bash
# Demo registry, Kitchen Sink v2 section resolution, docs stage capture specs, and generic
# `packages/modules/<cap>/example/` auto-discovery for `scripts/capture-demo-screenshots.sh`.
#
# All resolution functions run in the parent shell (no subshells) so build caches
# (`BUILT_CDYLIBS`, `BUILT_BINS`, `TMP_LOCKS`) persist across demos and themes.

KITCHEN_SINK_SECTIONS="overview forms selection overlays layout markdown virtualization drag-drop vector"
KITCHEN_SINK_EXPLICIT_SECTIONS="overview forms selection overlays layout motion markdown virtualization drag-drop vector"

BUILT_BINS=()
BUILT_BIN_PATH=""

# Populated by `resolve_demo_spec`:
DEMO_ID=""
DEMO_KIND=""             # core | ks-section | docs-stage | module-cdylib | module-skia-bin
DEMO_KS_SECTION=""       # Kitchen Sink v2 section slug when DEMO_KIND=ks-section
DEMO_STAGE_SLUG=""       # StageCaptureApp demo slug (`camera` | `motion`) when DEMO_KIND=docs-stage
DEMO_EXAMPLE_DIR=""      # packages/modules/<cap>/example when DEMO_KIND=module-*
DEMO_CDYLIB_MANIFEST=""  # Cargo.toml for cdylib build when DEMO_KIND=module-cdylib
DEMO_CDYLIB_STEM=""      # lib stem for cdylib when DEMO_KIND=module-cdylib
DEMO_BIN_NAME=""         # [[bin]] name for standalone Skia --screenshot binary
DEMO_HAS_WEB=0           # 1 when packages/modules/<cap>/example/web/index.html + web feature exist
DEMO_WEB_LIB_STEM=""     # [lib] name for wasm-bindgen pkg
DEMO_WIDTH=""            # Resolved logical capture width
DEMO_HEIGHT=""           # Resolved logical capture height
DEMO_TUI_COLS=""         # Resolved TUI cell columns
DEMO_TUI_ROWS=""         # Resolved TUI cell rows
DEMO_SKIP_WEB=0          # 1 when Live interactive stage already covers Web

# Parse `[lib] name = "..."` (falling back to `[package] name` with `-` -> `_`).
parse_cargo_lib_stem() {
  local manifest="$1"
  awk -F'"' '
    /^\[lib\]/ { sec="lib"; next }
    /^\[package\]/ { sec="pkg"; next }
    /^\[/ { sec=""; next }
    sec=="lib" && /^name[[:space:]]*=/ { lib=$2 }
    sec=="pkg" && /^name[[:space:]]*=/ { pkg=$2 }
    END {
      if (lib != "") print lib;
      else if (pkg != "") { gsub(/-/, "_", pkg); print pkg; }
    }
  ' "$manifest"
}

# Parse first `[[bin]] name = "..."` from a Cargo.toml.
parse_cargo_bin_name() {
  local manifest="$1"
  awk -F'"' '
    /^\[\[bin\]\]/ { in_bin=1; next }
    /^\[/ { in_bin=0; next }
    in_bin && /^name[[:space:]]*=/ { print $2; exit }
  ' "$manifest"
}

# Returns 0 if a Cargo.toml `[lib]` declares `cdylib` in `crate-type`.
cargo_has_cdylib_crate_type() {
  local manifest="$1"
  awk '
    /^\[lib\]/ { in_lib=1; next }
    /^\[/ { in_lib=0; next }
    in_lib && /^crate-type/ && /"cdylib"/ { found=1; exit }
    END { exit(found ? 0 : 1) }
  ' "$manifest"
}

# Returns 0 if a Cargo.toml defines a `[features]` `web = [...]` entry.
cargo_has_web_feature() {
  local manifest="$1"
  awk '
    /^\[features\]/ { in_feat=1; next }
    /^\[/ { in_feat=0; next }
    in_feat && /^web[[:space:]]*=/ { found=1; exit }
    END { exit(found ? 0 : 1) }
  ' "$manifest"
}

# Resolve any demo slug into parent-shell `DEMO_*` descriptors.
# Supports:
#   - Core workspace apps: `studio`, `kitchen-sink`
#   - Docs interactive stages: `stage-camera`, `stage-motion` (420x520 @ 2x via stage-cdylib)
#   - Kitchen Sink v2 sections: `kitchen-sink:<section>` or direct section slugs
#     (`forms`, `selection`, `overlays`, `layout`, `markdown`, `virtualization`, `drag-drop`, `vector`, `overview`)
#   - Auto-discovered `packages/modules/<cap>/example/` apps (cdylib `export_nv_app!`,
#     standalone Skia `[[bin]] --screenshot`, and/or `web/index.html` WASM)
resolve_demo_spec() {
  local raw="$1"
  DEMO_ID=""
  DEMO_KIND=""
  DEMO_KS_SECTION=""
  DEMO_STAGE_SLUG=""
  DEMO_EXAMPLE_DIR=""
  DEMO_CDYLIB_MANIFEST=""
  DEMO_CDYLIB_STEM=""
  DEMO_BIN_NAME=""
  DEMO_HAS_WEB=0
  DEMO_WEB_LIB_STEM=""
  DEMO_WIDTH="${WIDTH:-1280}"
  DEMO_HEIGHT="${HEIGHT:-800}"
  DEMO_TUI_COLS="${NV_TUI_COLS:-144}"
  DEMO_TUI_ROWS="${NV_TUI_ROWS:-42}"
  DEMO_SKIP_WEB=0

  case "$raw" in
    studio|kitchen-sink)
      DEMO_ID="$raw"
      DEMO_KIND="core"
      return 0
      ;;
    stage-camera|stage-motion)
      DEMO_ID="$raw"
      DEMO_KIND="docs-stage"
      DEMO_STAGE_SLUG="${raw#stage-}"
      [ "${EXPLICIT_WIDTH:-0}" -eq 0 ] && DEMO_WIDTH=420
      [ "${EXPLICIT_HEIGHT:-0}" -eq 0 ] && DEMO_HEIGHT=520
      [ -z "${NV_TUI_COLS:-}" ] && DEMO_TUI_COLS=56
      [ -z "${NV_TUI_ROWS:-}" ] && DEMO_TUI_ROWS=32
      DEMO_SKIP_WEB=1
      return 0
      ;;
    kitchen-sink:*)
      local sec="${raw#kitchen-sink:}"
      case " $KITCHEN_SINK_EXPLICIT_SECTIONS " in
        *" $sec "*)
          DEMO_ID="$sec"
          DEMO_KIND="ks-section"
          DEMO_KS_SECTION="$sec"
          return 0
          ;;
        *)
          echo "error: unsupported Kitchen Sink section '$sec' (expected one of: $KITCHEN_SINK_EXPLICIT_SECTIONS)" >&2
          return 1
          ;;
      esac
      ;;
  esac

  case " $KITCHEN_SINK_SECTIONS " in
    *" $raw "*)
      DEMO_ID="$raw"
      DEMO_KIND="ks-section"
      DEMO_KS_SECTION="$raw"
      return 0
      ;;
  esac

  # Auto-discover standalone `packages/modules/<cap>/example/` apps.
  if [[ ! "$raw" =~ ^[a-z0-9][a-z0-9_-]*$ ]]; then
    echo "error: invalid demo slug '$raw'" >&2
    return 1
  fi

  local example_dir="$ROOT/packages/modules/$raw/example"
  local manifest="$example_dir/Cargo.toml"
  if [ ! -f "$manifest" ]; then
    echo "error: unsupported demo '$raw' (expected studio, kitchen-sink, stage-camera, stage-motion, kitchen-sink:<section>, one of [$KITCHEN_SINK_SECTIONS], or a module with packages/modules/<cap>/example/Cargo.toml)" >&2
    return 1
  fi

  DEMO_ID="$raw"
  DEMO_EXAMPLE_DIR="$example_dir"

  if [ -f "$example_dir/web/index.html" ] && cargo_has_web_feature "$manifest"; then
    DEMO_HAS_WEB=1
    DEMO_WEB_LIB_STEM="$(parse_cargo_lib_stem "$manifest")"
  fi

  if [ -f "$example_dir/cdylib/Cargo.toml" ]; then
    DEMO_KIND="module-cdylib"
    DEMO_CDYLIB_MANIFEST="$example_dir/cdylib/Cargo.toml"
    DEMO_CDYLIB_STEM="$(parse_cargo_lib_stem "$DEMO_CDYLIB_MANIFEST")"
    return 0
  fi

  if [ -d "$example_dir/src" ] && grep -rq 'export_nv_app!' "$example_dir/src" 2>/dev/null \
    && cargo_has_cdylib_crate_type "$manifest"; then
    DEMO_KIND="module-cdylib"
    DEMO_CDYLIB_MANIFEST="$manifest"
    DEMO_CDYLIB_STEM="$(parse_cargo_lib_stem "$manifest")"
    return 0
  fi

  if [ -f "$example_dir/src/main.rs" ] && grep -q -- '--screenshot' "$example_dir/src/main.rs" 2>/dev/null; then
    DEMO_BIN_NAME="$(parse_cargo_bin_name "$manifest")"
  fi

  if [ -n "$DEMO_BIN_NAME" ] || [ "$DEMO_HAS_WEB" -eq 1 ]; then
    DEMO_KIND="module-skia-bin"
    return 0
  fi

  echo "error: module example '$raw' ($example_dir) has no runnable cdylib, --screenshot binary, or web showcase" >&2
  return 1
}

# Build (or reuse cached) host-loadable cdylib for `studio`, `kitchen-sink`, `ks-section`,
# `docs-stage`, or any auto-discovered `module-cdylib` example. Returns path via `BUILT_DYLIB_PATH`.
build_demo_cdylib() {
  local raw="$1"
  BUILT_DYLIB_PATH=""
  resolve_demo_spec "$raw" || return 1

  local cache_key="$DEMO_ID"
  if [ "$DEMO_KIND" = "ks-section" ]; then
    cache_key="kitchen-sink"
  elif [ "$DEMO_KIND" = "docs-stage" ]; then
    cache_key="docs-stage"
  fi

  local entry key val
  for entry in ${BUILT_CDYLIBS[@]+"${BUILT_CDYLIBS[@]}"}; do
    key="${entry%%=*}"
    val="${entry#*=}"
    if [ "$key" = "$cache_key" ] && [ -f "$val" ]; then
      BUILT_DYLIB_PATH="$val"
      return 0
    fi
  done

  local dylib_path=""
  case "$DEMO_KIND" in
    core)
      if [ "$DEMO_ID" = "studio" ]; then
        log "Building studio cdylib (nativeview-studio-workspace, $PROFILE)..."
        nv_cargo build --locked -p nativeview-studio-workspace ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
        dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_studio_workspace.${DYLIB_EXT}"
      else
        log "Building kitchen-sink cdylib (nativeview-example-kitchen-sink, $PROFILE)..."
        nv_cargo build --locked -p nativeview-example-kitchen-sink ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
        dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_example_kitchen_sink.${DYLIB_EXT}"
      fi
      ;;
    ks-section)
      log "Building shared kitchen-sink cdylib for section '$DEMO_KS_SECTION' (nativeview-example-kitchen-sink, $PROFILE)..."
      nv_cargo build --locked -p nativeview-example-kitchen-sink ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
      dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_example_kitchen_sink.${DYLIB_EXT}"
      ;;
    docs-stage)
      log "Building docs stage cdylib (examples/nativeview-docs-site/stage-cdylib, $PROFILE)..."
      nv_cargo build --locked -p nativeview-docs-site-stage-cdylib ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
      dylib_path="$CARGO_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}nativeview_docs_site_stage_cdylib.${DYLIB_EXT}"
      ;;
    module-cdylib)
      local manifest_dir
      manifest_dir="$(dirname "$DEMO_CDYLIB_MANIFEST")"
      log "Building $DEMO_ID demo cdylib (${manifest_dir#"$ROOT/"}, $PROFILE)..."
      seed_standalone_lock "$manifest_dir"
      nv_cargo build --manifest-path "$DEMO_CDYLIB_MANIFEST" \
        --lib --target-dir "$MODULE_EXAMPLES_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
      dylib_path="$MODULE_EXAMPLES_TARGET/$PROFILE_SUBDIR/${DYLIB_PREFIX}${DEMO_CDYLIB_STEM}.${DYLIB_EXT}"
      ;;
    *)
      echo "error: demo '$raw' ($DEMO_KIND) does not export an nv_app cdylib" >&2
      return 1
      ;;
  esac

  if [ ! -f "$dylib_path" ]; then
    echo "error: expected cdylib not found at $dylib_path" >&2
    return 1
  fi
  BUILT_CDYLIBS+=("${cache_key}=${dylib_path}")
  # shellcheck disable=SC2034
  BUILT_DYLIB_PATH="$dylib_path"
}

# Build (or reuse cached) standalone Skia `--screenshot` binary for a `module-skia-bin` demo.
# Returns path via `BUILT_BIN_PATH`.
build_module_skia_bin() {
  local demo_id="$1"
  local example_dir="$2"
  local bin_name="$3"
  BUILT_BIN_PATH=""

  local entry key val
  for entry in ${BUILT_BINS[@]+"${BUILT_BINS[@]}"}; do
    key="${entry%%=*}"
    val="${entry#*=}"
    if [ "$key" = "$demo_id" ] && [ -x "$val" ]; then
      BUILT_BIN_PATH="$val"
      return 0
    fi
  done

  log "Building $demo_id standalone Skia binary ($bin_name, $PROFILE)..."
  seed_standalone_lock "$example_dir"
  nv_cargo build --manifest-path "$example_dir/Cargo.toml" \
    --bin "$bin_name" --target-dir "$MODULE_EXAMPLES_TARGET" \
    ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  local bin_path="$MODULE_EXAMPLES_TARGET/$PROFILE_SUBDIR/${bin_name}${EXE_EXT}"
  if [ ! -x "$bin_path" ]; then
    echo "error: expected standalone Skia binary not found at $bin_path" >&2
    return 1
  fi
  BUILT_BINS+=("${demo_id}=${bin_path}")
  # shellcheck disable=SC2034
  BUILT_BIN_PATH="$bin_path"
}

# Detect header selector to hide in a standalone module `web/index.html` capture.
detect_module_web_hide_selector() {
  local index_html="$1"
  if grep -q 'class="bar"' "$index_html" 2>/dev/null; then
    printf '%s' ".bar"
  elif grep -q '<header' "$index_html" 2>/dev/null; then
    printf '%s' "header"
  fi
}

# Build a reliable JS wait expression for any standalone module `web/index.html`.
detect_module_web_wait_expr() {
  local demo_id="$1"
  case "$demo_id" in
    camera)
      printf '%s' 'Boolean(window.__nvCameraDemo && document.querySelectorAll("#app *").length > 10)'
      ;;
    motion)
      printf '%s' 'Boolean(window.__nvMotionHandle && document.querySelectorAll("#motion-root *").length > 10)'
      ;;
    *)
      printf '%s' 'Boolean(document.readyState === "complete" && Object.keys(window).some((k) => k.startsWith("__nv") && Boolean(window[k])) && document.querySelectorAll("#app *, main *, [id$=\"-root\"] *, [data-nv-node], [data-nv-id]").length > 5)'
      ;;
  esac
}
