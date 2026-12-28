//! Pooled, zero-allocation steady-state [`ParagraphStore`] compiling every paragraph root
//! (`text {}` with 1 or N inline runs) into flat publishable `NvParagraphSpan` / `NvTextRun` /
//! UTF-8 text slabs with O(1) `owner_paragraph` lift and split `layout_hash` / `paint_hash`.

mod compile;
mod hash;
pub mod marker;
pub mod measure;
pub mod measure_cache;
mod overflow;
pub mod run;
mod sync;

use nativeview_abi::{
    NodeId, NvFontSetting, NvParagraphSpan, NvStrSlice, NvTextParagraphView, NvTextRun,
    TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS, NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
    NV_PARAGRAPH_NONE,
};
use nativeview_store::{NodeStore, Rgba, Span, SpanPool};

use crate::measure::{ResolvedTextOverflow, ResolvedTextStyle};
use crate::responsive::text::ResponsiveTextEnv;

/// Resolved inheritance paragraphs compile against: every box's resolved text style and
/// direction (indexed by node slot; empty = defaults), plus the active responsive environment
/// (`None` when no `@media` / `@container` rule exists).
#[derive(Clone, Copy, Default)]
pub struct InheritedText<'a> {
    /// Dense slice of resolved inherited [`ResolvedTextStyle`] indexed by `NodeId::index()`.
    pub text: &'a [ResolvedTextStyle],
    /// Dense slice of inherited RTL base-direction flags indexed by `NodeId::index()`.
    pub rtl: &'a [bool],
    /// Active responsive `@media` / `@container` typography patch environment, if any.
    pub responsive: Option<ResponsiveTextEnv<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct InlineDfsFrame {
    pub(super) id: NodeId,
    pub(super) style: ResolvedTextStyle,
    pub(super) background: Rgba,
    pub(super) hidden: bool,
    pub(super) display_none: bool,
    pub(super) is_interactive: bool,
    pub(super) depth: u16,
}

/// Internal per-paragraph metadata kept in one contiguous array parallel to `spans`
/// (reduces heap allocations and cache misses vs. 5 separate parallel `Vec`s).
#[derive(Debug, Clone, Copy)]
pub(super) struct ParagraphMeta {
    pub(super) run_span: Span<NvTextRun>,
    pub(super) text_span: Span<u8>,
    pub(super) settings_span: Span<NvFontSetting>,
    pub(super) base_layout_hash: u64,
    pub(super) base_paint_hash: u64,
    pub(super) layout_hash: u64,
    pub(super) paint_hash: u64,
    pub(super) base_style: ResolvedTextStyle,
    pub(super) base_rtl: bool,
    /// The paragraph root's resolved `text-overflow`.
    pub(super) overflow: ResolvedTextOverflow,
    /// Last computed `text-overflow` cut (kept across recompiles; keyed by its inputs).
    pub(super) cut: overflow::CutMemo,
    /// Truncated display text/runs published in `spans[slot]` while a cut is applied.
    pub(super) display: Option<overflow::Display>,
}

/// Compact flat store of all compiled paragraphs for a surface.
///
/// Shared by `TaffyStoreLayout`, `YogaLayoutEngine`, `SkiaBackend`, and `nativeview-runtime`.
#[derive(Debug, Clone)]
pub struct ParagraphStore {
    /// Monotonic non-zero epoch bumped on every mutation to `node_to_para`, `spans`, `runs`, or `text`.
    epoch: u64,
    /// Dense `NodeIndex -> paragraph slot` (`NV_PARAGRAPH_NONE` = not a paragraph root).
    pub(super) node_to_para: Vec<u32>,
    /// Dense `NodeIndex -> owning paragraph root NodeId` (`NodeId::NULL` for non-inline nodes).
    pub(super) owner_paragraph: Vec<NodeId>,
    /// Dense `NodeIndex -> was inline on previous sync` (detects `box <-> inline` transitions).
    pub(super) was_inline: Vec<bool>,
    /// Compact live paragraph spans published in `NvSceneView::paragraphs`.
    pub(super) spans: Vec<NvParagraphSpan>,
    /// Parallel internal metadata (`run_span`, `text_span`, hashes, cached inherited base style).
    pub(super) meta: Vec<ParagraphMeta>,
    /// Pooled flat `NvTextRun` slab (`NvSceneView::paragraph_runs`).
    pub(super) runs: SpanPool<NvTextRun>,
    /// Pooled flat UTF-8 text slab (`NvSceneView::paragraph_text`).
    pub(super) text: SpanPool<u8>,
    /// Pooled flat OpenType axis + feature slab for `NvTextParagraphView::font_settings`.
    pub(super) font_settings: SpanPool<NvFontSetting>,
    /// Per-sync delta outputs (cleared on next `sync_changes` / `sync_interaction_dirty`).
    pub(super) dirty_layout_paras: Vec<NodeId>,
    pub(super) dirty_paint_paras: Vec<NodeId>,
    pub(super) box_to_inline: Vec<NodeId>,
    pub(super) inline_to_box: Vec<NodeId>,
    /// Reusable scratch buffers (0 allocs per frame after warm-up).
    pub(super) dirty_paras: Vec<NodeId>,
    pub(super) dirty_stamp: Vec<u32>,
    pub(super) dirty_epoch: u32,
    pub(super) paint_dirty_stamp: Vec<u32>,
    pub(super) paint_dirty_epoch: u32,
    pub(super) layout_dirty_stamp: Vec<u32>,
    pub(super) layout_dirty_epoch: u32,
    pub(super) created_stamp: Vec<u32>,
    pub(super) created_epoch: u32,
    pub(super) scratch_text: Vec<u8>,
    pub(super) scratch_runs: Vec<NvTextRun>,
    pub(super) scratch_font_settings: Vec<NvFontSetting>,
    /// Grapheme boundaries of the paragraph a `text-overflow` cut is searched in.
    pub(super) scratch_bounds: Vec<usize>,
    pub(super) dfs_stack: Vec<InlineDfsFrame>,
    pub(super) subtree_stack: Vec<NodeId>,
    /// Lists whose markers were queued this sync (deduplicates renumbering).
    pub(super) marker_lists: Vec<NodeId>,
    pub(super) marker_memo: marker::MarkerMemo,
}

impl Default for ParagraphStore {
    fn default() -> Self {
        Self {
            epoch: 1,
            node_to_para: Vec::new(),
            owner_paragraph: Vec::new(),
            was_inline: Vec::new(),
            spans: Vec::new(),
            meta: Vec::new(),
            runs: SpanPool::default(),
            text: SpanPool::default(),
            font_settings: SpanPool::default(),
            dirty_layout_paras: Vec::new(),
            dirty_paint_paras: Vec::new(),
            box_to_inline: Vec::new(),
            inline_to_box: Vec::new(),
            dirty_paras: Vec::new(),
            dirty_stamp: Vec::new(),
            dirty_epoch: 0,
            paint_dirty_stamp: Vec::new(),
            paint_dirty_epoch: 0,
            layout_dirty_stamp: Vec::new(),
            layout_dirty_epoch: 0,
            created_stamp: Vec::new(),
            created_epoch: 0,
            scratch_text: Vec::new(),
            scratch_runs: Vec::new(),
            scratch_font_settings: Vec::new(),
            scratch_bounds: Vec::new(),
            dfs_stack: Vec::new(),
            subtree_stack: Vec::new(),
            marker_lists: Vec::new(),
            marker_memo: marker::MarkerMemo::default(),
        }
    }
}

impl ParagraphStore {
    /// Creates an empty [`ParagraphStore`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic non-zero epoch bumped on every mutation to the published paragraph slabs
    /// (`node_to_paragraph`, `spans`, `runs_slab`, or `text_slab`; never `0`).
    #[inline(always)]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[inline(always)]
    pub(super) fn bump_content_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.epoch = 1;
        }
    }

    /// Clears all compiled paragraphs, runs, text slabs, and scratch buffers.
    pub fn reset(&mut self) {
        self.node_to_para.clear();
        self.owner_paragraph.clear();
        self.was_inline.clear();
        self.spans.clear();
        self.meta.clear();
        self.runs = SpanPool::default();
        self.text = SpanPool::default();
        self.font_settings = SpanPool::default();
        self.dirty_layout_paras.clear();
        self.dirty_paint_paras.clear();
        self.box_to_inline.clear();
        self.inline_to_box.clear();
        self.dirty_paras.clear();
        self.dirty_stamp.clear();
        self.dirty_epoch = 0;
        self.paint_dirty_stamp.clear();
        self.paint_dirty_epoch = 0;
        self.layout_dirty_stamp.clear();
        self.layout_dirty_epoch = 0;
        self.created_stamp.clear();
        self.created_epoch = 0;
        self.scratch_text.clear();
        self.scratch_runs.clear();
        self.scratch_font_settings.clear();
        self.dfs_stack.clear();
        self.subtree_stack.clear();
        self.bump_content_epoch();
    }

    /// Ensures per-node lookup tables cover at least `cap` node indices.
    pub fn ensure_capacity(&mut self, cap: usize) {
        if self.node_to_para.len() < cap {
            self.node_to_para.resize(cap, NV_PARAGRAPH_NONE);
            self.owner_paragraph.resize(cap, NodeId::NULL);
            self.was_inline.resize(cap, false);
            self.dirty_stamp.resize(cap, 0);
            self.paint_dirty_stamp.resize(cap, 0);
            self.layout_dirty_stamp.resize(cap, 0);
            self.created_stamp.resize(cap, 0);
            self.bump_content_epoch();
        }
    }

    /// Dense `NodeId::index() -> paragraph slot` table (`NV_PARAGRAPH_NONE` when absent).
    #[inline(always)]
    pub fn node_to_paragraph_slice(&self) -> &[u32] {
        &self.node_to_para
    }

    /// Contiguous slice of all live compiled [`NvParagraphSpan`] headers.
    #[inline(always)]
    pub fn spans(&self) -> &[NvParagraphSpan] {
        &self.spans
    }

    /// Contiguous backing slab of all [`NvTextRun`] records referenced by [`Self::spans`].
    #[inline(always)]
    pub fn runs_slab(&self) -> &[NvTextRun] {
        self.runs.data()
    }

    /// Contiguous UTF-8 backing slab storing concatenated multi-run paragraph text.
    #[inline(always)]
    pub fn text_slab(&self) -> &[u8] {
        self.text.data()
    }

    /// O(1) indexed lookup returning the compact paragraph slot for paragraph root `id`.
    #[inline(always)]
    pub fn paragraph_slot(&self, id: NodeId) -> Option<u32> {
        let slot = *self.node_to_para.get(id.index())?;
        if slot == NV_PARAGRAPH_NONE {
            return None;
        }
        let span = self.spans.get(slot as usize)?;
        (span.owner_node_id == id).then_some(slot)
    }

    /// O(1) indexed lookup returning the compact [`NvParagraphSpan`] for paragraph root `id`.
    #[inline(always)]
    pub fn paragraph_of(&self, id: NodeId) -> Option<&NvParagraphSpan> {
        let slot = self.paragraph_slot(id)?;
        self.spans.get(slot as usize)
    }

    /// O(1) lift from any inline descendant `id` (at arbitrary nesting depth) to its owning
    /// paragraph root `NodeId` (`None` for box nodes).
    #[inline(always)]
    pub fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        let owner = *self.owner_paragraph.get(id.index())?;
        (!owner.is_null()).then_some(owner)
    }

    /// Returns the layout-affecting content hash of paragraph root `id`, if compiled.
    #[inline]
    pub fn layout_hash(&self, id: NodeId) -> Option<u64> {
        let slot = self.paragraph_slot(id)? as usize;
        self.meta.get(slot).map(|m| m.layout_hash)
    }

    /// Returns the paint-affecting content hash of paragraph root `id`, if compiled.
    #[inline]
    pub fn paint_hash(&self, id: NodeId) -> Option<u64> {
        let slot = self.paragraph_slot(id)? as usize;
        self.meta.get(slot).map(|m| m.paint_hash)
    }

    /// Returns `true` when compiled paragraph root `id` contains inline widget placeholders
    /// (`NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS`).
    #[inline]
    pub fn has_placeholders(&self, id: NodeId) -> bool {
        self.paragraph_of(id)
            .is_some_and(|s| (s.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0)
    }

    /// Updates laid-out placeholder `(outer_width, outer_height)` dimensions in-place on
    /// published `NvTextRun`s for paragraph root `pid` so backends (Skia/SVG/native hosts) shape
    /// exact gaps matching laid-out widget boxes. Returns `true` if any dimension changed.
    pub fn update_placeholder_sizes(&mut self, pid: NodeId, sizes: &[(NodeId, f32, f32)]) -> bool {
        if sizes.is_empty() {
            return false;
        }
        let Some(slot) = self.paragraph_slot(pid) else {
            return false;
        };
        let meta = self.meta[slot as usize];
        let mut changed = false;
        let mut s_idx = 0usize;
        for run in self.runs.get_mut(meta.run_span) {
            if !run.run_flags.contains(TextRunFlags::PLACEHOLDER) {
                continue;
            }
            let found = sizes
                .get(s_idx)
                .filter(|&&(nid, _, _)| nid == run.node_id)
                .or_else(|| sizes.iter().find(|&&(nid, _, _)| nid == run.node_id));
            if let Some(&(_, w, h)) = found {
                s_idx += 1;
                if run.font_size.to_bits() != w.to_bits() || run.line_height.to_bits() != h.to_bits() {
                    run.font_size = w;
                    run.line_height = h;
                    changed = true;
                }
            }
        }
        if meta.display.is_some() {
            let mut d_idx = 0usize;
            for run in self.runs.get_mut(meta.display_runs()) {
                if !run.run_flags.contains(TextRunFlags::PLACEHOLDER) { continue; }
                let found = sizes.get(d_idx).filter(|&&(nid, _, _)| nid == run.node_id)
                    .or_else(|| sizes.iter().find(|&&(nid, _, _)| nid == run.node_id));
                if let Some(&(_, w, h)) = found {
                    d_idx += 1;
                    (run.font_size, run.line_height) = (w, h);
                }
            }
        }
        if changed {
            let mut lh = nativeview_abi::Xxh64Hasher::new(meta.base_layout_hash);
            let mut ph = nativeview_abi::Xxh64Hasher::new(meta.base_paint_hash);
            for run in self.runs.get(meta.run_span) {
                if run.run_flags.contains(TextRunFlags::PLACEHOLDER) {
                    for word in [run.node_id.raw(), run.font_size.to_bits(), run.line_height.to_bits()] {
                        lh.update_u32(word);
                        ph.update_u32(word);
                    }
                }
            }
            self.meta[slot as usize].layout_hash = lh.digest();
            self.meta[slot as usize].paint_hash = ph.digest();
            self.meta[slot as usize].cut = Default::default();
            if !self.dirty_paint_paras.contains(&pid) { self.dirty_paint_paras.push(pid); }
            self.bump_content_epoch();
        }
        changed
    }

    /// Returns the slice of [`NvTextRun`] entries belonging to paragraph root `id`.
    #[inline]
    pub fn paragraph_runs_slice(&self, id: NodeId) -> &[NvTextRun] {
        let Some(slot) = self.paragraph_slot(id) else {
            return &[];
        };
        self.runs.get(self.meta[slot as usize].display_runs())
    }

    /// Resolves the logical UTF-8 text of paragraph root `id` (never the `text-overflow` truncated
    /// text it paints), zero-copy from `store.text_slab()` for 1-run paragraphs or `self.text`.
    #[inline]
    pub fn paragraph_text_str<'a>(&'a self, store: &'a NodeStore, id: NodeId) -> Option<&'a str> {
        let span = self.paragraph_of(id)?;
        let bytes = self.slab_bytes(store, span, span.full_text_off.as_usize(), span.full_text_len.as_usize());
        core::str::from_utf8(bytes).ok()
    }

    #[inline]
    fn slab_bytes<'a>(&'a self, store: &'a NodeStore, span: &NvParagraphSpan, off: usize, len: usize) -> &'a [u8] {
        if len == 0 {
            return &[];
        }
        let Some(end) = off.checked_add(len) else {
            return &[];
        };
        let slab = if (span.flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0 {
            store.text_slab()
        } else {
            self.text.data()
        };
        slab.get(off..end).unwrap_or(&[])
    }

    /// Builds a zero-copy [`NvTextParagraphView`] of what paragraph root `id` paints: its
    /// `text-overflow` truncated text while a cut is applied, else its full text.
    #[inline]
    pub fn paragraph_view<'a>(
        &'a self,
        store: &'a NodeStore,
        id: NodeId,
    ) -> Option<NvTextParagraphView> {
        let slot = self.paragraph_slot(id)?;
        self.paragraph_view_by_slot(store, slot)
    }

    /// Builds a zero-copy [`NvTextParagraphView`] of paragraph root `id`'s full text, which layout
    /// measures (never the `text-overflow` truncated text [`Self::paragraph_view`] paints).
    #[inline]
    pub fn layout_paragraph_view<'a>(
        &'a self,
        store: &'a NodeStore,
        id: NodeId,
    ) -> Option<NvTextParagraphView> {
        let slot = self.paragraph_slot(id)? as usize;
        let meta = &self.meta[slot];
        let span = meta.display.as_ref().map_or(&self.spans[slot], |d| &d.source);
        Some(self.build_view(store, span, meta.run_span, meta.settings_span))
    }

    /// Builds a zero-copy painted [`NvTextParagraphView`] (see [`Self::paragraph_view`]) directly
    /// from compact `slot`.
    #[inline]
    pub fn paragraph_view_by_slot<'a>(
        &'a self,
        store: &'a NodeStore,
        slot: u32,
    ) -> Option<NvTextParagraphView> {
        let span = self.spans.get(slot as usize)?;
        let meta = &self.meta[slot as usize];
        Some(self.build_view(store, span, meta.display_runs(), meta.settings_span))
    }

    #[inline]
    fn build_view(
        &self,
        store: &NodeStore,
        span: &NvParagraphSpan,
        runs: Span<NvTextRun>,
        vars: Span<NvFontSetting>,
    ) -> NvTextParagraphView {
        let text_bytes = self.slab_bytes(store, span, span.text_off.as_usize(), span.text_len.as_usize());
        let families = nativeview_store::words_as_le_bytes(store.resources().word_slab());
        let runs = self.runs.get(runs);
        let vars = self.font_settings.get(vars);
        NvTextParagraphView {
            max_lines: span.max_lines,
            run_count: runs.len() as u32,
            text_align: span.text_align,
            white_space: span.white_space,
            word_break: span.word_break,
            overflow_wrap: span.overflow_wrap,
            base_direction: span.base_direction,
            flags: span.flags,
            text_wrap: span.text_wrap,
            _reserved: 0,
            text: NvStrSlice {
                ptr: nativeview_abi::slab_ptr(text_bytes),
                len: text_bytes.len(),
            },
            font_families_slab: NvStrSlice {
                ptr: nativeview_abi::slab_ptr(families),
                len: families.len(),
            },
            runs: nativeview_abi::slab_ptr(runs),
            font_settings: nativeview_abi::slab_ptr(vars),
            font_setting_count: vars.len() as u32,
            _pad: 0,
        }
    }

    /// Paragraph roots whose layout hash changed during the most recent sync.
    #[inline]
    pub fn dirty_layout_paragraphs(&self) -> &[NodeId] {
        &self.dirty_layout_paras
    }

    /// Paragraph roots whose paint hash changed during the most recent sync.
    #[inline]
    pub fn dirty_paint_paragraphs(&self) -> &[NodeId] {
        &self.dirty_paint_paras
    }

    /// Nodes that transitioned from layout boxes to inline paragraph children on the last sync.
    #[inline]
    pub fn box_to_inline_transitions(&self) -> &[NodeId] {
        &self.box_to_inline
    }

    /// Nodes that transitioned from inline paragraph children back to layout boxes on the last sync.
    #[inline]
    pub fn inline_to_box_transitions(&self) -> &[NodeId] {
        &self.inline_to_box
    }

    #[inline]
    pub(super) fn bump_epoch(epoch: &mut u32, stamps: &mut [u32]) -> u32 {
        *epoch = epoch.wrapping_add(1);
        if *epoch == 0 {
            stamps.fill(0);
            *epoch = 1;
        }
        *epoch
    }

    #[inline]
    pub(super) fn queue_dirty(&mut self, id: NodeId, push_list: bool) {
        let idx = id.index();
        if idx < self.dirty_stamp.len() && self.dirty_stamp[idx] != self.dirty_epoch {
            self.dirty_stamp[idx] = self.dirty_epoch;
            if push_list {
                self.dirty_paras.push(id);
            }
        }
    }

    #[inline]
    pub(super) fn record_layout_dirty(&mut self, id: NodeId) {
        let idx = id.index();
        if idx < self.layout_dirty_stamp.len()
            && self.layout_dirty_stamp[idx] != self.layout_dirty_epoch
        {
            self.layout_dirty_stamp[idx] = self.layout_dirty_epoch;
            self.dirty_layout_paras.push(id);
        }
    }

    #[inline]
    pub(super) fn record_paint_dirty(&mut self, id: NodeId) {
        let idx = id.index();
        if idx < self.paint_dirty_stamp.len()
            && self.paint_dirty_stamp[idx] != self.paint_dirty_epoch
        {
            self.paint_dirty_stamp[idx] = self.paint_dirty_epoch;
            self.dirty_paint_paras.push(id);
        }
    }

    #[inline]
    pub(super) fn is_created_this_frame(&self, id: NodeId) -> bool {
        let idx = id.index();
        idx < self.created_stamp.len() && self.created_stamp[idx] == self.created_epoch
    }

    pub(super) fn reset_frame_deltas(&mut self) {
        self.dirty_layout_paras.clear();
        self.dirty_paint_paras.clear();
        self.box_to_inline.clear();
        self.inline_to_box.clear();
        self.dirty_paras.clear();
        Self::bump_epoch(&mut self.dirty_epoch, &mut self.dirty_stamp);
        Self::bump_epoch(&mut self.paint_dirty_epoch, &mut self.paint_dirty_stamp);
        Self::bump_epoch(&mut self.layout_dirty_epoch, &mut self.layout_dirty_stamp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;
    use nativeview_tables::tables::{TextContent, Visual};

    #[test]
    fn epoch_bumps_on_mutations_and_holds_on_noop_sync() {
        let (mut store, mut paras, mut changes) = (NodeStore::new(), ParagraphStore::new(), ChangeSet::default());
        let e0 = paras.epoch();
        assert_ne!(e0, 0, "initial paragraph epoch must be non-zero");

        paras.ensure_capacity(8);
        let e1 = paras.epoch();
        assert!(e1 > e0, "ensure_capacity growth must bump epoch");
        paras.ensure_capacity(8);
        paras.ensure_capacity(4);
        assert_eq!(paras.epoch(), e1, "non-growing ensure_capacity must not bump epoch");

        let (p, box_node) = {
            let mut tx = store.tx();
            let (p, b) = (tx.create(), tx.create());
            tx.set_children(NodeId::ROOT, &[p, b]);
            tx.edit::<TextContent>(p).text("hello");
            tx.commit_into(&mut changes);
            (p, b)
        };
        paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
        let e2 = paras.epoch();
        assert!(e2 > e1, "adding a paragraph must bump epoch");

        paras.sync_changes(&store, &ChangeSet::default(), InheritedText::default(), None, false);
        assert_eq!(paras.epoch(), e2, "empty steady-state sync must not bump epoch");

        { let mut tx = store.tx(); tx.edit::<Visual>(box_node).opacity(0.5); tx.commit_into(&mut changes); }
        paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
        assert_eq!(paras.epoch(), e2, "non-paragraph edit must not bump epoch");

        { let mut tx = store.tx(); tx.edit::<TextContent>(p).text("hello world"); tx.commit_into(&mut changes); }
        paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
        let e3 = paras.epoch();
        assert!(e3 > e2, "editing a paragraph must bump epoch");

        { let mut tx = store.tx(); tx.set_children(NodeId::ROOT, &[box_node]); tx.remove(p); tx.commit_into(&mut changes); }
        paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
        let e4 = paras.epoch();
        assert!(e4 > e3, "removing a paragraph must bump epoch");

        paras.reset();
        assert!(paras.epoch() > e4, "reset must bump epoch");
    }

    #[test]
    fn paint_only_edit_patches_runs_in_place_without_touching_text_or_layout_hash() {
        use nativeview_tables::tables::{TextDecoration, Typography};

        let (mut store, mut paras, mut changes) = (NodeStore::new(), ParagraphStore::new(), ChangeSet::default());
        let (root, span_child) = {
            let mut tx = store.tx();
            let (root, child) = (tx.create(), tx.create());
            tx.set_children(NodeId::ROOT, &[root]);
            tx.set_children(root, &[child]);
            tx.edit::<TextContent>(root).text("Hello ");
            tx.edit::<TextContent>(child).text("World");
            tx.edit::<Typography>(child).color(Rgba::rgb(200, 10, 10));
            tx.commit_into(&mut changes);
            (root, child)
        };
        paras.sync_changes(&store, &changes, InheritedText::default(), None, false);

        let slot = paras.paragraph_slot(root).expect("compiled paragraph") as usize;
        let (old_lh, old_ph) = (paras.layout_hash(root).unwrap(), paras.paint_hash(root).unwrap());
        let (old_te, old_ve) = (paras.text.epoch(), paras.font_settings.epoch());
        let (old_rs, old_ts) = (paras.meta[slot].run_span, paras.meta[slot].text_span);
        assert_eq!(paras.paragraph_runs_slice(root).len(), 2);

        let (blue, bg) = (Rgba::rgb(10, 40, 240), Rgba::rgb(255, 255, 180));
        {
            let mut tx = store.tx();
            tx.edit::<Typography>(span_child).color(blue).text_decoration(TextDecoration::UNDERLINE);
            tx.edit::<Visual>(span_child).background(bg);
            tx.commit_into(&mut changes);
        }
        paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
        assert!(paras.dirty_layout_paragraphs().is_empty());
        assert_eq!(paras.dirty_paint_paragraphs(), &[root]);
        assert_eq!(paras.layout_hash(root), Some(old_lh));
        assert_ne!(paras.paint_hash(root), Some(old_ph));
        assert_eq!((paras.text.epoch(), paras.font_settings.epoch()), (old_te, old_ve));
        assert_eq!((paras.meta[slot].run_span, paras.meta[slot].text_span), (old_rs, old_ts));

        let runs = paras.paragraph_runs_slice(root);
        assert_eq!((runs[1].color, runs[1].background, runs[1].text_decoration), (blue.0, bg.0, TextDecoration::UNDERLINE.bits()));
        assert_eq!(paras.paragraph_text_str(&store, root), Some("Hello World"));
    }
}
