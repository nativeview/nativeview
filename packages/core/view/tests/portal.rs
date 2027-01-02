//! `Portal` and `PortalTarget`: where a content is shown, whose it is, and that it moves without being made again.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{LocalSignal, on_cleanup, provide_context, try_use_context};
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::growth::assert_linear;
use nativeview_test_support::measure_allocs;
use nativeview_view::{
    AnyView, For, KeepAliveSwitch, Node, Portal, PortalKey, PortalShow, PortalTarget,
    ReactiveSurface, Show, View, provide_portal_scope,
};

nativeview_test_support::install_counting_allocator!();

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
fn without_a_place_a_content_waits_or_stands_where_it_is_declared() {
    let mut page = Page::new(switches, |[there, is_placed]| {
        // The box around the place goes away together with it, and must not take the contents along.
        named("root")
            .child(when(there, || {
                AnyView::new(named("bar").child(PortalTarget::new(PLACE)))
            }))
            .child(named("a").child(Portal::new(PLACE, named("waits"))))
            .child(
                named("b").child(
                    Portal::new(PLACE, named("stays"))
                        .or_here()
                        .is_placed(is_placed),
                ),
            )
    });
    let nodes = (page.id("waits"), page.id("stays"));
    for _ in 0..2 {
        assert_eq!(page.inside("bar"), ["waits", "stays"]);
        assert!(page.inside("b").is_empty());
        page.act(|[_, is_placed]| assert!(is_placed.peek()));
        page.act(|[there, _]| there.set(false));
        assert_eq!(
            (page.inside("a"), page.inside("b")),
            (vec![], vec!["stays".to_owned()])
        );
        page.act(|[there, is_placed]| {
            assert!(!is_placed.peek());
            there.set(true);
        });
    }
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

/// Pages that stay alive while they are hidden.
fn pages(page: LocalSignal<u32>, view: impl Fn(u32) -> Node + 'static) -> Node {
    Node::new().child(KeepAliveSwitch::new(
        move || page.get(),
        move |&number: &u32| view(number),
    ))
}

#[test]
fn a_place_in_a_hidden_page_gives_its_contents_to_the_page_that_is_seen() {
    let made = Rc::new(Cell::new(0));
    let count = Rc::clone(&made);
    let mut page = Page::new(
        || LocalSignal::new(0_u32),
        move |shown| {
            let places = pages(shown, |number| {
                let other = named(&format!("empty-{number}"));
                named(&format!("bar-{number}")).child(PortalTarget::new(PLACE).otherwise(other))
            });
            count.set(count.get() + 1);
            Node::new()
                .child(places)
                .child(Portal::new(PLACE, named("content")))
        },
    );
    let id = page.id("content");
    assert_eq!(page.inside("bar-0"), ["content"]);
    for (number, other) in [(1, 0), (0, 1), (1, 0), (0, 1)] {
        page.act(|shown| shown.set(number));
        assert_eq!(
            page.inside(&format!("bar-{number}")),
            ["content"],
            "the page that is seen"
        );
        assert_eq!(
            page.inside(&format!("bar-{other}")),
            [format!("empty-{other}")],
            "the hidden one"
        );
        assert_eq!(page.id("content"), id, "the same nodes");
    }
    assert_eq!(made.get(), 1);
}

#[test]
fn what_a_hidden_page_declares_is_not_shown_outside_of_it() {
    for show in [PortalShow::All, PortalShow::Newest] {
        let mut page = Page::new(
            || LocalSignal::new(0_u32),
            move |shown| {
                let contents = pages(shown, |number| {
                    Node::new().child(Portal::new(PLACE, named(&format!("status-{number}"))))
                });
                let bar = named("bar").child(PortalTarget::new(PLACE).show(show));
                Node::new().child(contents).child(bar)
            },
        );
        assert_eq!(page.inside("bar"), ["status-0"]);
        for number in [1, 0, 2, 1, 0] {
            page.act(|shown| shown.set(number));
            assert_eq!(page.inside("bar"), [format!("status-{number}")], "{show:?}");
        }
    }
}

#[test]
fn what_a_hidden_page_shows_in_itself_stays_in_it() {
    let mut page = Page::new(
        || LocalSignal::new(0_u32),
        |shown| {
            pages(shown, |number| {
                named(&format!("page-{number}"))
                    .child(named(&format!("bar-{number}")).child(PortalTarget::new(PLACE)))
                    .child(Portal::new(PLACE, named(&format!("status-{number}"))))
            })
        },
    );
    assert_eq!(page.inside("bar-0"), ["status-0"]);
    page.act(|shown| shown.set(1));
    assert_eq!(page.inside("bar-1"), ["status-1"]);
    assert_eq!(page.inside("bar-0"), ["status-0"], "nothing takes it out");
    page.act(|shown| shown.set(0));
    assert_eq!(
        (page.inside("bar-0"), page.inside("bar-1")),
        (vec!["status-0".to_owned()], vec!["status-1".to_owned()])
    );
}

#[test]
fn a_place_of_a_hidden_page_counts_for_nothing() {
    let mut page = Page::new(
        || (LocalSignal::new(0_u32), LocalSignal::new(true)),
        |(shown, is_there)| {
            let places = pages(shown, move |number| {
                named(&format!("bar-{number}"))
                    .child(when(is_there, || AnyView::new(PortalTarget::new(PLACE))))
            });
            let content = Portal::new(PLACE, named("content")).or_here();
            let content = named("here").child(content);
            named("all").child(places).child(content)
        },
    );
    page.act(|(shown, _)| shown.set(1));
    assert_eq!(page.inside("bar-1"), ["content"]);
    assert!(page.inside("here").is_empty());
    // Only the hidden page still has its place: its condition is not looked at while it is suspended.
    page.act(|(_, is_there)| is_there.set(false));
    assert_eq!(
        page.inside("here"),
        ["content"],
        "no page that is seen has a place"
    );
    assert_eq!(page.inside("bar-0"), Vec::<String>::new());
    page.act(|(shown, _)| shown.set(0));
    assert_eq!(page.inside("bar-0"), Vec::<String>::new(), "now it knows");
    page.act(|(_, is_there)| is_there.set(true));
    assert_eq!(page.inside("bar-0"), ["content"]);
    assert!(page.inside("here").is_empty());
}

#[test]
fn a_portal_in_the_content_of_another_one_is_the_newer_one() {
    let inner = || AnyView::new(Portal::new(PLACE, named("inner")));
    let mut page = Page::new(
        || LocalSignal::new(true),
        move |inside| {
            let bar = named("bar").child(PortalTarget::new(PLACE).show(PortalShow::Newest));
            let outer = named("outer").child(when(inside, inner));
            Node::new().child(bar).child(Portal::new(PLACE, outer))
        },
    );
    assert_eq!(page.inside("bar"), ["inner"], "declared at once");
    page.act(|inside| inside.set(false));
    assert_eq!(page.inside("bar"), ["outer"]);
    page.act(|inside| inside.set(true));
    assert_eq!(page.inside("bar"), ["inner"], "declared later");
}

#[test]
fn a_place_inside_of_a_content_leaves_it_where_it_was() {
    for at_once in [true, false] {
        let mut page = Page::new(
            move || LocalSignal::new(at_once),
            |on| {
                let own = named("own").child(when(on, || AnyView::new(PortalTarget::new(PLACE))));
                Node::new()
                    .child(named("bar").child(PortalTarget::new(PLACE)))
                    .child(Portal::new(PLACE, named("content").child(own)))
                    .child(Portal::new(PLACE, named("other")))
            },
        );
        page.act(|on| on.set(true));
        assert_eq!(
            page.inside("bar"),
            ["content"],
            "the last place that is not inside of it"
        );
        assert_eq!(
            page.inside("own"),
            ["other"],
            "for others it is the last one"
        );
        page.act(|on| on.set(false));
        assert_eq!(page.inside("bar"), ["content", "other"]);
    }
}

#[test]
fn a_place_inside_of_a_content_is_for_others_only() {
    let content = || named("content").child(named("own").child(PortalTarget::new(PLACE)));
    let mut page = Page::new(switches, move |[_, newer]| {
        named("root")
            .child(named("bar").child(PortalTarget::new(PLACE)))
            .child(named("here").child(Portal::new(PLACE, content()).or_here()))
            .child(when(newer, || {
                AnyView::new(Portal::new(PLACE, named("newer")))
            }))
    });
    assert_eq!(page.inside("bar"), ["content"], "its own place is the last one, but not for it");
    assert_eq!(page.inside("own"), ["newer"]);
    page.act(|[_, newer]| newer.set(false));
    assert_eq!(page.inside("bar"), ["content"]);
    assert!(page.inside("own").is_empty() && page.inside("here").is_empty());
}

#[test]
fn what_stood_where_it_is_declared_gives_way_to_a_newer_one() {
    let make = || [LocalSignal::new(false), LocalSignal::new(true)];
    let mut page = Page::new(make, |[there, newer]| {
        named("root")
            .child(when(there, || {
                AnyView::new(named("bar").child(PortalTarget::new(PLACE).show(PortalShow::Newest)))
            }))
            .child(named("here").child(Portal::new(PLACE, named("first")).or_here()))
            .child(when(newer, || {
                AnyView::new(Portal::new(PLACE, named("newer")))
            }))
    });
    for _ in 0..2 {
        assert_eq!(page.inside("here"), ["first"]);
        page.act(|[there, _]| there.set(true));
        assert_eq!(page.inside("bar"), ["newer"]);
        assert!(page.inside("here").is_empty());
        page.act(|[there, _]| there.set(false));
    }
}

#[test]
fn behind_a_newer_one_a_content_does_not_go_home() {
    let mut page = Page::new(switches, |[_, newer]| {
        named("root")
            .child(named("bar").child(PortalTarget::new(PLACE).show(PortalShow::Newest)))
            .child(named("here").child(Portal::new(PLACE, named("first")).or_here()))
            .child(when(newer, || {
                AnyView::new(Portal::new(PLACE, named("newer")).or_here())
            }))
    });
    assert_eq!(page.inside("bar"), ["newer"]);
    assert!(page.inside("here").is_empty());
    page.act(|[_, newer]| newer.set(false));
    assert_eq!(page.inside("bar"), ["first"]);
}

#[test]
fn a_key_that_nobody_uses_any_more_leaves_nothing_behind() {
    let mut page = Page::new(
        || LocalSignal::new(false),
        |on| {
            Node::new().child(when(on, || {
                let key = PortalKey::unique();
                let portal = Portal::new(key, named("content")).or_here();
                AnyView::new(named("both").child(PortalTarget::new(key)).child(portal))
            }))
        },
    );
    let mut cycles = |count: usize| {
        for _ in 0..count {
            page.act(|on| on.set(true));
            page.act(|on| on.set(false));
        }
    };
    cycles(100);
    let ((), stats) = measure_allocs(|| cycles(1_000));
    assert!(stats.allocs > 1_000, "it is measured");
    assert!(
        stats.live_bytes < 20_000,
        "{} bytes stay after 1,000 keys",
        stats.live_bytes
    );
}

#[test]
fn many_contents_cost_as_much_as_their_number() {
    assert_linear("contents of one place", 200, |count| {
        let mut page = Page::new(
            move || LocalSignal::new((0..count).collect::<Vec<_>>()),
            |numbers| {
                let contents = For::new(
                    move || numbers.get(),
                    |number: &usize| *number,
                    |_| Portal::new(PLACE, named("content")),
                );
                let bar = named("bar").child(PortalTarget::new(PLACE));
                Node::new().child(contents).child(bar)
            },
        );
        assert_eq!(page.inside("bar").len(), count);
        page.act(move |numbers| numbers.set((1..count).collect()));
        assert_eq!(page.inside("bar").len(), count - 1);
        page.act(|numbers| numbers.set(Vec::new()));
        assert!(page.inside("bar").is_empty());
    });
}
