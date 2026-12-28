//! Build-vs-current [`LiveTemplate`] structural differ for [`crate::live_edits`].
//!
//! Shares the exact Slice 4A/4B template classification (`walk_template_block`) and anchor
//! contract (`block.children.first().map_or(block.span.start, |c| c.span().start)`).

mod compile;
mod emit;
mod matching;
mod signatures;

use std::collections::{BTreeSet, HashSet};

use nativeview_style_live::{Code, LiveTemplate};
use nativeview_view_syntax::{ByteSpan, ViewBlock, ViewNode, walk_template_block};

use crate::change::display_position;
use crate::live::{
    LiveEdit, NeedsBuild, Slot, TokenDiffErr, diff_token_range, same_element_id_order,
};
use crate::source::Source;

use super::identity::ElementMap;
use emit::{TemplateBuilder, same_ordered_children};
use matching::{index_built_block, index_now_block, match_block_items};

/// Context shared across recursive `ViewBlock` comparisons in one `live_edits` pass.
pub(crate) struct DiffContext<'a> {
    pub(crate) built: &'a Source<'a>,
    pub(crate) now: &'a Source<'a>,
    pub(crate) built_slots: &'a [Slot],
    pub(crate) now_slots: &'a [Slot],
    pub(crate) built_map: &'a ElementMap,
    pub(crate) now_map: &'a ElementMap,
    pub(crate) built_views: &'a [(ByteSpan, ViewBlock)],
    pub(crate) now_views: &'a [(ByteSpan, ViewBlock)],
    pub(crate) edits: Vec<LiveEdit>,
    pub(crate) new_component_names: BTreeSet<String>,
    pub(crate) new_component_tag_spans: Vec<ByteSpan>,
}

pub(super) enum StructDiffErr {
    /// Specific structural refusal (duplicate slot, Opus F8 violation, non-literal prop, etc.).
    Explicit(NeedsBuild),
    /// Non-structural token edit inside an existing slot/component: prefer token-diff error.
    Fallback,
}

impl DiffContext<'_> {
    /// Diffs a paired `(built_block, now_block)`:
    /// 1. Tries value-only fast path first (zero structural remount when structure is identical).
    /// 2. Falls back to `walk_template_block` + structural matching + `Code::Template` emission.
    /// 3. Emits interior `Code::Style`/`Value`/`Text` edits at BUILT `(line, col)` coordinates and
    ///    recurses into nested `ViewBlock`s (`if`/`match`/`for` arms, component `{ ... }` children).
    pub(crate) fn diff_view_block(
        &mut self,
        built_block: &ViewBlock,
        now_block: &ViewBlock,
        is_top_level_view: bool,
    ) -> Result<(), NeedsBuild> {
        let saved_len = self.edits.len();
        let token_err = if same_element_id_order(
            self.built_map,
            self.now_map,
            built_block.span,
            now_block.span,
        ) {
            match diff_token_range(
                self.built,
                built_block.span,
                self.now,
                now_block.span,
                self.built_slots,
                self.now_slots,
                &mut self.edits,
            ) {
                Ok(()) => return Ok(()),
                Err(TokenDiffErr::SlotValue(err)) => {
                    self.edits.truncate(saved_len);
                    return Err(err);
                }
                Err(TokenDiffErr::TokenMismatch(tok_err)) => {
                    self.edits.truncate(saved_len);
                    Some(tok_err)
                }
            }
        } else {
            None
        };

        match self.diff_view_block_structural(built_block, now_block, is_top_level_view) {
            Ok(()) => Ok(()),
            Err(StructDiffErr::Explicit(e)) => Err(e),
            Err(StructDiffErr::Fallback) => {
                if let Some(tok_err) = token_err {
                    Err(tok_err)
                } else {
                    // Fall back to token-diff message for clear diagnostic when structural diff
                    // rejected a non-structural token change.
                    let mut scratch = Vec::new();
                    match diff_token_range(
                        self.built,
                        built_block.span,
                        self.now,
                        now_block.span,
                        self.built_slots,
                        self.now_slots,
                        &mut scratch,
                    ) {
                        Err(TokenDiffErr::TokenMismatch(e) | TokenDiffErr::SlotValue(e)) => Err(e),
                        Ok(()) => Err(NeedsBuild::new("structural edit needs a build")),
                    }
                }
            }
        }
    }

    pub(super) fn diff_slot_range_with_nested_views(
        &mut self,
        built_span: ByteSpan,
        now_span: ByteSpan,
    ) -> Result<(), StructDiffErr> {
        let b_nested = nested_views_in(self.built_views, built_span);
        let n_nested = nested_views_in(self.now_views, now_span);
        if b_nested.is_empty() && n_nested.is_empty() {
            return diff_token_range(
                self.built,
                built_span,
                self.now,
                now_span,
                self.built_slots,
                self.now_slots,
                &mut self.edits,
            )
            .map_err(|e| match e {
                TokenDiffErr::SlotValue(err) => StructDiffErr::Explicit(err),
                TokenDiffErr::TokenMismatch(_) => StructDiffErr::Fallback,
            });
        }
        if b_nested.len() != n_nested.len() {
            return Err(StructDiffErr::Fallback);
        }
        let mut b_cur = built_span.start;
        let mut n_cur = now_span.start;
        for (&bi, &ni) in b_nested.iter().zip(&n_nested) {
            let (b_vspan, ref b_vblock) = self.built_views[bi];
            let (n_vspan, ref n_vblock) = self.now_views[ni];
            diff_token_range(
                self.built,
                ByteSpan::new(b_cur, b_vspan.start),
                self.now,
                ByteSpan::new(n_cur, n_vspan.start),
                self.built_slots,
                self.now_slots,
                &mut self.edits,
            )
            .map_err(|e| match e {
                TokenDiffErr::SlotValue(err) => StructDiffErr::Explicit(err),
                TokenDiffErr::TokenMismatch(_) => StructDiffErr::Fallback,
            })?;
            let b_clone = b_vblock.clone();
            let n_clone = n_vblock.clone();
            self.diff_view_block(&b_clone, &n_clone, true)
                .map_err(StructDiffErr::Explicit)?;
            b_cur = b_vspan.end;
            n_cur = n_vspan.end;
        }
        diff_token_range(
            self.built,
            ByteSpan::new(b_cur, built_span.end),
            self.now,
            ByteSpan::new(n_cur, now_span.end),
            self.built_slots,
            self.now_slots,
            &mut self.edits,
        )
        .map_err(|e| match e {
            TokenDiffErr::SlotValue(err) => StructDiffErr::Explicit(err),
            TokenDiffErr::TokenMismatch(_) => StructDiffErr::Fallback,
        })
    }

    fn diff_view_block_structural(
        &mut self,
        built_block: &ViewBlock,
        now_block: &ViewBlock,
        is_top_level_view: bool,
    ) -> Result<(), StructDiffErr> {
        // Slice 4B mounts zero `LiveTemplateInstance`s for empty `ViewBlock`s and for single
        // unattributed top-level `view! { {expr} }` expressions; structural edits there require a
        // rebuild.
        if built_block.children.is_empty() {
            return Err(StructDiffErr::Explicit(NeedsBuild::new(
                "empty view block cannot be patched live",
            )));
        }
        if is_top_level_view
            && matches!(built_block.children.as_slice(), [ViewNode::Expr(e)] if e.attrs.is_empty())
        {
            return Err(StructDiffErr::Explicit(NeedsBuild::new(
                "single-expression view! has no live template",
            )));
        }

        let plan = walk_template_block(built_block, &self.built.lex)
            .map_err(|e| StructDiffErr::Explicit(NeedsBuild::new(e.to_string())))?;

        let built_items = index_built_block(
            self.built,
            self.built_slots,
            self.built_map,
            built_block,
            &plan,
        );
        let now_items = index_now_block(self.now, self.now_slots, self.now_map, now_block);

        let now_to_built = match_block_items(
            &self.built.lex,
            self.now,
            self.now_slots,
            self.built_map,
            self.now_map,
            &built_items,
            &now_items,
        )
        .map_err(StructDiffErr::Explicit)?;

        let saved_start = self.edits.len();
        let mut builder = TemplateBuilder {
            ctx: self,
            built_items: &built_items,
            now_items: &now_items,
            now_to_built: &now_to_built,
            tpl: LiveTemplate {
                built_hash: plan.built_hash,
                ops: Vec::new(),
                styles: Vec::new(),
                props: Vec::new(),
                texts: Vec::new(),
            },
            used_slots: HashSet::new(),
            used_keeps: HashSet::new(),
            block_changed: false,
            local_new_comp_names: BTreeSet::new(),
            local_new_comp_spans: Vec::new(),
        };

        let root_now: Vec<usize> = (0..now_items.len())
            .filter(|&i| now_items[i].parent.is_none())
            .collect();
        let root_built: Vec<usize> = (0..built_items.len())
            .filter(|&i| built_items[i].parent.is_none())
            .collect();
        if !same_ordered_children(&root_built, &root_now, &now_to_built) {
            builder.block_changed = true;
        }

        if let Err(err) = builder.emit_children(&root_now, false) {
            builder.ctx.edits.truncate(saved_start);
            return Err(err);
        }

        let block_changed = builder.block_changed;
        let tpl = builder.tpl;
        let new_names = builder.local_new_comp_names;
        let new_spans = builder.local_new_comp_spans;

        if block_changed {
            tpl.check_against_built(plan.built_hash, plan.slot_count, plan.static_count)
                .map_err(|e| {
                    self.edits.truncate(saved_start);
                    StructDiffErr::Explicit(NeedsBuild::new(e.to_string()))
                })?;

            let anchor_offset = built_block
                .children
                .first()
                .map_or(built_block.span.start, |c| c.span().start);
            let (line, column) = display_position(self.built.src(), anchor_offset);
            self.edits.insert(
                saved_start,
                LiveEdit {
                    line,
                    column,
                    code: Code::Template(tpl),
                },
            );
            self.new_component_names.extend(new_names);
            self.new_component_tag_spans.extend(new_spans);
        }
        Ok(())
    }
}

fn nested_views_in(views: &[(ByteSpan, ViewBlock)], span: ByteSpan) -> Vec<usize> {
    let mut out = Vec::new();
    let mut last_end = 0usize;
    for (idx, (vspan, _)) in views.iter().enumerate() {
        if vspan.start >= span.start && vspan.end <= span.end && vspan.start >= last_end {
            out.push(idx);
            last_end = vspan.end;
        }
    }
    out
}
