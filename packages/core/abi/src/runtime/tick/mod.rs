//! Per-frame tick outcome record, demand constants, and generic module-free C-ABI `FrameTickHook`
//! plugin contract (`NvPublishOverride`, `NvCommitView`, `NvTickHookVtable`, and the app-side
//! `NvTickHookRegistrar` / `NvTickHooksApi`) for
//! [`super::NvRuntimeApi::tick_ex`], [`super::NvRuntimeApi::add_tick_hook`], and
//! [`super::NvRuntimeApi::set_reduced_motion`].

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};

use nativeview_abi_macros::{abi_callbacks, abi_consts, NvAbi};

use crate::ffi::{NvAppHandle, NvBufferSlice, NV_IFACE_TICK_HOOKS};
use crate::id::NodeId;
use crate::table::NvTableView;

mod param_override;

pub use param_override::*;
pub(super) use param_override::{PARAM_OVERRIDE_CALLBACKS, PARAM_OVERRIDE_CONSTS};

use super::{
    NvAnimKeyframe, NvCompositorAnimation, NvLayoutRect, NvNodeRow, NvScrollOffset,
};

abi_consts! {
    pub(super) const TICK_CONSTS;

    /// `NvTickOutcome::demand`: all hooks, animations, scroll physics, and pending work are idle;
    /// hosts should sleep at 0% CPU until woken by input or the wake callback.
    pub const NV_TICK_DEMAND_IDLE: u32 = 0;
    /// `NvTickOutcome::demand`: at least one participant needs the next vsync frame.
    pub const NV_TICK_DEMAND_NEXT_FRAME: u32 = 1;
    /// `NvTickOutcome::demand`: no participant needs the next vsync frame, but at least one timed
    /// participant has a deadline after `NvTickOutcome::next_tick_ms` milliseconds.
    pub const NV_TICK_DEMAND_AFTER_MS: u32 = 2;

    /// `NvPublishOverride::mask`: override `Visual::background`.
    pub const NV_OVERRIDE_BACKGROUND: u32 = 1 << 0;
    /// `NvPublishOverride::mask`: override `Visual::border_color`.
    pub const NV_OVERRIDE_BORDER_COLOR: u32 = 1 << 1;
    /// `NvPublishOverride::mask`: override `Visual::border_radius`.
    pub const NV_OVERRIDE_BORDER_RADIUS: u32 = 1 << 2;
    /// `NvPublishOverride::mask`: override `Visual::opacity`.
    pub const NV_OVERRIDE_OPACITY: u32 = 1 << 3;
    /// `NvPublishOverride::mask`: override `Typography::color`.
    pub const NV_OVERRIDE_TEXT_COLOR: u32 = 1 << 4;
    /// `NvPublishOverride::mask`: override all 7 `Transform` (`Transform2D`) channels.
    pub const NV_OVERRIDE_TRANSFORM: u32 = 1 << 5;
    /// `NvPublishOverride::mask`: override published layout rect `(x, y, width, height)` without
    /// mutating `NodeStore` or running per-frame layout.
    pub const NV_OVERRIDE_RECT: u32 = 1 << 6;
    /// `NvPublishOverride::mask`: override only `Transform::translate_x` (preserving cascaded/authored other channels).
    pub const NV_OVERRIDE_TRANSLATE_X: u32 = 1 << 7;
    /// `NvPublishOverride::mask`: override only `Transform::translate_y` (preserving cascaded/authored other channels).
    pub const NV_OVERRIDE_TRANSLATE_Y: u32 = 1 << 8;
    /// `NvPublishOverride::mask`: override only `Transform::scale_x` (preserving cascaded/authored other channels).
    pub const NV_OVERRIDE_SCALE_X: u32 = 1 << 9;
    /// `NvPublishOverride::mask`: override only `Transform::scale_y` (preserving cascaded/authored other channels).
    pub const NV_OVERRIDE_SCALE_Y: u32 = 1 << 10;
    /// `NvPublishOverride::mask`: override only `Transform::rotate_deg` (preserving cascaded/authored other channels).
    pub const NV_OVERRIDE_ROTATE_DEG: u32 = 1 << 11;
    /// `NvPublishOverride::mask`: paint the node (and its subtree) as an extra top-layer root above
    /// every open overlay, escaping ancestor `overflow` clips, stacking contexts, group opacity,
    /// and transforms without moving it in the tree or running layout. The node keeps its
    /// published layout rect (after `NV_OVERRIDE_RECT`) carried by its ancestors' scroll and sticky
    /// offsets; hosts see it as `NV_TOP_LAYER_STATE_HOISTED` plus one trailing `NvSceneView::overlays`
    /// entry.
    pub const NV_OVERRIDE_TOP_LAYER_PROMOTE: u32 = 1 << 12;
    /// `NvPublishOverride::mask`: clip the node and its subtree to the rounded rect
    /// `(clip_x, clip_y, clip_width, clip_height)` with corner radius `clip_radius`, in the node's
    /// own untransformed border-box space (origin at its top-left corner). Replaces any authored
    /// `clip-path` while active.
    pub const NV_OVERRIDE_CLIP_RECT: u32 = 1 << 13;
    /// `NvPublishOverride::mask`: some of the node's `Visual` resource fields are replaced by
    /// resource overrides (`NvEmitResourceOverrideFn`: an in-flight corner-shape or filter
    /// transition). The runtime sets it itself for every node a resource override targets.
    pub const NV_OVERRIDE_RESOURCES: u32 = 1 << 14;
    /// `NvPublishOverride::mask`: override only `Transform::rotate_x` (preserving other channels).
    pub const NV_OVERRIDE_ROTATE_X: u32 = 1 << 15;
    /// `NvPublishOverride::mask`: override only `Transform::rotate_y` (preserving other channels).
    pub const NV_OVERRIDE_ROTATE_Y: u32 = 1 << 16;
    /// `NvPublishOverride::mask`: override only `Transform::translate_z` (preserving other channels).
    pub const NV_OVERRIDE_TRANSLATE_Z: u32 = 1 << 17;
    /// `NvPublishOverride::mask`: override only `Transform::perspective` (preserving other channels).
    pub const NV_OVERRIDE_PERSPECTIVE: u32 = 1 << 18;
    /// `NvPublishOverride::mask`: override only `Transform::skew_x` (preserving other channels).
    pub const NV_OVERRIDE_SKEW_X: u32 = 1 << 19;
    /// `NvPublishOverride::mask`: override only `Transform::skew_y` (preserving other channels).
    pub const NV_OVERRIDE_SKEW_Y: u32 = 1 << 20;
    /// `NvPublishOverride::mask`: override `Visual::mix_blend_mode` (packed in bits `8..13` of
    /// `NvPublishOverride::transform_flags`).
    pub const NV_OVERRIDE_MIX_BLEND_MODE: u32 = 1 << 21;

    /// `NvPublishOverride::transform_flags`: bit 0 = `TransformStyle::Preserve3d`.
    pub const NV_TRANSFORM_FLAG_PRESERVE_3D: u32 = 1 << 0;
    /// `NvPublishOverride::transform_flags`: bit 1 = `BackfaceVisibility::Hidden`.
    pub const NV_TRANSFORM_FLAG_BACKFACE_HIDDEN: u32 = 1 << 1;
    /// `NvPublishOverride::transform_flags`: bit shift of packed `BlendMode` (`bits 8..13`).
    pub const NV_OVERRIDE_MIX_BLEND_MODE_SHIFT: u32 = 8;
    /// `NvPublishOverride::transform_flags`: 5-bit mask for packed `BlendMode` (`bits 8..13`).
    #[nativeview_abi(hex)]
    pub const NV_OVERRIDE_MIX_BLEND_MODE_MASK: u32 = 0x0000_1F00;
    /// Largest valid `BlendMode` discriminant (`0 = Normal ..= 16 = PlusLighter`).
    pub const NV_OVERRIDE_MIX_BLEND_MODE_MAX: u32 = 16;

    /// `NvEmitResourceOverrideFn::field`: `Visual::border_shape` (`nv.res.box_shape`).
    pub const NV_OVERRIDE_RES_BORDER_SHAPE: u32 = 0;
    /// `NvEmitResourceOverrideFn::field`: `Visual::filter` (`nv.res.filter_list`).
    pub const NV_OVERRIDE_RES_FILTER: u32 = 1;
    /// `NvEmitResourceOverrideFn::field`: `Visual::backdrop_filter` (`nv.res.filter_list`).
    pub const NV_OVERRIDE_RES_BACKDROP_FILTER: u32 = 2;
    /// `NvEmitResourceOverrideFn::field`: `Visual::box_borders` (`nv.res.box_borders`).
    pub const NV_OVERRIDE_RES_BOX_BORDERS: u32 = 3;
    /// `NvEmitResourceOverrideFn::field`: `Visual::mask_image` (`nv.res.mask_image`).
    pub const NV_OVERRIDE_RES_MASK_IMAGE: u32 = 4;
    /// Number of `NV_OVERRIDE_RES_*` fields.
    pub const NV_OVERRIDE_RES_FIELDS: u32 = 5;
    /// Maximum payload words of one resource override (fits 4 KiB mask image URIs and large gradients).
    pub const NV_OVERRIDE_RES_MAX_WORDS: u32 = 1088;
    /// `NvPublishOverride::mask`: bitmask of every `Visual` override channel.
    pub const NV_OVERRIDE_VISUAL_MASK: u32 = 0x0020_400F;
    /// `NvPublishOverride::mask`: bitmask of fine-grained per-channel `Transform` overrides.
    pub const NV_OVERRIDE_TRANSFORM_CHANNELS_MASK: u32 = 0x001F_8F80;
    /// `NvPublishOverride::mask`: bitmask matching either full `NV_OVERRIDE_TRANSFORM` or any per-channel transform bit.
    pub const NV_OVERRIDE_TRANSFORM_ANY_MASK: u32 = 0x001F_8FA0;
    /// `NvPublishOverride::mask`: bitmask of every defined override channel.
    pub const NV_OVERRIDE_ALL_MASK: u32 = 0x003F_FFFF;

    /// `NvScrollContainer::flags`: scroll container permits horizontal scrolling (post-cascade).
    pub const NV_SCROLL_CONTAINER_ALLOW_X: u32 = 1 << 0;
    /// `NvScrollContainer::flags`: scroll container permits vertical scrolling (post-cascade).
    pub const NV_SCROLL_CONTAINER_ALLOW_Y: u32 = 1 << 1;
    /// `NvScrollContainer::flags`: scroll container uses right-to-left horizontal scroll coordinates (`[-max_x, 0]`).
    pub const NV_SCROLL_CONTAINER_RTL: u32 = 1 << 2;

    /// `NvTickHookLayoutFn::flags`: layout notification came solely from a scroll-triggered
    /// in-tree anchor update; hooks should shift geometry synchronously without launching new
    /// transitions.
    pub const NV_LAYOUT_FLAG_SCROLL_ONLY: u32 = 1 << 0;

    /// `NvCommitView::flags`: `TokenTable` palettes or registered `@property` definitions changed
    /// on this commit (hooks tracking semantic colors must re-evaluate targets).
    pub const NV_COMMIT_FLAG_TOKENS_CHANGED: u32 = 1 << 0;
    /// `NvCommitView::flags`: single-frame transition suppression (e.g. theme skin/polarity flip);
    /// hooks must snap active transitions, rect glides, and layout projections instead of launching
    /// new animations on this commit.
    pub const NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS: u32 = 1 << 1;

    /// `NvEmitSettledOverrideFn` settled-channel bit: `Visual` override settled/cancelled.
    pub const NV_SETTLED_VISUAL: u32 = 1 << 0;
    /// `NvEmitSettledOverrideFn` settled-channel bit: `Transform` override settled/cancelled.
    pub const NV_SETTLED_TRANSFORM: u32 = 1 << 1;
    /// `NvEmitSettledOverrideFn` settled-channel bit: `Typography` override settled/cancelled.
    pub const NV_SETTLED_TYPOGRAPHY: u32 = 1 << 2;
    /// `NvEmitSettledOverrideFn` settled-channel bit: published layout rect override settled/cancelled.
    pub const NV_SETTLED_RECT: u32 = 1 << 3;
}

/// 16-byte outcome returned by [`super::NvRuntimeApi::tick_ex`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvTickOutcome {
    /// Non-zero when a new scene frame was published on this tick.
    #[nativeview_abi(offset = 0)]
    pub changed: u32,
    /// Aggregate pacing demand (`NV_TICK_DEMAND_{IDLE, NEXT_FRAME, AFTER_MS}`).
    #[nativeview_abi(offset = 4)]
    pub demand: u32,
    /// Milliseconds until the earliest timed deadline when `demand == NV_TICK_DEMAND_AFTER_MS`
    /// (`0` otherwise).
    #[nativeview_abi(offset = 8)]
    pub next_tick_ms: u32,
    /// Reserved for future flags (`0`).
    #[nativeview_abi(offset = 12)]
    pub flags: u32,
}

/// One resource override in a flat batch: `words[start..start + len]` of the batch's word arena
/// (a `kind` payload) replace `node`'s `Visual` resource field `field` (`NV_OVERRIDE_RES_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResourceOverrideRecord {
    /// Target node.
    pub node: NodeId,
    /// `NV_OVERRIDE_RES_*` field.
    pub field: u32,
    /// Resource kind (`Key64`) of the payload.
    pub kind: u64,
    /// First payload word in the arena.
    pub start: u32,
    /// Payload word count.
    pub len: u32,
}

/// 128-byte per-node publish-time override patched into `NvSceneView` without mutating `NodeStore`.
/// Resource-valued fields travel as resource overrides (`NvEmitResourceOverrideFn`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 128)]
pub struct NvPublishOverride {
    /// Target node whose published visual/transform fields are overridden.
    #[nativeview_abi(offset = 0)]
    pub node_id: NodeId,
    /// Bitmask of active channels (`NV_OVERRIDE_*`).
    #[nativeview_abi(offset = 4)]
    pub mask: u32,
    /// Packed RGBA8888 background color when [`NV_OVERRIDE_BACKGROUND`] is set.
    #[nativeview_abi(offset = 8)]
    pub background: u32,
    /// Packed RGBA8888 border color when [`NV_OVERRIDE_BORDER_COLOR`] is set.
    #[nativeview_abi(offset = 12)]
    pub border_color: u32,
    /// Border radius in logical pixels when [`NV_OVERRIDE_BORDER_RADIUS`] is set.
    #[nativeview_abi(offset = 16)]
    pub border_radius: f32,
    /// Group opacity (`0.0..=1.0`) when [`NV_OVERRIDE_OPACITY`] is set.
    #[nativeview_abi(offset = 20)]
    pub opacity: f32,
    /// Packed RGBA8888 text color when [`NV_OVERRIDE_TEXT_COLOR`] is set.
    #[nativeview_abi(offset = 24)]
    pub text_color: u32,
    /// Horizontal translation in logical pixels when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 28)]
    pub translate_x: f32,
    /// Vertical translation in logical pixels when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 32)]
    pub translate_y: f32,
    /// Horizontal scale factor when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 36)]
    pub scale_x: f32,
    /// Vertical scale factor when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 40)]
    pub scale_y: f32,
    /// Clockwise rotation in degrees when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 44)]
    pub rotate_deg: f32,
    /// Normalized horizontal transform origin (`0.5` = center) when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 48)]
    pub origin_x: f32,
    /// Normalized vertical transform origin (`0.5` = center) when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 52)]
    pub origin_y: f32,
    /// Absolute viewport-space X coordinate when [`NV_OVERRIDE_RECT`] is set.
    #[nativeview_abi(offset = 56)]
    pub rect_x: f32,
    /// Absolute viewport-space Y coordinate when [`NV_OVERRIDE_RECT`] is set.
    #[nativeview_abi(offset = 60)]
    pub rect_y: f32,
    /// Layout box width in logical pixels when [`NV_OVERRIDE_RECT`] is set.
    #[nativeview_abi(offset = 64)]
    pub rect_width: f32,
    /// Layout box height in logical pixels when [`NV_OVERRIDE_RECT`] is set.
    #[nativeview_abi(offset = 68)]
    pub rect_height: f32,
    /// Clip rect X in the node's border-box space when [`NV_OVERRIDE_CLIP_RECT`] is set.
    #[nativeview_abi(offset = 72)]
    pub clip_x: f32,
    /// Clip rect Y in the node's border-box space when [`NV_OVERRIDE_CLIP_RECT`] is set.
    #[nativeview_abi(offset = 76)]
    pub clip_y: f32,
    /// Clip rect width in logical pixels when [`NV_OVERRIDE_CLIP_RECT`] is set.
    #[nativeview_abi(offset = 80)]
    pub clip_width: f32,
    /// Clip rect height in logical pixels when [`NV_OVERRIDE_CLIP_RECT`] is set.
    #[nativeview_abi(offset = 84)]
    pub clip_height: f32,
    /// Clip corner radius in logical pixels when [`NV_OVERRIDE_CLIP_RECT`] is set.
    #[nativeview_abi(offset = 88)]
    pub clip_radius: f32,
    /// X-axis rotation in degrees when [`NV_OVERRIDE_TRANSFORM`] or [`NV_OVERRIDE_ROTATE_X`] is set.
    #[nativeview_abi(offset = 92)]
    pub rotate_x: f32,
    /// Y-axis rotation in degrees when [`NV_OVERRIDE_TRANSFORM`] or [`NV_OVERRIDE_ROTATE_Y`] is set.
    #[nativeview_abi(offset = 96)]
    pub rotate_y: f32,
    /// Z-axis translation in logical pixels when [`NV_OVERRIDE_TRANSFORM`] or [`NV_OVERRIDE_TRANSLATE_Z`] is set.
    #[nativeview_abi(offset = 100)]
    pub translate_z: f32,
    /// Perspective distance in logical pixels when [`NV_OVERRIDE_TRANSFORM`] or [`NV_OVERRIDE_PERSPECTIVE`] is set.
    #[nativeview_abi(offset = 104)]
    pub perspective: f32,
    /// Normalized horizontal perspective origin (`0.5` = center) when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 108)]
    pub perspective_origin_x: f32,
    /// Normalized vertical perspective origin (`0.5` = center) when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 112)]
    pub perspective_origin_y: f32,
    /// Packed `NV_TRANSFORM_FLAG_*` bits (`Preserve3d`, `BackfaceHidden`) when [`NV_OVERRIDE_TRANSFORM`] is set.
    #[nativeview_abi(offset = 116)]
    pub transform_flags: u32,
    /// Horizontal shear angle in degrees (`skewX`) when [`NV_OVERRIDE_TRANSFORM`] or [`NV_OVERRIDE_SKEW_X`] is set.
    #[nativeview_abi(offset = 120)]
    pub skew_x: f32,
    /// Vertical shear angle in degrees (`skewY`) when [`NV_OVERRIDE_TRANSFORM`] or [`NV_OVERRIDE_SKEW_Y`] is set.
    #[nativeview_abi(offset = 124)]
    pub skew_y: f32,
}

abi_callbacks! {
    pub(super) const TICK_HOOK_CALLBACKS;

    /// Borrows the canonical bytes and kind `Key64` of `resource_id` during `on_commit` (`0` = OK,
    /// non-zero = not found).
    pub type NvCommitResourcePayloadFn = unsafe extern "C" fn(
        resource_ctx: *mut c_void,
        resource_id: u32,
        out_kind: *mut u64,
        out_payload: *mut NvBufferSlice,
    ) -> i32;

    /// Emits one active `NvPublishOverride` into the runtime's reusable override buffer.
    pub type NvEmitPublishOverrideFn =
        unsafe extern "C" fn(sink_ctx: *mut c_void, ov: *const NvPublishOverride);

    /// Emits one resource override: `words[..len]`, an encoded `kind` payload, replaces
    /// `node_id`'s `Visual` resource field `field` (`NV_OVERRIDE_RES_*`) for this publish. The
    /// runtime validates the payload against the field's resource kind and drops invalid ones.
    pub type NvEmitResourceOverrideFn = unsafe extern "C" fn(
        sink_ctx: *mut c_void,
        node_id: NodeId,
        field: u32,
        kind: u64,
        words: *const u32,
        len: u32,
    );

    /// Emits a settled/cancelled override notification (`settled_mask` = `NV_SETTLED_*`).
    pub type NvEmitSettledOverrideFn =
        unsafe extern "C" fn(sink_ctx: *mut c_void, node_id: NodeId, settled_mask: u32);

    /// Reports a C-ABI tick hook's scheduling demand (`NV_TICK_DEMAND_*`; writes delay into `out_next_ms`).
    pub type NvTickHookDemandFn =
        unsafe extern "C" fn(ctx: *mut c_void, out_next_ms: *mut u32) -> u32;

    /// Delivers committed authored store rows, tables, and change slices to a C-ABI tick hook.
    pub type NvTickHookCommitFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        commit: *const NvCommitView,
        out_next_ms: *mut u32,
    ) -> u32;

    /// Delivers post-layout absolute rects and effective laid-out `box_kinds` (`node_capacity`
    /// entries each: `NV_BOX_KIND_BOX` only when effectively visible and laid out,
    /// `NV_BOX_KIND_CONTENTS` for `display: contents`, `NV_BOX_KIND_NONE` when hidden, inside a
    /// `Display::None` ancestor / closed `Overlay`, or unlaid-out) plus `flags`
    /// (`NV_LAYOUT_FLAG_*`) to a C-ABI tick hook after layout and before
    /// `collect_publish_overrides`.
    pub type NvTickHookLayoutFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        rects: *const NvLayoutRect,
        box_kinds: *const u8,
        node_capacity: u32,
        flags: u32,
        out_next_ms: *mut u32,
    ) -> u32;

    /// Advances a C-ABI tick hook by `dt_s` seconds at monotonic `now_ms`.
    pub type NvTickHookTickFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        dt_s: f32,
        now_ms: u64,
        out_next_ms: *mut u32,
    ) -> u32;

    /// Forwards OS `prefers-reduced-motion` (`0`/`1`) into a C-ABI tick hook.
    pub type NvTickHookReducedMotionFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        reduced: u32,
        out_next_ms: *mut u32,
    ) -> u32;

    /// Reports the runtime's monotonic clock `now_ms` to a C-ABI tick hook before a commit,
    /// layout, scroll, or caps notification, so a hook sleeping on compositor-offloaded tracks
    /// can catch up the elapsed time before anything retargets or starts.
    pub type NvTickHookClockFn = unsafe extern "C" fn(ctx: *mut c_void, now_ms: u64);

    /// Forwards the host's [`super::NvCompositorAnimCaps`] bitmask into a C-ABI tick hook.
    pub type NvTickHookCompositorAnimCapsFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        caps: u32,
        out_next_ms: *mut u32,
    ) -> u32;

    /// Emits one compositor-offloaded [`NvCompositorAnimation`] track and its keyframe slice into
    /// the runtime's reusable buffer (`keyframes` may be NULL when `keyframe_count == 0`).
    pub type NvEmitCompositorAnimationFn = unsafe extern "C" fn(
        sink_ctx: *mut c_void,
        anim: *const NvCompositorAnimation,
        keyframes: *const NvAnimKeyframe,
        keyframe_count: u32,
    );

    /// Collects active compositor-offloaded animations into the runtime sink.
    pub type NvTickHookCollectCompositorAnimsFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        sink_ctx: *mut c_void,
        emit_anim: NvEmitCompositorAnimationFn,
    );

    /// Boolean query on a C-ABI tick hook (`0` = false, non-zero = true).
    pub type NvTickHookQueryFn = unsafe extern "C" fn(ctx: *mut c_void) -> u32;

    /// Collects active publish overrides and settled notifications into the runtime sink.
    pub type NvTickHookCollectFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        sink_ctx: *mut c_void,
        emit_override: NvEmitPublishOverrideFn,
        emit_resource: NvEmitResourceOverrideFn,
        emit_settled: NvEmitSettledOverrideFn,
    );

    /// Void lifecycle callback (`on_scene_reset` / `destroy`) on a C-ABI tick hook.
    pub type NvTickHookVoidFn = unsafe extern "C" fn(ctx: *mut c_void);

    /// Delivers sorted logical scroll offsets (`scroll_offsets[0..scroll_count]`) and cascaded
    /// visible scroll-container geometry (`containers[0..container_count]`, sorted by `node_id`)
    /// to a C-ABI tick hook immediately before `collect_publish_overrides` without running layout.
    pub type NvTickHookScrollFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        scroll_offsets: *const NvScrollOffset,
        scroll_count: u32,
        containers: *const NvScrollContainer,
        container_count: u32,
        out_next_ms: *mut u32,
    ) -> u32;

    /// Wakes the runtime slot of the tick hook that received it through `bind_waker`, so its next
    /// frame runs even when nothing was committed. Callable from any thread until the hook's
    /// `destroy` returns.
    pub type NvTickHookWakeFn = unsafe extern "C" fn(wake_ctx: *mut c_void);

    /// Hands a C-ABI tick hook the wake callback of its runtime slot right after registration
    /// (`wake(wake_ctx)` is valid until the hook's `destroy` returns). Should the runtime bind
    /// again, the previous `wake_ctx` stays valid until that `bind_waker` call returns.
    pub type NvTickHookBindWakerFn =
        unsafe extern "C" fn(ctx: *mut c_void, wake: NvTickHookWakeFn, wake_ctx: *mut c_void);

    /// Registers one C-ABI tick hook through an [`NvTickHookRegistrar`]. On `NV_RUNTIME_OK` the
    /// runtime owns `ctx` (it calls `hook.destroy(ctx)` when it removes the hook); on any other
    /// status the caller still owns `ctx`.
    pub type NvTickHookAddFn = unsafe extern "C" fn(
        registrar_ctx: *mut c_void,
        hook: *const NvTickHookVtable,
        ctx: *mut c_void,
    ) -> i32;
}

/// 24-byte cascaded scroll-container descriptor handed to [`NvTickHookVtable::on_scroll`] and
/// `FrameTickHook::on_scroll` (sorted ascending by `node_id`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 24)]
pub struct NvScrollContainer {
    /// Scroll container `NodeId`.
    #[nativeview_abi(offset = 0)]
    pub node_id: NodeId,
    /// Bitmask of `NV_SCROLL_CONTAINER_*` (`ALLOW_X`, `ALLOW_Y`, `RTL`).
    #[nativeview_abi(offset = 4)]
    pub flags: u32,
    /// Total scrollable content width in logical px (post-cascade, RTL-aware, virtualized).
    #[nativeview_abi(offset = 8)]
    pub content_width: f32,
    /// Total scrollable content height in logical px (post-cascade, virtualized).
    #[nativeview_abi(offset = 12)]
    pub content_height: f32,
    /// Cascaded border width in logical px (subtracted from border-box to obtain the padding-box scrollport).
    #[nativeview_abi(offset = 16)]
    pub border_width: f32,
    /// Optional virtualized top spacer offset (`Scroll::virtual_top_spacer`, `0.0` when absent).
    #[nativeview_abi(offset = 20)]
    pub virtual_top_spacer: f32,
}

impl NvScrollContainer {
    /// Returns `true` when this container allows scrolling on the horizontal (inline) axis.
    #[inline]
    pub const fn allow_x(self) -> bool {
        (self.flags & NV_SCROLL_CONTAINER_ALLOW_X) != 0
    }

    /// Returns `true` when this container allows scrolling on the vertical (block) axis.
    #[inline]
    pub const fn allow_y(self) -> bool {
        (self.flags & NV_SCROLL_CONTAINER_ALLOW_Y) != 0
    }

    /// Returns `true` when this container resolves horizontal scroll offsets in RTL (`[-max_x, 0.0]`).
    #[inline]
    pub const fn is_rtl(self) -> bool {
        (self.flags & NV_SCROLL_CONTAINER_RTL) != 0
    }
}

/// Borrowed view of committed authored store tables and change slices handed to
/// [`NvTickHookVtable::on_commit`] before scene publication (zero heap allocations).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 80)]
pub struct NvCommitView {
    /// Total slot capacity of the `rows` array (`1..node_capacity`).
    #[nativeview_abi(offset64 = 0)]
    pub node_capacity: u32,
    /// Number of published tables in `tables`.
    #[nativeview_abi(offset64 = 4)]
    pub table_count: u32,
    /// Number of newly created node IDs in `created`.
    #[nativeview_abi(offset64 = 8)]
    pub created_count: u32,
    /// Number of mutated node IDs in `touched`.
    #[nativeview_abi(offset64 = 12)]
    pub touched_count: u32,
    /// Number of removed node IDs in `removed`.
    #[nativeview_abi(offset64 = 16)]
    pub removed_count: u32,
    /// Commit-wide bitflags (`NV_COMMIT_FLAG_*`).
    #[nativeview_abi(offset64 = 20)]
    pub flags: u32,
    /// Borrowed node header array of length `node_capacity`.
    #[nativeview_abi(offset64 = 24)]
    pub rows: *const NvNodeRow,
    /// Borrowed table column descriptors of length `table_count`.
    #[nativeview_abi(offset64 = 32)]
    pub tables: *const NvTableView,
    /// Borrowed slice of `created_count` newly created node IDs.
    #[nativeview_abi(offset64 = 40)]
    pub created: *const NodeId,
    /// Borrowed slice of `touched_count` modified node IDs.
    #[nativeview_abi(offset64 = 48)]
    pub touched: *const NodeId,
    /// Borrowed slice of `removed_count` destroyed node IDs.
    #[nativeview_abi(offset64 = 56)]
    pub removed: *const NodeId,
    /// Opaque context pointer passed to `resource_payload`.
    #[nativeview_abi(offset64 = 64)]
    pub resource_ctx: *mut c_void,
    /// Optional lookup callback for resolving flat resource payloads during `on_commit`.
    #[nativeview_abi(offset64 = 72)]
    pub resource_payload: Option<NvCommitResourcePayloadFn>,
}

/// Module-free C-ABI `FrameTickHook` vtable registered via [`super::NvRuntimeApi::add_tick_hook`].
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 136)]
pub struct NvTickHookVtable {
    /// Must equal `sizeof(NvTickHookVtable)`.
    #[nativeview_abi(offset64 = 0)]
    pub struct_size: u32,
    /// Dispatch priority (`TickPriority`: lower runs earlier; e.g. `10` = motion).
    #[nativeview_abi(offset64 = 4)]
    pub priority: i32,
    /// Optional pacing demand query callback.
    #[nativeview_abi(offset64 = 8)]
    pub demand: Option<NvTickHookDemandFn>,
    /// Optional commit observer invoked after every store transaction.
    #[nativeview_abi(offset64 = 16)]
    pub on_commit: Option<NvTickHookCommitFn>,
    /// Optional per-frame tick callback advancing hook state by `dt_s`.
    #[nativeview_abi(offset64 = 24)]
    pub tick: Option<NvTickHookTickFn>,
    /// Optional handler for OS `prefers-reduced-motion` updates.
    #[nativeview_abi(offset64 = 32)]
    pub set_reduced_motion: Option<NvTickHookReducedMotionFn>,
    /// Optional fast-path check indicating whether the hook holds active publish overrides.
    #[nativeview_abi(offset64 = 40)]
    pub has_publish_overrides: Option<NvTickHookQueryFn>,
    /// Optional dirty-flag check/clear indicating publish overrides changed since last frame.
    #[nativeview_abi(offset64 = 48)]
    pub take_publish_dirty: Option<NvTickHookQueryFn>,
    /// Optional collector emitting active [`NvPublishOverride`]s and settled notifications.
    #[nativeview_abi(offset64 = 56)]
    pub collect_publish_overrides: Option<NvTickHookCollectFn>,
    /// Optional hook reset callback invoked when the surface clears or reloads its scene.
    #[nativeview_abi(offset64 = 64)]
    pub on_scene_reset: Option<NvTickHookVoidFn>,
    /// Optional destructor invoked when the runtime drops the hook registration.
    #[nativeview_abi(offset64 = 72)]
    pub destroy: Option<NvTickHookVoidFn>,
    /// Optional post-layout observer invoked after layout and before `collect_publish_overrides`.
    #[nativeview_abi(offset64 = 80)]
    pub on_layout: Option<NvTickHookLayoutFn>,
    /// Optional scroll-offset and scroll-container observer invoked before `collect_publish_overrides`.
    #[nativeview_abi(offset64 = 88)]
    pub on_scroll: Option<NvTickHookScrollFn>,
    /// Optional receiver of the hook's slot wake callback, called once right after registration.
    #[nativeview_abi(offset64 = 96)]
    pub bind_waker: Option<NvTickHookBindWakerFn>,
    /// Optional handler for host [`super::NvCompositorAnimCaps`] updates.
    #[nativeview_abi(offset64 = 104)]
    pub set_compositor_anim_caps: Option<NvTickHookCompositorAnimCapsFn>,
    /// Optional collector emitting active compositor-offloaded [`NvCompositorAnimation`] tracks.
    #[nativeview_abi(offset64 = 112)]
    pub collect_compositor_animations: Option<NvTickHookCollectCompositorAnimsFn>,
    /// Optional receiver of the runtime clock before each commit / layout / scroll / caps
    /// notification ([`NvTickHookClockFn`]).
    #[nativeview_abi(offset64 = 120)]
    pub on_clock: Option<NvTickHookClockFn>,
    /// Optional collector emitting active [`super::NvParamOverride`] entries.
    #[nativeview_abi(offset64 = 128)]
    pub collect_param_overrides: Option<NvTickHookCollectParamOverridesFn>,
}

/// Registrar the runtime passes to an app's [`NvTickHooksApi::install`]: the app registers its
/// tick hooks for that surface through `add(ctx, ..)`, and the runtime removes and destroys them
/// before it destroys or hot-swaps the app.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvTickHookRegistrar {
    /// Opaque runtime context passed back to `add`.
    #[nativeview_abi(offset64 = 0)]
    pub ctx: *mut c_void,
    /// Registers one hook (see [`NvTickHookAddFn`]).
    #[nativeview_abi(offset64 = 8)]
    pub add: NvTickHookAddFn,
}

/// Optional app interface (`NV_IFACE_TICK_HOOKS = 10`): frame tick hooks the app image supplies
/// for each surface (e.g. its animation drivers), so they run against the app's own statics.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_TICK_HOOKS)]
pub struct NvTickHooksApi {
    /// Registers the app's tick hooks for `handle` through `registrar` (valid only during the
    /// call). Called once after the app is attached, before its first render.
    pub install: unsafe extern "C" fn(handle: NvAppHandle, registrar: *const NvTickHookRegistrar),
}

const _: () = {
    assert!(size_of::<NvTickOutcome>() == 16 && align_of::<NvTickOutcome>() == 4);
    assert!(offset_of!(NvTickOutcome, changed) == 0 && offset_of!(NvTickOutcome, demand) == 4);
    assert!(offset_of!(NvTickOutcome, next_tick_ms) == 8 && offset_of!(NvTickOutcome, flags) == 12);
    assert!(size_of::<NvPublishOverride>() == 128 && align_of::<NvPublishOverride>() == 4);
    assert!(offset_of!(NvPublishOverride, node_id) == 0 && offset_of!(NvPublishOverride, mask) == 4);
    assert!(offset_of!(NvPublishOverride, opacity) == 20 && offset_of!(NvPublishOverride, translate_x) == 28);
    assert!(offset_of!(NvPublishOverride, origin_y) == 52 && offset_of!(NvPublishOverride, rect_x) == 56);
    assert!(offset_of!(NvPublishOverride, rect_height) == 68 && offset_of!(NvPublishOverride, clip_x) == 72);
    assert!(offset_of!(NvPublishOverride, clip_radius) == 88 && offset_of!(NvPublishOverride, rotate_x) == 92);
    assert!(offset_of!(NvPublishOverride, transform_flags) == 116);
    assert!(offset_of!(NvPublishOverride, skew_x) == 120 && offset_of!(NvPublishOverride, skew_y) == 124);
    assert!(size_of::<NvScrollContainer>() == 24 && align_of::<NvScrollContainer>() == 4);
    assert!(offset_of!(NvScrollContainer, node_id) == 0 && offset_of!(NvScrollContainer, flags) == 4);
    assert!(offset_of!(NvScrollContainer, content_width) == 8 && offset_of!(NvScrollContainer, content_height) == 12);
    assert!(offset_of!(NvScrollContainer, border_width) == 16 && offset_of!(NvScrollContainer, virtual_top_spacer) == 20);
    assert!(size_of::<NvCommitView>() == 24 + 7 * size_of::<*const u8>());
    assert!(size_of::<NvTickHookVtable>() == 8 + 16 * size_of::<*const u8>());
    assert!(size_of::<NvTickHookRegistrar>() == 2 * size_of::<*const u8>());
};
