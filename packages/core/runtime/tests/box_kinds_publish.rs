//! The published `box_kinds` scene fact (`NVE_BOX_KIND_*` per node slot) is each node's own
//! effective `display` under the full cascade, which hosts read instead of the raw
//! `nve.layout.display` base row:
//! - a failing `show_on` gate hides a node whose base row says `flex` (the kitchen sink's mobile
//!   nav at desktop width, which GTK / Qt used to keep visible as a 0x0 subtree);
//! - viewport resizes flip it, and the flipping node joins `dirty_indices` (hosts re-read its
//!   visibility; its rect alone would not tell them);
//! - raw `display: none` / `contents`, a closed overlay and a hidden text input map to their kinds;
//! - the kind is per node, not inherited: descendants of a hidden root keep their own kind (the
//!   root's native view hides them; kept-alive closed overlays keep their subtree unchanged);
//! - only the cascade's changed inputs re-resolve: a responsive epoch alone flips a kind whose
//!   rect did not move, a `StateRules` pseudo-state flips it, and freed / reused slots reset.

use nve_abi::{
    InteractionEvent, NveLayoutRect, SceneFact, NVE_BOX_KIND_BOX, NVE_BOX_KIND_CONTENTS, NVE_BOX_KIND_NONE,
};
use nve_engine::Viewport;
use nve_runtime::{RuntimeBuilder, SurfaceRuntime};
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nve_tables::StylePatchExt;
use nve_tables::interaction::{InteractionState, StateStyleRule};
use nve_tables::media::{MediaQuery, ResponsiveRule};
use nve_tables::tables::{
    Display, InputKind, Interaction, Layout, Overlay, OverlayFlags, Responsive, ResponsiveRules, StateRules,
    TextInput,
};

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

/// The `box_kinds` column and the frame's `dirty_indices`.
fn read(rt: &SurfaceRuntime) -> (Vec<u8>, Vec<u32>) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    // SAFETY: reader lock held; runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let e = table[SceneFact::ALL.iter().position(|&f| f == SceneFact::BoxKinds).expect("registered")];
    assert_eq!((e.fact_id.0, e.stride, e.count), (SceneFact::BoxKinds.id(), 1, v.node_capacity));
    // SAFETY: reader lock held; a per-node u8 fact borrows `node_capacity` bytes.
    let kinds = unsafe { std::slice::from_raw_parts(e.data, e.count as usize) }.to_vec();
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
        self.rt.submit_nve2(&self.buf).expect("submit");
        r
    }

    fn resize(&mut self, width: f32) {
        self.rt.set_viewport(viewport(width)).expect("resize");
        self.rt.tick(0.0).expect("frame");
    }

    /// `id`'s published absolute rect.
    fn rect(&self, id: NodeId) -> NveLayoutRect {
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
        tx.edit::<TextInput>(hidden_input).input_kind(InputKind::Hidden);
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
    assert_eq!(kind(NodeId::ROOT), NVE_BOX_KIND_BOX);
    assert_eq!(kind(mobile_nav), NVE_BOX_KIND_NONE, "show_on max-width 899 fails at 1280 although the row says flex");
    assert_eq!(kind(plain), NVE_BOX_KIND_BOX);
    assert_eq!(kind(raw_none), NVE_BOX_KIND_NONE);
    assert_eq!(kind(contents), NVE_BOX_KIND_CONTENTS);
    assert_eq!(kind(closed), NVE_BOX_KIND_NONE, "a closed overlay generates no box");
    assert_eq!(kind(hidden_input), NVE_BOX_KIND_NONE, "a hidden text input generates no box");
    for child in [nav_label, raw_none_child, closed_child] {
        assert_eq!(kind(child), NVE_BOX_KIND_BOX, "per node: the hidden root's view hides {child:?}");
    }

    // Narrow viewport: the gate passes, the strip is a box again and is re-listed for hosts.
    s.resize(600.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[mobile_nav.index()], NVE_BOX_KIND_BOX);
    assert!(dirty.contains(&(mobile_nav.index() as u32)), "a kind flip dirties the node: {dirty:?}");
    assert!(!dirty.contains(&(plain.index() as u32)), "an unchanged kind is not re-listed: {dirty:?}");

    // Wide again: hidden again, and dirty again.
    s.resize(1280.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[mobile_nav.index()], NVE_BOX_KIND_NONE);
    assert!(dirty.contains(&(mobile_nav.index() as u32)), "{dirty:?}");

    // Opening the overlay makes it a box.
    s.commit(|tx| {
        tx.edit::<Overlay>(closed).options(OverlayFlags::OPEN);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[closed.index()], NVE_BOX_KIND_BOX);
    assert_eq!(kinds[closed_child.index()], NVE_BOX_KIND_BOX);

    // A removed hidden node frees its slot as `BOX`; a node reusing the slot resolves its own kind.
    s.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[mobile_nav, plain, contents, closed, hidden_input]);
        tx.remove(raw_none);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[raw_none.index()], NVE_BOX_KIND_BOX, "a dead slot publishes BOX");
    let reused = s.commit(|tx| {
        let id = tx.create();
        tx.edit::<Layout>(id).display(Display::Contents);
        tx.set_children(NodeId::ROOT, &[mobile_nav, plain, contents, closed, hidden_input, id]);
        id
    });
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[reused.index()], NVE_BOX_KIND_CONTENTS);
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
        tx.edit::<Responsive>(flip).rules(Some(ResponsiveRules::new(vec![ResponsiveRule {
            query: MediaQuery::max_width(899),
            patch: RowPatch::new().display(Display::Contents),
        }])));
        let plain = tx.create();
        tx.edit::<Layout>(plain).height(Length::points(10.0));
        tx.set_children(NodeId::ROOT, &[flip, plain]);
        (flip, plain)
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NVE_BOX_KIND_NONE);
    let wide_rect = s.rect(flip);

    s.resize(600.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NVE_BOX_KIND_CONTENTS);
    assert_eq!(s.rect(flip), wide_rect, "the flip moves no rect");
    assert!(dirty.contains(&(flip.index() as u32)), "the kind flip alone dirties it: {dirty:?}");
    assert!(!dirty.contains(&(plain.index() as u32)), "{dirty:?}");

    // A resize that crosses no breakpoint keeps every kind and lists nothing for it.
    s.resize(610.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NVE_BOX_KIND_CONTENTS);
    assert!(!dirty.contains(&(flip.index() as u32)), "{dirty:?}");

    s.resize(1280.0);
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[flip.index()], NVE_BOX_KIND_NONE);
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
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::DISABLED,
                RowPatch::new().display(Display::None),
            )])),
        );
        let sibling = tx.create();
        tx.edit::<Layout>(sibling).height(Length::points(10.0));
        tx.set_children(NodeId::ROOT, &[guarded, sibling]);
        (guarded, sibling)
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[guarded.index()], NVE_BOX_KIND_BOX, "the rule is inactive");

    s.commit(|tx| {
        tx.edit::<Interaction>(guarded).disabled(true);
    });
    let (kinds, dirty) = read(&s.rt);
    assert_eq!(kinds[guarded.index()], NVE_BOX_KIND_NONE, ":disabled patches display: none");
    assert_eq!(kinds[sibling.index()], NVE_BOX_KIND_BOX);
    assert!(dirty.contains(&(guarded.index() as u32)), "{dirty:?}");

    s.commit(|tx| {
        tx.edit::<Interaction>(guarded).disabled(false);
    });
    let (kinds, _) = read(&s.rt);
    assert_eq!(kinds[guarded.index()], NVE_BOX_KIND_BOX);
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
    assert_eq!(kinds[card.index()], NVE_BOX_KIND_NONE);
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
