# shellcheck shell=bash
# Declarative demo capture registry for `scripts/capture-demo-screenshots.sh`.
#
# Resolves per-demo cdylib build recipe, capture geometry (logical width/height and TUI grid),
# launch `--demo` slug (`DEMO_PROP_SLUG`), and platform skip flags (`DEMO_SKIP_WEB`,
# `DEMO_SKIP_MOBILE`) via `resolve_demo_spec`.

SUPPORTED_DEMOS="studio camera motion kitchen-sink stage-camera stage-motion"
DEFAULT_DEMOS="studio,camera,motion"

# Resolved outputs (populated in the parent shell by `resolve_demo_spec`).
DEMO_CDYLIB_KIND=""
DEMO_CDYLIB_TARGET=""
DEMO_CDYLIB_STEM=""
DEMO_CDYLIB_LABEL=""
DEMO_WIDTH=""
DEMO_HEIGHT=""
DEMO_TUI_COLS=""
DEMO_TUI_ROWS=""
DEMO_PROP_SLUG=""
DEMO_SKIP_WEB=0
DEMO_SKIP_MOBILE=0

resolve_demo_spec() {
  local demo="$1"
  local default_cols="${NV_TUI_COLS:-144}"
  local default_rows="${NV_TUI_ROWS:-42}"

  DEMO_CDYLIB_KIND=""
  DEMO_CDYLIB_TARGET=""
  DEMO_CDYLIB_STEM=""
  DEMO_CDYLIB_LABEL=""
  DEMO_WIDTH="$WIDTH"
  DEMO_HEIGHT="$HEIGHT"
  DEMO_TUI_COLS="$default_cols"
  DEMO_TUI_ROWS="$default_rows"
  DEMO_PROP_SLUG=""
  DEMO_SKIP_WEB=0
  DEMO_SKIP_MOBILE=0

  case "$demo" in
    studio)
      DEMO_CDYLIB_KIND="workspace"
      DEMO_CDYLIB_TARGET="nativeview-studio-workspace"
      DEMO_CDYLIB_STEM="nativeview_studio_workspace"
      DEMO_CDYLIB_LABEL="studio cdylib (nativeview-studio-workspace)"
      ;;
    kitchen-sink)
      DEMO_CDYLIB_KIND="workspace"
      DEMO_CDYLIB_TARGET="nativeview-example-kitchen-sink"
      DEMO_CDYLIB_STEM="nativeview_example_kitchen_sink"
      DEMO_CDYLIB_LABEL="kitchen-sink cdylib (nativeview-example-kitchen-sink)"
      ;;
    camera)
      DEMO_CDYLIB_KIND="standalone"
      DEMO_CDYLIB_TARGET="$ROOT/packages/modules/camera/example"
      DEMO_CDYLIB_STEM="nativeview_camera_demo"
      DEMO_CDYLIB_LABEL="camera demo cdylib (packages/modules/camera/example)"
      ;;
    motion)
      DEMO_CDYLIB_KIND="standalone"
      DEMO_CDYLIB_TARGET="$ROOT/packages/modules/motion/example/cdylib"
      DEMO_CDYLIB_STEM="nativeview_motion_showcase_cdylib"
      DEMO_CDYLIB_LABEL="motion showcase cdylib (packages/modules/motion/example/cdylib)"
      ;;
    stage-camera)
      DEMO_CDYLIB_KIND="workspace"
      DEMO_CDYLIB_TARGET="nativeview-docs-site-stage-cdylib"
      DEMO_CDYLIB_STEM="nativeview_docs_site_stage_cdylib"
      DEMO_CDYLIB_LABEL="docs stage cdylib (examples/nativeview-docs-site/stage-cdylib)"
      DEMO_PROP_SLUG="camera"
      [ "${EXPLICIT_WIDTH:-0}" -eq 0 ] && DEMO_WIDTH=420
      [ "${EXPLICIT_HEIGHT:-0}" -eq 0 ] && DEMO_HEIGHT=520
      [ -z "${NV_TUI_COLS:-}" ] && DEMO_TUI_COLS=56
      [ -z "${NV_TUI_ROWS:-}" ] && DEMO_TUI_ROWS=32
      DEMO_SKIP_WEB=1
      DEMO_SKIP_MOBILE=1
      ;;
    stage-motion)
      DEMO_CDYLIB_KIND="workspace"
      DEMO_CDYLIB_TARGET="nativeview-docs-site-stage-cdylib"
      DEMO_CDYLIB_STEM="nativeview_docs_site_stage_cdylib"
      DEMO_CDYLIB_LABEL="docs stage cdylib (examples/nativeview-docs-site/stage-cdylib)"
      DEMO_PROP_SLUG="motion"
      [ "${EXPLICIT_WIDTH:-0}" -eq 0 ] && DEMO_WIDTH=420
      [ "${EXPLICIT_HEIGHT:-0}" -eq 0 ] && DEMO_HEIGHT=520
      [ -z "${NV_TUI_COLS:-}" ] && DEMO_TUI_COLS=56
      [ -z "${NV_TUI_ROWS:-}" ] && DEMO_TUI_ROWS=32
      DEMO_SKIP_WEB=1
      DEMO_SKIP_MOBILE=1
      ;;
    *)
      echo "error: no demo capture spec for '$demo'" >&2
      return 1
      ;;
  esac
}
