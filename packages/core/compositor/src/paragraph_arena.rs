//! Self-contained pooled multi-run paragraph snapshots for [`super::CompositorScene`] and
//! zero-allocation in-place inline hover/focus updates.

use nativeview_abi::{
    ArenaOffset, ByteLen, ColorRgba, NodeId, NvParagraphSpan, NvStrSlice, NvTextParagraphView,
    NvTextRun, TextRunFlags, Xxh64Hasher, NV_BASE_DIR_AUTO, NV_LINE_HEIGHT_AUTO,
};
use nativeview_layout::{
    LaidOutScene, MAX_TREE_DEPTH, StackingNodeRole, StoreLayoutEngine, paragraph_runs,
    paragraph_text_str, run_font_family,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{
    FontStyle, OverflowWrap, TextAlign, VerticalAlign, WhiteSpace, WordBreak,
};

use crate::chunks::{LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
use crate::emit::{SceneSyncEnv, compute_inherit_hash, resolve_node_is_rtl};
use crate::hooks::{
    normalize_text_align, resolve_node_text_style, CompositorFrameHooks, CompositorPlugins,
};
use crate::sync::CompositorStackingStyleSource;
use crate::CompositorScene;

/// Self-contained snapshot of a compiled multi-run (or richly styled) paragraph owned by
/// [`super::ChunkArenas`] so `CompositorScene` replays without borrowing `&NodeStore`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneParagraph {
    /// Styled inline text runs referencing slices of `self.text` and `self.families`.
    pub runs: Vec<NvTextRun>,
    /// Concatenated UTF-8 paragraph text shared by all runs.
    pub text: String,
    /// Concatenated font-family names referenced by `NvTextRun::font_family_off/len`.
    pub families: String,
    /// Paragraph-level layout and wrapping span metadata.
    pub span: NvParagraphSpan,
    /// Bitmask of runs (`bit i = run i` for `i < 128`) belonging to the currently focused inline
    /// node (e.g. a keyboard-focused inline `Link`).
    pub focused_run_bits: u128,
    /// Sorted run indices `>= 128` belonging to the currently focused inline node (stays empty /
    /// zero-capacity for normal `< 128`-run paragraphs).
    pub focused_run_extra: Vec<u32>,
    /// Content + styling + focus hash used as a fast Skia `TextBlob` / software-paint cache key.
    pub paint_hash: u64,
}

impl SceneParagraph {
    /// Updates this snapshot in-place from `view`, `span`, and focused node state, reusing existing
    /// `Vec`/`String` capacities so steady-state inline `:hover`/`:focus` updates allocate zero bytes.
    pub fn update_from_view(
        &mut self,
        store: &NodeStore,
        owner_para: NodeId,
        view: &NvTextParagraphView,
        span: NvParagraphSpan,
        focused_node: Option<NodeId>,
        root_color_override: Option<(NodeId, ColorRgba)>,
    ) {
        let text = paragraph_text_str(view);
        if self.text.as_str() != text {
            self.text.clear();
            self.text.push_str(text);
        }
        let runs = paragraph_runs(view);
        self.runs.clear();
        self.families.clear();
        for &src_run in runs {
            let mut run = src_run;
            if let Some((root_id, color)) = root_color_override
                && run.node_id == root_id
            {
                run.color = color.to_u32();
            }
            if run.font_family_len.raw() > 0 {
                let fam = run_font_family(view, &src_run);
                if fam.is_empty() {
                    run.font_family_off = ArenaOffset::ZERO;
                    run.font_family_len = ByteLen::ZERO;
                } else {
                    let off = self.families.len() as u32;
                    self.families.push_str(fam);
                    run.font_family_off = ArenaOffset(off);
                    run.font_family_len = ByteLen(fam.len() as u32);
                }
            } else {
                run.font_family_off = ArenaOffset::ZERO;
                run.font_family_len = ByteLen::ZERO;
            }
            self.runs.push(run);
        }
        self.span = span;
        self.focused_run_bits =
            compute_focused_runs(store, owner_para, &self.runs, focused_node, &mut self.focused_run_extra);
        self.paint_hash = compute_scene_paragraph_hash(
            &self.text,
            &self.families,
            &self.runs,
            &self.span,
            self.focused_run_bits,
            &self.focused_run_extra,
        );
    }

    /// Borrows a zero-copy [`NvTextParagraphView`] backed by this snapshot's buffers.
    #[inline]
    pub fn as_view(&self) -> NvTextParagraphView {
        NvTextParagraphView {
            max_lines: self.span.max_lines,
            run_count: self.runs.len() as u32,
            text_align: self.span.text_align,
            white_space: self.span.white_space,
            word_break: self.span.word_break,
            overflow_wrap: self.span.overflow_wrap,
            base_direction: self.span.base_direction,
            flags: self.span.flags,
            _reserved: 0,
            text: NvStrSlice {
                ptr: nativeview_abi::slab_ptr(self.text.as_bytes()),
                len: self.text.len(),
            },
            font_families_slab: NvStrSlice {
                ptr: nativeview_abi::slab_ptr(self.families.as_bytes()),
                len: self.families.len(),
            },
            runs: nativeview_abi::slab_ptr(&self.runs),
        }
    }

    /// Returns `true` if the inline text run at `run_idx` currently has keyboard focus.
    #[inline]
    pub fn is_run_focused(&self, run_idx: usize) -> bool {
        if run_idx < 128 {
            ((self.focused_run_bits >> run_idx) & 1) != 0
        } else {
            self.focused_run_extra.binary_search(&(run_idx as u32)).is_ok()
        }
    }
}

pub(crate) fn compute_scene_paragraph_hash(
    text: &str,
    families: &str,
    runs: &[NvTextRun],
    span: &NvParagraphSpan,
    focused_run_bits: u128,
    focused_run_extra: &[u32],
) -> u64 {
    let mut h = Xxh64Hasher::new(0x5041_5241);
    h.update(text.as_bytes());
    h.update(&[0xFF]);
    h.update(families.as_bytes());
    h.update(&[0xFE]);
    h.update_u32(span.max_lines);
    h.update(&[
        span.text_align,
        span.white_space,
        span.word_break,
        span.overflow_wrap,
        span.base_direction,
        span.flags,
    ]);
    h.update(&focused_run_bits.to_le_bytes());
    h.update_u32(focused_run_extra.len() as u32);
    for &extra in focused_run_extra {
        h.update_u32(extra);
    }
    for r in runs {
        h.update_u32(r.text_off.raw());
        h.update_u32(r.text_len.raw());
        h.update_u32(r.color);
        h.update_u32(r.background);
        h.update_u32(r.font_size.to_bits());
        h.update_u32(r.letter_spacing.to_bits());
        h.update_u32(r.line_height.to_bits());
        h.update_u32(r.font_family_off.raw());
        h.update_u32(r.font_family_len.raw());
        h.update(&r.font_weight.to_le_bytes());
        h.update(&[
            r.line_height_unit,
            r.font_style,
            r.text_decoration,
            r.vertical_align,
            r.run_flags.raw(),
        ]);
    }
    h.digest()
}

/// Returns `true` when `candidate` equals `target` or has `target` as an inline ancestor in `store`.
#[inline]
pub fn is_same_or_inline_descendant(
    store: &NodeStore,
    candidate: NodeId,
    target: NodeId,
) -> bool {
    if candidate == target {
        return true;
    }
    let mut cur = candidate;
    for _ in 0..MAX_TREE_DEPTH {
        if !store.is_inline(cur) {
            return false;
        }
        let Some(parent) = store.parent(cur) else {
            return false;
        };
        if parent == target {
            return true;
        }
        cur = parent;
    }
    false
}

/// Computes focused-run bitmask (`0..128`) and overflow indices (`>= 128`, sorted ascending) for a
/// paragraph root given `focused_node`. Zero-alloc when all focused runs have index `< 128`.
pub(crate) fn compute_focused_runs(
    store: &NodeStore,
    owner_para: NodeId,
    runs: &[NvTextRun],
    focused_node: Option<NodeId>,
    extra_out: &mut Vec<u32>,
) -> u128 {
    extra_out.clear();
    let Some(fid) = focused_node else {
        return 0;
    };
    if fid == owner_para || !store.is_inline(fid) {
        return 0;
    }
    let mut bits = 0u128;
    for (idx, run) in runs.iter().enumerate() {
        if is_same_or_inline_descendant(store, run.node_id, fid) {
            if idx < 128 {
                bits |= 1u128 << idx;
            } else if let Ok(idx_u32) = u32::try_from(idx) {
                extra_out.push(idx_u32);
            }
        }
    }
    bits
}

/// Returns `true` when `focused_node` is an inline descendant of `owner_para` matching at least one
/// run in `runs`.
#[inline]
pub(crate) fn has_focused_inline_run(
    store: &NodeStore,
    owner_para: NodeId,
    runs: &[NvTextRun],
    focused_node: Option<NodeId>,
) -> bool {
    let Some(fid) = focused_node else {
        return false;
    };
    if fid == owner_para || !store.is_inline(fid) {
        return false;
    }
    runs.iter()
        .any(|run| is_same_or_inline_descendant(store, run.node_id, fid))
}

/// Returns `true` when `id` can stay on the fast plain single-run `DrawText` path (no inline
/// children, no rich inline attributes, no focused inline descendant).
pub(crate) fn is_plain_single_run_paragraph(
    store: &NodeStore,
    id: NodeId,
    view: &NvTextParagraphView,
    resolved_text: ResolvedChunkText,
    has_focused_inline: bool,
    text_color_hooked: bool,
) -> bool {
    if has_focused_inline
        || !store.children(id).is_empty()
        || view.run_count != 1
        || view.max_lines != 0
        || WhiteSpace::from_word(u32::from(view.white_space)) != WhiteSpace::Normal
        || WordBreak::from_word(u32::from(view.word_break)) != WordBreak::Normal
        || OverflowWrap::from_word(u32::from(view.overflow_wrap)) != OverflowWrap::Normal
        || view.base_direction != NV_BASE_DIR_AUTO
    {
        return false;
    }
    let Some(run) = paragraph_runs(view).first() else {
        return false;
    };
    run.node_id == id
        && run.background == 0
        && FontStyle::from_word(u32::from(run.font_style)) == FontStyle::Normal
        && run.text_decoration == 0
        && VerticalAlign::from_word(u32::from(run.vertical_align)) == VerticalAlign::Baseline
        && run.letter_spacing == 0.0
        && run.font_family_len.raw() == 0
        && run.line_height_unit == NV_LINE_HEIGHT_AUTO
        && !run.run_flags.contains(TextRunFlags::HIDDEN)
        && (text_color_hooked || ColorRgba::from_u32(run.color) == resolved_text.text_color)
        && run.font_size.to_bits() == resolved_text.font_size.to_bits()
        && run.font_weight == resolved_text.font_weight
        && normalize_text_align(TextAlign::from_word(u32::from(view.text_align)))
            == resolved_text.text_align
}

/// Resolves an inline node `id` up to its owning paragraph root, or returns `id` unchanged for
/// regular box nodes.
#[inline]
pub(crate) fn lift_inline_to_paragraph<
    L: StoreLayoutEngine,
    H: CompositorFrameHooks,
    P: CompositorPlugins,
>(
    env: &SceneSyncEnv<'_, L, H, P>,
    id: NodeId,
) -> Option<NodeId> {
    if !env.store.is_inline(id) {
        return Some(id);
    }
    if let Some(paras) = env.layout_scene.paragraphs()
        && let Some(owner) = paras.owner_paragraph(id)
    {
        return Some(owner);
    }
    let mut cur = env.store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let nid = cur?;
        if !env.store.is_inline(nid) {
            return Some(nid);
        }
        cur = env.store.parent(nid);
    }
    None
}

/// Builds a fresh `SceneParagraph` for fresh-traversal `DisplayList` oracle parity.
pub fn build_oracle_paragraph<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    focused_node: Option<NodeId>,
    frame_hooks: &H,
    id: NodeId,
    resolved_text: ResolvedChunkText,
) -> Option<SceneParagraph> {
    let paras = layout_scene.paragraphs()?;
    let span = *paras.paragraph_of(id)?;
    let view = paras.paragraph_view(store, id)?;
    let runs = paragraph_runs(&view);
    if runs.is_empty() || paragraph_text_str(&view).is_empty() {
        return None;
    }
    let has_focused = has_focused_inline_run(store, id, runs, focused_node);
    let text_color_hooked = frame_hooks.overrides_text_color(id);
    if is_plain_single_run_paragraph(
        store,
        id,
        &view,
        resolved_text,
        has_focused,
        text_color_hooked,
    ) {
        return None;
    }
    let mut snap = SceneParagraph::default();
    snap.update_from_view(
        store,
        id,
        &view,
        span,
        focused_node,
        text_color_hooked.then_some((id, resolved_text.text_color)),
    );
    Some(snap)
}

/// Builds a fresh `PaintOp::DrawParagraph` for fresh-traversal `DisplayList` oracle parity.
pub fn build_oracle_paragraph_op<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    focused_node: Option<NodeId>,
    frame_hooks: &H,
    id: NodeId,
    rect: nativeview_engine::LayoutRect,
    resolved_text: ResolvedChunkText,
) -> Option<crate::PaintOp> {
    let para =
        build_oracle_paragraph(store, layout_scene, focused_node, frame_hooks, id, resolved_text)?;
    let (cl, ct, cr, cb) = layout_scene.paragraph_content_insets(store, id, rect.width);
    let content_rect = nativeview_engine::LayoutRect {
        x: rect.x + cl,
        y: rect.y + ct,
        width: (rect.width - cl - cr).max(0.0),
        height: (rect.height - ct - cb).max(0.0),
    };
    Some(crate::PaintOp::DrawParagraph {
        rect: content_rect,
        paragraph: std::sync::Arc::new(para),
    })
}

impl CompositorScene {
    /// Zero-allocation in-place fast path for dirty multi-run paragraphs (e.g. inline `:hover` or
    /// `:focus` toggles inside a rich `text {}`): updates the existing `SceneParagraph` slot
    /// in-place and patches `paint_hash` on `LocalPaintOp::DrawParagraph` without retiring ops or
    /// triggering arena compaction.
    pub(crate) fn try_update_paragraphs_in_place<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
    ) -> bool {
        if self.dirty_nodes_scratch.is_empty() {
            return false;
        }
        let Some(paras) = env.layout_scene.paragraphs() else {
            return false;
        };

        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        // Pre-validate every queued dirty node so we fall back cleanly if any node needs full
        // chunk re-emission (e.g. box background/border/visibility/z-index change or not a
        // `DrawParagraph` chunk).
        for i in 0..self.dirty_nodes_scratch.len() {
            let id = self.dirty_nodes_scratch[i];
            let Some(cidx) = self.live_chunk_idx(id) else {
                return false;
            };
            if paras.paragraph_of(id).is_none() {
                return false;
            }
            let meta = self.chunks[cidx.index()];
            let (parent_hidden, parent_rtl, parent_text) = if meta.parent_chunk.is_some() {
                let pmeta = self.chunks[meta.parent_chunk.index()];
                let peff = self.props.effects[meta.parent_chunk.index()];
                (peff.effective_hidden, pmeta.is_rtl(), Some(pmeta.resolved_text))
            } else {
                (
                    false,
                    env.store
                        .parent(id)
                        .is_some_and(|p| env.layout_scene.style_cascade().is_rtl(env.store, p)),
                    None,
                )
            };
            let mut style = env.layout_scene.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);
            let tf = self.props.transforms[cidx.index()];
            let role = StackingNodeRole::resolve(env.store, &style_src, id, tf.is_top_layer(), parent_hidden);
            if meta.is_real_sc() != role.is_real_sc
                || tf.has_transform() != role.has_transform
                || meta.pos_display_bits() != NodeChunkMeta::encode_pos_display(role.position, role.display)
                || style.opacity != self.props.effects[cidx.index()].opacity
                || (role.is_real_sc && self.stacking.sc_item_z_changed(id, role.sc_z))
                || role.effective_hidden
                || self.props.effects[cidx.index()].effective_hidden
            {
                return false;
            }
            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_scene,
                env.frame_hooks,
                id,
                &style,
                parent_text,
            );
            let is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, id, parent_rtl);
            if compute_inherit_hash(resolved_text, role.effective_hidden, is_rtl) != meta.child_inherit_hash {
                return false;
            }
            let radius = style.border_radius.max(0.0);
            let has_shadows = env
                .layout_scene
                .effective_box_shadows_res(env.store, id)
                .is_some();
            if env.frame_hooks.overrides_text_color(id)
                || role.clips_children != self.props.clips[cidx.index()].clips_children
                || self.props.clips[cidx.index()].radius.to_bits() != radius.to_bits()
                || meta.shadow_len.get() > 0
                || has_shadows
                || env.plugins.has_any_on(env.store, id)
                || env
                    .layout_scene
                    .effective_background_fill_res(env.store, id)
                    .is_some()
            {
                return false;
            }
            let body = self.arenas.op_slice_body(&meta);
            if !matches!(body.last(), Some(LocalPaintOp::DrawParagraph { .. })) {
                return false;
            }
            // Allow background/border prefix ops to stay untouched in-place whenever they still
            // match current `style` 1-to-1 (e.g. inline `:hover` inside a badged/bordered paragraph).
            let mut prefix_idx = 0usize;
            let prefix = &body[..body.len() - 1];
            if style.background.a > 0 {
                match prefix.get(prefix_idx) {
                    Some(LocalPaintOp::FillRoundedRect {
                        radius: op_r,
                        color: op_c,
                        corner_curve: op_cc,
                        ..
                    }) if op_r.to_bits() == radius.to_bits()
                        && *op_c == style.background
                        && *op_cc == style.corner_curve =>
                    {
                        prefix_idx += 1;
                    }
                    _ => return false,
                }
            }
            if style.border_width > 0.0 && style.border_color.a > 0 {
                match prefix.get(prefix_idx) {
                    Some(LocalPaintOp::StrokeRoundedRect {
                        radius: op_r,
                        width: op_w,
                        color: op_c,
                        corner_curve: op_cc,
                        ..
                    }) if op_r.to_bits() == radius.to_bits()
                        && op_w.to_bits() == style.border_width.to_bits()
                        && *op_c == style.border_color
                        && *op_cc == style.corner_curve =>
                    {
                        prefix_idx += 1;
                    }
                    _ => return false,
                }
            }
            if prefix_idx != prefix.len() {
                return false;
            }
            let expected_outline = if style.outline_color.a > 0 {
                nativeview_tables::tables::OutlineOuterBox::compute(
                    0.0,
                    0.0,
                    tf.width,
                    tf.height,
                    radius,
                    style.outline_width,
                    style.outline_offset,
                )
            } else {
                None
            };
            match (expected_outline, self.arenas.op_outline(&meta)) {
                (None, None) => {}
                (
                    Some(ob),
                    Some(LocalPaintOp::StrokeRoundedRect {
                        local_rect: op_rect,
                        radius: op_r,
                        width: op_w,
                        color: op_c,
                        corner_curve: op_cc,
                    }),
                ) if op_rect.x.to_bits() == ob.x.to_bits()
                    && op_rect.y.to_bits() == ob.y.to_bits()
                    && op_rect.width.to_bits() == ob.width.to_bits()
                    && op_rect.height.to_bits() == ob.height.to_bits()
                    && op_r.to_bits() == ob.outer_radius.to_bits()
                    && op_w.to_bits() == ob.stroke_width.to_bits()
                    && op_c == style.outline_color
                    && op_cc == if ob.outer_radius > 0.0 { style.corner_curve } else { nativeview_tables::tables::CornerCurve::Circular } => {}
                _ => return false,
            }
            let Some(view) = paras.paragraph_view(env.store, id) else {
                return false;
            };
            let runs = paragraph_runs(&view);
            if runs.is_empty() || paragraph_text_str(&view).is_empty() {
                return false;
            }
        }

        // All dirty nodes are live `DrawParagraph` chunks with unchanged box chrome: update each
        // `SceneParagraph` slot in-place (0 allocations in steady state).
        for i in 0..self.dirty_nodes_scratch.len() {
            let id = self.dirty_nodes_scratch[i];
            let Some(cidx) = self.live_chunk_idx(id) else {
                continue;
            };
            let Some(span) = paras.paragraph_of(id).copied() else {
                continue;
            };
            let Some(view) = paras.paragraph_view(env.store, id) else {
                continue;
            };
            let meta = self.chunks[cidx.index()];
            let eff_tf = env
                .frame_hooks
                .resolve_transform(id, env.layout_scene.effective_transform(env.store, id));
            self.props.transforms[cidx.index()].set_transform(eff_tf);
            let op_idx = (meta.op_start + meta.op_len.get() - 1) as usize;
            if let Some(LocalPaintOp::DrawParagraph {
                para_slot,
                paint_hash,
                ..
            }) = self.arenas.ops.get_mut(op_idx)
            {
                let slot = *para_slot as usize;
                if let Some(entry) = self.arenas.paragraphs.get_mut(slot) {
                    entry.update_from_view(env.store, id, &view, span, env.focused_node, None);
                    *paint_hash = entry.paint_hash;
                }
            }
            self.stats.chunks_emitted += 1;
        }
        true
    }
}
