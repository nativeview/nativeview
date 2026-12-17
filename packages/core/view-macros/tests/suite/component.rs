//! Integration tests for `#[component]` covering required/default/optional/into/strip_option
//! props, `Prop`/`OptProp`/`TextProp`/`OptTextProp`/`AnyView`/`ChildrenFn`, lazy child-scope
//! mounting, positional `::new(...)`, typestate `::builder()`, generics, early return, and 1:1
//! `view!` invocation.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{current_scope_id, on_cleanup, ScopeId, Signal};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_view::prelude::*;

fn collect_texts(store: &NodeStore, node: NodeId, out: &mut Vec<String>) {
    if store.has::<TextContent>(node) {
        out.push(store.row::<TextContent>(node).text().to_owned());
    }
    for &child in store.children(node) {
        collect_texts(store, child, out);
    }
}

fn root_texts(store: &NodeStore) -> Vec<String> {
    let mut out = Vec::new();
    collect_texts(store, NodeId::ROOT, &mut out);
    out
}

#[component]
pub fn FullPropsCard(
    title: TextProp,
    count: Prop<i32>,
    #[prop(default)] badge: OptTextProp,
    #[prop(default = 10)] limit: Prop<i32>,
    #[prop(optional)] highlighted: bool,
    #[prop(optional, strip_option, into)] subtitle: Option<String>,
    children: AnyView,
) -> impl View {
    let sub = subtitle.unwrap_or_else(|| "none".to_owned());
    let flag = if highlighted { "hi" } else { "lo" };
    view! {
        Node {
            Text(title)
            Text(move || format!("{}/{}", count.get(), limit.get()))
            Text(move || badge.get().unwrap_or_else(|| "no-badge".into()))
            Text(format!("{flag}:{sub}")),
            {children}
        }
    }
}

#[component]
fn LazyScopeProbe(
    mounted: Rc<Cell<bool>>,
    disposed: Rc<Cell<bool>>,
    seen_scope: Rc<Cell<Option<ScopeId>>>,
) -> impl View {
    mounted.set(true);
    seen_scope.set(Some(current_scope_id()));
    let d = Rc::clone(&disposed);
    on_cleanup(move || d.set(true));
    view! { Text("probe-live") }
}

#[component]
fn EarlyReturnComp(show_body: bool) -> AnyView {
    if !show_body {
        return view! { Text("early") }.into_any_view();
    }
    view! { Text("normal") }.into_any_view()
}

#[component]
fn ZeroRequiredComp(
    #[prop(default = "default-label")] label: TextProp,
    #[prop(optional)] count: i32,
) -> impl View {
    view! { Text(move || format!("{}:{count}", label.get())) }
}

#[component]
fn GenericValueComp<T: core::fmt::Display + Clone + 'static>(
    val: Prop<T>,
    #[prop(default)] opt: OptProp<T>,
) -> impl View {
    view! {
        Node {
            Text(move || format!("v={}", val.get()))
            Text(move || match opt.get() {
                Some(o) => format!("o={o}"),
                None => "o=none".to_owned(),
            })
        }
    }
}

#[component]
fn DialogLike(open: Prop<bool>, children: ChildrenFn) -> impl View {
    view! {
        if open.get() {
            {children.call()}
        }
    }
}

#[test]
fn component_lazy_mount_and_child_scope_disposal() {
    let mounted = Rc::new(Cell::new(false));
    let disposed = Rc::new(Cell::new(false));
    let seen_scope = Rc::new(Cell::new(None::<ScopeId>));

    // Constructing the component struct must be strictly lazy (body NOT executed yet!).
    let comp = LazyScopeProbe::new(
        Rc::clone(&mounted),
        Rc::clone(&disposed),
        Rc::clone(&seen_scope),
    );
    assert!(!mounted.get(), "component body must not run before View::mount");

    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sh = Rc::clone(&show_h);
    let comp_slot = Rc::new(RefCell::new(Some(comp)));

    let m_outer = Rc::clone(&mounted);
    let d_outer = Rc::clone(&disposed);
    let s_outer = Rc::clone(&seen_scope);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sh.borrow_mut() = Some(show);
        let parent_scope = current_scope_id();
        let comp_slot = Rc::clone(&comp_slot);
        let m2 = Rc::clone(&m_outer);
        let d2 = Rc::clone(&d_outer);
        let s2 = Rc::clone(&s_outer);

        assert_eq!(parent_scope, ScopeId::ROOT);
        Show::new(show, move || {
            if let Some(c) = comp_slot.borrow_mut().take() {
                c
            } else {
                LazyScopeProbe::new(Rc::clone(&m2), Rc::clone(&d2), Rc::clone(&s2))
            }
        })
    });

    surface.reconcile(FrameId(1));
    assert!(mounted.get(), "component body must run on View::mount");
    assert!(!disposed.get());
    let child_scope = seen_scope.get().expect("component scope recorded");
    assert_ne!(
        child_scope,
        ScopeId::ROOT,
        "component must mount inside its own fresh child ScopeId"
    );
    assert_eq!(root_texts(surface.store()), vec!["probe-live"]);

    // Hide the `Show` branch: component's child scope and cleanup must run.
    surface.run_in_runtime(|| show_h.borrow().expect("show").set(false));
    surface.reconcile(FrameId(2));
    assert!(disposed.get(), "component child scope cleanup must fire on unmount");
    assert!(root_texts(surface.store()).is_empty());
}

#[test]
fn component_positional_new_view_sugar_and_reactive_props() {
    let count_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let ch = Rc::clone(&count_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let count = Signal::new(3i32);
        *ch.borrow_mut() = Some(count);

        view! {
            FullPropsCard("Orders", count, badge: "NEW", highlighted: true, subtitle: "today") {
                Text("child-item")
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        root_texts(surface.store()),
        vec!["Orders", "3/10", "NEW", "hi:today", "child-item"]
    );

    surface.run_in_runtime(|| count_h.borrow().expect("count").set(7));
    surface.reconcile(FrameId(2));
    assert_eq!(
        root_texts(surface.store()),
        vec!["Orders", "7/10", "NEW", "hi:today", "child-item"]
    );
}

#[test]
fn component_typestate_builder_build_and_direct_view_impl() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        // 1) `.build()` collapses builder to concrete `FullPropsCard`
        let built: FullPropsCard = FullPropsCard::builder()
            .title("Built")
            .count(1)
            .limit(5)
            .build();

        // 2) Direct `View` impl on complete builder without calling `.build()`
        let direct = FullPropsCard::builder()
            .count(2)
            .title("Direct")
            .badge("OK")
            .children(Text("builder-child"));

        // 3) Zero-required component builder + defaults
        let zero_req = ZeroRequiredComp::builder().count(9).build();

        Node::new().child(built).child(direct).child(zero_req)
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        root_texts(surface.store()),
        vec![
            "Built",
            "1/5",
            "no-badge",
            "lo:none",
            "Direct",
            "2/10",
            "OK",
            "lo:none",
            "builder-child",
            "default-label:9",
        ]
    );
}

#[test]
fn component_generics_early_return_and_children_fn() {
    let open_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let oh = Rc::clone(&open_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = Signal::new(false);
        *oh.borrow_mut() = Some(open);

        view! {
            Node {
                GenericValueComp::<i32>(11, opt: 22)
                EarlyReturnComp(false)
                EarlyReturnComp(true)
                DialogLike(open) {
                    Text("dialog-body")
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        root_texts(surface.store()),
        vec!["v=11", "o=22", "early", "normal"]
    );

    surface.run_in_runtime(|| open_h.borrow().expect("open").set(true));
    surface.reconcile(FrameId(2));
    assert_eq!(
        root_texts(surface.store()),
        vec!["v=11", "o=22", "early", "normal", "dialog-body"]
    );
}

/// Raw-identifier props (`r#type`, `r#move`): generated setter/helper names (`__nv_set_type`) must
/// strip the `r#` prefix while the public builder method keeps the raw name.
#[component]
pub fn RawIdentProps(
    r#match: TextProp,
    #[prop(default)] r#type: OptTextProp,
    #[prop(optional, strip_option, into)] r#move: Option<String>,
) -> impl View {
    let kind = r#type.get().unwrap_or_else(|| "no-type".into());
    let step = r#move.unwrap_or_else(|| "no-move".to_owned());
    view! {
        Text(r#match)
        Text(kind)
        Text(step)
    }
}

#[test]
fn component_raw_identifier_props() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let built = RawIdentProps::builder()
            .r#match("m")
            .r#type("gauge")
            .r#move("left")
            .build();
        let defaults = RawIdentProps::builder().r#match("d");
        let sugar = view! { RawIdentProps("s", r#type: "t") };
        Node::new().child(built).child(defaults).child(sugar)
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        root_texts(surface.store()),
        vec!["m", "gauge", "left", "d", "no-type", "no-move", "s", "t", "no-move"]
    );
}
