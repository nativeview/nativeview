//! Template-tree node indexing, multi-pass structural matching (`ElementId` + value-erased
//! signatures + child-overlap container resolution), and Opus F8 cross-block/component slot guards.

use std::collections::HashMap;

use nativeview_view_syntax::{ByteSpan, Lex, PlanOp, TemplatePlan, ViewBlock, ViewNode};

use crate::live::{NeedsBuild, Slot};
use crate::source::Source;

use super::super::identity::{ElementId, ElementMap};
use super::super::tree::ViewNodeKind;
use super::signatures::{
    node_meta, normalized_node_tokens, span_was_compiled_slot, value_erased_signature,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BuiltRole {
    StaticContainer(u16),
    StaticLeaf(u16),
    StaticText(u16),
    OpenSlotNode(u16),
    Slot(u16),
}

impl BuiltRole {
    #[inline]
    pub(super) fn is_compiled_slot(self) -> bool {
        matches!(self, Self::Slot(_) | Self::OpenSlotNode(_))
    }

    #[inline]
    pub(super) fn static_idx(self) -> Option<u16> {
        match self {
            Self::StaticContainer(i) | Self::StaticLeaf(i) | Self::StaticText(i) => Some(i),
            Self::OpenSlotNode(_) | Self::Slot(_) => None,
        }
    }
}

pub(super) struct BuiltItem<'a> {
    pub(super) node: &'a ViewNode,
    pub(super) role: BuiltRole,
    pub(super) parent: Option<usize>,
    pub(super) children: Vec<usize>,
    pub(super) element_id: Option<ElementId>,
    pub(super) kind: ViewNodeKind,
    pub(super) tag: Option<String>,
    pub(super) test_id: Option<String>,
    pub(super) static_text: Option<String>,
    pub(super) norm_tokens: String,
    pub(super) value_erased: String,
    pub(super) has_slot_descendant: bool,
}

pub(super) struct NowItem<'a> {
    pub(super) node: &'a ViewNode,
    pub(super) parent: Option<usize>,
    pub(super) children: Vec<usize>,
    pub(super) element_id: Option<ElementId>,
    pub(super) kind: ViewNodeKind,
    pub(super) tag: Option<String>,
    pub(super) test_id: Option<String>,
    pub(super) static_text: Option<String>,
    pub(super) norm_tokens: String,
    pub(super) value_erased: String,
}

pub(super) fn index_built_block<'a>(
    source: &Source<'_>,
    slots: &[Slot],
    map: &ElementMap,
    block: &'a ViewBlock,
    plan: &TemplatePlan,
) -> Vec<BuiltItem<'a>> {
    let mut role_by_span: HashMap<ByteSpan, BuiltRole> = HashMap::new();
    for op in &plan.ops {
        match *op {
            PlanOp::OpenNode {
                static_idx, span, ..
            } => {
                role_by_span.insert(span, BuiltRole::StaticContainer(static_idx));
            }
            PlanOp::OpenSlotNode { slot_idx, span, .. } => {
                role_by_span.insert(span, BuiltRole::OpenSlotNode(slot_idx));
            }
            PlanOp::Leaf {
                static_idx, span, ..
            } => {
                role_by_span.insert(span, BuiltRole::StaticLeaf(static_idx));
            }
            PlanOp::Text {
                static_idx, span, ..
            } => {
                role_by_span.insert(span, BuiltRole::StaticText(static_idx));
            }
            PlanOp::Slot { slot_idx, span } => {
                role_by_span.insert(span, BuiltRole::Slot(slot_idx));
            }
            PlanOp::CloseNode => {}
        }
    }
    let mut out = Vec::new();
    for child in &block.children {
        push_built_node(source, slots, map, &role_by_span, None, child, &mut out);
    }
    for i in (0..out.len()).rev() {
        let has_slot = out[i].role.is_compiled_slot()
            || out[i].children.iter().any(|&c| out[c].has_slot_descendant);
        out[i].has_slot_descendant = has_slot;
    }
    out
}

fn push_built_node<'a>(
    source: &Source<'_>,
    slots: &[Slot],
    map: &ElementMap,
    role_by_span: &HashMap<ByteSpan, BuiltRole>,
    parent: Option<usize>,
    node: &'a ViewNode,
    out: &mut Vec<BuiltItem<'a>>,
) -> usize {
    let span = node.span();
    let role = role_by_span
        .get(&span)
        .copied()
        .unwrap_or(BuiltRole::Slot(u16::MAX));
    let (kind, tag, test_id, static_text) = node_meta(map, span, node);
    let idx = out.len();
    out.push(BuiltItem {
        node,
        role,
        parent,
        children: Vec::new(),
        element_id: map.id_by_span(span),
        kind,
        tag,
        test_id,
        static_text,
        norm_tokens: normalized_node_tokens(&source.lex, node),
        value_erased: value_erased_signature(source, slots, node),
        has_slot_descendant: false,
    });
    if matches!(
        role,
        BuiltRole::StaticContainer(_) | BuiltRole::OpenSlotNode(_)
    ) && let ViewNode::Element(el) = node
        && let Some(ref cb) = el.children
    {
        let mut kids = Vec::with_capacity(cb.children.len());
        for c in &cb.children {
            kids.push(push_built_node(
                source,
                slots,
                map,
                role_by_span,
                Some(idx),
                c,
                out,
            ));
        }
        out[idx].children = kids;
    }
    idx
}

pub(super) fn index_now_block<'a>(
    source: &Source<'_>,
    slots: &[Slot],
    map: &ElementMap,
    block: &'a ViewBlock,
) -> Vec<NowItem<'a>> {
    let mut out = Vec::new();
    for child in &block.children {
        push_now_node(source, slots, map, None, child, &mut out);
    }
    out
}

fn push_now_node<'a>(
    source: &Source<'_>,
    slots: &[Slot],
    map: &ElementMap,
    parent: Option<usize>,
    node: &'a ViewNode,
    out: &mut Vec<NowItem<'a>>,
) -> usize {
    let span = node.span();
    let (kind, tag, test_id, static_text) = node_meta(map, span, node);
    let idx = out.len();
    out.push(NowItem {
        node,
        parent,
        children: Vec::new(),
        element_id: map.id_by_span(span),
        kind,
        tag,
        test_id,
        static_text,
        norm_tokens: normalized_node_tokens(&source.lex, node),
        value_erased: value_erased_signature(source, slots, node),
    });
    if let ViewNode::Element(el) = node
        && el.is_primitive()
        && el.tag_name() == "Node"
        && node.attrs().is_empty()
        && !el.args.iter().flatten().any(|a| !a.attrs().is_empty())
        && let Some(ref cb) = el.children
        && !cb.children.iter().any(|c| !c.attrs().is_empty())
    {
        let mut kids = Vec::with_capacity(cb.children.len());
        for c in &cb.children {
            kids.push(push_now_node(source, slots, map, Some(idx), c, out));
        }
        out[idx].children = kids;
    }
    idx
}

pub(super) fn match_block_items(
    built_lex: &Lex<'_>,
    now: &Source<'_>,
    now_slots: &[Slot],
    built_map: &ElementMap,
    now_map: &ElementMap,
    built_items: &[BuiltItem<'_>],
    now_items: &[NowItem<'_>],
) -> Result<Vec<Option<usize>>, NeedsBuild> {
    let built_ids_in_block: HashMap<ElementId, usize> = built_items
        .iter()
        .enumerate()
        .filter_map(|(bi, b)| b.element_id.map(|id| (id, bi)))
        .collect();

    // Pass 0 (Opus F8): forbid moving a compiled slot across different `ViewBlock`s (whether out
    // of a nested arm/component block, into one, or across sibling blocks).
    for n in now_items {
        if let Some(eid) = n.element_id
            && !built_ids_in_block.contains_key(&eid)
            && built_map.span_of(eid).is_some()
            && span_was_compiled_slot(built_lex, built_map, eid)
        {
            return Err(NeedsBuild::new(
                "cannot move compiled slot across different view blocks",
            ));
        }
    }

    let mut now_to_built = vec![None; now_items.len()];
    let mut built_used = vec![false; built_items.len()];

    // Pass 1: exact `ElementId` match within this `ViewBlock`.
    for (ni, n) in now_items.iter().enumerate() {
        if let Some(eid) = n.element_id
            && let Some(&bi) = built_ids_in_block.get(&eid)
            && !built_used[bi]
            && built_items[bi].kind == n.kind
            && built_items[bi].tag == n.tag
        {
            now_to_built[ni] = Some(bi);
            built_used[bi] = true;
        }
    }

    // Pass 2: strictly unique exact normalized tokens.
    match_unique_by(
        built_items,
        now_items,
        &mut now_to_built,
        &mut built_used,
        |b| Some((b.kind, b.tag.as_deref(), b.norm_tokens.as_str())),
        |n| Some((n.kind, n.tag.as_deref(), n.norm_tokens.as_str())),
    );

    // Pass 3a: unique `(kind, tag, test_id, value_erased)`.
    match_unique_by(
        built_items,
        now_items,
        &mut now_to_built,
        &mut built_used,
        |b| {
            b.test_id
                .as_deref()
                .map(|t| (b.kind, b.tag.as_deref(), t, b.value_erased.as_str()))
        },
        |n| {
            n.test_id
                .as_deref()
                .map(|t| (n.kind, n.tag.as_deref(), t, n.value_erased.as_str()))
        },
    );

    // Pass 3b: unique `(kind, tag, static_text, value_erased)`.
    match_unique_by(
        built_items,
        now_items,
        &mut now_to_built,
        &mut built_used,
        |b| {
            b.static_text
                .as_deref()
                .map(|t| (b.kind, b.tag.as_deref(), t, b.value_erased.as_str()))
        },
        |n| {
            n.static_text
                .as_deref()
                .map(|t| (n.kind, n.tag.as_deref(), t, n.value_erased.as_str()))
        },
    );

    // Pass 4: bottom-up container matching via matched-child overlap.
    loop {
        let mut progressed = false;
        for ni in (0..now_items.len()).rev() {
            if now_to_built[ni].is_some() || now_items[ni].children.is_empty() {
                continue;
            }
            let n = &now_items[ni];
            let mut cands: Vec<usize> = Vec::new();
            for &nc in &n.children {
                if let Some(bc) = now_to_built[nc]
                    && let Some(bp) = built_items[bc].parent
                    && !built_used[bp]
                    && built_items[bp].kind == n.kind
                    && built_items[bp].tag == n.tag
                    && built_items[bp].value_erased == n.value_erased
                    && !cands.contains(&bp)
                {
                    cands.push(bp);
                }
            }
            if cands.len() == 1 {
                now_to_built[ni] = Some(cands[0]);
                built_used[cands[0]] = true;
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }

    // Pass 5: strictly unique `(kind, tag, value_erased)`.
    match_unique_by(
        built_items,
        now_items,
        &mut now_to_built,
        &mut built_used,
        |b| Some((b.kind, b.tag.as_deref(), b.value_erased.as_str())),
        |n| Some((n.kind, n.tag.as_deref(), n.value_erased.as_str())),
    );

    // Pass 6: remaining identical-token items (both compiled slots and static siblings) paired
    // 1-to-1 in source order so duplicate static siblings keep `Keep(k)` without spurious remount.
    for (ni, n) in now_items.iter().enumerate() {
        if now_to_built[ni].is_some() {
            continue;
        }
        if let Some(bi) = (0..built_items.len()).find(|&bi| {
            !built_used[bi]
                && built_items[bi].kind == n.kind
                && built_items[bi].tag == n.tag
                && built_items[bi].norm_tokens == n.norm_tokens
        }) {
            now_to_built[ni] = Some(bi);
            built_used[bi] = true;
        }
    }

    // Pass 7 (Opus F8): forbid wrapping any compiled slot inside a new non-primitive component.
    let wrap_ctx = WrapCheckCtx {
        built_ids_in_block: &built_ids_in_block,
        built_items,
        built_used: &built_used,
        built_lex,
        now,
        now_slots,
        built_map,
        now_map,
    };
    for (ni, n) in now_items.iter().enumerate() {
        if now_to_built[ni].is_some() {
            continue;
        }
        if let ViewNode::Element(el) = n.node
            && !el.is_primitive()
            && let Some(ref cb) = el.children
        {
            wrap_ctx.check_block(cb, el.tag_name())?;
        }
    }

    Ok(now_to_built)
}

struct WrapCheckCtx<'a> {
    built_ids_in_block: &'a HashMap<ElementId, usize>,
    built_items: &'a [BuiltItem<'a>],
    built_used: &'a [bool],
    built_lex: &'a Lex<'a>,
    now: &'a Source<'a>,
    now_slots: &'a [Slot],
    built_map: &'a ElementMap,
    now_map: &'a ElementMap,
}

impl WrapCheckCtx<'_> {
    fn check_block(&self, block: &ViewBlock, comp_name: &str) -> Result<(), NeedsBuild> {
        for child in &block.children {
            if let Some(eid) = self.now_map.id_by_span(child.span()) {
                if let Some(&bi) = self.built_ids_in_block.get(&eid)
                    && self.built_items[bi].role.is_compiled_slot()
                {
                    return Err(NeedsBuild::new(format!(
                        "cannot wrap existing compiled slot inside component `{comp_name}`"
                    )));
                }
                if self.built_map.span_of(eid).is_some()
                    && span_was_compiled_slot(self.built_lex, self.built_map, eid)
                {
                    return Err(NeedsBuild::new(format!(
                        "cannot wrap existing compiled slot inside component `{comp_name}`"
                    )));
                }
            }
            // Raw-text `live_edits` fallback: if an unmatched compiled slot from `built` reappears
            // inside the new component (matching by value-erased signature so simultaneous class/
            // prop edits cannot bypass Opus F8), refuse rather than silently dropping the stateful
            // slot and mounting a fresh `NewComponent`.
            let (ckind, ctag, _, _) = node_meta(self.now_map, child.span(), child);
            let child_erased = value_erased_signature(self.now, self.now_slots, child);
            let matches_unmatched_slot = self.built_items.iter().enumerate().any(|(bi, b)| {
                !self.built_used[bi]
                    && b.role.is_compiled_slot()
                    && b.kind == ckind
                    && b.tag == ctag
                    && b.value_erased == child_erased
            });
            if matches_unmatched_slot {
                return Err(NeedsBuild::new(format!(
                    "cannot wrap existing compiled slot inside component `{comp_name}`"
                )));
            }
            match child {
                ViewNode::Element(el) => {
                    if let Some(ref cb) = el.children {
                        self.check_block(cb, comp_name)?;
                    }
                }
                ViewNode::Expr(_) | ViewNode::If(_) | ViewNode::Match(_) | ViewNode::For(_) => {
                    return Err(NeedsBuild::new(format!(
                        "cannot wrap existing compiled slot inside component `{comp_name}`"
                    )));
                }
                ViewNode::TextLit(_) => {}
            }
        }
        Ok(())
    }
}

fn match_unique_by<'a, K: Eq + std::hash::Hash>(
    built_items: &'a [BuiltItem<'a>],
    now_items: &'a [NowItem<'a>],
    now_to_built: &mut [Option<usize>],
    built_used: &mut [bool],
    key_b: impl Fn(&'a BuiltItem<'a>) -> Option<K>,
    key_n: impl Fn(&'a NowItem<'a>) -> Option<K>,
) {
    let mut bmap: HashMap<K, Vec<usize>> = HashMap::new();
    for (bi, b) in built_items.iter().enumerate() {
        if !built_used[bi]
            && let Some(k) = key_b(b)
        {
            bmap.entry(k).or_default().push(bi);
        }
    }
    let mut nmap: HashMap<K, Vec<usize>> = HashMap::new();
    for (ni, n) in now_items.iter().enumerate() {
        if now_to_built[ni].is_none()
            && let Some(k) = key_n(n)
        {
            nmap.entry(k).or_default().push(ni);
        }
    }
    for (k, bis) in bmap {
        if bis.len() == 1
            && let Some(nis) = nmap.get(&k)
            && nis.len() == 1
        {
            let bi = bis[0];
            let ni = nis[0];
            if !built_used[bi] && now_to_built[ni].is_none() {
                now_to_built[ni] = Some(bi);
                built_used[bi] = true;
            }
        }
    }
}
