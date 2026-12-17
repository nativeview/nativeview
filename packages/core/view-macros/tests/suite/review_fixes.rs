//! Regression tests covering adversarial review findings across `view!` and `#[component]`
//! (#2, #3, #4, #5, #7, #8, #10, #11, #12, #14, #15, #16, #17, #19).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{use_shared_atom, use_shared_signal, SharedAtom, SharedSignal, Signal};
use nativeview_store::NodeId;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::{subtree_texts, TextScope};
use nativeview_view::prelude::*;

// ===========================================================================
// Finding #2 & #16: MatchSwitch arm body untrack & uppercase payload binding
// ===========================================================================

#[test]
#[allow(non_snake_case)]
fn finding2_and_16_match_switch_untracks_arm_body_and_updates_uppercase_payload_bindings() {
    let mode_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let unrelated_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let payload_h = Rc::new(RefCell::new(None::<Signal<Option<i32>>>));
    let mh = Rc::clone(&mode_h);
    let uh = Rc::clone(&unrelated_h);
    let ph = Rc::clone(&payload_h);

    let arm_builds = Rc::new(Cell::new(0usize));
    let ab = Rc::clone(&arm_builds);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mode = Signal::new(0i32);
        let unrelated = Signal::new(100i32);
        let payload = Signal::new(Some(1i32));
        *mh.borrow_mut() = Some(mode);
        *uh.borrow_mut() = Some(unrelated);
        *ph.borrow_mut() = Some(payload);
        let ab = Rc::clone(&ab);

        view! {
            Node {
                match mode.get() {
                    0 => {
                        {
                            ab.set(ab.get() + 1);
                            let snap = unrelated.get();
                            Text(format!("arm0:{snap}"))
                        }
                    }
                    _ => Text("other"),
                }
                match payload.get() {
                    Some(VAL) => Text("upper:{VAL}"),
                    None => Text("none"),
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["arm0:100", "upper:1"]
    );
    assert_eq!(arm_builds.get(), 1);

    // Mutating `unrelated` MUST NOT re-trigger `MatchSwitch` (read inside arm body was untracked!).
    surface.run_in_runtime(|| unrelated_h.borrow().expect("unrelated").set(200));
    surface.reconcile(FrameId(2));
    assert_eq!(arm_builds.get(), 1);
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["arm0:100", "upper:1"]
    );

    // Updating `payload` from `Some(1)` -> `Some(2)` MUST update uppercase payload binding `VAL`!
    surface.run_in_runtime(|| payload_h.borrow().expect("payload").set(Some(2)));
    surface.reconcile(FrameId(3));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["arm0:100", "upper:2"]
    );
}

// ===========================================================================
// Finding #3 & #12: Interpolation specifiers, SharedAtom/SharedSignal, &Signal, move prec$, heuristics
// ===========================================================================

static TEST_ATOM: SharedAtom<i32> = SharedAtom::new(|| 15);
static TEST_VEC_ATOM: SharedAtom<Vec<i32>> = SharedAtom::new(|| vec![10, 20]);

#[test]
fn finding3_and_12_interpolation_debug_hex_bin_exp_shared_ref_precision_and_heuristics() {
    let count_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let float_h = Rc::new(RefCell::new(None::<Signal<f64>>));
    let vec_h = Rc::new(RefCell::new(None::<Signal<Vec<i32>>>));
    let shared_sig = SharedSignal::new(7i32);
    let shared_sig_w = shared_sig.clone();

    let ch = Rc::clone(&count_h);
    let fh = Rc::clone(&float_h);
    let vh = Rc::clone(&vec_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let count = Signal::new(10i32);
        let val = Signal::new(12.3456f64);
        let items = Signal::new(vec![1i32, 2]);
        let atom_h = use_shared_atom(&TEST_ATOM);
        let sig_h = use_shared_signal(&shared_sig);
        let sig_ref: &Signal<i32> = &count;
        let prec: usize = 2;

        *ch.borrow_mut() = Some(count);
        *fh.borrow_mut() = Some(val);
        *vh.borrow_mut() = Some(items);

        view! {
            Node {
                Text("{count:?}")
                Text("{count:x}")
                Text("{count:b}")
                Text("{val:.1e}")
                Text("{val:.prec$}")
                Text("{atom_h}")
                Text("{sig_h:?}")
                Text("{sig_ref}")
                Text("{items.len()}:{items.is_empty()}")
            }
        }
    });

    TEST_ATOM.set(15);
    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec![
            "10",
            "a",
            "1010",
            "1.2e1",
            "12.35",
            "15",
            "7",
            "10",
            "2:false",
        ]
    );

    TEST_ATOM.set(42);
    shared_sig_w.set(99);
    surface.run_in_runtime(|| {
        count_h.borrow().expect("count").set(255);
        float_h.borrow().expect("val").set(3.5);
        vec_h.borrow().expect("items").clear();
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec![
            "255",
            "ff",
            "11111111",
            "3.5e0",
            "3.50",
            "42",
            "99",
            "255",
            "0:true",
        ]
    );
}

// ===========================================================================
// Finding #4 & #19: Keyed `for` local Vec, Range, RangeInclusive, destructured reactivity, handles
// ===========================================================================

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct RowEntry {
    id: u32,
    label: String,
}

#[test]
fn finding4_and_19_for_keyed_local_vec_ranges_destructured_updates_and_shared_handles() {
    let pairs_h = Rc::new(RefCell::new(None::<Signal<Vec<(u32, String)>>>));
    let shared_list = SharedSignal::new(vec![100i32, 200]);
    let shared_list_w = shared_list.clone();
    let ph = Rc::clone(&pairs_h);

    TEST_VEC_ATOM.set(vec![10, 20]);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let local_vec = vec![
            RowEntry {
                id: 1,
                label: "v1".into(),
            },
            RowEntry {
                id: 2,
                label: "v2".into(),
            },
        ];
        let pairs = Signal::new(vec![(1u32, "old".to_owned()), (2u32, "stay".to_owned())]);
        *ph.borrow_mut() = Some(pairs);

        let atom_vec = use_shared_atom(&TEST_VEC_ATOM);
        let shared_vec = use_shared_signal(&shared_list);
        let copy_vec = Prop::Static(vec![7i32, 8]).into_copy();
        let local_range = 0..3;

        view! {
            Node {
                for item in local_vec key item.id {
                    Text(move || item.get().label)
                }
                for i in local_range key i {
                    Text("r:{i}")
                }
                for j in 1..=2 key j {
                    Text("ri:{j}")
                }
                for (id, label) in pairs key *id {
                    Text("p:{id}:{label}")
                }
                for a in atom_vec key a {
                    Text("a:{a}")
                }
                for s in shared_vec key s {
                    Text("s:{s}")
                }
                for c in copy_vec key c {
                    Text("c:{c}")
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec![
            "v1", "v2", "r:0", "r:1", "r:2", "ri:1", "ri:2", "p:1:old", "p:2:stay", "a:10",
            "a:20", "s:100", "s:200", "c:7", "c:8",
        ]
    );

    // Update destructured pair payload on the SAME key `1` AND update SharedAtom/SharedSignal lists!
    TEST_VEC_ATOM.set(vec![30]);
    shared_list_w.set(vec![300]);
    surface.run_in_runtime(|| {
        pairs_h
            .borrow()
            .expect("pairs")
            .set(vec![(1, "new".to_owned()), (2, "stay".to_owned())]);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec![
            "v1", "v2", "r:0", "r:1", "r:2", "ri:1", "ri:2", "p:1:new", "p:2:stay", "a:30",
            "s:300", "c:7", "c:8",
        ]
    );
}

// ===========================================================================
// Finding #5, #7, #8, #11, #14, #15: Raw idents, #[component] attrs & props, named-arg builder,
// LazyChildren non-Copy borrowing, Text cfg args, closure generic return types
// ===========================================================================

mod r#match {
    use nativeview_view::prelude::*;

    /// Documented raw-ident component.
    #[cfg(test)]
    #[allow(dead_code)]
    #[inline]
    #[track_caller]
    #[component]
    pub fn RawInput(
        #[prop(strip_option, into)] r#type: Option<String>,
        #[allow(unused_variables)]
        #[prop(default)]
        unused_hint: i32,
    ) -> impl View {
        Text(r#type.unwrap_or_else(|| "text".into()))
    }
}

#[cfg(not(test))]
#[component]
fn DisabledByCfgComp(req: i32) -> impl View {
    Text(format!("{req}"))
}

#[component]
fn NamedReqCard(
    title: TextProp,
    #[prop(strip_option, into)] badge: Option<String>,
    #[prop(default = Text("default-body"))] children: Option<AnyView>,
) -> impl View {
    let mut n = Node::new().child(Text(title));
    if let Some(b) = badge {
        n = n.child(Text(b));
    }
    if let Some(c) = children {
        n = n.child(c);
    }
    n
}

#[component]
fn RepeatChildren(children: ChildrenFn) -> impl View {
    Node::new().child(children.call()).child(children.call())
}

#[component]
fn PhantomGenericComp<T: 'static>() -> impl View {
    let short = core::any::type_name::<T>()
        .rsplit("::")
        .next()
        .unwrap_or("?");
    Text(short)
}

type EvalPairFn = Rc<dyn Fn(i32, i32) -> Result<i32, ()>>;

#[component]
fn ResultClosureHost(#[prop(strip_option)] on_eval: Option<EvalPairFn>) -> impl View {
    let v = on_eval.and_then(|f| f(2, 3).ok()).unwrap_or(0);
    Text(format!("res:{v}"))
}

#[test]
fn findings_5_7_8_11_14_15_raw_idents_named_required_props_lazy_children_cfg_text_and_generics() {
    let count_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let ch = Rc::clone(&count_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let count = Signal::new(3i32);
        *ch.borrow_mut() = Some(count);
        let shared_msg = String::from("shared");
        let borrowed_ref: &str = "ref";

        view! {
            Node(
                #[cfg(not(test))]
                test_id: "never-set",
            ) {
                r#match::RawInput(r#type: "password")
                NamedReqCard(title: "Hi", #[cfg(test)] badge: "B") {
                    Text("{shared_msg}:{borrowed_ref}")
                }
                NamedReqCard(title: "Second") {
                    Text("{shared_msg}:{count}")
                }
                NamedReqCard(title: "DefaultChild")
                RepeatChildren {
                    Text("rep:{shared_msg}")
                }
                PhantomGenericComp::<u64>()
                Text(
                    #[cfg(test)] "cfg-A:{count}",
                    #[cfg(not(test))] "cfg-B:{count}",
                    test_id: "cfg-t",
                )
                ResultClosureHost(
                    on_eval: Rc::new(move |a, b| -> Result<i32, ()> { Ok(a + b) }),
                )
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec![
            "password",
            "Hi",
            "B",
            "shared:ref",
            "Second",
            "shared:3",
            "DefaultChild",
            "default-body",
            "rep:shared",
            "rep:shared",
            "u64",
            "cfg-A:3",
            "res:5",
        ]
    );

    surface.run_in_runtime(|| count_h.borrow().expect("count").set(9));
    surface.reconcile(FrameId(2));
    let texts = subtree_texts(surface.store(), NodeId::ROOT, TextScope::All);
    assert!(texts.contains(&"shared:9".to_owned()));
    assert!(texts.contains(&"cfg-A:9".to_owned()));

    // Verify `test_id` on `Text(#[cfg(...)] ...)` stayed attached.
    let root = surface.store().children(NodeId::ROOT)[0];
    let has_cfg_t = surface.store().children(root).iter().any(|&id| {
        surface.store().has::<DebugId>(id)
            && surface.store().row::<DebugId>(id).test_id() == "cfg-t"
    });
    assert!(has_cfg_t);
}

// ===========================================================================
// Finding #10 & #17: Rust 2024 `if` let-chains & multi-branch `if ... else` with non-Copy local
// ===========================================================================

#[test]
fn findings_10_and_17_if_let_chains_and_multi_branch_non_copy_local() {
    let ready_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let opt_h = Rc::new(RefCell::new(None::<Signal<Option<i32>>>));
    let rh = Rc::clone(&ready_h);
    let oh = Rc::clone(&opt_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ready = Signal::new(false);
        let opt = Signal::new(Some(10i32));
        *rh.borrow_mut() = Some(ready);
        *oh.borrow_mut() = Some(opt);
        let label = String::from("hi");

        view! {
            Node {
                if ready.get() && let Some(x) = opt.get() {
                    Text("chain:{x}")
                } else {
                    Text("chain:off")
                }
                if ready.get() {
                    Text("{label}")
                } else {
                    Text("no {label}")
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["chain:off", "no hi"]
    );

    surface.run_in_runtime(|| ready_h.borrow().expect("ready").set(true));
    surface.reconcile(FrameId(2));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["chain:10", "hi"]
    );

    // Updating `opt` while `ready` stays `true` MUST update the let-chain binding `x`!
    surface.run_in_runtime(|| opt_h.borrow().expect("opt").set(Some(42)));
    surface.reconcile(FrameId(3));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["chain:42", "hi"]
    );

    // Toggle back to `false` to ensure multi-branch closure stays reusable!
    surface.run_in_runtime(|| ready_h.borrow().expect("ready").set(false));
    surface.reconcile(FrameId(4));
    assert_eq!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All),
        vec!["chain:off", "no hi"]
    );
}
