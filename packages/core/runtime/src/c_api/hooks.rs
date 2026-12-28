//! Embedding-host entry points: intrinsic leaf measurement, scene-guarded resource payloads,
//! and optional app capabilities (props, outbound events, state snapshots, hot patches).

use std::sync::Arc;

use nativeview_abi::{
    finite_non_neg_f32, Key64, NvBufferSlice, NvEventBatch, NvLeafMeasureInput,
    NvMapEntry, NvPropsRef, NvRuntimeHandle, NvRuntimeMeasureLeafFn, NvStrSlice,
    NV_AVAIL_SPACE_DEFINITE, NV_AVAIL_SPACE_MAX_CONTENT, NV_AVAIL_SPACE_MIN_CONTENT,
    NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT, NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT,
    NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN,
};
use nativeview_engine::HotPatchMsg;
use nativeview_layout::{
    AvailableSpace, LeafInsets, LeafMeasureContext, LeafMeasureHook, Size,
};
use nativeview_store::{ResourceId, TableSlot};
use nativeview_tables::tables::{Typography, has_visual_children};

use super::{host_bytes, required, runtime_catch_unwind, with_runtime, write_opt, SendPtr};
use crate::builder::RuntimeError;

#[inline]
fn avail_space_parts(space: AvailableSpace) -> (f32, u8) {
    match space {
        AvailableSpace::Definite(v) => (finite_non_neg_f32(v), NV_AVAIL_SPACE_DEFINITE),
        AvailableSpace::MinContent => (0.0, NV_AVAIL_SPACE_MIN_CONTENT),
        AvailableSpace::MaxContent => (0.0, NV_AVAIL_SPACE_MAX_CONTENT),
    }
}

unsafe extern "C" fn measure_leaf_text_trampoline(
    text_ctx: *mut core::ffi::c_void,
    text: NvStrSlice,
    font_size: f32,
    font_weight: u16,
    max_width: f32,
    out_width: *mut f32,
    out_height: *mut f32,
) {
    runtime_catch_unwind("nv_runtime::measure_leaf_text", (), || {
        if text_ctx.is_null() || out_width.is_null() || out_height.is_null() {
            return;
        }
        // SAFETY: `text_ctx` borrows the stack-lived `LeafMeasureContext` for this synchronous call.
        let ctx = unsafe { &*(text_ctx.cast::<LeafMeasureContext<'_>>()) };
        // SAFETY: Caller supplies a readable UTF-8 slice (`as_str` validates null, `len > isize::MAX`, and UTF-8).
        let text_str = match unsafe { text.as_str() } {
            Ok(s) => s,
            Err(_) => {
                // SAFETY: Checked non-null above.
                unsafe {
                    *out_width = 0.0;
                    *out_height = 0.0;
                }
                return;
            }
        };
        let mut style = ctx.resolved_text.in_store(ctx.store);
        if font_size.is_finite() && font_size > 0.0 {
            style.font_size = font_size;
        }
        if font_weight > 0 {
            style.font_weight = font_weight.clamp(100, 900);
        }
        let max_w = (max_width.is_finite() && max_width >= 0.0).then_some(max_width);
        let (w, h) = ctx.text_measurer.measure(text_str, &style, max_w);
        // SAFETY: Checked non-null above.
        unsafe {
            *out_width = finite_non_neg_f32(w);
            *out_height = finite_non_neg_f32(h);
        }
    });
}

/// [`LeafMeasureHook`] calling a host `NvRuntimeMeasureLeafFn` on the owner thread during layout.
struct HostLeafMeasurer {
    slot: TableSlot,
    measure: NvRuntimeMeasureLeafFn,
    ctx: SendPtr,
}

impl LeafMeasureHook for HostLeafMeasurer {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let words = ctx.store.words(ctx.node, self.slot)?;
        let mut flags = 0u32;
        if has_visual_children(ctx.store, ctx.node) {
            flags |= NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
        }
        let typo = ctx.store.try_row::<Typography>(ctx.node);
        let font_size = match typo.as_ref() {
            Some(t) if t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0 => {
                flags |= NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT;
                t.font_size()
            }
            _ => ctx.resolved_text.font_size,
        };
        let font_weight = match typo.as_ref() {
            Some(t) if t.is_font_weight_explicit() && t.font_weight() > 0 => {
                flags |= NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT;
                t.font_weight()
            }
            _ => ctx.resolved_text.font_weight,
        };
        let LeafInsets { padding_x, padding_y, border_width, .. } = ctx.insets();
        let (avail_width, avail_width_kind) = avail_space_parts(ctx.available_space.width);
        let (avail_height, avail_height_kind) = avail_space_parts(ctx.available_space.height);
        let text_slab_bytes = ctx.store.text_slab();
        let input = NvLeafMeasureInput {
            node_id: ctx.node,
            flags,
            known_width: ctx.known_dimensions.width.unwrap_or(f32::NAN),
            known_height: ctx.known_dimensions.height.unwrap_or(f32::NAN),
            avail_width,
            avail_height,
            padding_x,
            padding_y,
            border_width,
            aspect_ratio: ctx.aspect_ratio.unwrap_or(f32::NAN),
            font_size,
            row_word_count: words.len() as u32,
            font_weight,
            avail_width_kind,
            avail_height_kind,
            _reserved: 0,
            row_words: if words.is_empty() {
                core::ptr::null()
            } else {
                words.as_ptr().cast::<u32>()
            },
            text_slab: NvStrSlice {
                ptr: if text_slab_bytes.is_empty() {
                    core::ptr::null()
                } else {
                    text_slab_bytes.as_ptr()
                },
                len: text_slab_bytes.len(),
            },
            measure_text_ctx: core::ptr::from_ref(ctx).cast_mut().cast(),
            measure_text: Some(measure_leaf_text_trampoline),
        };
        let (mut out_w, mut out_h) = (0.0f32, 0.0f32);
        // SAFETY: Host guarantees `measure(ctx, ..)` stays valid until cleared or surface destroyed;
        // `input`, `words`, `text_slab`, `ctx`, and out slots all live for this synchronous call.
        let handled = unsafe { (self.measure)(self.ctx.as_ptr(), &raw const input, &raw mut out_w, &raw mut out_h) };
        if handled == 0 {
            return None;
        }
        Some(Size {
            width: finite_non_neg_f32(out_w),
            height: finite_non_neg_f32(out_h),
        })
    }
}

pub(super) unsafe extern "C" fn rt_set_leaf_measurer(
    handle: NvRuntimeHandle,
    table_key: u64,
    measure: Option<NvRuntimeMeasureLeafFn>,
    ctx: *mut core::ffi::c_void,
) -> i32 {
    with_runtime("nv_runtime::set_leaf_measurer", handle, |rt| {
        if table_key == 0 {
            return Err(RuntimeError::InvalidArg(
                "set_leaf_measurer: table_key must be non-zero",
            ));
        }
        let make = measure.map(|measure| {
            let ctx_ptr = SendPtr(ctx);
            Box::new(move |slot: TableSlot| -> Arc<dyn LeafMeasureHook> {
                Arc::new(HostLeafMeasurer {
                    slot,
                    measure,
                    ctx: SendPtr(ctx_ptr.as_ptr()),
                })
            }) as Box<dyn Fn(TableSlot) -> Arc<dyn LeafMeasureHook> + Send + Sync>
        });
        rt.set_keyed_measure_hook_shared(Key64(table_key), make)
    })
}

pub(super) unsafe extern "C" fn rt_set_props(
    handle: NvRuntimeHandle,
    entries: *const NvMapEntry,
    count: u32,
    out_changed: *mut u32,
) -> i32 {
    with_runtime("nv_runtime::set_props", handle, |rt| {
        // SAFETY: Caller guarantees `entries` holds `count` valid entries for this call.
        let props = unsafe { NvPropsRef::try_from_raw_parts(entries, count) }.ok_or(
            RuntimeError::InvalidArg("invalid NvMapEntry array (null/misaligned pointer or len overflow)"),
        )?;
        let changed = rt.set_props_shared(props)?;
        // SAFETY: `out_changed` is null or a valid caller out slot.
        unsafe { write_opt(out_changed, u32::from(changed)) };
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_drain_emitted_events(
    handle: NvRuntimeHandle,
    out_events: *mut NvEventBatch,
) -> i32 {
    with_runtime("nv_runtime::drain_emitted_events", handle, |rt| {
        // Draining is destructive: validate the slot before any events leave the app.
        let out = required(out_events, "null out_events")?;
        let events = rt.drain_emitted_events_shared()?;
        // SAFETY: `out` is a non-null caller out slot.
        unsafe { out.write(events) };
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_snapshot_state(
    handle: NvRuntimeHandle,
    out_state: *mut NvBufferSlice,
) -> i32 {
    with_runtime("nv_runtime::snapshot_state", handle, |rt| {
        let out = required(out_state, "null out_state")?;
        let state = rt.snapshot_state_shared()?;
        // SAFETY: `out` is a non-null caller out slot.
        unsafe { out.write(state) };
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_restore_state(
    handle: NvRuntimeHandle,
    state: NvBufferSlice,
) -> i32 {
    with_runtime("nv_runtime::restore_state", handle, |rt| {
        // SAFETY: Caller guarantees `state` is readable for `state.len` bytes when valid.
        let bytes = unsafe { host_bytes(state, "invalid state NvBufferSlice") }?;
        rt.restore_state_shared(bytes)
    })
}

pub(super) unsafe extern "C" fn rt_apply_hot_patch(
    handle: NvRuntimeHandle,
    patch: NvBufferSlice,
    out_changed: *mut u32,
) -> i32 {
    with_runtime("nv_runtime::apply_hot_patch", handle, |rt| {
        // SAFETY: Caller guarantees `patch` is readable for `len` bytes when valid.
        let bytes = unsafe { host_bytes(patch, "invalid patch NvBufferSlice") }?;
        let patch = HotPatchMsg::from_bytes(bytes)
            .map_err(|_| RuntimeError::InvalidArg("malformed NV_HOT_PATCH frame"))?;
        let changed = rt.apply_hot_patch_shared(&patch)?;
        // SAFETY: `out_changed` is null or a valid caller out slot.
        unsafe { write_opt(out_changed, u32::from(changed)) };
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_resource_payload(
    handle: NvRuntimeHandle,
    resource_id: u32,
    out_kind: *mut u64,
    out_payload: *mut NvBufferSlice,
) -> i32 {
    with_runtime("nv_runtime::resource_payload", handle, |rt| {
        let out = required(out_payload, "null out_payload")?;
        rt.check_not_poisoned()?;
        let _reader = rt.core.lock.scene_bound_read_guard().ok_or(RuntimeError::InvalidArg(
            "resource_payload requires an active scene_acquire",
        ))?;
        // SAFETY: `_reader` (and the host's own `scene_acquire`, which the returned borrow is
        // documented to be tied to) exclude writers.
        let (kind, bytes) = unsafe { rt.published_resource(ResourceId(resource_id)) }
            .ok_or(RuntimeError::NotFound("resource id is not live in the published scene"))?;
        // SAFETY: `out_kind` is null or a valid slot; `out` is a non-null caller out slot.
        unsafe {
            write_opt(out_kind, kind.0);
            out.write(NvBufferSlice::from_slice(bytes));
        }
        Ok(())
    })
}


