//! Single-run zero-copy fast path and multi-run DFS compiler for [`ParagraphStore`], including
//! `StateRules` cascade application and split `layout_hash` / `paint_hash` computation.

use nativeview_abi::{
    ArenaOffset, ByteLen, NodeId, NvFontVariationAxis, NvParagraphSpan, NvTextRun,
    ParagraphRunCount, ParagraphRunIndex, TextRunFlags, Xxh64Hasher, xxh64, NV_BASE_DIR_AUTO,
    NV_BASE_DIR_LTR, NV_BASE_DIR_RTL, NV_LINE_HEIGHT_AUTO, NV_LINE_HEIGHT_PERCENT,
    NV_LINE_HEIGHT_POINTS, NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS, NV_PARAGRAPH_FLAG_MULTI_STYLE,
    NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeStore, ResourceId, Rgba, Span};
use nativeview_tables::font_variation::FontVariations;
use nativeview_tables::interaction::{CursorKind, visit_state_rules_in_cascade};
use nativeview_tables::semantics::resolve_effective_visibility_hidden;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, Interaction, PointerCaptureMode, TextContent,
    TextTransform, Visual, WhiteSpace,
};

use nativeview_tables::tables::list_marker::is_list_marker;

use crate::measure::{ResolvedTextStyle, resolve_inherited_text};
use crate::scene::{NoResponsivePatches, ResponsivePatches, StyleCascade};
use crate::responsive::PassPatches;
use crate::responsive::text::{
    ResponsiveTextEnv, apply_patch_to_resolved_text_style, responsive_inherited_text,
};
use crate::MAX_TREE_DEPTH;

use super::{InlineDfsFrame, ParagraphMeta, ParagraphStore};

impl ParagraphStore {
    /// Compiles paragraph root `pid` into `spans`/`runs`/`text` and returns `(layout_changed,
    /// paint_changed)`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile_paragraph(
        &mut self,
        store: &NodeStore,
        pid: NodeId,
        parent_text: ResolvedTextStyle,
        parent_rtl: bool,
        interaction: Option<&InteractionTracker>,
        responsive: Option<ResponsiveTextEnv<'_>>,
    ) -> (bool, bool) {
        let mut root_style = match responsive {
            Some(env) => responsive_inherited_text(store, pid, parent_text, env),
            None => resolve_inherited_text(store, pid, parent_text),
        };
        // Inline runs resolve `@container` against the paragraph root's nearest container.
        let run_scope = responsive.map(|env| (env.container_scope_of)(pid));
        apply_root_interaction_state_rules(store, pid, interaction, &mut root_style);

        let root_cascade = StyleCascade {
            responsive: match &responsive {
                Some(env) => env as &dyn ResponsivePatches,
                None => &NoResponsivePatches,
            },
            interaction,
            inert: None,
        };
        let base_direction = match root_cascade.own_direction(store, pid) {
            Direction::Ltr => NV_BASE_DIR_LTR,
            Direction::Rtl => NV_BASE_DIR_RTL,
            Direction::Inherit => {
                let eff_rtl = if responsive.is_some() || interaction.is_some() {
                    store
                        .parent(pid)
                        .filter(|&p| p != pid)
                        .is_some_and(|p| root_cascade.is_rtl(store, p))
                } else {
                    parent_rtl
                };
                if eff_rtl { NV_BASE_DIR_RTL } else { NV_BASE_DIR_AUTO }
            }
        };
        let root_hidden_inline = resolve_effective_visibility_hidden(store, &root_cascade, pid);

        // A list marker (`::marker`) shows its item's counter on one line in the marker color,
        // never text-transformed (CSS markers ignore `text-transform`).
        let marker = is_list_marker(store, pid);
        if marker {
            root_style.white_space = WhiteSpace::NoWrap;
            root_style.text_transform = TextTransform::None;
            if let Some(color) = root_style.list.color {
                root_style.color = color;
            }
        }
        let children = store.children(pid);
        let single_run_fast =
            !marker && children.is_empty() && root_style.text_transform == TextTransform::None;
        self.scratch_variations.clear();
        let mut var_hasher = Xxh64Hasher::new(0x5041_5241_4656_4152);
        var_hasher.update(&root_style.font_variations.raw().to_le_bytes());
        if marker {
            // Outside vs inside moves the marker box: relayout even when the text is unchanged.
            var_hasher.update(&[1 + root_style.list.position as u8]);
        }

        let (span_text_off, span_text_len, use_store_slab, para_flags) = if single_run_fast {
            self.scratch_runs.clear();
            let tc_span = store
                .try_row::<TextContent>(pid)
                .map_or(nativeview_store::StrSpan::EMPTY, |tc| tc.text_span());
            let mut flags = NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB;
            if !tc_span.is_empty() {
                let (fv_off, fv_len) = push_run_variations(
                    store,
                    root_style.font_variations,
                    &mut self.scratch_variations,
                    &mut var_hasher,
                );
                let run = build_text_run(
                    0,
                    tc_span.len(),
                    pid,
                    &root_style,
                    Rgba::TRANSPARENT,
                    false,
                    root_hidden_inline,
                    fv_off,
                    fv_len,
                );
                if run.text_decoration != 0 {
                    flags |= NV_PARAGRAPH_FLAG_MULTI_STYLE;
                }
                self.scratch_runs.push(run);
            }
            (tc_span.off(), tc_span.len(), true, flags)
        } else {
            self.scratch_text.clear();
            self.scratch_runs.clear();
            self.dfs_stack.clear();

            if let Some(tc) = store.try_row::<TextContent>(pid) {
                let own_text = tc.text();
                if marker || !own_text.is_empty() {
                    let off = self.scratch_text.len() as u32;
                    if marker {
                        self.write_marker_text(store, pid, &root_style.list);
                    } else {
                        root_style
                            .text_transform
                            .write_transformed(own_text, &mut self.scratch_text);
                    }
                    let len = (self.scratch_text.len() as u32).saturating_sub(off);
                    if len > 0 {
                        let (fv_off, fv_len) = push_run_variations(
                            store,
                            root_style.font_variations,
                            &mut self.scratch_variations,
                            &mut var_hasher,
                        );
                        let run = build_text_run(
                            off,
                            len,
                            pid,
                            &root_style,
                            Rgba::TRANSPARENT,
                            false,
                            root_hidden_inline,
                            fv_off,
                            fv_len,
                        );
                        self.scratch_runs.push(run);
                    }
                }
            }

            for &cid in children.iter().rev() {
                self.dfs_stack.push(InlineDfsFrame {
                    id: cid,
                    style: root_style,
                    background: Rgba::TRANSPARENT,
                    hidden: root_hidden_inline,
                    display_none: false,
                    is_interactive: false,
                    depth: 1,
                });
            }

            let mut any_interactive = false;
            let mut any_bg_or_dec = false;
            let pass_patches = responsive.zip(run_scope).map(|(env, scope)| PassPatches {
                media: env.media,
                container_scope: scope,
                container_records: env.container_records,
            });
            let cascade_resp: &dyn ResponsivePatches = match &pass_patches {
                Some(p) => p,
                None => &NoResponsivePatches,
            };
            let cascade = StyleCascade {
                responsive: cascade_resp,
                interaction,
                inert: None,
            };

            while let Some(mut frame) = self.dfs_stack.pop() {
                let nid = frame.id;
                // Out-of-flow subtrees (top-layer overlays anchored inside the text) lay out as
                // boxes: they contribute no runs and are not owned by this paragraph.
                if (frame.depth as usize) > MAX_TREE_DEPTH
                    || !store.is_live(nid)
                    || store.is_out_of_flow(nid)
                {
                    continue;
                }
                let nidx = nid.index();
                if nidx < self.owner_paragraph.len() {
                    self.owner_paragraph[nidx] = pid;
                    self.was_inline[nidx] = true;
                }
                if frame.display_none {
                    for &child in store.children(nid).iter().rev() {
                        self.dfs_stack.push(InlineDfsFrame {
                            id: child,
                            display_none: true,
                            depth: frame.depth.saturating_add(1),
                            ..frame
                        });
                    }
                    continue;
                }

                frame.style = resolve_inherited_text(store, nid, frame.style);
                let parent_hidden = frame.hidden;
                if let Some(vis) = store.try_row::<Visual>(nid) {
                    let bg = vis.background();
                    if bg.a() > 0 {
                        frame.background = bg;
                    }
                    frame.hidden = vis.visibility().resolve(parent_hidden);
                }
                if is_inline_node_interactive(store, nid) {
                    frame.is_interactive = true;
                }
                let effective = cascade.fold_box(store, nid, |_, pv| {
                    apply_patch_to_resolved_text_style(pv, &mut frame.style);
                    if let Some(bg) = pv.get_prop(Visual::BACKGROUND) {
                        frame.background = bg;
                    }
                    if let Some(vis) = pv.get_prop(Visual::VISIBILITY) {
                        frame.hidden = vis.resolve(parent_hidden);
                    }
                });
                if effective.is_none() {
                    for &child in store.children(nid).iter().rev() {
                        self.dfs_stack.push(InlineDfsFrame {
                            id: child,
                            display_none: true,
                            depth: frame.depth.saturating_add(1),
                            ..frame
                        });
                    }
                    continue;
                }

                if let Some(tc) = store.try_row::<TextContent>(nid) {
                    let s = tc.text();
                    if !s.is_empty() {
                        let off = self.scratch_text.len() as u32;
                        frame
                            .style
                            .text_transform
                            .write_transformed(s, &mut self.scratch_text);
                        let len = (self.scratch_text.len() as u32).saturating_sub(off);
                        let (fv_off, fv_len) = push_run_variations(
                            store,
                            frame.style.font_variations,
                            &mut self.scratch_variations,
                            &mut var_hasher,
                        );
                        let run = build_text_run(
                            off,
                            len,
                            nid,
                            &frame.style,
                            frame.background,
                            frame.is_interactive,
                            frame.hidden,
                            fv_off,
                            fv_len,
                        );
                        if frame.is_interactive {
                            any_interactive = true;
                        }
                        if run.background != 0 || run.text_decoration != 0 {
                            any_bg_or_dec = true;
                        }
                        self.scratch_runs.push(run);
                    }
                }

                for &child in store.children(nid).iter().rev() {
                    self.dfs_stack.push(InlineDfsFrame {
                        id: child,
                        depth: frame.depth.saturating_add(1),
                        ..frame
                    });
                }
            }

            let mut flags = 0u8;
            if any_interactive {
                flags |= NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS;
            }
            if self.scratch_runs.len() > 1 || any_bg_or_dec {
                flags |= NV_PARAGRAPH_FLAG_MULTI_STYLE;
            }
            (0u32, self.scratch_text.len() as u32, false, flags)
        };

        let text_bytes: &[u8] = if use_store_slab {
            let start = span_text_off as usize;
            let end = start.saturating_add(span_text_len as usize);
            store.text_slab().get(start..end).unwrap_or(&[])
        } else {
            &self.scratch_text
        };

        let mut new_span = NvParagraphSpan {
            owner_node_id: pid,
            text_off: ArenaOffset(span_text_off),
            text_len: ByteLen(span_text_len),
            run_off: ParagraphRunIndex::ZERO,
            run_len: ParagraphRunCount(self.scratch_runs.len() as u32),
            max_lines: root_style.max_lines,
            text_align: root_style.text_align as u8,
            white_space: root_style.white_space as u8,
            word_break: root_style.word_break as u8,
            overflow_wrap: root_style.overflow_wrap as u8,
            base_direction,
            flags: para_flags,
            _reserved: 0,
        };

        let (new_layout_hash, new_paint_hash) = compute_paragraph_hashes(
            &new_span,
            text_bytes,
            store.text_slab(),
            &self.scratch_runs,
            var_hasher.digest(),
        );

        let pidx = pid.index();
        let existing = self.paragraph_slot(pid);
        if let Some(slot) = existing {
            let su = slot as usize;
            let old_meta = self.meta[su];
            let layout_changed = old_meta.layout_hash != new_layout_hash;
            let paint_changed = old_meta.paint_hash != new_paint_hash;
            self.meta[su].base_style = parent_text;
            self.meta[su].base_rtl = parent_rtl;
            if !layout_changed && !paint_changed {
                // Content bytes and hashes matched, but `StrArena` offsets (`TextContent::text`
                // on the zero-copy store-slab path or any run's `Typography::font_family`) may
                // have relocated when strings were rewritten and recycled. Refresh offsets in
                // place (zero allocs) so published views never point at freed `StrArena` bytes.
                let mut mutated = false;
                if use_store_slab
                    && (self.spans[su].text_off != new_span.text_off
                        || self.spans[su].text_len != new_span.text_len)
                {
                    self.spans[su].text_off = new_span.text_off;
                    self.spans[su].text_len = new_span.text_len;
                    mutated = true;
                }
                let existing_runs = self.runs.get(old_meta.run_span);
                let run_offsets_moved = existing_runs.len() != self.scratch_runs.len()
                    || existing_runs.iter().zip(&self.scratch_runs).any(|(old_r, new_r)| {
                        old_r.font_family_off != new_r.font_family_off
                            || old_r.font_family_len != new_r.font_family_len
                    });
                if run_offsets_moved {
                    let refreshed = self.runs.replace(old_meta.run_span, &self.scratch_runs);
                    self.spans[su].run_off = ParagraphRunIndex(refreshed.off());
                    self.spans[su].run_len = ParagraphRunCount(refreshed.len());
                    self.meta[su].run_span = refreshed;
                    mutated = true;
                }
                if mutated {
                    self.bump_content_epoch();
                }
                return (false, false);
            }
            let same_slab_mode = ((self.spans[su].flags ^ new_span.flags)
                & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB)
                == 0;
            if !layout_changed
                && same_slab_mode
                && old_meta.run_span.len() as usize == self.scratch_runs.len()
            {
                // Paint-only fast path: patch run paint fields and span flags in place without
                // touching `self.text`, `self.variations`, or `layout_hash` (0 allocs).
                if use_store_slab {
                    self.spans[su].text_off = new_span.text_off;
                    self.spans[su].text_len = new_span.text_len;
                }
                self.spans[su].text_align = new_span.text_align;
                self.spans[su].flags = new_span.flags;
                for (dst, src) in self.runs.get_mut(old_meta.run_span).iter_mut().zip(&self.scratch_runs) {
                    dst.node_id = src.node_id;
                    dst.color = src.color;
                    dst.background = src.background;
                    dst.text_decoration = src.text_decoration;
                    dst.run_flags = src.run_flags;
                    dst.font_family_off = src.font_family_off;
                    dst.font_family_len = src.font_family_len;
                }
                self.meta[su].paint_hash = new_paint_hash;
                self.bump_content_epoch();
                return (false, true);
            }
            let new_run_span = self.runs.replace(old_meta.run_span, &self.scratch_runs);
            let new_text_span = if use_store_slab {
                self.text.free(old_meta.text_span);
                Span::EMPTY
            } else {
                self.text.replace(old_meta.text_span, &self.scratch_text)
            };
            let new_var_span = self
                .variations
                .replace(old_meta.var_span, &self.scratch_variations);
            if !use_store_slab {
                new_span.text_off = ArenaOffset(new_text_span.off());
                new_span.text_len = ByteLen(new_text_span.len());
            }
            new_span.run_off = ParagraphRunIndex(new_run_span.off());
            new_span.run_len = ParagraphRunCount(new_run_span.len());
            self.spans[su] = new_span;
            self.meta[su] = ParagraphMeta {
                run_span: new_run_span,
                text_span: new_text_span,
                var_span: new_var_span,
                layout_hash: new_layout_hash,
                paint_hash: new_paint_hash,
                base_style: parent_text,
                base_rtl: parent_rtl,
            };
            self.bump_content_epoch();
            (layout_changed, paint_changed)
        } else {
            let new_run_span = self.runs.replace(Span::EMPTY, &self.scratch_runs);
            let new_text_span = if use_store_slab {
                Span::EMPTY
            } else {
                self.text.replace(Span::EMPTY, &self.scratch_text)
            };
            let new_var_span = self
                .variations
                .replace(Span::EMPTY, &self.scratch_variations);
            if !use_store_slab {
                new_span.text_off = ArenaOffset(new_text_span.off());
                new_span.text_len = ByteLen(new_text_span.len());
            }
            new_span.run_off = ParagraphRunIndex(new_run_span.off());
            new_span.run_len = ParagraphRunCount(new_run_span.len());
            let slot = self.spans.len() as u32;
            self.node_to_para[pidx] = slot;
            self.spans.push(new_span);
            self.meta.push(ParagraphMeta {
                run_span: new_run_span,
                text_span: new_text_span,
                var_span: new_var_span,
                layout_hash: new_layout_hash,
                paint_hash: new_paint_hash,
                base_style: parent_text,
                base_rtl: parent_rtl,
            });
            self.bump_content_epoch();
            (true, true)
        }
    }
}

#[inline]
fn is_inline_node_interactive(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Interaction>(id).is_some_and(|i| {
        !i.listeners().is_empty()
            || i.cursor() != CursorKind::Auto
            || i.disabled()
            || i.focusable()
            || i.capture_mode() != PointerCaptureMode::None
            || !i.state_rules().is_none()
            || i.tab_index().is_some()
    }) || store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.role() == Some(AriaRole::Link))
}

fn apply_root_interaction_state_rules(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    style: &mut ResolvedTextStyle,
) {
    let Some(tracker) = interaction else {
        return;
    };
    let state = tracker.state(id);
    if state.is_empty() {
        return;
    }
    let Some(rules) = crate::scene::state_rules_of(store, id) else {
        return;
    };
    visit_state_rules_in_cascade(rules, state, |patch| {
        apply_patch_to_resolved_text_style(patch, style);
    });
}

#[inline]
fn push_run_variations(
    store: &NodeStore,
    fv_id: ResourceId,
    scratch: &mut Vec<NvFontVariationAxis>,
    var_hasher: &mut Xxh64Hasher,
) -> (u16, u16) {
    var_hasher.update(&fv_id.raw().to_le_bytes());
    if fv_id.is_none() {
        return (0, 0);
    }
    let Some(fv) = store.resource::<FontVariations>(fv_id) else {
        return (0, 0);
    };
    if fv.is_empty() {
        return (0, 0);
    }
    let Ok(start) = u16::try_from(scratch.len()) else {
        return (0, 0);
    };
    let avail = usize::from(u16::MAX).saturating_sub(usize::from(start));
    let len = fv.len().min(avail) as u16;
    for ax in fv.iter().take(usize::from(len)) {
        let tag = ax.tag.to_be_u32();
        var_hasher.update_u32(tag);
        var_hasher.update_u32(ax.value.to_bits());
        scratch.push(NvFontVariationAxis { tag, value: ax.value });
    }
    (start, len)
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn build_text_run(
    text_off: u32,
    text_len: u32,
    node_id: NodeId,
    style: &ResolvedTextStyle,
    background: Rgba,
    is_interactive: bool,
    hidden: bool,
    font_var_off: u16,
    font_var_len: u16,
) -> NvTextRun {
    let font_size = if style.font_size.is_finite() && style.font_size >= 0.0 {
        style.font_size
    } else {
        16.0
    };
    let letter_spacing = if style.letter_spacing.is_finite() {
        style.letter_spacing
    } else {
        0.0
    };
    let (line_height, line_height_unit) = if style.line_height.is_auto() {
        (0.0, NV_LINE_HEIGHT_AUTO)
    } else if style.line_height.is_percent() {
        let v = style.line_height.value();
        (if v.is_finite() { v } else { 0.0 }, NV_LINE_HEIGHT_PERCENT)
    } else {
        let v = style.line_height.value();
        (if v.is_finite() { v } else { 0.0 }, NV_LINE_HEIGHT_POINTS)
    };
    let mut run_flags = TextRunFlags::EMPTY;
    if is_interactive {
        run_flags |= TextRunFlags::INTERACTIVE;
    }
    if matches!(style.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre) {
        run_flags |= TextRunFlags::NOWRAP;
    }
    if hidden {
        run_flags |= TextRunFlags::HIDDEN;
    }
    NvTextRun {
        text_off: ArenaOffset(text_off),
        text_len: ByteLen(text_len),
        node_id,
        color: style.color.0,
        background: background.0,
        font_size,
        letter_spacing,
        line_height,
        font_family_off: ArenaOffset(style.font_family.span.off()),
        font_family_len: ByteLen(style.font_family.span.len()),
        font_weight: style.font_weight.clamp(100, 900),
        line_height_unit,
        font_style: style.font_style as u8,
        text_decoration: style.text_decoration.bits(),
        vertical_align: style.vertical_align as u8,
        run_flags,
        _reserved: 0,
        font_variations: style.font_variations.raw(),
        font_var_off,
        font_var_len,
    }
}

fn compute_paragraph_hashes(
    span: &NvParagraphSpan,
    text_bytes: &[u8],
    families_slab: &[u8],
    runs: &[NvTextRun],
    var_hash: u64,
) -> (u64, u64) {
    let mut lh = Xxh64Hasher::new(0x5041_5241_4C41_5931);
    lh.update_u64(var_hash);
    lh.update(&span.max_lines.to_le_bytes());
    lh.update(&[
        span.white_space,
        span.word_break,
        span.overflow_wrap,
        span.base_direction,
    ]);
    lh.update_u64(text_bytes.len() as u64);
    lh.update(text_bytes);
    lh.update_u64(runs.len() as u64);
    for r in runs {
        let fam_hash = if r.font_family_len.raw() == 0 {
            0u64
        } else {
            let start = r.font_family_off.as_usize();
            let end = start.saturating_add(r.font_family_len.as_usize());
            families_slab
                .get(start..end)
                .map_or(0, |b| xxh64(b, 0))
        };
        lh.update(&r.text_len.raw().to_le_bytes());
        lh.update(&r.font_size.to_bits().to_le_bytes());
        lh.update(&r.letter_spacing.to_bits().to_le_bytes());
        lh.update(&r.line_height.to_bits().to_le_bytes());
        lh.update_u64(fam_hash);
        lh.update(&r.font_weight.to_le_bytes());
        lh.update(&[
            r.line_height_unit,
            r.font_style,
            r.vertical_align,
            r.run_flags.raw() & TextRunFlags::NOWRAP.raw(),
        ]);
    }
    let layout_hash = lh.digest();

    let mut ph = Xxh64Hasher::new(0x5041_5241_5041_494E);
    ph.update_u64(layout_hash);
    ph.update(&[span.text_align, span.flags]);
    for r in runs {
        ph.update(&r.node_id.raw().to_le_bytes());
        ph.update(&r.color.to_le_bytes());
        ph.update(&r.background.to_le_bytes());
        ph.update(&[r.text_decoration, r.run_flags.raw()]);
    }
    (layout_hash, ph.digest())
}
