//! Comprehensive integration tests for `view!` including string interpolation, control flow,
//! closures, turbofish, `ChildrenFn`, `#[cfg]` attrs, and nested `view!`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::{subtree_texts, TextScope};
use nativeview_view::prelude::*;

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct TodoItem {
    id: u32,
    label: String,
}

#[component]
fn RepeatableHost(children: ChildrenFn) -> impl View {
    Node::new().child(children.call()).child(children.call())
}

#[component]
fn GenericBox<T: core::fmt::Display + Clone + 'static>(
    value: Prop<T>,
    children: AnyView,
) -> impl View {
    Node::new()
        .child(Text(move || format!("box:{}", value.get())))
        .child(children)
}

#[component]
fn SlotCard(#[prop(default, strip_option)] footer: Option<AnyView>, children: AnyView) -> impl View {
    let mut n = Node::new().child(children);
    if let Some(f) = footer {
        n = n.child(f);
    }
    n
}

#[component]
fn PairCallbackHost(
    #[prop(optional, strip_option)] on_pair: Option<std::rc::Rc<dyn Fn(i32, i32) -> i32>>,
) -> impl View {
    let sum = on_pair.map_or(0, |f| f(3, 4));
    Text(format!("pair:{sum}"))
}

mod ui {
    use nativeview_view::prelude::*;

    #[component]
    pub fn Badge(label: TextProp) -> impl View {
        Text(label)
    }
}

#[test]
fn primitives_static_and_interpolated_text_reactive_and_local_no_double_move() {
    let count_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let ch = Rc::clone(&count_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let count = Signal::new(1i32);
        *ch.borrow_mut() = Some(count);
        let name = String::from("Alice");
        let local_ref: &str = "borrowed";
        let price = 12.3456f64;

        view! {
            Node(test_id: "root") {
                "static {{braces}}"
                "Count: {count}"
                "Double: {count.get() * 2}"
                "Hello {name}"
                "Again {name} ({local_ref}) ${price:.2} #{count}"
                Text("Explicit {count}", test_id: "explicit-text")
                LeafNode(test_id: "leaf")
            }
        }
    });

    surface.reconcile(FrameId(1));
    let texts = subtree_texts(surface.store(), NodeId::ROOT, TextScope::All);
    assert_eq!(
        texts,
        vec![
            "static {braces}",
            "Count: 1",
            "Double: 2",
            "Hello Alice",
            "Again Alice (borrowed) $12.35 #1",
            "Explicit 1",
        ]
    );

    // Update signal and confirm all reactive interpolations update while static/local stay intact.
    surface.run_in_runtime(|| count_h.borrow().expect("count").set(5));
    surface.reconcile(FrameId(2));
    let texts2 = subtree_texts(surface.store(), NodeId::ROOT, TextScope::All);
    assert_eq!(
        texts2,
        vec![
            "static {braces}",
            "Count: 5",
            "Double: 10",
            "Hello Alice",
            "Again Alice (borrowed) $12.35 #5",
            "Explicit 5",
        ]
    );

    let root = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(surface.store().row::<DebugId>(root).test_id(), "root");
    let leaf = *surface.store().children(root).last().expect("leaf");
    assert_eq!(surface.store().row::<DebugId>(leaf).test_id(), "leaf");
}

#[test]
fn control_flow_if_else_if_and_if_let_reactive() {
    let step_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let opt_h = Rc::new(RefCell::new(None::<Signal<Option<String>>>));
    let sh = Rc::clone(&step_h);
    let oh = Rc::clone(&opt_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let step = Signal::new(0i32);
        let opt = Signal::new(None::<String>);
        *sh.borrow_mut() = Some(step);
        *oh.borrow_mut() = Some(opt);

        view! {
            Node {
                if step.get() == 0 {
                    Text("zero")
                } else if step.get() == 1 {
                    Text("one")
                } else {
                    Text("many")
                }
                if let Some(msg) = opt.get() {
                    Text(msg)
                } else {
                    Text("empty")
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["zero", "empty"]
    );

    surface.run_in_runtime(|| {
        step_h.borrow().expect("step").set(1);
        opt_h.borrow().expect("opt").set(Some(String::from("hello")));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["one", "hello"]
    );

    surface.run_in_runtime(|| {
        step_h.borrow().expect("step").set(9);
        opt_h.borrow().expect("opt").set(Some(String::from("world")));
    });
    surface.reconcile(FrameId(3));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["many", "world"]
    );

    surface.run_in_runtime(|| {
        opt_h.borrow().expect("opt").set(None);
    });
    surface.reconcile(FrameId(4));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["many", "empty"]
    );
}

#[test]
fn control_flow_match_with_guards_empty_arm_cfg_and_reuse() {
    // Intentionally `!PartialEq` to verify MatchSwitch does not require PartialEq/Clone.
    enum Mode {
        Hidden,
        Small(i32),
        Named(String),
    }

    let mode_sig_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let mh = Rc::clone(&mode_sig_h);
    let hidden_mounts = Rc::new(Cell::new(0usize));
    let hm = Rc::clone(&hidden_mounts);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let state = Signal::new(0i32);
        *mh.borrow_mut() = Some(state);
        let hm = Rc::clone(&hm);

        view! {
            Node {
                match {
                    match state.get() {
                        0 | 1 => Mode::Hidden,
                        2 => Mode::Small(3),
                        3 => Mode::Small(50),
                        _ => Mode::Named(String::from("done")),
                    }
                } {
                    #[cfg(test)]
                    Mode::Hidden => {
                        {
                            hm.set(hm.get() + 1);
                            ()
                        }
                    }
                    Mode::Small(n) if n > 10 => Text("big:{n}"),
                    Mode::Small(n) => Text("small:{n}"),
                    Mode::Named(label) => Text(label),
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert!(subtree_texts(surface.store(), NodeId::ROOT, TextScope::All).is_empty());
    assert_eq!(hidden_mounts.get(), 1);

    // State 0 -> 1 stays on the binding-free `Mode::Hidden` arm: must reuse without remount!
    surface.run_in_runtime(|| mode_sig_h.borrow().expect("state").set(1));
    surface.reconcile(FrameId(2));
    assert!(subtree_texts(surface.store(), NodeId::ROOT, TextScope::All).is_empty());
    assert_eq!(hidden_mounts.get(), 1);

    // State 2 -> Small(3) (guard false).
    surface.run_in_runtime(|| mode_sig_h.borrow().expect("state").set(2));
    surface.reconcile(FrameId(3));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["small:3"]
    );

    // State 3 -> Small(50) (guard true).
    surface.run_in_runtime(|| mode_sig_h.borrow().expect("state").set(3));
    surface.reconcile(FrameId(4));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["big:50"]
    );

    // State 4 -> Named("done") (owned binding moved directly into Text).
    surface.run_in_runtime(|| mode_sig_h.borrow().expect("state").set(4));
    surface.reconcile(FrameId(5));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["done"]
    );
}

#[test]
fn control_flow_for_keyed_and_unkeyed() {
    let items_h = Rc::new(RefCell::new(None::<Signal<Vec<TodoItem>>>));
    let ih = Rc::clone(&items_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = Signal::new(vec![
            TodoItem {
                id: 1,
                label: "first".into(),
            },
            TodoItem {
                id: 2,
                label: "second".into(),
            },
        ]);
        *ih.borrow_mut() = Some(items);

        view! {
            Node {
                for row in items key |item| item.id {
                    Text(move || row.get().label)
                }
                for n in 0..2 {
                    "static-{n}"
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["first", "second", "static-0", "static-1"]
    );

    surface.run_in_runtime(|| {
        items_h.borrow().expect("items").set(vec![
            TodoItem {
                id: 2,
                label: "second-updated".into(),
            },
            TodoItem {
                id: 3,
                label: "third".into(),
            },
        ]);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["second-updated", "third", "static-0", "static-1"]
    );
}

#[test]
fn nested_view_multi_param_closures_turbofish_paths_cfg_and_children_fn() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            Node(
                #[cfg(test)]
                test_id: "outer",
            ) {
                #[cfg(test)]
                ui::Badge("qualified")
                #[cfg(not(test))]
                ui::Badge("never")
                GenericBox::<i32>(42) {
                    "inside-generic"
                }
                RepeatableHost {
                    "repeated"
                }
                SlotCard(footer: view! { Text("nested-footer") }) {
                    Text("card-body")
                }
                PairCallbackHost(on_pair: Rc::new(|x, y| x + y))
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec![
            "qualified",
            "box:42",
            "inside-generic",
            "repeated",
            "repeated",
            "card-body",
            "nested-footer",
            "pair:7",
        ]
    );
}

#[test]
fn match_bare_unit_arm_and_non_closure_for_key_expression() {
    let flag_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let fh = Rc::clone(&flag_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let flag = Signal::new(false);
        *fh.borrow_mut() = Some(flag);
        let items = vec![
            TodoItem {
                id: 10,
                label: "ten".into(),
            },
            TodoItem {
                id: 20,
                label: "twenty".into(),
            },
        ];

        view! {
            Node {
                match flag.get() {
                    false => (),
                    true => Text("active"),
                }
                for item in items.clone() key item.id {
                    Text(move || item.get().label)
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["ten", "twenty"]
    );

    surface.run_in_runtime(|| flag_h.borrow().expect("flag").set(true));
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["active", "ten", "twenty"]
    );
}
