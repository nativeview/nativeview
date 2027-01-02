//! `Portal` and `PortalTarget`: where a content is shown, whose it is, and that it moves without being made again.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{LocalSignal, on_cleanup, provide_context, try_use_context};
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::DebugId;
use nativeview_view::{
    AnyView, Node, Portal, PortalKey, PortalShow, PortalTarget, ReactiveSurface, Show, View,
    provide_portal_scope,
};

const PLACE: PortalKey = PortalKey::new("place");

struct Page<S> {
    surface: ReactiveSurface,
    signals: S,
    frame: u64,
}

impl<S: Copy + 'static> Page<S> {
    fn new<V: View + 'static>(
        make: impl FnOnce() -> S + 'static,
        view: impl FnOnce(S) -> V + 'static,
    ) -> Self {
        nativeview_tables::tables::register_core_tables();
        let slot = Rc::new(Cell::new(None));
        let filled = Rc::clone(&slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let signals = make();
            filled.set(Some(signals));
            view(signals)
        });
        surface.reconcile(FrameId(1));
        Self {
            surface,
            signals: slot.get().expect("rendered"),
            frame: 1,
        }
    }

    fn act(&mut self, f: impl FnOnce(S)) {
        let signals = self.signals;
        self.surface.in_root_scope(|| f(signals));
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    fn id(&self, name: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(name)
    }

    /// The names of the children of `name`, in order.
    fn inside(&self, name: &str) -> Vec<String> {
        let store = self.surface.store();
        let children = store.children(self.id(name).expect(name));
        children
            .iter()
            .filter_map(|&id| Some(store.try_row::<DebugId>(id)?.test_id().to_owned()))
            .collect()
    }
}

fn named(name: &str) -> Node {
    Node::new().test_id(name.to_owned())
}

fn when(on: LocalSignal<bool>, view: impl Fn() -> AnyView + 'static) -> impl View {
    Show::new(move || on.get(), view)
}

/// Two switches: the first for the target or targets, the second for the content or contents.
fn switches() -> [LocalSignal<bool>; 2] {
    [LocalSignal::new(true), LocalSignal::new(true)]
}

#[test]
fn a_content_appears_elsewhere_whichever_comes_first() {
    for target_first in [true, false] {
        let mut page = Page::new(switches, move |[there, on]| {
            let place = named("bar").child(when(there, || AnyView::new(PortalTarget::new(PLACE))));
            let body =
                named("body").child(when(on, || AnyView::new(Portal::new(PLACE, named("text")))));
            let root = named("root");
            if target_first {
                root.child(place).child(body)
            } else {
                root.child(body).child(place)
            }
        });
        assert_eq!(
            (page.inside("bar"), page.inside("body")),
            (vec!["text".to_owned()], vec![])
        );
        page.act(|[_, on]| on.set(false));
        assert!(page.inside("bar").is_empty() && page.id("text").is_none());
        page.act(|[_, on]| on.set(true));
        assert_eq!(page.inside("bar"), ["text"]);
    }
}

#[test]
fn several_contents_stand_in_order_or_the_newest_wins_and_gives_way_again() {
    for (show, both, one) in [
        (PortalShow::All, vec!["second", "first"], vec!["first"]),
        (PortalShow::Newest, vec!["second"], vec!["first"]),
    ] {
        let mut page = Page::new(switches, move |[_, second]| {
            named("root")
                .child(named("bar").child(PortalTarget::new(PLACE).show(show)))
                .child(Portal::new(PLACE, named("first")))
                .child(when(second, || {
                    AnyView::new(Portal::new(PLACE, named("second")).order(-1))
                }))
        });
        assert_eq!(page.inside("bar"), both);
        let mut first = None;
        for _ in 0..2 {
            page.act(|[_, second]| second.set(false));
            assert_eq!(page.inside("bar"), one);
            assert_eq!(
                page.id("first"),
                *first.get_or_insert(page.id("first")),
                "it was only away"
            );
            page.act(|[_, second]| second.set(true));
            assert_eq!(page.inside("bar"), both);
        }
    }
}

#[test]
fn a_place_shows_something_else_while_it_has_no_content() {
    let mut page = Page::new(switches, |[_, on]| {
        named("root")
            .child(named("bar").child(PortalTarget::new(PLACE).otherwise(named("ready"))))
            .child(when(on, || AnyView::new(Portal::new(PLACE, named("text")))))
    });
    assert_eq!(page.inside("bar"), ["text"]);
    page.act(|[_, on]| on.set(false));
    assert_eq!(page.inside("bar"), ["ready"]);
}

#[test]
fn without_a_place_a_content_waits_and_something_else_can_stand_where_it_is_declared() {
    let mut page = Page::new(switches, |[there, _]| {
        // The box around the place goes away together with it, and must not take the contents along.
        named("root")
            .child(when(there, || {
                AnyView::new(named("bar").child(PortalTarget::new(PLACE)))
            }))
            .child(named("a").child(Portal::new(PLACE, named("waits"))))
            .child(
                named("b").child(Portal::new(PLACE, named("stays")).otherwise(|| named("instead"))),
            )
    });
    let nodes = (page.id("waits"), page.id("stays"));
    assert_eq!(page.inside("bar"), ["waits", "stays"]);
    page.act(|[there, _]| there.set(false));
    assert_eq!(
        (page.inside("a"), page.inside("b")),
        (vec![], vec!["instead".to_owned()])
    );
    page.act(|[there, _]| there.set(true));
    assert_eq!(page.inside("bar"), ["waits", "stays"]);
    assert!(page.inside("b").is_empty());
    assert_eq!(
        (page.id("waits"), page.id("stays")),
        nodes,
        "nothing was made again"
    );
}

#[test]
fn one_view_moves_between_two_places_and_is_made_once() {
    let made = Rc::new(Cell::new(0));
    let counted = Rc::clone(&made);
    let mut page = Page::new(switches, move |[left, _]| {
        let notes = PortalKey::unique();
        let place = move |name: &'static str| {
            move || AnyView::new(named(name).child(PortalTarget::new(notes)))
        };
        counted.set(counted.get() + 1);
        named("root")
            .child(Portal::new(notes, named("notes").child(named("note"))))
            .child(Show::new(move || left.get(), place("left")))
            .child(Show::new(move || !left.get(), place("right")))
    });
    let nodes = (page.id("notes"), page.id("note"));
    for (left, name) in [(false, "right"), (true, "left"), (false, "right")] {
        page.act(|[signal, _]| signal.set(left));
        assert_eq!(page.inside(name), ["notes"]);
        assert_eq!((page.id("notes"), page.id("note")), nodes);
    }
    assert_eq!(made.get(), 1);
}

#[test]
fn of_two_places_the_last_one_has_the_contents_until_it_goes() {
    let mut page = Page::new(switches, |[second, _]| {
        named("root")
            .child(named("one").child(PortalTarget::new(PLACE).otherwise(named("empty"))))
            .child(when(second, || {
                AnyView::new(named("two").child(PortalTarget::new(PLACE)))
            }))
            .child(Portal::new(PLACE, named("text")))
    });
    assert_eq!(
        (page.inside("one"), page.inside("two")),
        (vec!["empty".to_owned()], vec!["text".to_owned()])
    );
    page.act(|[second, _]| second.set(false));
    assert_eq!(page.inside("one"), ["text"]);
}

#[test]
fn a_content_has_the_context_and_the_lifetime_of_where_it_is_declared() {
    let (seen, ended) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (s, e) = (Rc::clone(&seen), Rc::clone(&ended));
    let mut page = Page::new(switches, move |[_, on]| {
        named("root")
            .child(named("bar").child(PortalTarget::new(PLACE)))
            .child(when(on, move || {
                provide_context(7u32);
                let (seen, ended) = (Rc::clone(&s), Rc::clone(&e));
                let asks = move || {
                    seen.set(try_use_context::<u32>().unwrap_or(0));
                    let ended = Rc::clone(&ended);
                    on_cleanup(move || ended.set(ended.get() + 1));
                    AnyView::new(named("text"))
                };
                AnyView::new(Portal::new(PLACE, Show::new(|| true, asks)))
            }))
    });
    assert_eq!((seen.get(), ended.get()), (7, 0));
    page.act(|[_, on]| on.set(false));
    assert_eq!(ended.get(), 1);
}

#[test]
fn a_scope_keeps_its_keys_to_itself() {
    let mut page = Page::new(switches, |[there, _]| {
        let half = move |bar: &'static str, text: &'static str, there: LocalSignal<bool>| {
            Show::new(
                || true,
                move || {
                    provide_portal_scope();
                    AnyView::new(
                        Node::new()
                            .child(
                                named(bar)
                                    .child(when(there, || AnyView::new(PortalTarget::new(PLACE)))),
                            )
                            .child(Portal::new(PLACE, named(text))),
                    )
                },
            )
        };
        Node::new()
            .child(half("bar-1", "text-1", there))
            .child(half("bar-2", "text-2", LocalSignal::new(true)))
    });
    assert_eq!(
        (page.inside("bar-1"), page.inside("bar-2")),
        (vec!["text-1".to_owned()], vec!["text-2".to_owned()])
    );
    page.act(|[there, _]| there.set(false));
    assert!(page.inside("bar-1").is_empty());
    assert_eq!(page.inside("bar-2"), ["text-2"]);
}

#[test]
fn a_place_inside_of_its_own_content_shows_nothing_and_breaks_nothing() {
    let mut page = Page::new(switches, |_| {
        named("root")
            .child(Portal::new(
                PLACE,
                named("loop").child(PortalTarget::new(PLACE)),
            ))
            .child(named("after"))
    });
    page.act(|_| {});
    assert_eq!(page.inside("root"), ["after"]);
}
