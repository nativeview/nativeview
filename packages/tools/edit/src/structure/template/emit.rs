//! Emitting `LiveTemplate` ops for matched compiled slots, `OpenSlotNode`s, kept static subtrees,
//! and nested `ViewBlock` recursion.

use std::collections::{BTreeSet, HashSet};

use nativeview_style_live::{LiveTemplate, TemplateOp};
use nativeview_view_syntax::{ByteSpan, Lex, ViewNode};

use crate::change::display_position;
use crate::live::{NeedsBuild, TokenDiffErr, diff_token_range};

use super::matching::{BuiltItem, BuiltRole, NowItem};
use super::signatures::{element_header_end, normalize_range, normalized_node_tokens};
use super::{DiffContext, StructDiffErr};

pub(super) struct TemplateBuilder<'a, 'b> {
    pub(super) ctx: &'b mut DiffContext<'a>,
    pub(super) built_items: &'b [BuiltItem<'b>],
    pub(super) now_items: &'b [NowItem<'b>],
    pub(super) now_to_built: &'b [Option<usize>],
    pub(super) tpl: LiveTemplate,
    pub(super) used_slots: HashSet<u16>,
    pub(super) used_keeps: HashSet<u16>,
    pub(super) block_changed: bool,
    pub(super) local_new_comp_names: BTreeSet<String>,
    pub(super) local_new_comp_spans: Vec<ByteSpan>,
}

impl TemplateBuilder<'_, '_> {
    pub(super) fn emit_children(
        &mut self,
        child_indices: &[usize],
        inside_new_component: bool,
    ) -> Result<(), StructDiffErr> {
        for &ni in child_indices {
            self.emit_item(ni, inside_new_component)?;
        }
        Ok(())
    }

    fn emit_item(&mut self, ni: usize, inside_new_component: bool) -> Result<(), StructDiffErr> {
        let now_item = &self.now_items[ni];
        if let Some(bi) = self.now_to_built[ni] {
            let built_item = &self.built_items[bi];
            match built_item.role {
                BuiltRole::Slot(slot_idx) => {
                    if inside_new_component {
                        return Err(StructDiffErr::Explicit(NeedsBuild::new(
                            "cannot wrap existing compiled slot inside a new component",
                        )));
                    }
                    if !self.used_slots.insert(slot_idx) {
                        return Err(StructDiffErr::Explicit(NeedsBuild::new("slot duplicated")));
                    }
                    self.diff_matched_slot(built_item.node, now_item.node)?;
                    self.tpl.ops.push(TemplateOp::Slot(slot_idx));
                    return Ok(());
                }
                BuiltRole::OpenSlotNode(slot_idx) => {
                    if inside_new_component {
                        return Err(StructDiffErr::Explicit(NeedsBuild::new(
                            "cannot wrap existing compiled slot inside a new component",
                        )));
                    }
                    if !self.used_slots.insert(slot_idx) {
                        return Err(StructDiffErr::Explicit(NeedsBuild::new("slot duplicated")));
                    }
                    let (ViewNode::Element(b_el), ViewNode::Element(n_el)) =
                        (built_item.node, now_item.node)
                    else {
                        return Err(StructDiffErr::Fallback);
                    };
                    if !n_el.attrs.is_empty()
                        || n_el.children.as_ref().map_or(0, |cb| cb.children.len())
                            != now_item.children.len()
                    {
                        return Err(StructDiffErr::Fallback);
                    }
                    let b_hdr = ByteSpan::new(b_el.span.start, element_header_end(b_el));
                    let n_hdr = ByteSpan::new(n_el.span.start, element_header_end(n_el));
                    self.ctx.diff_slot_range_with_nested_views(b_hdr, n_hdr)?;

                    if !same_ordered_children(
                        &built_item.children,
                        &now_item.children,
                        self.now_to_built,
                    ) {
                        self.block_changed = true;
                    }
                    self.tpl.ops.push(TemplateOp::OpenSlotNode(slot_idx));
                    self.emit_children(&now_item.children, false)?;
                    self.tpl.ops.push(TemplateOp::CloseNode);
                    return Ok(());
                }
                BuiltRole::StaticLeaf(static_idx) | BuiltRole::StaticText(static_idx) => {
                    if inside_new_component {
                        self.block_changed = true;
                        return self.emit_new_view_node(now_item.node, true);
                    }
                    let saved = self.ctx.edits.len();
                    match diff_token_range(
                        self.ctx.built,
                        built_item.node.span(),
                        self.ctx.now,
                        now_item.node.span(),
                        self.ctx.built_slots,
                        self.ctx.now_slots,
                        &mut self.ctx.edits,
                    ) {
                        Ok(()) => {
                            if !self.used_keeps.insert(static_idx) {
                                return Err(StructDiffErr::Explicit(NeedsBuild::new(
                                    "slot duplicated",
                                )));
                            }
                            self.tpl.ops.push(TemplateOp::Keep(static_idx));
                            return Ok(());
                        }
                        Err(TokenDiffErr::SlotValue(err)) => {
                            self.ctx.edits.truncate(saved);
                            return Err(StructDiffErr::Explicit(err));
                        }
                        Err(TokenDiffErr::TokenMismatch(_)) => {
                            self.ctx.edits.truncate(saved);
                            self.block_changed = true;
                            return self.emit_new_view_node(now_item.node, false);
                        }
                    }
                }
                BuiltRole::StaticContainer(static_idx) => {
                    let (ViewNode::Element(b_el), ViewNode::Element(n_el)) =
                        (built_item.node, now_item.node)
                    else {
                        return Err(StructDiffErr::Fallback);
                    };
                    if !n_el.attrs.is_empty()
                        || n_el.children.as_ref().map_or(0, |cb| cb.children.len())
                            != now_item.children.len()
                    {
                        return Err(StructDiffErr::Fallback);
                    }
                    if !inside_new_component
                        && !built_item.has_slot_descendant
                        && self.is_subtree_structurally_identical(bi, ni)
                    {
                        let saved = self.ctx.edits.len();
                        match diff_token_range(
                            self.ctx.built,
                            built_item.node.span(),
                            self.ctx.now,
                            now_item.node.span(),
                            self.ctx.built_slots,
                            self.ctx.now_slots,
                            &mut self.ctx.edits,
                        ) {
                            Ok(()) => {
                                if !self.used_keeps.insert(static_idx) {
                                    return Err(StructDiffErr::Explicit(NeedsBuild::new(
                                        "slot duplicated",
                                    )));
                                }
                                self.mark_descendant_keeps(bi);
                                self.tpl.ops.push(TemplateOp::Keep(static_idx));
                                return Ok(());
                            }
                            Err(TokenDiffErr::SlotValue(err)) => {
                                self.ctx.edits.truncate(saved);
                                return Err(StructDiffErr::Explicit(err));
                            }
                            Err(TokenDiffErr::TokenMismatch(_)) => {
                                self.ctx.edits.truncate(saved);
                            }
                        }
                    }

                    if !same_ordered_children(
                        &built_item.children,
                        &now_item.children,
                        self.now_to_built,
                    ) {
                        self.block_changed = true;
                    }
                    let b_hdr = ByteSpan::new(b_el.span.start, element_header_end(b_el));
                    let n_hdr = ByteSpan::new(n_el.span.start, element_header_end(n_el));
                    if normalize_range(&self.ctx.built.lex, b_hdr)
                        != normalize_range(&self.ctx.now.lex, n_hdr)
                    {
                        self.block_changed = true;
                    }

                    // Synthetic `OpenNode`/`Leaf` compiles all current `n_el` styles & props
                    // directly — never emit phantom `Code::Style`/`Value` edits for the parked
                    // built static container header.
                    let (style, props_start, props_len) =
                        self.compile_primitive_args(n_el, true)?;
                    let (line, col) = display_position(self.ctx.now.src(), n_el.tag_span.start);
                    let is_group =
                        super::compile::slice_has_is_group(&self.tpl.props, props_start, props_len);
                    if now_item.children.is_empty() && !is_group {
                        self.block_changed = true;
                        self.tpl.ops.push(TemplateOp::Leaf {
                            style,
                            props_start,
                            props_len,
                            line,
                            col,
                        });
                    } else {
                        if now_item.children.is_empty() {
                            self.block_changed = true;
                        }
                        self.tpl.ops.push(TemplateOp::OpenNode {
                            style,
                            props_start,
                            props_len,
                            line,
                            col,
                        });
                        self.emit_children(&now_item.children, inside_new_component)?;
                        self.tpl.ops.push(TemplateOp::CloseNode);
                    }
                    return Ok(());
                }
            }
        }

        self.block_changed = true;
        self.emit_unmatched_item(ni, inside_new_component)
    }

    fn emit_unmatched_item(
        &mut self,
        ni: usize,
        inside_new_component: bool,
    ) -> Result<(), StructDiffErr> {
        let now_item = &self.now_items[ni];
        let matches_existing_slot = self.built_items.iter().any(|b| {
            b.role.is_compiled_slot()
                && b.kind == now_item.kind
                && b.tag == now_item.tag
                && b.norm_tokens == now_item.norm_tokens
        });

        match self.emit_new_view_node_indexed(ni, inside_new_component) {
            Ok(()) => Ok(()),
            Err(err) => {
                if matches_existing_slot {
                    Err(StructDiffErr::Explicit(NeedsBuild::new("slot duplicated")))
                } else {
                    Err(err)
                }
            }
        }
    }

    fn emit_new_view_node_indexed(
        &mut self,
        ni: usize,
        inside_new_component: bool,
    ) -> Result<(), StructDiffErr> {
        let now_item = &self.now_items[ni];
        if let ViewNode::Element(el) = now_item.node
            && el.is_primitive()
            && el.tag_name() == "Node"
            && el.attrs.is_empty()
            && !el.args.iter().flatten().any(|a| !a.attrs().is_empty())
            && !el
                .children
                .as_ref()
                .is_some_and(|cb| cb.children.iter().any(|c| !c.attrs().is_empty()))
            && !now_item.children.is_empty()
        {
            let (style, props_start, props_len) = self.compile_primitive_args(el, true)?;
            let (line, col) = display_position(self.ctx.now.src(), el.tag_span.start);
            self.tpl.ops.push(TemplateOp::OpenNode {
                style,
                props_start,
                props_len,
                line,
                col,
            });
            self.emit_children(&now_item.children, inside_new_component)?;
            self.tpl.ops.push(TemplateOp::CloseNode);
            return Ok(());
        }
        self.emit_new_view_node(now_item.node, inside_new_component)
    }

    fn diff_matched_slot(
        &mut self,
        built_node: &ViewNode,
        now_node: &ViewNode,
    ) -> Result<(), StructDiffErr> {
        if !same_attr_tokens(
            &self.ctx.built.lex,
            built_node.attrs(),
            &self.ctx.now.lex,
            now_node.attrs(),
        ) {
            return Err(StructDiffErr::Fallback);
        }
        match (built_node, now_node) {
            (ViewNode::If(b_if), ViewNode::If(n_if)) => {
                if b_if.branches.len() != n_if.branches.len()
                    || b_if.else_branch.is_some() != n_if.else_branch.is_some()
                    || normalized_node_tokens(&self.ctx.built.lex, built_node)
                        != normalized_node_tokens(&self.ctx.now.lex, now_node)
                {
                    return Err(StructDiffErr::Fallback);
                }
                for (bb, nb) in b_if.branches.iter().zip(&n_if.branches) {
                    self.ctx
                        .diff_view_block(&bb.body, &nb.body, false)
                        .map_err(StructDiffErr::Explicit)?;
                }
                if let (Some(be), Some(ne)) = (&b_if.else_branch, &n_if.else_branch) {
                    self.ctx
                        .diff_view_block(be, ne, false)
                        .map_err(StructDiffErr::Explicit)?;
                }
                Ok(())
            }
            (ViewNode::Match(b_m), ViewNode::Match(n_m)) => {
                if b_m.arms.len() != n_m.arms.len()
                    || normalize_range(&self.ctx.built.lex, b_m.scrutinee.span)
                        != normalize_range(&self.ctx.now.lex, n_m.scrutinee.span)
                {
                    return Err(StructDiffErr::Fallback);
                }
                for (ba, na) in b_m.arms.iter().zip(&n_m.arms) {
                    if !same_attr_tokens(
                        &self.ctx.built.lex,
                        &ba.attrs,
                        &self.ctx.now.lex,
                        &na.attrs,
                    ) || normalize_range(&self.ctx.built.lex, ba.pat.span)
                        != normalize_range(&self.ctx.now.lex, na.pat.span)
                        || ba
                            .guard
                            .as_ref()
                            .map(|g| normalize_range(&self.ctx.built.lex, g.span))
                            != na
                                .guard
                                .as_ref()
                                .map(|g| normalize_range(&self.ctx.now.lex, g.span))
                    {
                        return Err(StructDiffErr::Fallback);
                    }
                    self.ctx
                        .diff_view_block(&ba.body, &na.body, false)
                        .map_err(StructDiffErr::Explicit)?;
                }
                Ok(())
            }
            (ViewNode::For(b_f), ViewNode::For(n_f)) => {
                if normalized_node_tokens(&self.ctx.built.lex, built_node)
                    != normalized_node_tokens(&self.ctx.now.lex, now_node)
                {
                    return Err(StructDiffErr::Fallback);
                }
                self.ctx
                    .diff_view_block(&b_f.body, &n_f.body, false)
                    .map_err(StructDiffErr::Explicit)
            }
            (ViewNode::Element(b_el), ViewNode::Element(n_el)) if !b_el.is_primitive() => {
                if b_el.path_segments != n_el.path_segments
                    || b_el.leading_colon != n_el.leading_colon
                    || b_el
                        .generics
                        .as_ref()
                        .map(|g| normalize_range(&self.ctx.built.lex, g.span))
                        != n_el
                            .generics
                            .as_ref()
                            .map(|g| normalize_range(&self.ctx.now.lex, g.span))
                    || b_el.children.is_some() != n_el.children.is_some()
                {
                    return Err(StructDiffErr::Fallback);
                }
                let b_hdr = ByteSpan::new(b_el.span.start, element_header_end(b_el));
                let n_hdr = ByteSpan::new(n_el.span.start, element_header_end(n_el));
                self.ctx.diff_slot_range_with_nested_views(b_hdr, n_hdr)?;
                if let (Some(bc), Some(nc)) = (&b_el.children, &n_el.children) {
                    self.ctx
                        .diff_view_block(bc, nc, false)
                        .map_err(StructDiffErr::Explicit)?;
                }
                Ok(())
            }
            _ => self
                .ctx
                .diff_slot_range_with_nested_views(built_node.span(), now_node.span()),
        }
    }

    fn is_subtree_structurally_identical(&self, bi: usize, ni: usize) -> bool {
        let b = &self.built_items[bi];
        let n = &self.now_items[ni];
        if b.children.len() != n.children.len() {
            return false;
        }
        for (&bc, &nc) in b.children.iter().zip(&n.children) {
            if self.now_to_built[nc] != Some(bc) || !self.is_subtree_structurally_identical(bc, nc)
            {
                return false;
            }
        }
        true
    }

    fn mark_descendant_keeps(&mut self, bi: usize) {
        for &bc in &self.built_items[bi].children {
            if let Some(si) = self.built_items[bc].role.static_idx() {
                self.used_keeps.insert(si);
            }
            self.mark_descendant_keeps(bc);
        }
    }
}

pub(super) fn same_ordered_children(
    built_kids: &[usize],
    now_kids: &[usize],
    now_to_built: &[Option<usize>],
) -> bool {
    built_kids.len() == now_kids.len()
        && built_kids
            .iter()
            .zip(now_kids)
            .all(|(&bk, &nk)| now_to_built[nk] == Some(bk))
}

fn same_attr_tokens(
    b_lex: &Lex<'_>,
    b_attrs: &[ByteSpan],
    n_lex: &Lex<'_>,
    n_attrs: &[ByteSpan],
) -> bool {
    b_attrs.len() == n_attrs.len()
        && b_attrs
            .iter()
            .zip(n_attrs)
            .all(|(&ba, &na)| normalize_range(b_lex, ba) == normalize_range(n_lex, na))
}
