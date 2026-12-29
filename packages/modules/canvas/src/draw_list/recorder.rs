//! Flat-word [`DrawListSink`] and fluent [`DrawListRecorder`] backed by [`GuardedPainter`].

use std::sync::Arc;

use nativeview_abi::ColorRgba;

use crate::desc::{
    OP_CLEAR, OP_CLIP_RECT, OP_FILL_CIRCLE, OP_FILL_RECT, OP_FILL_ROUNDED_RECT, OP_RESTORE_CLIP,
    OP_STROKE_LINE, OP_STROKE_POLYLINE,
};
use crate::painter::{CanvasPainter, CanvasSink, GuardedPainter};
use crate::polyline::{PolylineBacking, PolylinePoints};
use crate::types::{paint_sparkline, CanvasOp, MAX_DRAW_OPS};

use super::{DrawList, WORDS_PER_OP_ESTIMATE};

#[derive(Debug, Clone)]
struct DrawListSink {
    words: Vec<u32>,
    base: usize,
    op_count: usize,
    open_clips: usize,
    skipped_clips: usize,
}

impl Default for DrawListSink {
    #[inline]
    fn default() -> Self {
        Self::with_capacity(16)
    }
}

impl DrawListSink {
    #[inline]
    fn with_capacity(op_capacity: usize) -> Self {
        let cap = 1 + op_capacity
            .min(MAX_DRAW_OPS)
            .saturating_mul(WORDS_PER_OP_ESTIMATE);
        let mut words = Vec::with_capacity(cap);
        words.push(0); // reserve slot 0 for `op_count`
        Self { words, base: 0, op_count: 0, open_clips: 0, skipped_clips: 0 }
    }

    #[inline]
    fn from_word_buf(mut words: Vec<u32>, base: usize) -> Self {
        words.push(0); // reserve slot `base` for `op_count`
        Self { words, base, op_count: 0, open_clips: 0, skipped_clips: 0 }
    }

    #[inline(always)]
    fn can_push_draw(&self) -> bool {
        // Never let draw ops escape a `MAX_DRAW_OPS`-skipped clip into the parent clip, and reserve
        // one op slot per currently-open clip so unwind `RestoreClip`s never exceed `MAX_DRAW_OPS`.
        self.skipped_clips == 0 && self.op_count + self.open_clips < MAX_DRAW_OPS
    }

    #[inline(always)]
    fn push_op_words<const N: usize>(&mut self, words: [u32; N]) {
        if self.can_push_draw() {
            self.words.extend_from_slice(&words);
            self.op_count += 1;
        }
    }
}

impl CanvasSink for DrawListSink {
    #[inline]
    fn clear(&mut self, color: ColorRgba) {
        self.push_op_words([OP_CLEAR, color.to_u32()]);
    }

    #[inline]
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        self.push_op_words([
            OP_FILL_RECT,
            x.to_bits(),
            y.to_bits(),
            w.to_bits(),
            h.to_bits(),
            color.to_u32(),
        ]);
    }

    #[inline]
    fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: ColorRgba,
    ) {
        self.push_op_words([
            OP_FILL_ROUNDED_RECT,
            x.to_bits(),
            y.to_bits(),
            w.to_bits(),
            h.to_bits(),
            radius.to_bits(),
            color.to_u32(),
        ]);
    }

    #[inline]
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        self.push_op_words([
            OP_FILL_CIRCLE,
            cx.to_bits(),
            cy.to_bits(),
            radius.to_bits(),
            color.to_u32(),
        ]);
    }

    #[inline]
    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        self.push_op_words([
            OP_STROKE_LINE,
            x0.to_bits(),
            y0.to_bits(),
            x1.to_bits(),
            y1.to_bits(),
            width.to_bits(),
            color.to_u32(),
        ]);
    }

    #[inline]
    fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        if !self.can_push_draw() {
            return;
        }
        let pt_count = points.len();
        self.words.reserve(4 + pt_count * 2);
        self.words.extend_from_slice(&[
            OP_STROKE_POLYLINE,
            width.to_bits(),
            color.to_u32(),
            pt_count as u32,
        ]);
        match points.backing() {
            PolylineBacking::Words(w) => {
                self.words.extend_from_slice(&w[..(w.len() & !1)]);
            }
            PolylineBacking::Slice(s) => {
                for &(px, py) in s {
                    self.words.push(px.to_bits());
                    self.words.push(py.to_bits());
                }
            }
        }
        self.op_count += 1;
    }

    #[inline]
    fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.skipped_clips == 0 && self.op_count + self.open_clips + 2 <= MAX_DRAW_OPS {
            self.words.extend_from_slice(&[
                OP_CLIP_RECT,
                x.to_bits(),
                y.to_bits(),
                w.to_bits(),
                h.to_bits(),
            ]);
            self.op_count += 1;
            self.open_clips += 1;
        } else {
            self.skipped_clips += 1;
        }
    }

    #[inline]
    fn pop_clip(&mut self) {
        if self.skipped_clips > 0 {
            self.skipped_clips -= 1;
        } else if self.open_clips > 0 {
            self.open_clips -= 1;
            self.words.push(OP_RESTORE_CLIP);
            self.op_count += 1;
        }
    }
}

/// Fluent single-pass flat-word recorder constructing a [`DrawList`] (`Arc<[u32]>`) through
/// [`GuardedPainter`].
///
/// Implements [`CanvasPainter`] (object-safe `-> ()`) and retains inherent fluent `-> &mut Self`
/// convenience methods forwarding to the canonical guarded contract.
#[derive(Debug, Clone, Default)]
pub struct DrawListRecorder {
    inner: GuardedPainter<DrawListSink>,
}

impl DrawListRecorder {
    #[inline]
    pub fn new() -> Self {
        Self::with_capacity(16)
    }

    #[inline]
    pub fn with_capacity(op_capacity: usize) -> Self {
        Self {
            inner: GuardedPainter::new(DrawListSink::with_capacity(op_capacity)),
        }
    }

    #[inline]
    pub(super) fn from_word_buf(buf: Vec<u32>, base: usize) -> Self {
        Self {
            inner: GuardedPainter::new(DrawListSink::from_word_buf(buf, base)),
        }
    }

    #[inline]
    pub(super) fn restore_into_on_drop(&mut self, out: &mut Vec<u32>, base: usize) {
        self.inner.unwind_clips();
        let mut words = std::mem::take(&mut self.inner.sink_mut().words);
        words.truncate(base);
        *out = words;
    }

    #[inline]
    pub fn op_count(&self) -> u32 {
        self.inner.sink().op_count.min(u32::MAX as usize) as u32
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.sink().op_count == 0
    }

    #[inline]
    pub fn clear(&mut self, color: ColorRgba) -> &mut Self {
        CanvasPainter::clear(self, color);
        self
    }

    #[inline]
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) -> &mut Self {
        CanvasPainter::fill_rect(self, x, y, w, h, color);
        self
    }

    #[inline]
    pub fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: ColorRgba,
    ) -> &mut Self {
        CanvasPainter::fill_rounded_rect(self, x, y, w, h, radius, color);
        self
    }

    #[inline]
    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) -> &mut Self {
        CanvasPainter::fill_circle(self, cx, cy, radius, color);
        self
    }

    #[inline]
    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        width: f32,
        color: ColorRgba,
    ) -> &mut Self {
        CanvasPainter::stroke_line(self, x0, y0, x1, y1, width, color);
        self
    }

    #[inline]
    pub fn stroke_polyline(
        &mut self,
        points: &[(f32, f32)],
        width: f32,
        color: ColorRgba,
    ) -> &mut Self {
        CanvasPainter::stroke_polyline(self, points, width, color);
        self
    }

    #[inline]
    pub fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) -> &mut Self {
        CanvasPainter::clip_rect(self, x, y, w, h);
        self
    }

    #[inline]
    pub fn restore_clip(&mut self) -> &mut Self {
        CanvasPainter::restore_clip(self);
        self
    }

    #[inline]
    pub fn push_op(&mut self, op: CanvasOp) -> &mut Self {
        op.replay(self);
        self
    }

    pub fn extend_ops(&mut self, ops: impl IntoIterator<Item = CanvasOp>) -> &mut Self {
        for op in ops {
            op.replay(self);
        }
        self
    }

    pub fn sparkline(
        &mut self,
        samples: &[f32],
        width: f32,
        height: f32,
        stroke_color: ColorRgba,
        background_color: ColorRgba,
    ) -> &mut Self {
        paint_sparkline(self, samples, width, height, stroke_color, background_color);
        self
    }

    #[inline]
    pub(super) fn finish_words_vec(mut self) -> Vec<u32> {
        self.inner.unwind_clips();
        let sink = self.inner.sink_mut();
        let base = sink.base;
        let op_count = sink.op_count as u32;
        let mut words = std::mem::take(&mut sink.words);
        if let Some(slot) = words.get_mut(base) {
            *slot = op_count;
        } else {
            words.push(0);
        }
        words
    }

    /// Unwinds any remaining open clips and returns owned [`CanvasOp`]s.
    pub fn into_ops(self) -> Vec<CanvasOp> {
        self.finish().to_ops()
    }

    /// Unwinds any remaining open clips, patches `words[0] = op_count`, and consumes this
    /// recorder into an immutable flat-word [`DrawList`].
    #[inline]
    pub fn finish(self) -> DrawList {
        DrawList { words: Arc::from(self.finish_words_vec()) }
    }
}

impl CanvasPainter for DrawListRecorder {
    #[inline]
    fn clear(&mut self, color: ColorRgba) {
        self.inner.clear(color);
    }

    #[inline]
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        self.inner.fill_rect(x, y, w, h, color);
    }

    #[inline]
    fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: ColorRgba,
    ) {
        self.inner.fill_rounded_rect(x, y, w, h, radius, color);
    }

    #[inline]
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        self.inner.fill_circle(cx, cy, radius, color);
    }

    #[inline]
    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        self.inner.stroke_line(x0, y0, x1, y1, width, color);
    }

    #[inline]
    fn stroke_polyline_points(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        self.inner.stroke_polyline_points(points, width, color);
    }

    #[inline]
    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: ColorRgba) {
        self.inner.stroke_polyline(points, width, color);
    }

    #[inline]
    fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.inner.clip_rect(x, y, w, h);
    }

    #[inline]
    fn restore_clip(&mut self) {
        self.inner.restore_clip();
    }
}
