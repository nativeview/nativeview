//! Single-pass flat-word immutable vector draw list (`DrawList`, backed directly by `Arc<[u32]>`)
//! and fluent [`DrawListRecorder`] backed by [`crate::painter::GuardedPainter`].

mod recorder;

pub use recorder::DrawListRecorder;

use std::sync::{Arc, OnceLock};

use nativeview_abi::ColorRgba;
use nativeview_store::FlatResource;

use crate::flat::{encode_ops_into, CanvasOpRef, DrawListOpsIter, DrawListView};
use crate::painter::CanvasPainter;
use crate::types::{paint_sparkline, CanvasOp, MAX_DRAW_OPS};

/// Average flat `u32` words per draw op used to pre-size `DrawListRecorder` word buffers.
pub(super) const WORDS_PER_OP_ESTIMATE: usize = 6;

/// Shared zero-allocation backing slice for [`DrawList::empty`].
static EMPTY_DRAW_LIST_WORDS: OnceLock<Arc<[u32]>> = OnceLock::new();

/// Immutable, `O(1)`-clonable flat 4-byte-aligned vector draw list (`Arc<[u32]>`).
///
/// Every non-empty `words` slice is sealed-valid canonical `nv.res.draw_list` wire format
/// (`[op_count, (opcode, args...)*]`); an empty 0-word slice represents an invalid raw
/// [`Self::from_ops`] payload rejected by [`FlatResource::write_words`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawList {
    pub(super) words: Arc<[u32]>,
}

impl Default for DrawList {
    #[inline]
    fn default() -> Self {
        Self::empty()
    }
}

impl From<Vec<CanvasOp>> for DrawList {
    #[inline]
    fn from(ops: Vec<CanvasOp>) -> Self {
        Self::from_ops(ops)
    }
}

impl DrawList {
    #[inline]
    pub fn empty() -> Self {
        Self {
            words: Arc::clone(EMPTY_DRAW_LIST_WORDS.get_or_init(|| Arc::from([0u32]))),
        }
    }

    #[inline]
    pub fn builder() -> DrawListRecorder {
        DrawListRecorder::new()
    }

    #[inline]
    pub fn with_capacity(op_capacity: usize) -> DrawListRecorder {
        DrawListRecorder::with_capacity(op_capacity)
    }

    /// Records a [`DrawList`] directly into flat `u32` words with canonical sanitization and
    /// automatic clip unwinding (zero intermediate `Vec<CanvasOp>`).
    #[inline]
    pub fn record(f: impl FnOnce(&mut DrawListRecorder)) -> Self {
        let mut rec = DrawListRecorder::new();
        f(&mut rec);
        rec.finish()
    }

    /// Like [`Self::record`] with a pre-sized flat word buffer.
    #[inline]
    pub fn record_with_capacity(op_capacity: usize, f: impl FnOnce(&mut DrawListRecorder)) -> Self {
        let mut rec = DrawListRecorder::with_capacity(op_capacity);
        f(&mut rec);
        rec.finish()
    }

    /// Records flat `nv.res.draw_list` `u32` words directly into `out`, reusing `out`'s existing
    /// capacity with zero `Arc` or intermediate `DrawList` allocation.
    ///
    /// Designed for `tx.edit::<Canvas>(node).draw_list_ephemeral_with(|out| { ...; true })`.
    #[inline]
    pub fn record_into_words(out: &mut Vec<u32>, f: impl FnOnce(&mut DrawListRecorder)) {
        struct RestoreGuard<'a> {
            out: &'a mut Vec<u32>,
            base: usize,
            rec: Option<DrawListRecorder>,
        }
        impl Drop for RestoreGuard<'_> {
            fn drop(&mut self) {
                if let Some(mut rec) = self.rec.take() {
                    rec.restore_into_on_drop(self.out, self.base);
                }
            }
        }

        let base = out.len();
        let buf = std::mem::take(out);
        let mut guard = RestoreGuard {
            out,
            base,
            rec: Some(DrawListRecorder::from_word_buf(buf, base)),
        };
        if let Some(rec) = guard.rec.as_mut() {
            f(rec);
        }
        if let Some(rec) = guard.rec.take() {
            *guard.out = rec.finish_words_vec();
        }
    }

    /// Encodes a raw vector of typed [`CanvasOp`]s directly into flat `u32` words.
    ///
    /// Invalid raw ops (e.g. non-finite floats or negative radius/width) produce an empty 0-word
    /// sentinel that [`FlatResource::write_words`] rejects cleanly without modifying its output.
    pub fn from_ops(ops: Vec<CanvasOp>) -> Self {
        let mut words = Vec::with_capacity(1 + ops.len().min(MAX_DRAW_OPS) * WORDS_PER_OP_ESTIMATE);
        if encode_ops_into(&ops, &mut words) {
            Self { words: Arc::from(words) }
        } else {
            Self { words: Arc::from([] as [u32; 0]) }
        }
    }

    /// Validates a flat `nv.res.draw_list` word slice and copies it into an immutable [`DrawList`].
    pub fn try_from_words(words: &[u32]) -> Option<Self> {
        <Self as FlatResource>::validate(words).then(|| Self::from_validated_words(words))
    }

    #[inline]
    pub(crate) fn from_validated_words(words: &[u32]) -> Self {
        Self { words: Arc::from(words) }
    }

    /// Underlying flat `u32` word slice (`[op_count, (opcode, args...)*]`).
    #[inline]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Byte length of the encoded flat binary IR stream (`words().len() * 4`).
    #[inline]
    pub fn byte_len(&self) -> usize {
        self.words.len() * 4
    }

    /// Zero-copy borrowed [`DrawListView`] over this draw list's flat `u32` words.
    #[inline]
    pub fn as_view(&self) -> DrawListView<'_> {
        DrawListView::from_validated_slice(&self.words)
    }

    /// Zero-allocation iterator yielding borrowed [`CanvasOpRef`] operations.
    #[inline]
    pub fn ops(&self) -> DrawListOpsIter<'_> {
        self.as_view().ops()
    }

    /// Materializes owned [`CanvasOp`]s (for diagnostics and tests).
    pub fn to_ops(&self) -> Vec<CanvasOp> {
        self.ops().map(CanvasOpRef::to_owned).collect()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.as_view().len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn op_count(&self) -> u32 {
        self.words.first().copied().unwrap_or(0)
    }

    /// `O(1)` pointer identity check for fast change-detection between frames.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.words, &other.words)
    }

    /// Replays every operation in this draw list into `painter` with zero allocations.
    #[inline]
    pub fn replay(&self, painter: &mut (impl CanvasPainter + ?Sized)) {
        self.as_view().replay(painter);
    }

    /// Builds a telemetry sparkline directly into a flat-word [`DrawList`].
    pub fn sparkline(
        samples: &[f32],
        width: f32,
        height: f32,
        stroke_color: ColorRgba,
        background_color: ColorRgba,
    ) -> Self {
        Self::record_with_capacity(12, |rec| {
            paint_sparkline(rec, samples, width, height, stroke_color, background_color);
        })
    }
}
