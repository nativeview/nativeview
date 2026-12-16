//! Embedding-host entry points: native paragraph measurement/hit-test, scene-guarded resource
//! payloads, and optional app capabilities (props, outbound events, state snapshots, hot patches).

use std::sync::Arc;

use nativeview_abi::{
    finite_non_neg_f32, ArenaOffset, ByteLen, Key64, NodeId, NvBufferSlice, NvEventBatch,
    NvLeafMeasureInput, NvMapEntry, NvPropsRef, NvRuntimeHandle, NvRuntimeHitTestParagraphFn,
    NvRuntimeMeasureLeafFn, NvRuntimeMeasureParagraphFn, NvStrSlice, NvTextParagraphView,
    NvTextRun, TextRunFlags, NV_AVAIL_SPACE_DEFINITE, NV_AVAIL_SPACE_MAX_CONTENT,
    NV_AVAIL_SPACE_MIN_CONTENT, NV_BASE_DIR_AUTO, NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT,
    NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT, NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN,
    NV_LINE_HEIGHT_AUTO, NV_LINE_HEIGHT_PERCENT, NV_LINE_HEIGHT_POINTS,
    NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_engine::HotPatchMsg;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ParagraphMeasureCache, Size, TextMeasurer,
    TextStyle, heuristic_hit_test_paragraph,
};
use nativeview_store::{Length, ResourceId, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual, WhiteSpace, has_visual_children};

use super::{host_bytes, required, runtime_catch_unwind, with_runtime, write_opt, SendPtr};
use crate::builder::RuntimeError;

/// [`TextMeasurer`] calling a host `NvRuntimeMeasureParagraphFn` (+ optional
/// `NvRuntimeHitTestParagraphFn`) on the owner thread during layout / hit-testing.
struct HostParagraphMeasurer {
    measure: NvRuntimeMeasureParagraphFn,
    hit_test: Option<NvRuntimeHitTestParagraphFn>,
    ctx: SendPtr,
    cache: ParagraphMeasureCache,
}

impl HostParagraphMeasurer {
    #[inline]
    fn measure_paragraph_impl(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32) {
        let runs = nativeview_layout::paragraph_runs(paragraph);
        if runs.is_empty()
            || paragraph.text.len == 0
            || runs
                .iter()
                .any(|r| !r.font_size.is_finite() || r.font_size <= 0.0)
        {
            return (0.0, 0.0);
        }
        // `nowrap` / `pre` never wrap: the host gets an unconstrained width regardless of probe.
        let wraps = paragraph.white_space != WhiteSpace::NoWrap as u8
            && paragraph.white_space != WhiteSpace::Pre as u8;
        let max_width = match max_width.filter(|_| wraps) {
            Some(w) if w.is_finite() => w.max(0.0),
            _ => f32::INFINITY,
        };
        self.cache
            .get_or_measure(paragraph, max_width, layout_hash, || {
                let (mut width, mut height) = (0.0f32, 0.0f32);
                // SAFETY: The host guarantees `measure(ctx, ..)` stays callable until replaced or
                // destroyed; `paragraph` and both out slots outlive the synchronous call.
                unsafe {
                    (self.measure)(
                        self.ctx.as_ptr(),
                        paragraph,
                        max_width,
                        &raw mut width,
                        &raw mut height,
                    );
                }
                (finite_non_neg_f32(width), finite_non_neg_f32(height))
            })
    }
}

impl TextMeasurer for HostParagraphMeasurer {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        if text.is_empty() || !style.font_size.is_finite() || style.font_size <= 0.0 {
            return (0.0, 0.0);
        }
        let lh = style.line_height;
        let (line_height, line_height_unit) = match lh.value() {
            v if lh.is_auto() || !v.is_finite() || v <= 0.0 => (0.0, NV_LINE_HEIGHT_AUTO),
            v if lh.is_percent() => (v, NV_LINE_HEIGHT_PERCENT),
            v => (v, NV_LINE_HEIGHT_POINTS),
        };
        let run = NvTextRun {
            text_off: ArenaOffset::ZERO,
            text_len: ByteLen(text.len() as u32),
            node_id: NodeId::NULL,
            color: style.color.0,
            background: 0,
            font_size: style.font_size,
            letter_spacing: if style.letter_spacing.is_finite() {
                style.letter_spacing
            } else {
                0.0
            },
            line_height,
            font_family_off: ArenaOffset::ZERO,
            font_family_len: ByteLen(style.font_family.len() as u32),
            font_weight: style.font_weight.clamp(100, 900),
            line_height_unit,
            font_style: style.font_style as u8,
            text_decoration: style.text_decoration.bits(),
            vertical_align: style.vertical_align as u8,
            run_flags: if style.wraps() {
                TextRunFlags::EMPTY
            } else {
                TextRunFlags::NOWRAP
            },
            _reserved: 0,
            font_variations: style.font_variations.raw(),
            font_var_off: 0,
            font_var_len: 0,
        };
        let view = NvTextParagraphView {
            max_lines: style.max_lines,
            run_count: 1,
            text_align: style.text_align as u8,
            white_space: style.white_space as u8,
            word_break: style.word_break as u8,
            overflow_wrap: style.overflow_wrap as u8,
            base_direction: NV_BASE_DIR_AUTO,
            flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
            _reserved: 0,
            text: NvStrSlice::from_str(text),
            font_families_slab: NvStrSlice::from_str(style.font_family),
            runs: &raw const run,
            variations: core::ptr::null(),
            variation_count: 0,
            _var_pad: 0,
        };
        self.measure_paragraph(&view, max_width)
    }

    fn measure_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_paragraph_impl(paragraph, max_width, None)
    }

    fn measure_paragraph_keyed(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32) {
        self.measure_paragraph_impl(paragraph, max_width, layout_hash)
    }

    fn clear_cache(&self) {
        self.cache.clear();
    }

    fn hit_test_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        if let Some(ht) = self.hit_test {
            // SAFETY: The host guarantees `hit_test(ctx, ..)` stays callable until replaced or
            // destroyed; `paragraph` outlives the synchronous call.
            let id = unsafe { ht(self.ctx.as_ptr(), paragraph, box_width, local_x, local_y) };
            (!id.is_null()).then_some(id)
        } else {
            heuristic_hit_test_paragraph(paragraph, box_width, local_x, local_y)
        }
    }
}

pub(super) unsafe extern "C" fn rt_set_paragraph_measurer(
    handle: NvRuntimeHandle,
    measure: Option<NvRuntimeMeasureParagraphFn>,
    hit_test: Option<NvRuntimeHitTestParagraphFn>,
    ctx: *mut core::ffi::c_void,
) -> i32 {
    with_runtime("nv_runtime::set_paragraph_measurer", handle, |rt| {
        if measure.is_none() && hit_test.is_some() {
            return Err(RuntimeError::InvalidArg(
                "set_paragraph_measurer: hit_test requires a non-null measure callback",
            ));
        }
        let measurer = measure.map(|measure| {
            Arc::new(HostParagraphMeasurer {
                measure,
                hit_test,
                ctx: SendPtr(ctx),
                cache: ParagraphMeasureCache::new(),
            }) as Arc<dyn TextMeasurer>
        });
        rt.set_text_measurer_shared(measurer)
    })
}

#[inline]
fn positive_points(len: Length) -> f32 {
    if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
        len.value()
    } else {
        0.0
    }
}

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
        let (padding_x, padding_y) = ctx.store.try_row::<Layout>(ctx.node).map_or((0.0, 0.0), |l| {
            (
                positive_points(l.padding_left()) + positive_points(l.padding_right()),
                positive_points(l.padding_top()) + positive_points(l.padding_bottom()),
            )
        });
        let border_width = ctx
            .store
            .try_row::<Visual>(ctx.node)
            .map(|v| v.border_width())
            .filter(|bw| bw.is_finite() && *bw > 0.0)
            .unwrap_or(0.0);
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    type Seen = (f32, u16, f32, u8, f32, String, f32);
    static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

    unsafe extern "C" fn record(
        _ctx: *mut core::ffi::c_void,
        paragraph: *const NvTextParagraphView,
        max_width: f32,
        out_width: *mut f32,
        out_height: *mut f32,
    ) {
        // SAFETY: The runtime passes a live paragraph view whose slices are borrowed for the call.
        let view = unsafe { &*paragraph };
        let runs = nativeview_layout::paragraph_runs(view);
        let r = &runs[0];
        let family = nativeview_layout::run_font_family(view, r).to_owned();
        SEEN.lock().unwrap().push((
            r.font_size,
            r.font_weight,
            r.line_height,
            r.line_height_unit,
            r.letter_spacing,
            family,
            max_width,
        ));
        // SAFETY: Runtime-owned out slots.
        unsafe {
            *out_width = 5.0;
            *out_height = 6.0;
        }
    }

    #[test]
    fn host_measurer_sanitizes_the_style_and_skips_degenerate_sizes() {
        use nativeview_store::Length;

        let m = HostParagraphMeasurer {
            measure: record,
            hit_test: None,
            ctx: SendPtr(core::ptr::null_mut()),
            cache: ParagraphMeasureCache::new(),
        };
        for size in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(m.measure("x", &TextStyle::sized(size), None), (0.0, 0.0));
        }
        assert!(SEEN.lock().unwrap().is_empty(), "degenerate sizes never reach the host");
        let base = TextStyle { font_family: "Mono", ..TextStyle::sized(12.0) };
        let cases = [
            TextStyle { font_weight: 0, letter_spacing: f32::NAN, ..base },
            TextStyle { font_weight: 1000, line_height: Length::points(-3.0), ..base },
            TextStyle { font_weight: 650, line_height: Length::percent(150.0), ..base },
            TextStyle { line_height: Length::points(20.0), letter_spacing: 1.5, ..base },
            TextStyle { white_space: WhiteSpace::NoWrap, ..base },
        ];
        for style in &cases {
            assert_eq!(m.measure("x", style, Some(10.0)), (5.0, 6.0));
        }
        let inf = f32::INFINITY;
        let mono = || "Mono".to_owned();
        assert_eq!(
            *SEEN.lock().unwrap(),
            [
                (12.0, 100, 0.0, NV_LINE_HEIGHT_AUTO, 0.0, mono(), 10.0),
                (12.0, 900, 0.0, NV_LINE_HEIGHT_AUTO, 0.0, mono(), 10.0),
                (12.0, 650, 150.0, NV_LINE_HEIGHT_PERCENT, 0.0, mono(), 10.0),
                (12.0, 400, 20.0, NV_LINE_HEIGHT_POINTS, 1.5, mono(), 10.0),
                (12.0, 400, 0.0, NV_LINE_HEIGHT_AUTO, 0.0, mono(), inf),
            ]
        );
    }
}
