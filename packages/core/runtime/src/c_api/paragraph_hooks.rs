//! Native host paragraph measurement, placeholder layout, and glyph hit-testing C ABI bridge
//! (`set_paragraph_measurer` + `set_paragraph_placeholder_measurer`).

use std::sync::Arc;

use nativeview_abi::{
    finite_non_neg_f32, ByteLen, NodeId, NvPlaceholderLayout, NvRuntimeHandle,
    NvRuntimeHitTestParagraphFn, NvRuntimeLayoutParagraphPlaceholdersFn,
    NvRuntimeMeasureParagraphFn, NvStrSlice, NvTextParagraphView, NvTextRun, TextRunFlags,
    NV_BASE_DIR_AUTO, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_layout::{
    ParagraphMeasureCache, PlaceholderLayout, RunFontSettings, TextMeasurer, TextStyle,
    heuristic_hit_test_paragraph, heuristic_layout_paragraph_placeholders, style_text_run,
};
use nativeview_tables::tables::WhiteSpace;

use super::{with_runtime, SendPtr};
use crate::builder::RuntimeError;

/// Owner-thread hook registry backing `set_paragraph_measurer` +
/// `set_paragraph_placeholder_measurer` so the two registrations compose in any order without
/// locking on the layout hot path.
#[derive(Default)]
pub(crate) struct HostParagraphHookState {
    inner: std::sync::Mutex<HostParagraphHookPair>,
}

#[derive(Clone, Copy)]
struct HostParagraphHookPair {
    measure: Option<NvRuntimeMeasureParagraphFn>,
    hit_test: Option<NvRuntimeHitTestParagraphFn>,
    ctx: SendPtr,
    layout_placeholders: Option<NvRuntimeLayoutParagraphPlaceholdersFn>,
    ph_ctx: SendPtr,
}

impl Default for HostParagraphHookPair {
    fn default() -> Self {
        Self {
            measure: None,
            hit_test: None,
            ctx: SendPtr(core::ptr::null_mut()),
            layout_placeholders: None,
            ph_ctx: SendPtr(core::ptr::null_mut()),
        }
    }
}

/// [`TextMeasurer`] calling a host `NvRuntimeMeasureParagraphFn` (+ optional
/// `NvRuntimeHitTestParagraphFn` and `NvRuntimeLayoutParagraphPlaceholdersFn`) on the owner
/// thread during layout / hit-testing.
struct HostParagraphMeasurer {
    measure: NvRuntimeMeasureParagraphFn,
    hit_test: Option<NvRuntimeHitTestParagraphFn>,
    ctx: SendPtr,
    layout_placeholders: Option<(NvRuntimeLayoutParagraphPlaceholdersFn, SendPtr)>,
    cache: ParagraphMeasureCache,
}

#[inline]
fn has_invalid_text_run(runs: &[NvTextRun]) -> bool {
    // Placeholder runs store outer widget width in `font_size` (which may legally be `0.0` for an
    // empty `InlineBlock`); only non-placeholder text runs require positive finite `font_size`.
    runs.iter().any(|r| {
        !r.run_flags.contains(TextRunFlags::PLACEHOLDER)
            && (!r.font_size.is_finite() || r.font_size <= 0.0)
    })
}

#[inline]
fn effective_host_max_width(paragraph: &NvTextParagraphView, max_width: Option<f32>) -> f32 {
    let wraps = paragraph.white_space != WhiteSpace::NoWrap as u8
        && paragraph.white_space != WhiteSpace::Pre as u8;
    match max_width.filter(|_| wraps) {
        Some(w) if w.is_finite() => w.max(0.0),
        _ => f32::INFINITY,
    }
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
        if runs.is_empty() || paragraph.text.len == 0 || has_invalid_text_run(runs) {
            return (0.0, 0.0);
        }
        let max_width = effective_host_max_width(paragraph, max_width);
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
        let mut run = style_text_run(
            style,
            0,
            style.font_family.len() as u32,
            RunFontSettings::default(),
        );
        run.text_len = ByteLen(text.len() as u32);
        let view = NvTextParagraphView {
            max_lines: style.max_lines,
            run_count: 1,
            text_align: style.text_align as u8,
            white_space: style.white_space as u8,
            word_break: style.word_break as u8,
            overflow_wrap: style.overflow_wrap as u8,
            base_direction: NV_BASE_DIR_AUTO,
            flags: NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
            text_wrap: style.text_wrap as u8,
            _reserved: 0,
            text: NvStrSlice::from_str(text),
            font_families_slab: NvStrSlice::from_str(style.font_family),
            runs: &raw const run,
            font_settings: core::ptr::null(),
            font_setting_count: 0,
            _pad: 0,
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

    fn layout_paragraph_placeholders(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        out: &mut Vec<PlaceholderLayout>,
    ) -> (f32, f32) {
        let Some((layout_ph, ph_ctx)) = self.layout_placeholders else {
            return heuristic_layout_paragraph_placeholders(paragraph, max_width, out);
        };
        let runs = nativeview_layout::paragraph_runs(paragraph);
        if runs.is_empty() || paragraph.text.len == 0 || has_invalid_text_run(runs) {
            out.clear();
            return (0.0, 0.0);
        }
        let host_max_width = effective_host_max_width(paragraph, max_width);
        let ph_count = runs
            .iter()
            .filter(|r| r.run_flags.contains(TextRunFlags::PLACEHOLDER))
            .count();
        out.clear();
        out.resize(ph_count, NvPlaceholderLayout::default());
        let (mut written, mut width, mut height) = (0u32, 0.0f32, 0.0f32);
        // SAFETY: `out` has `ph_count` initialized `NvPlaceholderLayout` slots (`PlaceholderLayout`
        // is a type alias for `NvPlaceholderLayout`); all pointers outlive the synchronous call.
        unsafe {
            layout_ph(
                ph_ctx.as_ptr(),
                paragraph,
                host_max_width,
                if ph_count > 0 { out.as_mut_ptr() } else { core::ptr::null_mut() },
                ph_count as u32,
                &raw mut written,
                &raw mut width,
                &raw mut height,
            );
        }
        // `u32::MAX` is the explicit host sentinel meaning "placeholder layout unsupported on
        // this measurer" (e.g., default Java `-1` or Swift `nil`); fall back to the heuristic
        // layout so inline widgets keep valid coordinates instead of collapsing to `0x0`.
        if written == u32::MAX {
            out.clear();
            return heuristic_layout_paragraph_placeholders(paragraph, max_width, out);
        }
        out.truncate((written as usize).min(ph_count));
        for p in out.iter_mut() {
            if !p.x.is_finite() { p.x = 0.0; }
            if !p.y.is_finite() { p.y = 0.0; }
            p.width = finite_non_neg_f32(p.width);
            p.height = finite_non_neg_f32(p.height);
        }
        (finite_non_neg_f32(width), finite_non_neg_f32(height))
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

fn build_host_measurer(pair: HostParagraphHookPair) -> Option<Arc<dyn TextMeasurer>> {
    pair.measure.map(|measure| {
        Arc::new(HostParagraphMeasurer {
            measure,
            hit_test: pair.hit_test,
            ctx: pair.ctx,
            layout_placeholders: pair.layout_placeholders.map(|cb| (cb, pair.ph_ctx)),
            cache: ParagraphMeasureCache::new(),
        }) as Arc<dyn TextMeasurer>
    })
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
        let prev = *rt.core.paragraph_hooks.inner.lock().unwrap_or_else(|e| e.into_inner());
        let next = if measure.is_some() {
            HostParagraphHookPair {
                measure,
                hit_test,
                ctx: SendPtr(ctx),
                layout_placeholders: prev.layout_placeholders,
                ph_ctx: prev.ph_ctx,
            }
        } else {
            HostParagraphHookPair::default()
        };
        let res = rt.set_text_measurer_shared(build_host_measurer(next));
        if res.is_ok() {
            *rt.core.paragraph_hooks.inner.lock().unwrap_or_else(|e| e.into_inner()) = next;
        }
        res
    })
}

pub(super) unsafe extern "C" fn rt_set_paragraph_placeholder_measurer(
    handle: NvRuntimeHandle,
    layout_placeholders: Option<NvRuntimeLayoutParagraphPlaceholdersFn>,
    ctx: *mut core::ffi::c_void,
) -> i32 {
    with_runtime("nv_runtime::set_paragraph_placeholder_measurer", handle, |rt| {
        let prev = *rt.core.paragraph_hooks.inner.lock().unwrap_or_else(|e| e.into_inner());
        let next = HostParagraphHookPair {
            layout_placeholders,
            ph_ctx: SendPtr(if layout_placeholders.is_some() { ctx } else { core::ptr::null_mut() }),
            ..prev
        };
        let res = if next.measure.is_some() {
            rt.set_text_measurer_shared(build_host_measurer(next))
        } else {
            rt.with_write(|_| Ok(()))
        };
        if res.is_ok() {
            *rt.core.paragraph_hooks.inner.lock().unwrap_or_else(|e| e.into_inner()) = next;
        }
        res
    })
}

/// Direct C ABI export for installing (NULL clears) an optional native inline placeholder layout
/// callback alongside `set_paragraph_measurer`.
///
/// # Safety
/// `handle` is null or a live handle returned by `rt_create` that has not been destroyed; `ctx`
/// must outlive the registration.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_set_paragraph_placeholder_measurer(
    handle: NvRuntimeHandle,
    layout_placeholders: Option<NvRuntimeLayoutParagraphPlaceholdersFn>,
    ctx: *mut core::ffi::c_void,
) -> i32 {
    // SAFETY: Caller upholds handle/callback lifetime invariants.
    unsafe { rt_set_paragraph_placeholder_measurer(handle, layout_placeholders, ctx) }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use nativeview_abi::{NV_LINE_HEIGHT_AUTO, NV_LINE_HEIGHT_PERCENT, NV_LINE_HEIGHT_POINTS};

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
            layout_placeholders: None,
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
