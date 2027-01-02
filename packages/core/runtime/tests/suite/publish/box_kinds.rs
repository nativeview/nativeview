//! The published `box_kinds` scene fact (`NV_BOX_KIND_*` per node slot) is each node's own
//! effective `display` under the full cascade, which hosts read instead of the raw
//! `nv.layout.display` base row:
//! - a failing `show_on` gate hides a node whose base row says `flex` (the kitchen sink's mobile
//!   nav at desktop width, which GTK / Qt used to keep visible as a 0x0 subtree);
//! - viewport resizes flip it, and the flipping node joins `dirty_indices` (hosts re-read its
//!   visibility; its rect alone would not tell them);
//! - raw `display: none` / `contents`, a closed overlay and a hidden text input map to their kinds;
//! - the kind is per node, not inherited: descendants of a hidden root keep their own kind (the
//!   root's native view hides them; kept-alive closed overlays keep their subtree unchanged);
//! - only the cascade's changed inputs re-resolve: a responsive epoch alone flips a kind whose
//!   rect did not move, a `StateRules` pseudo-state flips it, and freed / reused slots reset.

use nativeview_abi::{
    InteractionEvent, NvLayoutRect, SceneFact, NV_BOX_KIND_BOX, NV_BOX_KIND_CONTENTS, NV_BOX_KIND_FLOW, NV_BOX_KIND_NONE,
};
use nativeview_engine::Viewport;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    Display, Interaction, Layout, Overlay, OverlayFlags, Responsive, TextContent,
};

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

/// The `box_kinds` column and the frame's `dirty_indices`.
fn read(rt: &SurfaceRuntime) -> (Vec<u8>, Vec<u32>) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    let kinds = guard.facts().expect("valid fact table").bytes(SceneFact::BoxKinds).to_vec();
    assert_eq!(kinds.len(), v.node_capacity as usize);
    let dirty = if v.dirty_count == 0 {
        Vec::new()
    } else {
        // SAFETY: reader lock held; runtime guarantees `dirty_count` indices.
        unsafe { std::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }.to_vec()
    };
    (kinds, dirty)
}

/// One runtime fed by one store through the wire.
struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Session {
    fn new(width: f32) -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(viewport(width)).build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    /// Commits `f`'s edits and submits them.
    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
        r
    }

    fn resize(&mut self, width: f32) {
        self.rt.set_viewport(viewport(width)).expect("resize");
        self.rt.tick(0.0).expect("frame");
    }

    /// `id`'s published absolute rect.
    fn rect(&self, id: NodeId) -> NvLayoutRect {
        let guard = self.rt.acquire_scene().expect("acquire");
        let v = guard.view();
        assert!(id.index() < v.node_capacity as usize);
        // SAFETY: reader lock held; the runtime publishes `node_capacity` rects.
        unsafe { *v.rects.add(id.index()) }
    }
}

#[test]
fn box_kinds_follow_the_effective_cascade_per_node() {
    let mut s = Session::new(1280.0);
    let n = s.commit(|tx| {
        let ids: Vec<NodeId> = (0..9).map(|_| tx.create()).collect();
        let [mobile_nav, nav_label, plain, raw_none, raw_none_child, contents, closed, closed_child, hidden_input] =
            ids[..].try_into().expect("9 nodes");
        let (widths, env) = Responsive::pack_media_query(MediaQuery::max_width(899));
        tx.edit::<Layout>(mobile_nav).display(Display::Flex).height(Length::points(40.0));
        tx.edit::<Responsive>(mobile_nav).show_on_widths(widths).show_on_env(env);
        tx.edit::<Layout>(nav_label).height(Length::points(20.0));
        tx.edit::<Layout>(plain).height(Length::points(10.0));
        tx.edit::<Layout>(raw_none).display(Display::None);
        tx.edit::<Layout>(contents).display(Display::Contents);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        tx.edit::<Layout>(hidden_input).display(Display::None);
        tx.set_children(mobile_nav, &[nav_label]);
        tx.set_children(raw_none, &[raw_none_child]);
        tx.set_children(closed, &[closed_child]);
        tx.set_children(NodeId::ROOT, &[mobile_nav, plain, raw_none, contents, closed, hidden_input]);
        ids
    });
    let [mobile_nav, nav_label, plain, raw_none, raw_none_child, contents, closed, closed_child, hidden_input] =
        n[..].try_into().expect("9 nodes");

    let (kinds, _) = read(&s.rt);
    let kind = |id: NodeId| kinds[id.index()];
    assert_eq!(kind(NodeId::ROOT), NV_BOX_KIND_BOX);
    assert_eq!(kind(mobile_nav), NV_BOX_KIND_NONE, "show_on max-width 899 fails at 1280 although the row says flex");
    assert_eq!(kind(plain), NV_BOX_KIND_BOX);
    assert_eq!(kind(raw_none), NV_BOX_KIND_NONE);
    assert_eq!(kind(contents), NV_BOX_KIND_CONTENTS);
    assert_eq!(kind(closed), NV_BOX_KIND_NONE, "a closed overlay generates no box");
    assert_eq!(kind(hidden_input), NV_BOX_KIND_NONE, "a hidden text input generates no box");
    for child in [nav_label, raw_none_child, closed_child] {
        assert_eq!(kind(child), NV_BOX_KIND_BOX, "per node: the hidden root's view hides {child:?}");
    }

    // Narrow viewport: the gate passes, the strip is a box again and is re-listed for hosts.
    s.resize(600.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[mobile_nav.index()], NV_BOX_KIND_BOX);
    assert!(dirty.contains(&(mobile_nav.index() as u32)), "a kind flip dirties the node: {dirty:?}");
    assert!(!dirty.contains(&(plain.index() as u32)), "an unchanged kind is not re-listed: {dirty:?}");

    // Wide again: hidden again, and dirty again.
    s.resize(1280.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[mobile_nav.index()], NV_BOX_KIND_NONE);
    assert!(dirty.contains(&(mobile_nav.index() as u32)), "{dirty:?}");

    // Opening the overlay makes it a box.
    s.commit(|tx| {
        tx.edit::<Overlay>(closed).options(OverlayFlags::OPEN);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[closed.index()], NV_BOX_KIND_BOX);
    assert_eq!(kinds[closed_child.index()], NV_BOX_KIND_BOX);

    // A removed hidden node frees its slot as `BOX`; a node reusing the slot resolves its own kind.
    s.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[mobile_nav, plain, contents, closed, hidden_input]);
        tx.remove(raw_none);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[raw_none.index()], NV_BOX_KIND_BOX, "a dead slot publishes BOX");
    let reused = s.commit(|tx| {
        let id = tx.create();
        tx.edit::<Layout>(id).display(Display::Contents);
        tx.set_children(NodeId::ROOT, &[mobile_nav, plain, contents, closed, hidden_input, id]);
        id
    });
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[reused.index()], NV_BOX_KIND_CONTENTS);
    assert!(dirty.contains(&(reused.index() as u32)), "{dirty:?}");
}

/// The responsive epoch alone (no commit, no rect change) re-resolves a kind: `display: none`
/// flips to `contents` under an `@media` rule while the empty node's rect stays the zero box at
/// its parent's origin, and the flip still re-lists it in `dirty`.
#[test]
fn a_kind_flip_without_a_rect_change_or_commit_is_dirty() {
    let mut s = Session::new(1280.0);
    let (flip, plain) = s.commit(|tx| {
        let flip = tx.create();
        tx.edit::<Layout>(flip).display(Display::None);
        tx.edit::<Responsive>(flip).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(899)),
            RowPatch::new().display(Display::Contents),
        )])));
        let plain = tx.create();
        tx.edit::<Layout>(plain).height(Length::points(10.0));
        tx.set_children(NodeId::ROOT, &[flip, plain]);
        (flip, plain)
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NV_BOX_KIND_NONE);
    let wide_rect = s.rect(flip);

    s.resize(600.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NV_BOX_KIND_CONTENTS);
    assert_eq!(s.rect(flip), wide_rect, "the flip moves no rect");
    assert!(dirty.contains(&(flip.index() as u32)), "the kind flip alone dirties it: {dirty:?}");
    assert!(!dirty.contains(&(plain.index() as u32)), "{dirty:?}");

    // A resize that crosses no breakpoint keeps every kind and lists nothing for it.
    s.resize(610.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NV_BOX_KIND_CONTENTS);
    assert!(!dirty.contains(&(flip.index() as u32)), "{dirty:?}");

    s.resize(1280.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NV_BOX_KIND_NONE);
    assert!(dirty.contains(&(flip.index() as u32)), "{dirty:?}");
}

/// A `StateRules` `display` patch on `:disabled` hides the node while it is disabled and
/// restores it after, through the scene's live pseudo-state (not the raw row).
#[test]
fn a_state_rule_display_change_flips_the_kind() {
    let mut s = Session::new(800.0);
    let (guarded, sibling) = s.commit(|tx| {
        let guarded = tx.create();
        tx.edit::<Layout>(guarded).height(Length::points(20.0));
        tx.edit::<Interaction>(guarded).listen(InteractionEvent::Press);
        tx.set_resource(
            guarded,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::DISABLED),
                RowPatch::new().display(Display::None),
            )])),
        );
        let sibling = tx.create();
        tx.edit::<Layout>(sibling).height(Length::points(10.0));
        tx.set_children(NodeId::ROOT, &[guarded, sibling]);
        (guarded, sibling)
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[guarded.index()], NV_BOX_KIND_BOX, "the rule is inactive");

    s.commit(|tx| {
        tx.edit::<Interaction>(guarded).disabled(true);
    });
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[guarded.index()], NV_BOX_KIND_NONE, ":disabled patches display: none");
    assert_eq!(kinds[sibling.index()], NV_BOX_KIND_BOX);
    assert!(dirty.contains(&(guarded.index() as u32)), "{dirty:?}");

    s.commit(|tx| {
        tx.edit::<Interaction>(guarded).disabled(false);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[guarded.index()], NV_BOX_KIND_BOX);
}

/// A node entering or leaving the top layer moves between `overlays` and its DOM parent's native
/// children, so the runtime lists the node and its parent in `dirty`, also when only an ancestor
/// changed: hosts relink through their ordinary dirty path instead of diffing hoisted sets.
#[test]
fn top_layer_transitions_dirty_the_node_and_its_parent() {
    let mut s = Session::new(800.0);
    let (card, parent, dialog, sibling) = s.commit(|tx| {
        let [card, parent, dialog, sibling] = [(); 4].map(|_| tx.create());
        tx.edit::<Layout>(card).height(Length::points(50.0));
        tx.edit::<Layout>(dialog).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Overlay>(dialog).options(OverlayFlags::empty());
        tx.edit::<Layout>(sibling).height(Length::points(10.0));
        tx.set_children(parent, &[dialog]);
        tx.set_children(card, &[parent]);
        tx.set_children(NodeId::ROOT, &[card, sibling]);
        (card, parent, dialog, sibling)
    });
    let listed = |dirty: &[u32], id: NodeId| dirty.contains(&(id.index() as u32));

    s.commit(|tx| {
        tx.edit::<Overlay>(dialog).options(OverlayFlags::OPEN);
    });
    let (_, dirty) = read(&s.rt);
    assert!(listed(&dirty, dialog) && listed(&dirty, parent), "opening hoists: {dirty:?}");
    assert!(!listed(&dirty, card) && !listed(&dirty, sibling), "{dirty:?}");

    // The grandparent hides: the open overlay is un-hoisted although its own rows are untouched.
    s.commit(|tx| {
        tx.edit::<Layout>(card).display(Display::None);
    });
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[card.index()], NV_BOX_KIND_NONE);
    assert!(listed(&dirty, dialog) && listed(&dirty, parent), "un-hoisted by an ancestor: {dirty:?}");
    assert!(!listed(&dirty, sibling), "{dirty:?}");

    // An unrelated commit lists no transition.
    s.commit(|tx| {
        tx.edit::<Layout>(sibling).height(Length::points(12.0));
    });
    let (_, dirty) = read(&s.rt);
    assert!(!listed(&dirty, dialog) && !listed(&dirty, parent), "{dirty:?}");

    s.commit(|tx| {
        tx.edit::<Layout>(card).display(Display::Flex);
    });
    let (_, dirty) = read(&s.rt);
    assert!(listed(&dirty, dialog) && listed(&dirty, parent), "hoisted again: {dirty:?}");

    s.commit(|tx| {
        tx.edit::<Overlay>(dialog).options(OverlayFlags::empty());
    });
    let (_, dirty) = read(&s.rt);
    assert!(listed(&dirty, dialog) && listed(&dirty, parent), "closing un-hoists: {dirty:?}");
}

/// Whether `z-index` and `order` apply to the children is part of the kind, so it follows the cascade
/// like `display: none` does: a host that reads the base row of a `md:flex` block would not know it.
#[test]
fn a_block_that_becomes_a_flex_container_says_so() {
    for (display, kind) in [
        (Display::Flex, NV_BOX_KIND_BOX),
        (Display::InlineFlex, NV_BOX_KIND_BOX),
        (Display::Grid, NV_BOX_KIND_BOX),
        (Display::Block, NV_BOX_KIND_FLOW),
        (Display::Inline, NV_BOX_KIND_FLOW),
        (Display::InlineBlock, NV_BOX_KIND_FLOW),
        (Display::Contents, NV_BOX_KIND_CONTENTS),
        (Display::None, NV_BOX_KIND_NONE),
    ] {
        assert_eq!(display.box_kind(), kind, "{display:?}");
    }

    let mut s = Session::new(1280.0);
    let block = s.commit(|tx| {
        let block = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).display(Display::Block);
        tx.edit::<Layout>(block).display(Display::Block);
        tx.edit::<Responsive>(block).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(899)),
            RowPatch::new().display(Display::Flex),
        )])));
        tx.set_children(NodeId::ROOT, &[block]);
        block
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[NodeId::ROOT.index()], NV_BOX_KIND_FLOW);
    assert_eq!(kinds[block.index()], NV_BOX_KIND_FLOW);

    s.resize(600.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[block.index()], NV_BOX_KIND_BOX, "the rule makes its children flex items");
    assert!(dirty.contains(&(block.index() as u32)), "{dirty:?}");

    s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).display(Display::None);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[NodeId::ROOT.index()], NV_BOX_KIND_BOX, "the viewport always is a box");
}

/// A paragraph lays its boxes out in lines. That its `display` is `flex` when nobody set one must not make flex items
/// of them.
#[test]
fn a_paragraph_is_in_normal_flow_with_any_display() {
    let mut s = Session::new(1280.0);
    let (plain, flex, hidden) = s.commit(|tx| {
        let ids = (tx.create(), tx.create(), tx.create());
        for id in [ids.0, ids.1, ids.2] {
            tx.edit::<TextContent>(id).text("Words");
        }
        tx.edit::<Layout>(ids.1).display(Display::Flex);
        tx.edit::<Layout>(ids.2).display(Display::None);
        tx.set_children(NodeId::ROOT, &[ids.0, ids.1, ids.2]);
        ids
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!([plain, flex, hidden].map(|id| kinds[id.index()]), [NV_BOX_KIND_FLOW, NV_BOX_KIND_FLOW, NV_BOX_KIND_NONE]);

    s.commit(|tx| tx.detach::<TextContent>(plain));
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[plain.index()], NV_BOX_KIND_BOX, "without words it is a flex container");
}
