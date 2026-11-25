//! Deep behaviour tests of the fine-grained runtime: every frame is decoded by `nve_abi` and
//! applied to the headless mirror (see `common::Harness`).

mod common;

use common::{count, creates, removes, set_children, Harness};
use nve_abi::{encode_keydown_bytes, Command, EventMask, EventPayload, NativeEventKind};
use nve_reactive::{effect, memo, signal, stats, view, Memo, Signal, Surface, View};

/// A row with its own state: proves keyed reuse keeps scopes alive across reorders.
fn row(x: u32) -> View {
    let mut clicks = signal(0u32);
    view! {
        pressable {
            onpress: move |_| clicks += 1,
            text { "row {x} clicks {clicks}" }
        }
    }
}

#[test]
fn keyed_list_reorders_without_recreating_rows_and_keeps_row_state() {
    let items = signal(vec![1u32, 2, 3]);
    let (mut t, _) = Harness::new(move || view! { view { for x in items { view { key: x, {row(x)} } } } });
    assert_eq!(t.texts(), ["row 1 clicks 0", "row 2 clicks 0", "row 3 clicks 0"]);
    let p1 = t.h.node(t.node_with_text("row 1 clicks 0")).unwrap().parent.unwrap();
    assert!(t.press(p1));
    t.frame();
    let list = t.h.node(t.h.node(p1).unwrap().parent.unwrap()).unwrap().parent.unwrap();
    let before = t.h.node(list).unwrap().children.clone();

    items.set(vec![3, 1, 2]);
    let ops = t.frame();
    assert_eq!(creates(&ops), 0);
    assert!(removes(&ops).is_empty());
    assert_eq!(set_children(&ops), vec![(list, vec![before[2], before[0], before[1]])]);
    assert_eq!(t.texts(), ["row 3 clicks 0", "row 1 clicks 1", "row 2 clicks 0"]);

    // Remove: exactly the row's nodes (wrapper, pressable, text) go, plus its signal/effect/handler.
    let s0 = stats();
    items.set(vec![3, 2]);
    let ops = t.frame();
    assert_eq!(removes(&ops).len(), 3);
    let s1 = stats();
    assert_eq!((s0.signals - s1.signals, s0.handlers - s1.handlers, s0.effects - s1.effects), (2, 1, 1));
    assert_eq!(t.texts(), ["row 3 clicks 0", "row 2 clicks 0"]);

    // Insert at the front: only the new row is created.
    items.set(vec![4, 3, 2]);
    let ops = t.frame();
    assert_eq!(creates(&ops), 3);
    assert_eq!(t.texts(), ["row 4 clicks 0", "row 3 clicks 0", "row 2 clicks 0"]);

    // Duplicate keys: the second occurrence gets its own row.
    items.set(vec![2, 2]);
    t.frame();
    assert_eq!(t.texts(), ["row 2 clicks 0", "row 2 clicks 0"]);

    items.set(vec![]);
    let ops = t.frame();
    assert_eq!(set_children(&ops), vec![(list, vec![])]);
    assert!(t.texts().is_empty());
    assert_eq!(stats().handlers, 0);
}

#[test]
fn enumerate_binds_a_reactive_index_updated_in_place() {
    let items = signal(vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]);
    let (mut t, _) = Harness::new(move || {
        view! { view { for (i, name) in items.enumerate() { text { key: "{name}", "{i}:{name}" } } } }
    });
    assert_eq!(t.texts(), ["0:a", "1:b", "2:c"]);
    items.set(vec!["c".into(), "a".into(), "b".into()]);
    let ops = t.frame();
    assert_eq!(creates(&ops), 0);
    assert_eq!(count(&ops, |c| matches!(c, Command::SetText { .. })), 3);
    assert_eq!(t.texts(), ["0:c", "1:a", "2:b"]);
}

#[test]
fn large_list_reverse_and_shuffle_stay_correct() {
    let items: Signal<Vec<u32>> = signal((0..500).collect());
    let (mut t, _) = Harness::new(move || view! { view { for x in items { text { "{x}" } } } });
    let mut v: Vec<u32> = (0..500).rev().collect();
    items.set(v.clone());
    let ops = t.frame();
    assert_eq!(creates(&ops), 0);
    assert_eq!(t.texts(), v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    // Deterministic shuffle + drop every 7th + 50 new keys.
    let mut seed = 0x2545_F491u32;
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        v.swap(i, seed as usize % (i + 1));
    }
    v.retain(|x| x % 7 != 0);
    v.extend(1000..1050);
    items.set(v.clone());
    let ops = t.frame();
    assert_eq!(creates(&ops), 50);
    assert_eq!(removes(&ops).len(), 72);
    assert_eq!(t.texts(), v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
}

#[test]
fn nested_conditionals_switch_branches_and_free_everything() {
    let a = signal(true);
    let b = signal(true);
    let base = stats();
    let (mut t, _) = Harness::new(move || {
        view! {
            view {
                text { "head" }
                if a.get() {
                    view {
                        if b.get() { text { "both" } } else { text { "only a" } }
                        text { "tail a" }
                    }
                } else {
                    text { "none" }
                }
                text { "foot" }
            }
        }
    });
    assert_eq!(t.texts(), ["head", "both", "tail a", "foot"]);
    let mounted = stats();

    b.set(false);
    let ops = t.frame();
    assert_eq!((creates(&ops), removes(&ops).len()), (1, 1));
    assert_eq!(t.texts(), ["head", "only a", "tail a", "foot"]);

    a.set(false);
    let ops = t.frame();
    assert_eq!(removes(&ops).len(), 3, "inner view, inner branch text, tail");
    assert_eq!(t.texts(), ["head", "none", "foot"]);

    // Writing the inner signal while its region is gone does nothing.
    b.set(true);
    assert_eq!(t.frame(), vec![Command::Commit { sync_mount: false }]);

    a.set(true);
    t.frame();
    assert_eq!(t.texts(), ["head", "both", "tail a", "foot"]);
    assert_eq!(stats(), mounted, "no leaked effects/scopes/regions after switching back");
    // Same condition value: the branch is not rebuilt.
    a.set(true);
    assert_eq!(t.frame(), vec![Command::Commit { sync_mount: false }]);
    drop(t);
    assert_eq!(stats().effects, base.effects);
}

#[test]
fn if_inside_for_and_for_inside_if() {
    let show = signal(true);
    let items = signal(vec![1u32, 2, 3, 4]);
    let (mut t, _) = Harness::new(move || {
        view! {
            view {
                if show.get() {
                    view {
                        for x in items {
                            view { key: x, if x % 2 == 0 { text { "even {x}" } } else { text { "odd {x}" } } }
                        }
                    }
                }
            }
        }
    });
    assert_eq!(t.texts(), ["odd 1", "even 2", "odd 3", "even 4"]);
    items.set(vec![4, 1]);
    t.frame();
    assert_eq!(t.texts(), ["even 4", "odd 1"]);
    show.set(false);
    let ops = t.frame();
    assert_eq!(removes(&ops).len(), 5, "list container + 2 rows x (wrapper + text)");
    assert!(t.texts().is_empty());
    show.set(true);
    t.frame();
    assert_eq!(t.texts(), ["even 4", "odd 1"]);
}

#[test]
fn dynamic_styles_patch_only_the_changed_payload() {
    let w = signal(10u32);
    let c = signal("#ff0000");
    let (mut t, ops) = Harness::new(move || {
        view! { view { style: "height: 5px; width: {w}px; background-color: {c}; border-radius: 4px; font-weight: 700;", test_id: "box-{w}" } }
    });
    let id = t.node_with_test_id("box-10");
    let n = t.h.node(id).unwrap();
    assert_eq!(n.layout.width, nve_abi::Dimension::Points(10.0));
    assert_eq!(n.layout.height, nve_abi::Dimension::Points(5.0));
    assert_eq!((n.style.background.r, n.style.border_radius), (255, 4.0));
    assert_eq!(count(&ops, |c| matches!(c, Command::SetLayout { .. } | Command::SetStyle { .. })), 2);
    assert!(ops.iter().any(|c| matches!(c, Command::SetRawProp { key, .. } if key == "font-weight")));

    w.set(30);
    let ops = t.frame();
    assert_eq!(count(&ops, |c| matches!(c, Command::SetLayout { .. })), 1);
    assert_eq!(count(&ops, |c| matches!(c, Command::SetStyle { .. })), 0);
    assert_eq!(t.h.node(id).unwrap().layout.width, nve_abi::Dimension::Points(30.0));
    assert_eq!(t.h.node(id).unwrap().layout.height, nve_abi::Dimension::Points(5.0), "static part kept");

    c.set("#00ff0080");
    let ops = t.frame();
    assert_eq!(count(&ops, |c| matches!(c, Command::SetStyle { .. })), 1);
    let bg = t.h.node(id).unwrap().style.background;
    assert_eq!((bg.r, bg.g, bg.b, bg.a, t.h.node(id).unwrap().style.border_radius), (0, 255, 0, 128, 4.0));
}

#[test]
fn memos_cut_propagation_and_are_fresh_inside_handlers() {
    let n = signal(1u32);
    let parity: Memo<u32> = memo(move || n.get() % 2);
    let runs = signal(0u32);
    let seen = signal(99u32);
    let (mut t, _) = Harness::new(move || {
        effect(move || {
            parity.get();
            runs.update(|r| *r += 1);
        });
        view! {
            pressable {
                onpress: move |_| { n.set(n.get_untracked() + 1); seen.set(parity.get()); },
                text { "parity {parity}" }
            }
        }
    });
    assert_eq!(runs.get_untracked(), 1);
    n.set(3);
    assert_eq!(t.frame(), vec![Command::Commit { sync_mount: false }]);
    assert_eq!(runs.get_untracked(), 1, "memo value unchanged: dependents do not run");
    let p = t.h.node(t.node_with_text("parity 1")).unwrap().parent.unwrap();
    assert!(t.press(p));
    assert_eq!(seen.get_untracked(), 0, "memo pulled inside the handler, before the frame");
    t.frame();
    assert_eq!(t.texts(), ["parity 0"]);
    assert_eq!(runs.get_untracked(), 2);
}

#[test]
fn events_text_keydown_submit_and_masks() {
    let q = signal(String::new());
    let key = signal(String::new());
    let submitted = signal(String::new());
    let (mut t, ops) = Harness::new(move || {
        view! {
            textinput {
                test_id: "q",
                value: "{q}",
                onchange: move |e| q.set(e.value().to_owned()),
                onkeydown: move |e| { let (k, flags) = e.key(); key.set(format!("{k}/{flags}")); },
                onsubmit: move |e| submitted.set(e.value().to_owned()),
            }
        }
    });
    let id = t.node_with_test_id("q");
    let mask = ops.iter().find_map(|c| if let Command::SetEventMask { mask, .. } = c { Some(*mask) } else { None }).unwrap();
    assert_eq!(mask, EventMask::TEXT_CHANGE | EventMask::CUSTOM);

    assert!(t.send(id, NativeEventKind::TextChange, EventPayload::Text("héllo".into())));
    let ops = t.frame();
    assert!(ops.contains(&Command::SetRawProp { node_id: id, key: "value".into(), value: nve_abi::RawPropValue::String("héllo".into()) }));
    let nk1 = encode_keydown_bytes("ArrowDown", true, false, true, false);
    assert!(t.send(id, NativeEventKind::Custom, EventPayload::Custom { name: "onkeydown".into(), data: nk1 }));
    assert_eq!(key.get_untracked(), "ArrowDown/5");
    assert!(t.send(id, NativeEventKind::Custom, EventPayload::Custom { name: "submit".into(), data: b"go".to_vec() }));
    assert_eq!(submitted.get_untracked(), "go");
    assert!(!t.send(id, NativeEventKind::Custom, EventPayload::Custom { name: "metrics".into(), data: vec![] }));
    assert!(!t.send(id, NativeEventKind::Press, EventPayload::Point { x: 0.0, y: 0.0 }));
}

#[test]
fn handlers_of_removed_nodes_never_run() {
    let open = signal(true);
    let hits = signal(0u32);
    let (mut t, _) = Harness::new(move || {
        view! { view { if open.get() { pressable { test_id: "btn", onpress: move |_| { hits.update(|h| *h += 1); open.set(false); } } } } }
    });
    let id = t.node_with_test_id("btn");
    assert!(t.press(id));
    t.frame();
    assert!(!t.press(id));
    assert_eq!(hits.get_untracked(), 1);
}

#[test]
fn dynamic_child_closure_rebuilds_its_region() {
    let n = signal(2usize);
    let (mut t, _) = Harness::new(move || {
        view! { view { text { "a" } {move || if n.get() == 0 { View::empty() } else { view! { text { "n={n}" } } }} text { "z" } } }
    });
    assert_eq!(t.texts(), ["a", "n=2", "z"]);
    n.set(0);
    t.frame();
    assert_eq!(t.texts(), ["a", "z"]);
    n.set(5);
    t.frame();
    assert_eq!(t.texts(), ["a", "n=5", "z"]);
}

#[test]
fn mount_unmount_cycles_do_not_leak() {
    let shared = signal(0u32);
    let base = stats();
    for i in 0..50 {
        let items = signal(vec![1u32, 2, 3]);
        let (mut t, _) = Harness::new(move || {
            view! { view { for x in items { pressable { onpress: move |_| shared.set(x), text { "{x} {shared}" } } } } }
        });
        shared.set(i);
        t.frame();
        drop(t);
        items.set(vec![]);
    }
    let end = stats();
    // Only the 50 `items` signals created outside the surfaces remain (owned by no scope).
    assert_eq!((end.effects, end.scopes, end.handlers, end.regions), (base.effects, base.scopes, base.handlers, base.regions));
}

#[test]
fn two_surfaces_share_state_with_separate_frames() {
    let n = signal(0i32);
    let mut a = Surface::new(7, move || view! { text { "A {n}" } });
    let mut b = Surface::new(8, move || view! { text { "B {n}" } });
    a.render(1);
    b.render(1);
    n.set(-42);
    let fa = nve_abi::CommandDecoder::new(a.render(2)).unwrap().decode_all().unwrap();
    let fb = nve_abi::CommandDecoder::new(b.render(2)).unwrap().decode_all().unwrap();
    assert_eq!(fa.0.surface_id, 7);
    assert_eq!(fb.0.surface_id, 8);
    assert!(matches!(&fa.1[0], Command::SetText { text, .. } if text == "A -42"));
    assert!(matches!(&fb.1[0], Command::SetText { text, .. } if text == "B -42"));
}
