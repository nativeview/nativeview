//! Zero-copy host runtime C ABI (`nv_runtime_get_interface`, `NvRuntimeApi`,
//! `NvSceneView`, `NvNodeRow`, `NvLayoutRect`, `NvRuntimeConfig`,
//! `NvRuntimeMetrics`, `NvRuntimeStatus`): the one scene ABI every host reads.

mod compositor_anim;
mod focus;
mod gesture;
mod input;
mod leaf_measure;
mod overlay;
mod paragraph;
mod scene_facts;
mod scene_view;
mod tick;
mod view_prealloc;
mod vtable;
mod wm;

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{NvAbi, ReprEnum};

use crate::id::NodeId;
use crate::schema::{
    concat_abi_slices, hash_abi_descriptor_into, hash_tag_str, AbiAliasDescriptor,
    AbiCallbackDescriptor,
    AbiEnumDescriptor, AbiFileDescriptor, AbiRecordDescriptor, AbiVtableDescriptor,
    NvAliasSchema, NvEnumSchema,
    NvStructSchema, NvVtableSchema,
};
use crate::value::NvStrSlice;

pub use compositor_anim::{
    NvAnimKeyframe, NvCompositorAnimCaps, NvCompositorAnimation, NV_ANIM_KEYFRAME_SIZE,
    NV_COMPOSITOR_ANIMATION_SIZE, NV_COMP_ANIM_CAP_ALL, NV_COMP_ANIM_CAP_KEYFRAMES_BORDER_RADIUS,
    NV_COMP_ANIM_CAP_KEYFRAMES_COLOR, NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY,
    NV_COMP_ANIM_CAP_KEYFRAMES_TRANSFORM, NV_COMP_ANIM_CAP_TRANSITION_SPRING,
    NV_COMP_ANIM_CAP_TRANSITION_TIMED, NV_COMP_ANIM_DIR_ALTERNATE,
    NV_COMP_ANIM_DIR_ALTERNATE_REVERSE, NV_COMP_ANIM_DIR_NORMAL, NV_COMP_ANIM_DIR_REVERSE,
    NV_COMP_ANIM_EASING_CUBIC_BEZIER, NV_COMP_ANIM_EASING_EASE, NV_COMP_ANIM_EASING_EASE_IN,
    NV_COMP_ANIM_EASING_EASE_IN_OUT, NV_COMP_ANIM_EASING_EASE_OUT, NV_COMP_ANIM_EASING_LINEAR,
    NV_COMP_ANIM_FILL_BACKWARDS, NV_COMP_ANIM_FILL_BOTH, NV_COMP_ANIM_FILL_FORWARDS,
    NV_COMP_ANIM_FILL_NONE, NV_COMP_ANIM_KIND_KEYFRAME, NV_COMP_ANIM_KIND_SPRING,
    NV_COMP_ANIM_KIND_TIMED, NV_COMP_ANIM_PLAY_PAUSED, NV_COMP_ANIM_PLAY_RUNNING,
    NV_COMP_ANIM_PROP_BACKGROUND, NV_COMP_ANIM_PROP_BORDER_COLOR, NV_COMP_ANIM_PROP_BORDER_RADIUS,
    NV_COMP_ANIM_PROP_OPACITY, NV_COMP_ANIM_PROP_ROTATE_DEG, NV_COMP_ANIM_PROP_SCALE_X,
    NV_COMP_ANIM_PROP_SCALE_Y, NV_COMP_ANIM_PROP_TRANSLATE_X, NV_COMP_ANIM_PROP_TRANSLATE_Y,
};
pub use focus::{
    FocusMove, NV_FOCUS_DIR_DOWN, NV_FOCUS_DIR_FIRST, NV_FOCUS_DIR_LAST, NV_FOCUS_DIR_LEFT,
    NV_FOCUS_DIR_NEXT, NV_FOCUS_DIR_PREV, NV_FOCUS_DIR_RIGHT, NV_FOCUS_DIR_UP,
    NV_FOCUS_TRAVERSE_MASK, NV_FOCUS_TRAVERSE_NONE, NV_FOCUS_TRAVERSE_NO_WRAP,
    NV_FOCUS_TRAVERSE_OUT_SCROLLED, NV_FOCUS_TRAVERSE_OUT_TRAPPED, NV_FOCUS_TRAVERSE_OUT_WRAPPED,
    NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
};
/// Every [`crate::policy::PolicyHome::Core`] policy family: rendered with the core ABI files
/// (`nativeview_codegen::generate_all_abi_files`), so harnesses that materialize the host runtimes
/// get them without a hand-kept list.
pub const CORE_POLICIES: &[&crate::policy::Policy] = &[&GESTURE_POLICY, &VIEW_PREALLOC_POLICY];

pub use gesture::{
    NvGestureSettings, DOUBLE_TAP_MS, GESTURE_POLICY, LONG_PRESS_MS, MAX_ACTIVE_POINTERS,
    MIN_FLING_DP_S, MOUSE_DRAG_SLOP_PX, TOUCH_SLOP_DP,
};
pub use view_prealloc::{
    PREALLOC_MAX_CONTAINERS, PREALLOC_MAX_ITEMS_PER_SLICE, PREALLOC_MAX_SCROLLS,
    PREALLOC_MAX_TEXTS, PREALLOC_MIN_IDLE_SLACK_NS, VIEW_PREALLOC_POLICY,
};
pub use input::{
    NvInputDisposition, PointerOutcomeFlags, NV_INPUT_DISPOSITION_CONSUMED,
    NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT, NV_INPUT_DISPOSITION_MASK,
    NV_INPUT_DISPOSITION_PASS_THROUGH, NV_POINTER_OUTCOME_CAPTURED, NV_POINTER_OUTCOME_CLAIMED,
    NV_POINTER_OUTCOME_CONSUMED, NV_POINTER_OUTCOME_MODAL_BARRIER, NV_POINTER_OUTCOME_PRESSED,
    NV_POINTER_OUTCOME_REFUSED, NV_POINTER_OUTCOME_TARGETED,
};
pub use leaf_measure::{
    NvLeafMeasureInput, NvRuntimeMeasureLeafFn, NvRuntimeMeasureLeafTextFn,
    NV_AVAIL_SPACE_DEFINITE, NV_AVAIL_SPACE_MAX_CONTENT, NV_AVAIL_SPACE_MIN_CONTENT,
    NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT, NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT,
    NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN,
};
pub use overlay::{NvOverlayFlags, NvOverlayItem, NvOverlayLayer};
pub use scene_facts::{
    is_close_request_key, NvSceneFact, SceneFact, SceneFactElem, SceneFactShape, SceneFactSpec,
    CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK, CLOSE_REQUEST_KEYS,
};
pub use scene_view::NvSceneView;
pub use paragraph::{
    NvFontVariationAxis, NvParagraphSpan, NvTextParagraphView, NvTextRun, ParagraphRunCount,
    ParagraphRunIndex, TextRunFlags,
};
pub use tick::{
    NvCommitResourcePayloadFn, NvCommitView, NvEmitCompositorAnimationFn, NvEmitPublishOverrideFn,
    NvEmitSettledOverrideFn, NvPublishOverride, NvScrollContainer,
    NvTickHookCollectCompositorAnimsFn, NvTickHookCollectFn, NvTickHookCommitFn,
    NvTickHookCompositorAnimCapsFn, NvTickHookDemandFn, NvTickHookLayoutFn, NvTickHookQueryFn,
    NvTickHookReducedMotionFn, NvTickHookAddFn, NvTickHookBindWakerFn, NvTickHookRegistrar,
    NvTickHookScrollFn, NvTickHookTickFn, NvTickHookVoidFn, NvTickHookVtable, NvTickHookWakeFn,
    NvTickHooksApi, NvTickOutcome,
    NV_LAYOUT_FLAG_SCROLL_ONLY, NV_OVERRIDE_ALL_MASK, NV_OVERRIDE_BACKGROUND,
    NV_OVERRIDE_BORDER_COLOR, NV_OVERRIDE_BORDER_RADIUS, NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_OPACITY, NV_OVERRIDE_RECT,
    NV_OVERRIDE_ROTATE_DEG, NV_OVERRIDE_SCALE_X, NV_OVERRIDE_SCALE_Y, NV_OVERRIDE_TEXT_COLOR, NV_OVERRIDE_TOP_LAYER_PROMOTE,
    NV_OVERRIDE_TRANSFORM, NV_OVERRIDE_TRANSFORM_ANY_MASK, NV_OVERRIDE_TRANSFORM_CHANNELS_MASK,
    NV_OVERRIDE_TRANSLATE_X, NV_OVERRIDE_TRANSLATE_Y, NV_OVERRIDE_VISUAL_MASK,
    NV_SCROLL_CONTAINER_ALLOW_X, NV_SCROLL_CONTAINER_ALLOW_Y, NV_SCROLL_CONTAINER_RTL,
    NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
    NV_TICK_DEMAND_AFTER_MS, NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME,
};
pub use vtable::{NvRuntimeApi, NvRuntimeGetInterfaceFn};
pub use wm::{
    NvWmEvent, NvWmOpenDesc, NvWmRect, NvWmStatus, NvWmToggleDebounce,
    NV_WM_ANCHOR_NONE, NV_WM_ANCHOR_SCREEN_RECT, NV_WM_ANCHOR_STATUS_ITEM,
    NV_WM_ANCHOR_SURFACE_RECT, NV_WM_EVENT_CLOSED, NV_WM_EVENT_CLOSE_REQUESTED,
    NV_WM_EVENT_FOCUSED, NV_WM_EVENT_MOVED, NV_WM_EVENT_OPENED, NV_WM_EVENT_RESIZED,
    NV_WM_EVENT_SCENE_STATE_CHANGED, NV_WM_EVENT_STATE_CHANGED, NV_WM_PRES_ANCHORED_FLYOUT,
    NV_WM_PRES_FLOATING_PANEL, NV_WM_PRES_HEADLESS, NV_WM_PRES_PIP, NV_WM_PRES_PRIMARY,
    NV_WM_PRES_SECONDARY, NV_WM_PRES_SHEET,
};

nativeview_abi_macros::abi_consts! {
    const RUNTIME_BASE_CONSTS;

    /// Current C ABI version expected by `nv_runtime_get_interface(uint32_t abi_version)`.
    pub const NV_RUNTIME_ABI_VERSION: u32 = 20;
    /// Exact byte size of one `NvLayoutRect` record (16 bytes).
    pub const NV_LAYOUT_RECT_SIZE: usize = 16;
    /// Exact byte size of one `NvNodeRow` record (32 bytes, matching `nativeview_store::NodeRow`).
    pub const NV_NODE_ROW_SIZE: usize = 32;
    /// Exact byte size of one `NvFontVariationAxis` record (8 bytes).
    pub const NV_FONT_VARIATION_AXIS_SIZE: usize = 8;
    /// Exact byte size of one `NvTextRun` record (56 bytes).
    pub const NV_TEXT_RUN_SIZE: usize = 56;
    /// Exact byte size of one `NvParagraphSpan` record (32 bytes).
    pub const NV_PARAGRAPH_SPAN_SIZE: usize = 32;
    /// Exact byte size of one `NvOverlayItem` record (32 bytes).
    pub const NV_OVERLAY_ITEM_SIZE: usize = 32;
    /// `NvOverlayItem::flags`: overlay is modal (blocks background pointer, scroll, focus, and
    /// a11y; owns close requests even without `CLOSE_ON_ESCAPE`).
    pub const NV_OVERLAY_FLAG_MODAL: u16 = 1 << 0;
    /// `NvOverlayItem::flags`: paint a viewport scrim of `NvOverlayItem::backdrop_color` behind this overlay.
    pub const NV_OVERLAY_FLAG_BACKDROP_SCRIM: u16 = 1 << 1;
    /// `NvOverlayItem::flags`: outside/backdrop press emits `Custom { name: "close" }`.
    pub const NV_OVERLAY_FLAG_LIGHT_DISMISS: u16 = 1 << 2;
    /// `NvOverlayItem::flags`: an unconsumed close request (`Escape` / `GoBack` key down) emits
    /// a target-only `Custom { name: "close" }` to this overlay; the runtime routes it, hosts never do.
    pub const NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE: u16 = 1 << 3;
    /// Every defined `NvOverlayItem::flags` bit; readers reject any other bit.
    pub const NV_OVERLAY_FLAG_MASK: u16 = 0xF;
    /// `NvOverlayItem::layer`: anchored or manual popover.
    pub const NV_OVERLAY_LAYER_POPOVER: u8 = 0;
    /// `NvOverlayItem::layer`: modal dialog / sheet.
    pub const NV_OVERLAY_LAYER_MODAL: u8 = 1;
    /// `NvOverlayItem::layer`: tooltip (`popover="hint"`).
    pub const NV_OVERLAY_LAYER_TOOLTIP: u8 = 2;
    /// `NvOverlayItem::layer`: menu / listbox.
    pub const NV_OVERLAY_LAYER_MENU: u8 = 3;
    /// Largest valid `NvOverlayItem::layer`; readers reject anything above it.
    pub const NV_OVERLAY_LAYER_MAX: u8 = 3;
    /// Most entries a reader accepts in `NvSceneView::facts` (scanned once per frame).
    pub const NV_SCENE_FACT_MAX: u32 = 16;
    /// `top_layer_states` scene fact: not a top-layer root.
    pub const NV_TOP_LAYER_STATE_NONE: u8 = 0;
    /// `top_layer_states` scene fact: effectively-open top-layer root (listed in `overlays`).
    pub const NV_TOP_LAYER_STATE_HOISTED: u8 = 1;
    /// `top_layer_states` scene fact: closed overlay root; its subtree stays alive but hidden.
    pub const NV_TOP_LAYER_STATE_HIDDEN: u8 = 2;
    /// `box_kinds` scene fact: the node generates a box (also every inline run of a rendered
    /// paragraph, which the paragraph root lays out).
    pub const NV_BOX_KIND_BOX: u8 = 0;
    /// `box_kinds` scene fact: effective `display: contents` (no box, no native view; its
    /// children attach to the nearest box-generating ancestor).
    pub const NV_BOX_KIND_CONTENTS: u8 = 1;
    /// `box_kinds` scene fact: effectively `display: none` (its native view hides its subtree).
    pub const NV_BOX_KIND_NONE: u8 = 2;
    /// `layout_direction` scene fact: resolved left-to-right layout direction (`Direction::Ltr`).
    pub const NV_LAYOUT_DIR_LTR: u8 = 0;
    /// `layout_direction` scene fact: resolved right-to-left layout direction (`Direction::Rtl`).
    pub const NV_LAYOUT_DIR_RTL: u8 = 1;
    /// Sentinel value in `NvSceneView::node_to_paragraph` meaning the node is not a paragraph root.
    #[nativeview_abi(hex)]
    pub const NV_PARAGRAPH_NONE: u32 = u32::MAX;
    /// Flag bit in `NvNodeRow::flags` indicating an allocated live node slot (`nativeview_store::LIVE`).
    pub const NV_NODE_ROW_FLAG_LIVE: u8 = 1 << 0;
    /// Flag bit in `NvNodeRow::flags` indicating an inline run/container inside a paragraph root (`nativeview_store::INLINE`).
    pub const NV_NODE_ROW_FLAG_INLINE: u8 = 1 << 1;
    /// `NvParagraphSpan::flags`: text slice lives zero-copy in `NvSceneView::text_slab`.
    pub const NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB: u8 = 1 << 0;
    /// `NvParagraphSpan::flags`: at least one run has `INTERACTIVE` (gates per-run hit-testing).
    pub const NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS: u8 = 1 << 1;
    /// `NvParagraphSpan::flags`: paragraph has `run_len > 1` or non-trivial run background/decoration.
    pub const NV_PARAGRAPH_FLAG_MULTI_STYLE: u8 = 1 << 2;
    /// `NvTextRun::run_flags`: run has an inline `Interaction` listener/cursor/`StateRules` or interactive ARIA role inside its paragraph.
    pub const NV_TEXT_RUN_FLAG_INTERACTIVE: u8 = 1 << 1;
    /// `NvTextRun::run_flags`: run has `white_space` = `NoWrap` or `Pre`.
    pub const NV_TEXT_RUN_FLAG_NOWRAP: u8 = 1 << 2;
    /// `NvTextRun::run_flags`: run has `Visibility::Hidden` (occupies layout space, skipped during paint).
    pub const NV_TEXT_RUN_FLAG_HIDDEN: u8 = 1 << 3;
    /// `NvParagraphSpan::base_direction`: infer base direction from strong BiDi characters.
    pub const NV_BASE_DIR_AUTO: u8 = 0;
    /// `NvParagraphSpan::base_direction`: force left-to-right base direction.
    pub const NV_BASE_DIR_LTR: u8 = 1;
    /// `NvParagraphSpan::base_direction`: force right-to-left base direction.
    pub const NV_BASE_DIR_RTL: u8 = 2;
    /// `NvTextRun::line_height_unit`: absolute line height in points.
    pub const NV_LINE_HEIGHT_POINTS: u8 = 0;
    /// `NvTextRun::line_height_unit`: multiplier × 100 of `font_size`.
    pub const NV_LINE_HEIGHT_PERCENT: u8 = 1;
    /// `NvTextRun::line_height_unit`: `normal` (the font's own line height).
    pub const NV_LINE_HEIGHT_AUTO: u8 = 2;
    /// Flag bit in `measure_surface`: pure sizing pass; never mutates committed viewport/rects or publishes.
    pub const NV_MEASURE_FLAG_DRY_RUN: u32 = 1 << 0;
    /// Flag bit in `measure_surface`: intrinsic/unconstrained sizing pass.
    pub const NV_MEASURE_FLAG_IDEAL: u32 = 1 << 1;
    /// Flag bit in `NvRuntimeConfig::flags`: headless controller surface (`SurfacePresentation::Headless`).
    /// Allocates zero layout engine / scene / GPU resources while keeping app logic, events, wakes,
    /// and atomic module reloads live at 0 visible windows.
    pub const NV_RUNTIME_FLAG_HEADLESS: u32 = 1 << 0;
    /// Flag bit in `NvRuntimeConfig::flags`: host paints overlay scrollbar thumbs (`nv_scrollbar_thumbs`),
    /// enabling core pointer-stage thumb drag and track-jump handling.
    pub const NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS: u32 = 1 << 1;
}

nativeview_abi_macros::abi_aliases! {
    const RUNTIME_HANDLE_ALIASES;

    /// Opaque handle to a live `nativeview-runtime` surface instance.
    pub type NvRuntimeHandle = *mut c_void;
    /// Opaque handle to a shared loaded app module (`NvAppModule`) attached across N surfaces.
    pub type NvModuleHandle = *mut c_void;
}

concat_abi_slices!(RUNTIME_ALIASES: [AbiAliasDescriptor] = [
    RUNTIME_HANDLE_ALIASES,
    &[
        <NvOverlayFlags as NvAliasSchema>::SCHEMA,
        <NvOverlayLayer as NvAliasSchema>::SCHEMA,
    ],
]);

nativeview_abi_macros::abi_callbacks! {
    const RUNTIME_HOOK_CALLBACKS;

    /// Wake callback; may fire on any thread.
    pub type NvRuntimeWakeFn = unsafe extern "C" fn(ctx: *mut c_void);

    /// Native multi-run paragraph measurer; owner thread, during layout; measures `paragraph`
    /// (borrowed for the call); `max_width` is INFINITY when unconstrained.
    pub type NvRuntimeMeasureParagraphFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        paragraph: *const NvTextParagraphView,
        max_width: f32,
        out_width: *mut f32,
        out_height: *mut f32,
    );

    /// Optional native per-run glyph hit-tester; owner thread; given content-box local `(local_x,
    /// local_y)` inside a paragraph of width `box_width`, returns the hit run's owning `NodeId`
    /// (`NodeId::NULL` = 0 when clicking trailing whitespace / no glyph hit).
    pub type NvRuntimeHitTestParagraphFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        paragraph: *const NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> NodeId;

    /// Intrinsic-size-invalidated callback; owner thread, invoked outside internal locks after
    /// layout-affecting commits.
    pub type NvRuntimeIntrinsicSizeInvalidatedFn = unsafe extern "C" fn(ctx: *mut c_void);
}


/// Status codes returned by [`NvRuntimeApi`] entry points.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_RUNTIME_")]
#[repr_enum(fallback = Error)]
pub enum NvRuntimeStatus {
    /// Operation succeeded (`0`).
    Ok = 0,
    /// Caller supplied an invalid argument, null pointer, or out-of-range value (`1`).
    InvalidArg = 1,
    /// Requested operation is unsupported in the current runtime mode (`2`).
    Unsupported = 2,
    /// Resource is currently busy or locked (`3`).
    Busy = 3,
    /// Underlying I/O or library-load failure (`4`).
    Io = 4,
    /// Internal Rust panic caught at the FFI boundary (`5`).
    Panic = 5,
    /// Target handle, module, or table was not found (`6`).
    NotFound = 6,
    /// General unclassified runtime error (`7`).
    Error = 7,
}

/// Zero-copy 16-byte absolute layout rectangle indexed by `NodeIndex` (`1..node_capacity`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvLayoutRect {
    /// Absolute X coordinate relative to the surface origin in logical pixels.
    #[nativeview_abi(offset = 0)]
    pub x: f32,
    /// Absolute Y coordinate relative to the surface origin in logical pixels.
    #[nativeview_abi(offset = 4)]
    pub y: f32,
    /// Resolved border-box width in logical pixels.
    #[nativeview_abi(offset = 8)]
    pub width: f32,
    /// Resolved border-box height in logical pixels.
    #[nativeview_abi(offset = 12)]
    pub height: f32,
}

impl NvLayoutRect {
    /// Returns `true` when all four fields (`x`, `y`, `width`, `height`) are finite.
    #[inline]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }
}

/// Measured surface dimensions and optional baselines returned by [`NvRuntimeApi::measure_surface`].
///
/// `first_baseline` and `last_baseline` are `NaN` when absent.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvSurfaceMeasure {
    /// Measured surface width in logical pixels.
    #[nativeview_abi(offset = 0)]
    pub width: f32,
    /// Measured surface height in logical pixels.
    #[nativeview_abi(offset = 4)]
    pub height: f32,
    /// Distance from the top edge to the first alphabetic baseline (`NaN` = absent).
    #[nativeview_abi(offset = 8)]
    pub first_baseline: f32,
    /// Distance from the top edge to the last alphabetic baseline (`NaN` = absent).
    #[nativeview_abi(offset = 12)]
    pub last_baseline: f32,
}

impl NvSurfaceMeasure {
    /// Zero-sized surface measurement with absent (`NaN`) baselines.
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
        first_baseline: f32::NAN,
        last_baseline: f32::NAN,
    };

    /// Creates a surface measurement with `(width, height)` and absent (`NaN`) baselines.
    #[inline]
    pub const fn from_size(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            first_baseline: f32::NAN,
            last_baseline: f32::NAN,
        }
    }
}

impl Default for NvSurfaceMeasure {
    #[inline]
    fn default() -> Self {
        Self::ZERO
    }
}

/// Published 12-byte scroll state of one scroll container: the visual child shift (scroll offset
/// minus any `Scroll::virtual_top_spacer`) that hosts subtract from descendants' absolute
/// (pre-scroll) [`NvLayoutRect`]s.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 12)]
pub struct NvScrollOffset {
    /// Raw `NodeId` of the scroll container.
    #[nativeview_abi(offset = 0)]
    pub node_id: u32,
    /// Horizontal visual child shift in logical pixels.
    #[nativeview_abi(offset = 4)]
    pub x: f32,
    /// Vertical visual child shift in logical pixels.
    #[nativeview_abi(offset = 8)]
    pub y: f32,
}

/// Zero-copy 32-byte per-node header mirroring `nativeview_store::NodeRow` directly across C FFI.
///
/// Uses `[u32; 4]` instead of `u128` so C11/C++20/MSVC/32-bit/Swift ClangImporter all agree on
/// exact byte offsets with zero target ABI variance.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 32)]
pub struct NvNodeRow {
    /// 128-bit attached-table bitset in little-endian 32-bit words (`bit s = word[s/32] & (1<<(s%32))`).
    #[nativeview_abi(offset = 0)]
    pub table_set: [u32; 4],
    /// Parent `NodeId` (`0` = root / detached).
    #[nativeview_abi(offset = 16)]
    pub parent: u32,
    /// Element offset (in `u32` entries) into `NvSceneView::children_slab`.
    #[nativeview_abi(offset = 20)]
    pub child_off: u32,
    /// Number of child `u32` `NodeId`s in `NvSceneView::children_slab`.
    #[nativeview_abi(offset = 24)]
    pub child_len: u32,
    /// Slot generation counter (`1..=255`).
    #[nativeview_abi(offset = 28)]
    pub generation: u8,
    /// Highest-priority realizing `TableSlot` (`0xFF` = plain container).
    #[nativeview_abi(offset = 29)]
    pub primary_slot: u8,
    /// Internal per-frame `effect::*` scratch byte in `nativeview-store`; always `0` over FFI (cleared
    /// before publication).
    #[nativeview_abi(offset = 30)]
    pub effects: u8,
    /// Node row flags (`NV_NODE_ROW_FLAG_LIVE` = bit 0, `NV_NODE_ROW_FLAG_INLINE` = bit 1).
    #[nativeview_abi(offset = 31)]
    pub flags: u8,
}

impl NvNodeRow {
    /// Returns `true` when [`NV_NODE_ROW_FLAG_LIVE`] is set on this slot.
    #[inline]
    pub const fn is_live(&self) -> bool {
        (self.flags & NV_NODE_ROW_FLAG_LIVE) != 0
    }

    /// Returns `true` when [`NV_NODE_ROW_FLAG_INLINE`] is set on this slot.
    #[inline]
    pub const fn is_inline(&self) -> bool {
        (self.flags & NV_NODE_ROW_FLAG_INLINE) != 0
    }

    /// Returns `true` when `slot` (`0..128`) is present in `table_set`.
    #[inline]
    pub const fn has_table(&self, slot: u8) -> bool {
        if slot >= 128 {
            return false;
        }
        let word = (slot as usize) >> 5;
        let bit = (slot as u32) & 31;
        (self.table_set[word] & (1u32 << bit)) != 0
    }
}

/// Configuration passed to [`NvRuntimeApi::create`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, NvAbi)]
#[nativeview_abi(size = 24)]
pub struct NvRuntimeConfig {
    /// Raw `SurfaceId` assigned to the new runtime surface.
    #[nativeview_abi(offset = 0)]
    pub surface_id: u32,
    /// Initial logical viewport width in points/px.
    #[nativeview_abi(offset = 4)]
    pub width: f32,
    /// Initial logical viewport height in points/px.
    #[nativeview_abi(offset = 8)]
    pub height: f32,
    /// Initial display backing scale factor (`>= 1.0`).
    #[nativeview_abi(offset = 12)]
    pub scale_factor: f32,
    /// Bitwise OR of `NV_RUNTIME_FLAG_*` configuration flags.
    #[nativeview_abi(offset = 16)]
    pub flags: u32,
    /// Reserved for future expansion (`0`).
    #[nativeview_abi(offset = 20)]
    pub _reserved: u32,
}

impl Default for NvRuntimeConfig {
    fn default() -> Self {
        Self {
            surface_id: 1,
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
            flags: 0,
            _reserved: 0,
        }
    }
}

/// Live telemetry counters snapshot returned by [`NvRuntimeApi::get_metrics`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 64)]
pub struct NvRuntimeMetrics {
    /// Most recently published frame sequence number.
    #[nativeview_abi(offset = 0)]
    pub frame_id: u64,
    /// Last frame reconciliation duration in microseconds.
    #[nativeview_abi(offset = 8)]
    pub reconcile_us: u64,
    /// Last frame layout pass duration in microseconds.
    #[nativeview_abi(offset = 16)]
    pub layout_us: u64,
    /// Last frame scene publication duration in microseconds.
    #[nativeview_abi(offset = 24)]
    pub publish_us: u64,
    /// Cumulative inbound wire bytes received (remote/dev sessions).
    #[nativeview_abi(offset = 32)]
    pub wire_bytes_rx: u64,
    /// Cumulative outbound wire bytes transmitted.
    #[nativeview_abi(offset = 40)]
    pub wire_bytes_tx: u64,
    /// Current count of live allocated nodes in the surface store.
    #[nativeview_abi(offset = 48)]
    pub live_nodes: u32,
    /// Number of dirty nodes touched in the most recent frame.
    #[nativeview_abi(offset = 52)]
    pub dirty_nodes: u32,
    /// Non-zero when a remote dev/pairing transport is currently connected.
    #[nativeview_abi(offset = 56)]
    pub pair_connected: u32,
    /// Reserved for future expansion (`0`).
    #[nativeview_abi(offset = 60)]
    pub _reserved: u32,
}

const _: () = {
    assert!(size_of::<NvLayoutRect>() == NV_LAYOUT_RECT_SIZE);
    assert!(align_of::<NvLayoutRect>() == 4);
    assert!(size_of::<NvSurfaceMeasure>() == 16);
    assert!(align_of::<NvSurfaceMeasure>() == 4);
    assert!(offset_of!(NvSurfaceMeasure, width) == 0);
    assert!(offset_of!(NvSurfaceMeasure, height) == 4);
    assert!(offset_of!(NvSurfaceMeasure, first_baseline) == 8);
    assert!(offset_of!(NvSurfaceMeasure, last_baseline) == 12);
    assert!(size_of::<NvScrollOffset>() == 12);
    assert!(align_of::<NvScrollOffset>() == 4);
    assert!(size_of::<NvNodeRow>() == NV_NODE_ROW_SIZE);
    assert!(align_of::<NvNodeRow>() == 4);
    assert!(size_of::<NvFontVariationAxis>() == NV_FONT_VARIATION_AXIS_SIZE);
    assert!(align_of::<NvFontVariationAxis>() == 4);
    assert!(size_of::<NvTextRun>() == NV_TEXT_RUN_SIZE);
    assert!(align_of::<NvTextRun>() == 4);
    assert!(size_of::<NvParagraphSpan>() == NV_PARAGRAPH_SPAN_SIZE);
    assert!(align_of::<NvParagraphSpan>() == 4);
    assert!(offset_of!(NvTextParagraphView, text) == 16);
    assert!(offset_of!(NvTextParagraphView, font_families_slab) == 16 + size_of::<NvStrSlice>());
    assert!(offset_of!(NvTextParagraphView, runs) == 16 + 2 * size_of::<NvStrSlice>());
    assert!(
        offset_of!(NvTextParagraphView, variations)
            == 16 + 2 * size_of::<NvStrSlice>() + size_of::<*const NvTextRun>()
    );
    assert!(
        size_of::<NvTextParagraphView>()
            == 16
                + 2 * size_of::<NvStrSlice>()
                + size_of::<*const NvTextRun>()
                + size_of::<*const NvFontVariationAxis>()
                + 8
    );
    assert!(size_of::<NvOverlayItem>() == NV_OVERLAY_ITEM_SIZE);
    assert!(offset_of!(NvSceneView, text_slab_epoch) == 72);
    assert!(offset_of!(NvSceneView, paragraph_epoch) == 80);
    assert!(offset_of!(NvSceneView, rows) == 88);
    assert!(size_of::<NvSceneView>().is_multiple_of(8));
    assert!(offset_of!(NvSceneView, fact_count) == 88 + 16 * size_of::<*const u8>());
    assert!(offset_of!(NvSceneView, compositor_animation_count) == 88 + 16 * size_of::<*const u8>() + 4);
    assert!(offset_of!(NvSceneView, compositor_animations) == 88 + 16 * size_of::<*const u8>() + 8);
    assert!(offset_of!(NvSceneView, anim_keyframes) == 88 + 17 * size_of::<*const u8>() + 8);
    assert!(offset_of!(NvSceneView, anim_keyframe_count) == 88 + 18 * size_of::<*const u8>() + 8);
    assert!(size_of::<NvSceneView>() == 88 + 18 * size_of::<*const u8>() + 16);
    assert!(size_of::<NvSceneFact>() == 24);
    assert!(size_of::<NvRuntimeConfig>() == 24);
    assert!(align_of::<NvRuntimeConfig>() == 4);
    assert!(size_of::<NvRuntimeMetrics>() == 64);
    // 8 on every data model except i386 System V, where `u64` fields are 4-byte aligned.
    assert!(align_of::<NvRuntimeMetrics>() == align_of::<u64>());
};

concat_abi_slices!(RUNTIME_CONSTS: [crate::schema::AbiConstDescriptor] = [
    RUNTIME_BASE_CONSTS,
    compositor_anim::COMPOSITOR_ANIM_CONSTS,
    focus::FOCUS_CONSTS,
    input::INPUT_CONSTS,
    leaf_measure::LEAF_MEASURE_CONSTS,
    tick::TICK_CONSTS,
    wm::WM_CONSTS,
]);

concat_abi_slices!(RUNTIME_CALLBACKS: [AbiCallbackDescriptor] = [
    RUNTIME_HOOK_CALLBACKS,
    leaf_measure::LEAF_MEASURE_CALLBACKS,
    tick::TICK_HOOK_CALLBACKS,
    vtable::RUNTIME_ENTRY_CALLBACKS,
]);

const RUNTIME_ENUMS: &[AbiEnumDescriptor] = &[
    <NvRuntimeStatus as NvEnumSchema>::SCHEMA,
    <NvWmStatus as NvEnumSchema>::SCHEMA,
];

const RUNTIME_RECORDS: &[AbiRecordDescriptor] = &[
    AbiRecordDescriptor::Struct(<NvLayoutRect as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvSurfaceMeasure as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvScrollOffset as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvOverlayItem as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvSceneFact as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvNodeRow as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvFontVariationAxis as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvTextRun as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvParagraphSpan as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvTextParagraphView as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvLeafMeasureInput as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvRuntimeConfig as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvRuntimeMetrics as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvTickOutcome as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvPublishOverride as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvScrollContainer as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvCommitView as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvTickHookVtable as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvTickHookRegistrar as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvGestureSettings as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvAnimKeyframe as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvCompositorAnimation as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvSceneView as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvWmRect as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvWmOpenDesc as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvWmEvent as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvWmToggleDebounce as NvStructSchema>::SCHEMA),
];

const RUNTIME_VTABLES: &[AbiVtableDescriptor] =
    &[<NvRuntimeApi as NvVtableSchema>::SCHEMA, <NvTickHooksApi as NvVtableSchema>::SCHEMA];

/// Returns the single-source-of-truth Runtime ABI descriptor derived directly from the compiled
/// `#[derive(NvAbi)]` types in `packages/core/abi/src/runtime/`.
pub const fn runtime_abi_descriptor() -> AbiFileDescriptor {
    AbiFileDescriptor {
        namespace: Some("NvRuntimeAbi"),
        consts: RUNTIME_CONSTS,
        aliases: RUNTIME_ALIASES,
        callbacks: RUNTIME_CALLBACKS,
        enums: RUNTIME_ENUMS,
        records: RUNTIME_RECORDS,
        vtables: RUNTIME_VTABLES,
    }
}

/// Computes the deterministic, target-independent compile-time XXH64 fingerprint of
/// [`runtime_abi_descriptor`] chained with [`crate::ffi::NV_CORE_ABI_SCHEMA_HASH`].
pub const fn compute_runtime_schema_hash() -> u64 {
    let mut h = crate::Xxh64Hasher::new(0);
    hash_tag_str(&mut h, "nv.runtime_abi.v2");
    h.update_u64(crate::ffi::NV_CORE_ABI_SCHEMA_HASH);
    hash_abi_descriptor_into(&mut h, &runtime_abi_descriptor());
    SceneFact::hash_registry_into(&mut h);
    h.digest()
}

/// Deterministic XXH64 fingerprint of the zero-copy runtime scene and vtable ABI.
pub const NV_RUNTIME_SCHEMA_HASH: u64 = compute_runtime_schema_hash();
