//! Live IME preedit text splicing for intrinsic [`LeafMeasureHook`] measurement across retained
//! compositor backends.
//!
//! While an input method composes (e.g. CJK preedit), the uncommitted preedit string is not yet
//! stored in `NodeStore`. Wrapping registered [`LeafMeasureHook`]s with [`PreeditMeasureHook`]
//! lets rich multiline fields re-measure and grow immediately when preedit text wraps onto a new
//! line instead of clipping or scrolling by one line until commit.
//!
//! When no composition is active (the 99.99% steady-state path), [`PreeditMeasureHook::measure`]
//! checks a single relaxed `AtomicU32` and forwards straight to the inner hook with zero locks
//! and zero heap allocations.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::NodeId;
use nativeview_engine::editing::clamp_grapheme_boundary;
use nativeview_layout::{
    CaretRect, LaidOutScene, LeafMeasureContext, LeafMeasureHook, PlaceholderLayout, Size,
    StoreLayoutEngine, StyledRange, TextHitPosition, TextLayout, TextMeasurer, TextMetrics,
    TextStyle,
};
use nativeview_store::{ChangeSet, NodeStore};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActivePreedit {
    node: NodeId,
    text: String,
    caret_byte: usize,
}

#[derive(Debug, Default)]
struct PreeditInner {
    active: Option<ActivePreedit>,
    pending_relayout: Option<NodeId>,
}

/// Shared active-IME-preedit state consulted by [`PreeditMeasureHook`] during layout measurement.
#[derive(Debug, Default)]
pub struct PreeditMeasureState {
    /// Raw [`NodeId`] currently composing, or `0` when idle (lock-free fast path).
    active_node: AtomicU32,
    /// `true` when an `&self` cancellation cleared an active preedit that still needs relayout.
    has_pending_relayout: AtomicBool,
    inner: Mutex<PreeditInner>,
}

impl PreeditMeasureState {
    /// Creates an idle [`PreeditMeasureState`].
    #[inline]
    pub fn new() -> Self {
        Self {
            active_node: AtomicU32::new(0),
            has_pending_relayout: AtomicBool::new(false),
            inner: Mutex::new(PreeditInner::default()),
        }
    }

    /// Returns the currently composing [`NodeId`], if any (lock-free fast path when idle).
    #[inline]
    pub fn active_node(&self) -> Option<NodeId> {
        if self.active_node.load(Ordering::Acquire) == 0 {
            return None;
        }
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.active.as_ref().map(|p| p.node)
    }

    /// Updates or clears active preedit state. Returns `(changed, prev_node_if_different)`.
    pub fn set(&self, node: NodeId, preedit: Option<(&str, usize)>) -> (bool, Option<NodeId>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let prev_node = guard.active.as_ref().map(|p| p.node);
        match preedit {
            Some((text, caret_byte)) if !text.is_empty() => {
                let same = guard.active.as_ref().is_some_and(|p| {
                    p.node == node && p.caret_byte == caret_byte && p.text == text
                });
                if same {
                    return (false, None);
                }
                guard.active = Some(ActivePreedit {
                    node,
                    text: text.to_owned(),
                    caret_byte,
                });
                if guard.pending_relayout == Some(node) {
                    guard.pending_relayout = None;
                    self.has_pending_relayout.store(false, Ordering::Release);
                }
                self.active_node.store(node.raw(), Ordering::Release);
                let old = prev_node.filter(|&p| p != node);
                (true, old)
            }
            _ => {
                if guard.active.is_none() {
                    return (false, None);
                }
                guard.active = None;
                if prev_node.is_some() && guard.pending_relayout == prev_node {
                    guard.pending_relayout = None;
                    self.has_pending_relayout.store(false, Ordering::Release);
                }
                self.active_node.store(0, Ordering::Release);
                (true, prev_node)
            }
        }
    }

    /// Clears any active preedit state, returning the previously composing [`NodeId`] if any.
    pub fn clear(&self) -> Option<NodeId> {
        if self.active_node.load(Ordering::Acquire) == 0 {
            return None;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.active_node.store(0, Ordering::Release);
        guard.active.take().map(|p| p.node)
    }

    /// Clears any active preedit state via `&self` and records its [`NodeId`] as needing relayout
    /// on the next `&mut self` focus/commit transition (e.g. after `cancel_focused_composition`).
    pub fn clear_and_mark_relayout(&self) -> Option<NodeId> {
        if self.active_node.load(Ordering::Acquire) == 0 {
            return None;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.active_node.store(0, Ordering::Release);
        let cleared = guard.active.take().map(|p| p.node);
        if let Some(id) = cleared {
            guard.pending_relayout = Some(id);
            self.has_pending_relayout.store(true, Ordering::Release);
        }
        cleared
    }

    /// Drains any [`NodeId`] recorded by [`Self::clear_and_mark_relayout`] (lock-free when empty).
    #[inline]
    pub fn take_pending_relayout(&self) -> Option<NodeId> {
        if !self.has_pending_relayout.load(Ordering::Acquire) {
            return None;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.has_pending_relayout.store(false, Ordering::Release);
        guard.pending_relayout.take()
    }

    /// Updates preedit state for `target` and returns `(nodes, len)` needing relayout.
    pub fn collect_ime_change(
        &self,
        target: NodeId,
        preedit: Option<(&str, usize)>,
    ) -> ([NodeId; 2], usize) {
        let (changed, prev) = self.set(target, preedit);
        if !changed {
            return ([NodeId::ROOT; 2], 0);
        }
        let mut nodes = [NodeId::ROOT; 2];
        let mut n = 0;
        if let Some(p) = prev {
            nodes[n] = p;
            n += 1;
        }
        if !nodes[..n].contains(&target) {
            nodes[n] = target;
            n += 1;
        }
        (nodes, n)
    }

    /// Clears any active preedit and drains any pending relayout marker, returning unique nodes.
    pub fn collect_clear_and_pending(&self) -> ([NodeId; 2], usize) {
        let mut nodes = [NodeId::ROOT; 2];
        let mut n = 0;
        for id in [self.clear(), self.take_pending_relayout()].into_iter().flatten() {
            if !nodes[..n].contains(&id) {
                nodes[n] = id;
                n += 1;
            }
        }
        (nodes, n)
    }

    /// Clears both active preedit and any pending relayout marker (used on full backend reset).
    pub fn reset(&self) {
        if self.active_node.load(Ordering::Acquire) == 0
            && !self.has_pending_relayout.load(Ordering::Acquire)
        {
            return;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.active_node.store(0, Ordering::Release);
        self.has_pending_relayout.store(false, Ordering::Release);
        guard.active = None;
        guard.pending_relayout = None;
    }

    #[inline]
    fn snapshot_for(&self, node: NodeId) -> Option<(String, usize)> {
        if self.active_node.load(Ordering::Acquire) != node.raw() {
            return None;
        }
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .active
            .as_ref()
            .filter(|p| p.node == node && !p.text.is_empty())
            .map(|p| (p.text.clone(), p.caret_byte))
    }
}

/// Re-measures and relays out `nodes` inside `scene` after live IME preedit text changed
/// outside `NodeStore`. Returns `(dirty_nodes, len)` when layout actually ran.
pub fn relayout_preedit_in_scene<L: StoreLayoutEngine>(
    scene: &mut LaidOutScene<L>,
    store: &NodeStore,
    nodes: &[NodeId],
) -> ([NodeId; 2], usize) {
    let mut changes = ChangeSet::default();
    let mut dirty = [NodeId::ROOT; 2];
    let mut n = 0usize;
    for &id in nodes {
        if store.is_live(id) && !dirty[..n].contains(&id) {
            changes.touched.push(id);
            changes.effects.push(nativeview_store::effect::LAYOUT | nativeview_store::effect::MEASURE);
            if n < dirty.len() {
                dirty[n] = id;
                n += 1;
            }
        }
    }
    if n == 0 {
        return (dirty, 0);
    }
    scene.layout_engine_mut().sync_changes(store, &changes);
    if scene.recompute_layout(store) {
        (dirty, n)
    } else {
        (dirty, 0)
    }
}

/// [`LeafMeasureHook`] wrapper that injects live IME preedit text into `ctx.text_measurer` for
/// the actively composing node while adding zero overhead to all other nodes.
pub struct PreeditMeasureHook {
    inner: Arc<dyn LeafMeasureHook>,
    state: Arc<PreeditMeasureState>,
}

impl PreeditMeasureHook {
    /// Wraps `inner` so the actively composing node in `state` is measured with its live preedit.
    #[inline]
    pub fn new(inner: Arc<dyn LeafMeasureHook>, state: Arc<PreeditMeasureState>) -> Self {
        Self { inner, state }
    }
}

impl LeafMeasureHook for PreeditMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let Some((preedit, caret_byte)) = self.state.snapshot_for(ctx.node) else {
            return self.inner.measure(ctx);
        };
        let measurer = PreeditTextMeasurer {
            inner: ctx.text_measurer,
            preedit: &preedit,
            insert_at: caret_byte,
        };
        let patched = LeafMeasureContext {
            store: ctx.store,
            node: ctx.node,
            known_dimensions: ctx.known_dimensions,
            available_space: ctx.available_space,
            text_measurer: &measurer,
            resolved_text: ctx.resolved_text,
            aspect_ratio: ctx.aspect_ratio,
        };
        self.inner.measure(&patched)
    }
}

/// Splices `preedit` into `text` at the nearest valid grapheme boundary to `insert_at`,
/// returning `(composed, resolved_insert_at)`.
pub fn splice_preedit_text(text: &str, preedit: &str, insert_at: usize) -> (String, usize) {
    let at = clamp_grapheme_boundary(text, insert_at.min(text.len()));
    let mut composed = String::with_capacity(text.len().saturating_add(preedit.len()));
    composed.push_str(&text[..at]);
    composed.push_str(preedit);
    composed.push_str(&text[at..]);
    (composed, at)
}

/// Shifts `ranges` around a preedit inserted at byte offset `insert_at` with length `preedit_len`
/// (splitting any range that spans `insert_at` so the preedit stays unstyled while trailing styled
/// runs retain their exact offsets).
pub fn shift_styled_ranges(
    ranges: &[StyledRange],
    insert_at: usize,
    preedit_len: usize,
) -> Vec<StyledRange> {
    if ranges.is_empty() || preedit_len == 0 {
        return ranges.to_vec();
    }
    let mut out = Vec::with_capacity(ranges.len().saturating_add(1));
    for r in ranges {
        if r.end <= insert_at {
            out.push(*r);
        } else if r.start >= insert_at {
            out.push(StyledRange {
                start: r.start.saturating_add(preedit_len),
                end: r.end.saturating_add(preedit_len),
                ..*r
            });
        } else {
            if r.start < insert_at {
                out.push(StyledRange {
                    start: r.start,
                    end: insert_at,
                    ..*r
                });
            }
            if insert_at < r.end {
                out.push(StyledRange {
                    start: insert_at.saturating_add(preedit_len),
                    end: r.end.saturating_add(preedit_len),
                    ..*r
                });
            }
        }
    }
    out
}

struct PreeditTextMeasurer<'a> {
    inner: &'a dyn TextMeasurer,
    preedit: &'a str,
    insert_at: usize,
}

impl TextMeasurer for PreeditTextMeasurer<'_> {
    #[inline]
    fn cell_grid_size(&self) -> Option<(f32, f32)> {
        self.inner.cell_grid_size()
    }

    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        let (composed, _) = splice_preedit_text(text, self.preedit, self.insert_at);
        self.inner.measure(&composed, style, max_width)
    }

    fn measure_metrics(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        let (composed, _) = splice_preedit_text(text, self.preedit, self.insert_at);
        self.inner.measure_metrics(&composed, style, max_width)
    }

    fn caret_rect(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        let (composed, at) = splice_preedit_text(text, self.preedit, self.insert_at);
        let shifted = if byte_offset >= at {
            byte_offset.saturating_add(self.preedit.len())
        } else {
            byte_offset
        };
        self.inner.caret_rect(&composed, style, max_width, shifted)
    }

    fn hit_test_offset(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        let (composed, _) = splice_preedit_text(text, self.preedit, self.insert_at);
        self.inner
            .hit_test_offset(&composed, style, max_width, local_x, local_y)
    }

    fn text_layout(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        ranges: &[StyledRange],
        max_width: Option<f32>,
    ) -> TextLayout {
        let (composed, at) = splice_preedit_text(text, self.preedit, self.insert_at);
        let shifted = shift_styled_ranges(ranges, at, self.preedit.len());
        self.inner.text_layout(&composed, style, &shifted, max_width)
    }

    fn measure_paragraph(
        &self,
        paragraph: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.inner.measure_paragraph(paragraph, max_width)
    }

    fn measure_paragraph_keyed(
        &self,
        paragraph: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32) {
        self.inner
            .measure_paragraph_keyed(paragraph, max_width, layout_hash)
    }

    fn measure_paragraph_with_baseline(
        &self,
        paragraph: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32, Option<f32>) {
        self.inner
            .measure_paragraph_with_baseline(paragraph, max_width, layout_hash)
    }

    fn layout_paragraph_placeholders(
        &self,
        paragraph: &nativeview_abi::NvTextParagraphView,
        max_width: Option<f32>,
        out: &mut Vec<PlaceholderLayout>,
    ) -> (f32, f32) {
        self.inner
            .layout_paragraph_placeholders(paragraph, max_width, out)
    }

    fn clear_cache(&self) {
        self.inner.clear_cache();
    }

    fn font_epoch(&self) -> u64 {
        self.inner.font_epoch()
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::NodeId;
    use nativeview_layout::StyledRange;

    use super::{shift_styled_ranges, splice_preedit_text, PreeditMeasureState};

    #[test]
    fn splice_and_shift_styled_ranges_handles_before_spanning_after_and_overflow() {
        let (composed, at) = splice_preedit_text("hello world", "日本語", 5);
        assert_eq!(at, 5);
        assert_eq!(composed, "hello日本語 world");

        let plen = "日本語".len();
        let ranges = vec![
            StyledRange { start: 0, end: 3, font_weight: 700, italic: false, monospace: false },
            StyledRange { start: 3, end: 8, font_weight: 400, italic: true, monospace: false },
            StyledRange { start: 8, end: 11, font_weight: 600, italic: false, monospace: true },
            StyledRange { start: usize::MAX - 2, end: usize::MAX, font_weight: 400, italic: false, monospace: false },
        ];
        let shifted = shift_styled_ranges(&ranges, at, plen);
        assert_eq!(shifted.len(), 5);
        assert_eq!((shifted[0].start, shifted[0].end), (0, 3));
        assert_eq!((shifted[1].start, shifted[1].end), (3, 5));
        assert_eq!((shifted[2].start, shifted[2].end), (5 + plen, 8 + plen));
        assert_eq!((shifted[3].start, shifted[3].end), (8 + plen, 11 + plen));
        assert_eq!((shifted[4].start, shifted[4].end), (usize::MAX, usize::MAX));
    }

    #[test]
    fn preedit_state_tracks_active_and_pending_relayout_across_clear() {
        let st = PreeditMeasureState::new();
        let n = NodeId::new(1, 5);
        assert_eq!(st.active_node(), None);
        assert_eq!(st.take_pending_relayout(), None);

        assert_eq!(st.set(n, Some(("abc", 1))), (true, None));
        assert_eq!(st.active_node(), Some(n));
        assert_eq!(st.clear_and_mark_relayout(), Some(n));
        assert_eq!(st.active_node(), None);
        assert_eq!(st.take_pending_relayout(), Some(n));
        assert_eq!(st.take_pending_relayout(), None);
    }
}
