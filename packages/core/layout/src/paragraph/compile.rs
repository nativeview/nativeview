//! Single-run zero-copy fast path and multi-run DFS compiler for [`ParagraphStore`], including
//! `StateRules` cascade application and split `layout_hash` / `paint_hash` computation.

use nativeview_abi::{
    ArenaOffset, ByteLen, NodeId, NvParagraphSpan, NvTextRun,
    ParagraphRunCount, ParagraphRunIndex, TextRunFlags, Xxh64Hasher, NV_BASE_DIR_AUTO,
    NV_BASE_DIR_LTR, NV_BASE_DIR_RTL, NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS,
    NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS, NV_PARAGRAPH_FLAG_MULTI_STYLE,
    NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
};
use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeStore, Rgba, Span};
use nativeview_engine::semantics::resolve_effective_visibility_hidden;
use nativeview_tables::tables::{
    Direction, TextContent, TextTransform, Visual, WhiteSpace,
};

use nativeview_tables::tables::list_marker::is_list_marker;

use crate::measure::ResolvedTextStyle;
use crate::text_inherit::resolve_inherited_text;
use crate::scene::{NoResponsivePatches, ResponsivePatches, StyleCascade};
use crate::responsive::PassPatches;
use crate::responsive::text::{ResponsiveTextEnv, apply_patch_to_resolved_text_style, responsive_inherited_text};
use crate::MAX_TREE_DEPTH;

use super::hash::compute_paragraph_hashes;
use super::run::{
    apply_root_interaction_state_rules, build_text_run, is_inline_node_interactive,
    push_run_font_settings,
};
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
            Some(env) => responsive_inherited_text(store, pid, parent_text, interaction, env),
            None => {
                let mut s = resolve_inherited_text(store, pid, parent_text);
                apply_root_interaction_state_rules(store, pid, interaction, &mut s);
                s
            }
        };
        // Inline runs resolve `@container` against the paragraph root's nearest container.
        let run_scope = responsive.map(|env| (env.container_scope_of)(pid));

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
        // keeping the suffix's trailing space (`pre`), never text-transformed (CSS markers ignore
        // `text-transform`).
        let marker = is_list_marker(store, pid);
        if marker {
            root_style.white_space = WhiteSpace::Pre;
            root_style.text_transform = TextTransform::None;
            if let Some(color) = root_style.list.color {
                root_style.color = color;
            }
        }
        let children = store.children(pid);
        let single_run_fast =
            !marker && children.is_empty() && root_style.text_transform == TextTransform::None;
        self.scratch_font_settings.clear();
        let mut var_hasher = Xxh64Hasher::new(0x5041_5241_4656_4152);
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
                let fonts = push_run_font_settings(
                    store,
                    &root_style,
                    &mut self.scratch_font_settings,
                    &mut var_hasher,
                );
                let run = build_text_run(
                    store,
                    0,
                    tc_span.len(),
                    pid,
                    &root_style,
                    Rgba::TRANSPARENT,
                    false,
                    root_hidden_inline,
                    fonts,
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
                        self.write_marker_text(store, pid, &root_style.list, |n| root_cascade.effective_box(store, n).is_none());
                    } else {
                        root_style
                            .text_transform
                            .write_transformed(own_text, &mut self.scratch_text);
                    }
                    let len = (self.scratch_text.len() as u32).saturating_sub(off);
                    if len > 0 {
                        let fonts = push_run_font_settings(
                            store,
                            &root_style,
                            &mut self.scratch_font_settings,
                            &mut var_hasher,
                        );
                        let run = build_text_run(
                            store,
                            off,
                            len,
                            pid,
                            &root_style,
                            Rgba::TRANSPARENT,
                            false,
                            root_hidden_inline,
                            fonts,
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
            let mut any_placeholder = false;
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
                // Inline-level embedded widget boxes (`Display::InlineBlock | InlineFlex`, kept
                // `!INLINE` by `NodeStore`'s `InlineBoxRule`) emit a U+FFFC placeholder run in
                // document order without flattening their internal box subtree into runs.
                if !store.is_inline(nid) {
                    if !frame.display_none {
                        let mut widget_hidden = store
                            .try_row::<Visual>(nid)
                            .map_or(frame.hidden, |v| v.visibility().resolve(frame.hidden));
                        let mut widget_va = store
                            .try_row::<nativeview_tables::tables::Typography>(nid)
                            .filter(|t| t.is_vertical_align_explicit())
                            .map_or(
                                nativeview_tables::tables::VerticalAlign::Baseline,
                                |t| t.vertical_align(),
                            );
                        let effective = cascade.fold_box(store, nid, |_, pv| {
                            if let Some(vis) = pv.get_prop(Visual::VISIBILITY) {
                                widget_hidden = vis.resolve(frame.hidden);
                            }
                            if let Some(va) = pv.get_prop(nativeview_tables::tables::Typography::VERTICAL_ALIGN) {
                                widget_va = va;
                            }
                        });
                        if !effective.is_none() {
                            let off = self.scratch_text.len() as u32;
                            self.scratch_text.extend_from_slice("\u{FFFC}".as_bytes());
                            let len = (self.scratch_text.len() as u32).saturating_sub(off);
                            let mut run_flags = TextRunFlags::PLACEHOLDER;
                            if frame.is_interactive || is_inline_node_interactive(store, nid) {
                                run_flags |= TextRunFlags::INTERACTIVE;
                                any_interactive = true;
                            }
                            if widget_hidden {
                                run_flags |= TextRunFlags::HIDDEN;
                            }
                            self.scratch_runs.push(NvTextRun {
                                text_off: ArenaOffset(off),
                                text_len: ByteLen(len),
                                node_id: nid,
                                color: 0,
                                background: 0,
                                font_size: 0.0,
                                letter_spacing: 0.0,
                                line_height: 0.0,
                                font_family_off: ArenaOffset(0),
                                font_family_len: ByteLen(0),
                                font_weight: 400,
                                line_height_unit: widget_va as u8,
                                font_style: 0,
                                text_decoration: 0,
                                run_flags,
                                text_decoration_style: 0,
                                _reserved: 0,
                                font_variations: 0,
                                font_var_off: 0,
                                font_var_len: 0,
                                font_features: 0,
                                font_feat_off: 0,
                                font_feat_len: 0,
                                baseline_shift: 0.0,
                                font_family: 0,
                            });
                            any_placeholder = true;
                        }
                    }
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
                let palette = store.resolve_node_palette(nid).map(|p| &p.colors);
                let effective = cascade.fold_box(store, nid, |_, pv| {
                    apply_patch_to_resolved_text_style(store, nid, pv, &mut frame.style);
                    if let Some(bg) = pv.get_prop_with_palette(Visual::BACKGROUND, palette) {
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
                        let fonts = push_run_font_settings(
                            store,
                            &frame.style,
                            &mut self.scratch_font_settings,
                            &mut var_hasher,
                        );
                        let run = build_text_run(
                            store,
                            off,
                            len,
                            nid,
                            &frame.style,
                            frame.background,
                            frame.is_interactive,
                            frame.hidden,
                            fonts,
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
            if any_placeholder {
                flags |= NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS | NV_PARAGRAPH_FLAG_MULTI_STYLE;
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
            full_text_off: ArenaOffset(span_text_off),
            full_text_len: ByteLen(span_text_len),
            run_off: ParagraphRunIndex::ZERO,
            run_len: ParagraphRunCount(self.scratch_runs.len() as u32),
            max_lines: root_style.max_lines,
            text_align: root_style.text_align as u8,
            white_space: root_style.white_space as u8,
            word_break: root_style.word_break as u8,
            overflow_wrap: root_style.overflow_wrap as u8,
            base_direction,
            flags: para_flags,
            text_wrap: root_style.text_wrap as u8,
            _reserved: 0,
        };

        let overflow = root_style.text_overflow;
        let overflow_tok = store.text_res(overflow.token);
        let overflow_tok_hash = if overflow_tok.is_empty() {
            0
        } else {
            nativeview_abi::xxh64(overflow_tok.as_bytes(), 0)
        };
        let (new_layout_hash, new_paint_hash) = compute_paragraph_hashes(
            &new_span,
            text_bytes,
            nativeview_store::words_as_le_bytes(store.resources().word_slab()),
            &self.scratch_runs,
            var_hasher.digest(),
            overflow_tok_hash ^ overflow.mode as u64,
        );

        let pidx = pid.index();
        let existing = self.paragraph_slot(pid);
        if let Some(slot) = existing {
            let su = slot as usize;
            // Compiling rewrites the full text; the overflow pass re-applies any cut after layout.
            self.restore_display(su);
            self.meta[su].overflow = overflow;
            let old_meta = self.meta[su];
            let layout_changed = old_meta.base_layout_hash != new_layout_hash;
            let paint_changed = old_meta.base_paint_hash != new_paint_hash;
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
                    self.spans[su].set_text(new_span.text_off, new_span.text_len);
                    mutated = true;
                }
                let existing_runs = self.runs.get(old_meta.run_span);
                let run_offsets_moved = existing_runs.len() != self.scratch_runs.len()
                    || existing_runs.iter().zip(&self.scratch_runs).any(|(old_r, new_r)| {
                        old_r.font_family != new_r.font_family
                            || old_r.font_family_off != new_r.font_family_off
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
                // touching `self.text`, `self.font_settings`, or `layout_hash` (0 allocs).
                if use_store_slab {
                    self.spans[su].set_text(new_span.text_off, new_span.text_len);
                }
                self.spans[su].text_align = new_span.text_align;
                self.spans[su].flags = new_span.flags;
                for (dst, src) in self.runs.get_mut(old_meta.run_span).iter_mut().zip(&self.scratch_runs) {
                    dst.node_id = src.node_id;
                    dst.color = src.color;
                    dst.background = src.background;
                    dst.text_decoration = src.text_decoration;
                    dst.text_decoration_style = src.text_decoration_style;
                    dst.run_flags = src.run_flags;
                    dst.font_family = src.font_family;
                    dst.font_family_off = src.font_family_off;
                    dst.font_family_len = src.font_family_len;
                    dst.baseline_shift = src.baseline_shift;
                }
                self.meta[su].base_paint_hash = new_paint_hash;
                self.meta[su].paint_hash = if (new_span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) != 0 {
                    let mut ph = Xxh64Hasher::new(new_paint_hash);
                    for r in self.runs.get(old_meta.run_span) {
                        if r.run_flags.contains(TextRunFlags::PLACEHOLDER) {
                            ph.update_u32(r.node_id.raw());
                            ph.update_u32(r.font_size.to_bits());
                            ph.update_u32(r.line_height.to_bits());
                        }
                    }
                    ph.digest()
                } else {
                    new_paint_hash
                };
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
                .font_settings
                .replace(old_meta.settings_span, &self.scratch_font_settings);
            if !use_store_slab {
                new_span.set_text(ArenaOffset(new_text_span.off()), ByteLen(new_text_span.len()));
            }
            new_span.run_off = ParagraphRunIndex(new_run_span.off());
            new_span.run_len = ParagraphRunCount(new_run_span.len());
            self.spans[su] = new_span;
            self.meta[su] = ParagraphMeta {
                run_span: new_run_span,
                text_span: new_text_span,
                settings_span: new_var_span,
                base_layout_hash: new_layout_hash,
                base_paint_hash: new_paint_hash,
                layout_hash: new_layout_hash,
                paint_hash: new_paint_hash,
                base_style: parent_text,
                base_rtl: parent_rtl,
                overflow,
                cut: old_meta.cut,
                display: None,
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
                .font_settings
                .replace(Span::EMPTY, &self.scratch_font_settings);
            if !use_store_slab {
                new_span.set_text(ArenaOffset(new_text_span.off()), ByteLen(new_text_span.len()));
            }
            new_span.run_off = ParagraphRunIndex(new_run_span.off());
            new_span.run_len = ParagraphRunCount(new_run_span.len());
            let slot = self.spans.len() as u32;
            self.node_to_para[pidx] = slot;
            self.spans.push(new_span);
            self.meta.push(ParagraphMeta {
                run_span: new_run_span,
                text_span: new_text_span,
                settings_span: new_var_span,
                base_layout_hash: new_layout_hash,
                base_paint_hash: new_paint_hash,
                layout_hash: new_layout_hash,
                paint_hash: new_paint_hash,
                base_style: parent_text,
                base_rtl: parent_rtl,
                overflow,
                cut: Default::default(),
                display: None,
            });
            self.bump_content_epoch();
            (true, true)
        }
    }
}
