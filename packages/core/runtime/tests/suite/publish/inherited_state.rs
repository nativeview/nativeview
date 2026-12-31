//! `dirty_indices` covers everything a host reads from the ancestors of a node besides its text
//! style: `pointer_events`, `visibility`, `disabled`, `inert`, hidden from assistive technology,
//! `color_scheme` and `direction`. A flip on an ancestor lists exactly the descendants whose
//! resolved value flips, whatever caused it (a row edit, a detached row, another parent, a
//! `@media` or a state rule), so a host that keeps a view per node never keeps an old answer.

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, RawPointerInput, SceneFact, SurfaceId, TimestampUs,
    NV_FOCUSABLE_HOST_MARK, NV_FOCUSABLE_NONE, NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StructuralFlags, StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, AriaRole, ColorSchemeHint, CursorKind, Direction, Display, Interaction, Layout, Overlay, OverlayFlags,
    OverlayLayer, PointerEvents, Responsive, Visibility, Visual,
};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

use super::incremental_publish::ScriptedApp;

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

/// `page > [list > row > cell, own > deep]` beside `other`; `own` states its own values.
struct Tree {
    page: NodeId,
    list: NodeId,
    row: NodeId,
    cell: NodeId,
    own: NodeId,
    deep: NodeId,
    other: NodeId,
}

impl Tree {
    fn mount(tx: &mut Transaction<'_>, own_values: impl Fn(&mut Transaction<'_>, NodeId)) -> Self {
        let [page, list, row, cell, own, deep, other] = core::array::from_fn(|_| {
            let id = tx.create();
            tx.edit::<Layout>(id).width(Length::points(50.0)).height(Length::points(20.0));
            id
        });
        own_values(tx, own);
        tx.set_children(row, &[cell]);
        tx.set_children(list, &[row]);
        tx.set_children(own, &[deep]);
        tx.set_children(page, &[list, own]);
        tx.set_children(NodeId::ROOT, &[page, other]);
        Self { page, list, row, cell, own, deep, other }
    }
}

impl Session {
    fn new() -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(viewport(1200.0)).build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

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

    fn mount(&mut self, own: impl Fn(&mut Transaction<'_>, NodeId)) -> Tree {
        self.commit(|tx| Tree::mount(tx, own))
    }

    /// The dirty nodes of the last frame without the parents of `edited`: a row that says whether a
    /// node is an item of a list lists its parent as well.
    fn dirty_below(&self, edited: &[NodeId]) -> Vec<u32> {
        let above: Vec<NodeId> = edited
            .iter()
            .filter_map(|&id| self.store.parent(id))
            .filter(|p| !edited.contains(p))
            .collect();
        let above = indexes(&above);
        self.dirty().into_iter().filter(|idx| !above.contains(idx)).collect()
    }

    fn dirty(&self) -> Vec<u32> {
        dirty(&self.rt)
    }
}

/// The nodes of the last frame's `dirty_indices`, by index.
fn dirty(rt: &SurfaceRuntime) -> Vec<u32> {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    if v.dirty_count == 0 {
        return Vec::new();
    }
    // SAFETY: the guard keeps the published slices alive.
    let mut out = unsafe { std::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }.to_vec();
    out.sort_unstable();
    out
}

fn indexes(ids: &[NodeId]) -> Vec<u32> {
    let mut out: Vec<u32> = ids.iter().map(|id| id.index() as u32).collect();
    out.sort_unstable();
    out
}

type Edit = fn(&mut Transaction<'_>, NodeId);

/// One inherited property: how an ancestor turns it on and off, and how a node below states the
/// value it already has (`None`: no node can, the ancestor always wins).
struct Property {
    name: &'static str,
    on: Edit,
    off: Edit,
    own: Option<Edit>,
}

const PROPERTIES: &[Property] = &[
    Property {
        name: "pointer_events",
        on: |tx, id| { tx.edit::<Interaction>(id).pointer_events(Some(PointerEvents::None)); },
        off: |tx, id| { tx.edit::<Interaction>(id).pointer_events(None); },
        own: Some(|tx, id| { tx.edit::<Interaction>(id).pointer_events(Some(PointerEvents::Auto)); }),
    },
    Property {
        name: "visibility",
        on: |tx, id| { tx.edit::<Visual>(id).visibility(Visibility::Hidden); },
        off: |tx, id| { tx.edit::<Visual>(id).visibility(Visibility::Inherit); },
        own: Some(|tx, id| { tx.edit::<Visual>(id).visibility(Visibility::Visible); }),
    },
    Property {
        name: "disabled",
        on: |tx, id| { tx.edit::<Interaction>(id).disabled(true); },
        off: |tx, id| { tx.edit::<Interaction>(id).disabled(false); },
        own: None,
    },
    Property {
        name: "inert",
        on: |tx, id| { tx.edit::<Interaction>(id).inert(true); },
        off: |tx, id| { tx.edit::<Interaction>(id).inert(false); },
        own: None,
    },
    Property {
        name: "aria-hidden",
        on: |tx, id| { tx.edit::<Accessibility>(id).hidden(true); },
        off: |tx, id| { tx.edit::<Accessibility>(id).hidden(false); },
        own: None,
    },
    Property {
        name: "until-found",
        on: |tx, id| { tx.edit::<Accessibility>(id).until_found(true); },
        off: |tx, id| { tx.edit::<Accessibility>(id).until_found(false); },
        own: None,
    },
    Property {
        name: "color_scheme: dark",
        on: |tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Dark); },
        off: |tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Auto); },
        own: Some(|tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Light); }),
    },
    Property {
        name: "color_scheme: light",
        on: |tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Light); },
        off: |tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Auto); },
        own: Some(|tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Dark); }),
    },
    Property {
        name: "direction",
        on: |tx, id| { tx.edit::<Layout>(id).direction(Direction::Rtl); },
        off: |tx, id| { tx.edit::<Layout>(id).direction(Direction::Inherit); },
        own: Some(|tx, id| { tx.edit::<Layout>(id).direction(Direction::Ltr); }),
    },
];

#[test]
fn a_flip_on_an_ancestor_lists_what_inherits_it_and_nothing_else() {
    for p in PROPERTIES {
        let mut s = Session::new();
        let t = s.mount(|tx, id| {
            if let Some(own) = p.own {
                own(tx, id);
            }
        });
        let below = |t: &Tree| match p.own {
            Some(_) => indexes(&[t.page, t.list, t.row, t.cell]),
            None => indexes(&[t.page, t.list, t.row, t.cell, t.own, t.deep]),
        };
        for round in 0..2 {
            s.commit(|tx| (p.on)(tx, t.page));
            assert_eq!(s.dirty_below(&[t.page]), below(&t), "{} on, round {round}", p.name);
            s.commit(|tx| (p.off)(tx, t.page));
            assert_eq!(s.dirty_below(&[t.page]), below(&t), "{} off, round {round}", p.name);
        }
        assert!(!s.dirty().contains(&(t.other.index() as u32)));
    }
}

#[test]
fn a_flip_in_the_middle_only_goes_down() {
    for p in PROPERTIES {
        let mut s = Session::new();
        let t = s.mount(|_, _| {});
        s.commit(|tx| (p.on)(tx, t.row));
        assert_eq!(s.dirty_below(&[t.row]), indexes(&[t.row, t.cell]), "{}", p.name);
        // The page now says the same: what already had the value stays clean.
        s.commit(|tx| (p.on)(tx, t.page));
        assert_eq!(s.dirty_below(&[t.page]), indexes(&[t.page, t.list, t.own, t.deep]), "{} above", p.name);
        // The row stops saying it, and still has it from the page.
        s.commit(|tx| (p.off)(tx, t.row));
        assert_eq!(s.dirty_below(&[t.row]), indexes(&[t.row]), "{} from the page", p.name);
        s.commit(|tx| (p.off)(tx, t.page));
        assert_eq!(
            s.dirty_below(&[t.page]),
            indexes(&[t.page, t.list, t.row, t.cell, t.own, t.deep]),
            "{} gone",
            p.name
        );
    }
}

#[test]
fn flips_of_ancestors_and_descendants_in_one_frame_settle_whatever_their_order() {
    for p in PROPERTIES {
        let mut s = Session::new();
        let t = s.mount(|_, _| {});
        // Bottom up, then top down: nobody ends with the answer of a half-applied frame.
        s.commit(|tx| {
            (p.on)(tx, t.cell);
            (p.on)(tx, t.page);
        });
        assert_eq!(
            s.dirty_below(&[t.page]),
            indexes(&[t.page, t.list, t.row, t.cell, t.own, t.deep]),
            "{} bottom up",
            p.name
        );
        s.commit(|tx| {
            (p.off)(tx, t.page);
            (p.on)(tx, t.list);
        });
        assert_eq!(s.dirty_below(&[t.page]), indexes(&[t.page, t.list, t.own, t.deep]), "{} handed down", p.name);
        s.commit(|tx| {
            (p.off)(tx, t.list);
            (p.off)(tx, t.cell);
        });
        assert_eq!(s.dirty_below(&[t.list]), indexes(&[t.list, t.row, t.cell]), "{} gone", p.name);
    }
}

#[test]
fn a_detached_row_and_an_unrelated_edit() {
    let mut s = Session::new();
    let t = s.mount(|_, _| {});
    s.commit(|tx| {
        tx.edit::<Interaction>(t.page).pointer_events(Some(PointerEvents::None)).disabled(true);
    });
    s.commit(|tx| {
        tx.edit::<Interaction>(t.page).cursor(CursorKind::Pointer);
    });
    assert_eq!(s.dirty(), indexes(&[t.page]), "another word of the same row is nobody else's business");
    s.commit(|tx| tx.detach::<Interaction>(t.page));
    assert_eq!(
        s.dirty(),
        indexes(&[t.page, t.list, t.row, t.cell, t.own, t.deep]),
        "without the row nothing is left to inherit"
    );
}

#[test]
fn a_subtree_that_moves_takes_the_state_of_its_new_place() {
    for p in PROPERTIES {
        let mut s = Session::new();
        let t = s.mount(|_, _| {});
        s.commit(|tx| (p.on)(tx, t.other));
        s.commit(|tx| {
            tx.set_children(t.page, &[t.own]);
            tx.set_children(t.other, &[t.list]);
        });
        let d = s.dirty();
        for id in [t.list, t.row, t.cell] {
            assert!(d.contains(&(id.index() as u32)), "{}: {id:?} moved below: {d:?}", p.name);
        }
        assert!(!d.contains(&(t.deep.index() as u32)), "{}: {d:?}", p.name);

        // Back again, and then a flip of the new parent, which has none of them any more.
        s.commit(|tx| {
            tx.set_children(t.other, &[]);
            tx.set_children(t.page, &[t.list, t.own]);
        });
        let d = s.dirty();
        for id in [t.list, t.row, t.cell] {
            assert!(d.contains(&(id.index() as u32)), "{}: {id:?} moved back: {d:?}", p.name);
        }
        s.commit(|tx| (p.off)(tx, t.other));
        assert_eq!(s.dirty_below(&[t.other]), indexes(&[t.other]), "{}", p.name);
    }
}

#[test]
fn a_reused_slot_starts_with_the_state_of_its_new_ancestors() {
    for p in PROPERTIES {
        let mut s = Session::new();
        let t = s.mount(|_, _| {});
        s.commit(|tx| (p.on)(tx, t.page));
        s.commit(|tx| {
            tx.set_children(t.page, &[t.own]);
            tx.remove(t.list);
        });
        // New nodes in the freed slots, made from the inside out, below a parent without it.
        let (outer, inner) = s.commit(|tx| {
            let inner = tx.create();
            let middle = tx.create();
            let outer = tx.create();
            tx.set_children(middle, &[inner]);
            tx.set_children(outer, &[middle]);
            tx.set_children(t.other, &[outer]);
            (outer, inner)
        });
        s.commit(|tx| (p.on)(tx, t.other));
        let d = s.dirty();
        for id in [t.other, outer, inner] {
            assert!(d.contains(&(id.index() as u32)), "{}: {id:?} {d:?}", p.name);
        }
        s.commit(|tx| (p.off)(tx, t.other));
        let d = s.dirty();
        for id in [t.other, outer, inner] {
            assert!(d.contains(&(id.index() as u32)), "{}: {id:?} {d:?}", p.name);
        }
    }
}

#[test]
fn a_media_rule_that_hides_a_page_reaches_what_is_in_it() {
    let mut s = Session::new();
    let t = s.mount(|tx, id| { tx.edit::<Visual>(id).visibility(Visibility::Visible); });
    s.commit(|tx| {
        let mut patch = RowPatch::new();
        patch.set(Visual::VISIBILITY, Visibility::Hidden);
        let rule = StyleRule::new(RulePredicate::media(MediaQuery::max_width(800)), patch);
        tx.edit::<Responsive>(t.page).style_rules(Some(&StyleRules::new(vec![rule])));
    });
    for width in [600.0, 1200.0] {
        assert!(s.rt.set_viewport(viewport(width)).expect("viewport"));
        assert!(s.rt.tick(0.0).expect("publish"), "{width}");
        let d = s.dirty();
        for id in [t.page, t.list, t.row, t.cell] {
            assert!(d.contains(&(id.index() as u32)), "{width}: {id:?} {d:?}");
        }
        for id in [t.own, t.deep, t.other] {
            assert!(!d.contains(&(id.index() as u32)), "{width}: {id:?} {d:?}");
        }
    }
}

#[test]
fn a_state_rule_on_an_ancestor_reaches_what_is_in_it() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let t = Tree::mount(&mut tx, |tx, id| { tx.edit::<Visual>(id).color_scheme(ColorSchemeHint::Light); });
    let mut patch = RowPatch::new();
    patch.set(Visual::COLOR_SCHEME, ColorSchemeHint::Dark);
    let rule = StyleRule::new(RulePredicate::state(InteractionState::HOVER), patch);
    tx.edit::<Responsive>(t.page).style_rules(Some(&StyleRules::new(vec![rule])));
    tx.commit_into(&mut changes);
    let (app, _) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new().viewport(viewport(1200.0)).app(Box::new(app)).build();
    assert!(rt.tick(0.0).expect("first frame"));

    for (ts, x) in [(10, 5.0), (20, 900.0), (30, 5.0)] {
        let mut events = EventBatchBuf::new();
        events.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(ts),
            event: InteractionEvent::PointerMove,
            x,
            y: 5.0,
            pointer_id: 1,
            buttons: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::EMPTY,
        });
        rt.dispatch_events_with_outcome(events.as_validated()).expect("move");
        assert!(rt.tick(0.0).expect("publish"), "x = {x}");
        assert_eq!(dirty(&rt), indexes(&[t.page, t.list, t.row, t.cell]), "x = {x}");
    }
}

/// The `focusable` fact of a node.
fn focusable(rt: &SurfaceRuntime, id: NodeId) -> u8 {
    let guard = rt.acquire_scene().expect("acquire");
    guard.facts().expect("the facts").bytes(SceneFact::Focusable)[id.index()]
}

/// A host asks once per view whether it can have the focus. What decides it may be far above, or somewhere else.
#[test]
fn who_can_have_the_focus_again_is_listed() {
    let mut s = Session::new();
    let t = s.mount(|_, _| {});
    s.commit(|tx| {
        tx.edit::<Interaction>(t.cell).focusable(true);
        tx.edit::<Interaction>(t.other).focusable(true);
    });
    let edits: [(&str, Edit, Edit); 3] = [
        (
            "a page without a box",
            |tx, id| { tx.edit::<Layout>(id).display(Display::None); },
            |tx, id| { tx.edit::<Layout>(id).display(Display::Flex); },
        ),
        (
            "a closed overlay",
            |tx, id| { tx.edit::<Overlay>(id).layer(OverlayLayer::Popover).options(OverlayFlags::empty()); },
            |tx, id| { tx.edit::<Overlay>(id).options(OverlayFlags::OPEN); },
        ),
        (
            "hidden until somebody finds it",
            |tx, id| { tx.edit::<Accessibility>(id).until_found(true); },
            |tx, id| { tx.edit::<Accessibility>(id).until_found(false); },
        ),
    ];
    let has = |s: &Session, id: NodeId| s.dirty().contains(&(id.index() as u32));
    for (name, off, on) in edits {
        s.commit(|tx| off(tx, t.page));
        assert!(has(&s, t.cell), "{name}: gone");
        s.commit(|tx| on(tx, t.page));
        assert!(has(&s, t.cell), "{name}: back");
        assert!(!has(&s, t.other), "{name}: nothing happened there");
    }

    // A modal takes the focus from everything beside it, and gives it back.
    s.commit(|tx| { tx.edit::<Overlay>(t.page).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN); });
    assert!(has(&s, t.other), "behind a modal");
    s.commit(|tx| { tx.edit::<Overlay>(t.page).options(OverlayFlags::empty()); });
    assert!(has(&s, t.other), "in front again");

    // The role of a button makes it one.
    s.commit(|tx| { tx.edit::<Accessibility>(t.deep).role(Some(AriaRole::Button)); });
    let focusable = |id: NodeId| focusable(&s.rt, id);
    assert_eq!(focusable(t.deep), NV_FOCUSABLE_NONE, "it is in the closed overlay");
    assert_eq!(focusable(t.other), NV_FOCUSABLE_HOST_MARK);
}

#[test]
fn a_role_makes_a_button_in_a_frame_that_changes_nothing_else() {
    let mut s = Session::new();
    let t = s.mount(|_, _| {});
    s.commit(|tx| { tx.edit::<Accessibility>(t.deep).label("Send"); });
    assert_eq!(focusable(&s.rt, t.deep), NV_FOCUSABLE_NONE);
    s.commit(|tx| { tx.edit::<Accessibility>(t.deep).role(Some(AriaRole::Button)); });
    assert_eq!(focusable(&s.rt, t.deep), NV_FOCUSABLE_HOST_MARK);
}

/// An ancestor takes over what a node below it said, in one frame, and the other way round: nobody has another state.
#[test]
fn a_state_that_comes_from_elsewhere_now_is_no_news() {
    for p in PROPERTIES {
        let mut s = Session::new();
        let t = s.mount(|_, _| {});
        s.commit(|tx| (p.on)(tx, t.list));
        s.commit(|tx| {
            (p.off)(tx, t.list);
            (p.on)(tx, t.page);
        });
        assert_eq!(s.dirty_below(&[t.page, t.list]), indexes(&[t.page, t.list, t.own, t.deep]), "{} from above", p.name);
        s.commit(|tx| {
            (p.off)(tx, t.page);
            (p.on)(tx, t.list);
        });
        assert_eq!(s.dirty_below(&[t.page, t.list]), indexes(&[t.page, t.list, t.own, t.deep]), "{} from below", p.name);
    }
}

#[test]
fn another_order_of_the_children_hides_and_shows_what_is_in_them() {
    let mut s = Session::new();
    let t = s.mount(|_, _| {});
    s.commit(|tx| {
        for id in [t.list, t.own] {
            let mut patch = RowPatch::new();
            patch.set(Visual::VISIBILITY, Visibility::Hidden);
            let rule = StyleRule::new(RulePredicate::default().with_structural(StructuralFlags::NOT_FIRST_CHILD), patch);
            tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![rule])));
        }
    });
    s.commit(|tx| tx.set_children(t.page, &[t.own, t.list]));
    assert_eq!(s.dirty(), indexes(&[t.page, t.list, t.row, t.cell, t.own, t.deep]));
}
