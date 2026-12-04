//! In-depth + zero-allocation tests for `FocusTraversalPolicy` and `TabOrderPolicy` on
//! `LaidOutScene`.

use nativeview_engine::Viewport;
use nativeview_layout::{
    FocusMove, FocusTraversalOutcome, FocusTraverseFlags, LaidOutScene, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, Display, FlexDirection, Interaction, Layout,
    Overflow, Overlay, OverlayFlags, OverlayLayer, Scroll, Visibility, Visual,
};

nativeview_test_support::install_counting_allocator!();
use nativeview_test_support::count_allocs;

fn make_scene() -> LaidOutScene<TaffyStoreLayout> {
    register_core_tables();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    });
    scene
}

fn new_store() -> NodeStore {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    store
}

fn make_button(
    tx: &mut nativeview_store::Transaction<'_>,
    tab_index: Option<i16>,
    disabled: bool,
) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .width(Length::points(100.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);
    tx.edit::<Interaction>(id)
        .focusable(true)
        .disabled(disabled)
        .tab_index(tab_index);
    id
}

#[test]
fn tab_order_handles_positive_natural_disabled_display_none_visibility_and_non_tabbable_current() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (a, b_ti2, c_ti1, d_disabled, e_none, f_vis_hidden, g_vis_restored, h_neg, i_last) = {
        let mut tx = store.tx();
        let a = make_button(&mut tx, None, false);
        let b_ti2 = make_button(&mut tx, Some(2), false);
        let c_ti1 = make_button(&mut tx, Some(1), false);

        let disabled_box = tx.create();
        tx.edit::<Interaction>(disabled_box).disabled(true);
        let d_disabled = make_button(&mut tx, None, false);
        tx.set_children(disabled_box, &[d_disabled]);

        let none_box = tx.create();
        tx.edit::<Layout>(none_box).display(Display::None);
        let e_none = make_button(&mut tx, None, false);
        tx.set_children(none_box, &[e_none]);

        let hidden_box = tx.create();
        tx.edit::<Visual>(hidden_box).visibility(Visibility::Hidden);
        let f_vis_hidden = make_button(&mut tx, None, false);
        let g_vis_restored = make_button(&mut tx, None, false);
        tx.edit::<Visual>(g_vis_restored)
            .visibility(Visibility::Visible);
        tx.set_children(hidden_box, &[f_vis_hidden, g_vis_restored]);

        let h_neg = make_button(&mut tx, Some(-1), false);
        let i_last = make_button(&mut tx, Some(0), false);

        tx.set_children(
            NodeId::ROOT,
            &[
                a,
                b_ti2,
                c_ti1,
                disabled_box,
                none_box,
                hidden_box,
                h_neg,
                i_last,
            ],
        );
        tx.commit_into(&mut changes);
        (
            a,
            b_ti2,
            c_ti1,
            d_disabled,
            e_none,
            f_vis_hidden,
            g_vis_restored,
            h_neg,
            i_last,
        )
    };

    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);

    // Expected combined order: [c_ti1, b_ti2, a, g_vis_restored, i_last].
    let expected = [c_ti1, b_ti2, a, g_vis_restored, i_last];
    assert!(!expected.contains(&d_disabled));
    assert!(!expected.contains(&e_none));
    assert!(!expected.contains(&f_vis_hidden));
    assert!(!expected.contains(&h_neg));

    assert_eq!(
        scene.traverse_focus(&store, None, FocusMove::First, FocusTraverseFlags::NONE),
        FocusTraversalOutcome {
            target: Some(c_ti1),
            trapped: false,
            scrolled: false,
            wrapped: false,
        }
    );
    assert_eq!(
        scene.traverse_focus(&store, None, FocusMove::Last, FocusTraverseFlags::NONE),
        FocusTraversalOutcome {
            target: Some(i_last),
            trapped: false,
            scrolled: false,
            wrapped: false,
        }
    );

    // Step forward with NO_WRAP: stops cleanly at the end without wrapping.
    let mut cur = None;
    for &exp in &expected {
        let out = scene.traverse_focus(&store, cur, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
        assert_eq!(out.target, Some(exp));
        assert!(!out.wrapped);
        assert!(!out.trapped);
        cur = out.target;
    }
    let past_end = scene.traverse_focus(&store, cur, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
    assert_eq!(past_end.target, None);
    assert!(!past_end.wrapped);

    // Without NO_WRAP: wraps to c_ti1 with wrapped = true.
    let wrapped = scene.traverse_focus(&store, cur, FocusMove::Next, FocusTraverseFlags::NONE);
    assert_eq!(wrapped.target, Some(c_ti1));
    assert!(wrapped.wrapped);

    // Reverse wrap from first -> last.
    let rev_wrap = scene.traverse_focus(
        &store,
        Some(c_ti1),
        FocusMove::Prev,
        FocusTraverseFlags::NONE,
    );
    assert_eq!(rev_wrap.target, Some(i_last));
    assert!(rev_wrap.wrapped);

    // Programmatic focus on non-tabbable `h_neg` (between `g_vis_restored` and `i_last`):
    // Next -> `i_last`, Prev -> `g_vis_restored`.
    assert_eq!(
        scene
            .traverse_focus(&store, Some(h_neg), FocusMove::Next, FocusTraverseFlags::NO_WRAP)
            .target,
        Some(i_last)
    );
    assert_eq!(
        scene
            .traverse_focus(&store, Some(h_neg), FocusMove::Prev, FocusTraverseFlags::NO_WRAP)
            .target,
        Some(g_vis_restored)
    );

    // Directional moves under TabOrderPolicy return None.
    assert_eq!(
        scene.traverse_focus(&store, Some(a), FocusMove::Down, FocusTraverseFlags::NONE),
        FocusTraversalOutcome::default()
    );
}

#[test]
fn tab_order_modal_traps_even_empty_or_no_wrap_and_sorts_across_overlays() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (bg, modal, m_ti2, m_nat, pop_ti1) = {
        let mut tx = store.tx();
        let bg = make_button(&mut tx, Some(1), false);
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let m_ti2 = make_button(&mut tx, Some(2), false);
        let m_nat = make_button(&mut tx, None, false);

        let pop = tx.create();
        tx.edit::<Layout>(pop)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Overlay>(pop)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        let pop_ti1 = make_button(&mut tx, Some(1), false);

        tx.set_children(pop, &[pop_ti1]);
        tx.set_children(modal, &[m_ti2, m_nat, pop]);
        tx.set_children(NodeId::ROOT, &[bg, modal]);
        tx.commit_into(&mut changes);
        (bg, modal, m_ti2, m_nat, pop_ti1)
    };
    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);

    // Global sort across modal + popover: pop_ti1 -> m_ti2 -> m_nat -> wrap to pop_ti1.
    let o1 = scene.traverse_focus(&store, Some(bg), FocusMove::Next, FocusTraverseFlags::NO_WRAP);
    assert_eq!(o1.target, Some(pop_ti1));
    assert!(o1.trapped);
    let o2 = scene.traverse_focus(&store, o1.target, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
    assert_eq!(o2.target, Some(m_ti2));
    let o3 = scene.traverse_focus(&store, o2.target, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
    assert_eq!(o3.target, Some(m_nat));
    let o4 = scene.traverse_focus(&store, o3.target, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
    assert_eq!(o4.target, Some(pop_ti1));
    assert!(o4.trapped && o4.wrapped);

    // Empty modal still traps focus.
    {
        let mut tx = store.tx();
        tx.set_children(modal, &[]);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let empty = scene.traverse_focus(&store, None, FocusMove::Next, FocusTraverseFlags::NONE);
    assert_eq!(empty.target, None);
    assert!(empty.trapped);
}

#[test]
fn tab_order_scroll_into_view_and_warm_zero_alloc() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (scroller, buttons) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller);

        // Include > 32 positive tab_index nodes to also exercise the bottom-up merge sort path.
        let mut buttons = Vec::with_capacity(48);
        for i in 0..48i16 {
            let ti = if i < 40 { Some(40 - i) } else { None };
            buttons.push(make_button(&mut tx, ti, false));
        }
        tx.set_children(scroller, &buttons);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, buttons)
    };
    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);

    // Warm up scratch buffers (including positive_sort_buf and scroll_dirty).
    let mut cur = None;
    for _ in 0..64 {
        let out = scene.traverse_focus(
            &store,
            cur,
            FocusMove::Next,
            FocusTraverseFlags::SCROLL_INTO_VIEW,
        );
        assert!(out.target.is_some());
        cur = out.target;
    }
    assert!(scene.scroll_offset(scroller).1 > 0.0);

    // Steady-state warm traversal + scroll-into-view MUST allocate 0 bytes AND actually scroll.
    let ((steps, scrolled_steps), allocs) = count_allocs(|| {
        let mut c = cur;
        let mut count = 0usize;
        let mut scrolled = 0usize;
        for i in 0..200 {
            let dir = if i % 3 == 0 {
                FocusMove::Prev
            } else {
                FocusMove::Next
            };
            let out = scene.traverse_focus(&store, c, dir, FocusTraverseFlags::SCROLL_INTO_VIEW);
            if out.target.is_some() {
                count += 1;
                c = out.target;
            }
            if out.scrolled {
                scrolled += 1;
            }
        }
        (count, scrolled)
    });
    assert_eq!(steps, 200);
    assert!(scrolled_steps > 0, "zero-alloc loop must actually exercise scroll-into-view");
    assert_eq!(allocs, 0, "warm TabOrderPolicy::traverse must perform 0 heap allocations");

    // A subsequent non-scrolling traversal MUST clear `last_focus_scroll_dirty()`.
    let no_scroll = scene.traverse_focus(&store, cur, FocusMove::Next, FocusTraverseFlags::NONE);
    assert!(no_scroll.target.is_some());
    assert!(!no_scroll.scrolled);
    assert!(
        scene.last_focus_scroll_dirty().is_empty(),
        "stale scroll_dirty must be cleared on every traverse_focus call"
    );
    assert_eq!(buttons.len(), 48);
}

#[test]
fn tab_order_non_tabbable_current_with_positive_tabindex_edge_cases() {
    // Case 1: [P1(ti=1), N_neg(ti=-1), A(ti=0)]
    {
        let mut store = new_store();
        let mut changes = ChangeSet::default();
        let (p1, n_neg, a) = {
            let mut tx = store.tx();
            let p1 = make_button(&mut tx, Some(1), false);
            let n_neg = make_button(&mut tx, Some(-1), false);
            let a = make_button(&mut tx, Some(0), false);
            tx.set_children(NodeId::ROOT, &[p1, n_neg, a]);
            tx.commit_into(&mut changes);
            (p1, n_neg, a)
        };
        let mut scene = make_scene();
        scene.commit_frame(&store, &changes);

        let next = scene.traverse_focus(&store, Some(n_neg), FocusMove::Next, FocusTraverseFlags::NO_WRAP);
        assert_eq!(next.target, Some(a));
        assert!(!next.wrapped);

        let prev = scene.traverse_focus(&store, Some(n_neg), FocusMove::Prev, FocusTraverseFlags::NO_WRAP);
        assert_eq!(prev.target, Some(p1), "Shift+Tab from N_neg before natural block must step back to last positive P1");
        assert!(!prev.wrapped);
    }

    // Case 2: [N_neg(ti=-1), P1(ti=1)] (no natural tabbables at all)
    {
        let mut store = new_store();
        let mut changes = ChangeSet::default();
        let (n_neg, p1) = {
            let mut tx = store.tx();
            let n_neg = make_button(&mut tx, Some(-1), false);
            let p1 = make_button(&mut tx, Some(1), false);
            tx.set_children(NodeId::ROOT, &[n_neg, p1]);
            tx.commit_into(&mut changes);
            (n_neg, p1)
        };
        let mut scene = make_scene();
        scene.commit_frame(&store, &changes);

        // Next with NO_WRAP exits (no natural nodes follow N_neg); with wrap it wraps to P1.
        let next_no_wrap = scene.traverse_focus(&store, Some(n_neg), FocusMove::Next, FocusTraverseFlags::NO_WRAP);
        assert_eq!(next_no_wrap.target, None);
        assert!(!next_no_wrap.wrapped);
        let next_wrap = scene.traverse_focus(&store, Some(n_neg), FocusMove::Next, FocusTraverseFlags::NONE);
        assert_eq!(next_wrap.target, Some(p1));
        assert!(next_wrap.wrapped);

        // Prev from N_neg steps back to P1 without wrapping.
        let prev = scene.traverse_focus(&store, Some(n_neg), FocusMove::Prev, FocusTraverseFlags::NO_WRAP);
        assert_eq!(prev.target, Some(p1));
        assert!(!prev.wrapped);
    }

    // Case 3: [P1(ti=1), N_neg(ti=-1)] (positive precedes N_neg, no natural tabbables)
    {
        let mut store = new_store();
        let mut changes = ChangeSet::default();
        let (p1, n_neg) = {
            let mut tx = store.tx();
            let p1 = make_button(&mut tx, Some(1), false);
            let n_neg = make_button(&mut tx, Some(-1), false);
            tx.set_children(NodeId::ROOT, &[p1, n_neg]);
            tx.commit_into(&mut changes);
            (p1, n_neg)
        };
        let mut scene = make_scene();
        scene.commit_frame(&store, &changes);

        let next_no_wrap = scene.traverse_focus(&store, Some(n_neg), FocusMove::Next, FocusTraverseFlags::NO_WRAP);
        assert_eq!(next_no_wrap.target, None);
        let prev = scene.traverse_focus(&store, Some(n_neg), FocusMove::Prev, FocusTraverseFlags::NO_WRAP);
        assert_eq!(prev.target, Some(p1));
        assert!(!prev.wrapped);
    }
}

#[test]
fn tab_order_positive_stability_display_contents_stale_current_and_empty_scene() {
    // 1. Empty scene returns None without trapping.
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);
    assert_eq!(
        scene.traverse_focus(&store, None, FocusMove::Next, FocusTraverseFlags::NONE),
        FocusTraversalOutcome::default()
    );

    // 2. Stability for <= 32 (insertion sort) and > 32 (bottom-up merge sort) equal tab_index,
    // plus `display: contents` container and stale/removed `current`.
    for count in [10usize, 44usize] {
        let mut s = new_store();
        let mut ch = ChangeSet::default();
        let (expected_order, stale_id) = {
            let mut tx = s.tx();
            let stale_id = make_button(&mut tx, Some(0), false);
            let contents = tx.create();
            tx.edit::<Layout>(contents).display(Display::Contents);
            let mut ti1 = Vec::new();
            let mut ti2 = Vec::new();
            let mut children = Vec::with_capacity(count);
            for i in 0..count {
                let is_ti1 = i % 2 == 1;
                let btn = make_button(&mut tx, Some(if is_ti1 { 1 } else { 2 }), false);
                if is_ti1 {
                    ti1.push(btn);
                } else {
                    ti2.push(btn);
                }
                children.push(btn);
            }
            tx.set_children(contents, &children);
            tx.set_children(NodeId::ROOT, &[contents]);
            tx.remove(stale_id);
            tx.commit_into(&mut ch);
            ti1.extend(ti2);
            (ti1, stale_id)
        };
        let mut sc = make_scene();
        sc.commit_frame(&s, &ch);

        // Stale current falls back to first (Next) / last (Prev).
        assert_eq!(
            sc.traverse_focus(&s, Some(stale_id), FocusMove::Next, FocusTraverseFlags::NO_WRAP).target,
            Some(expected_order[0])
        );
        assert_eq!(
            sc.traverse_focus(&s, Some(stale_id), FocusMove::Prev, FocusTraverseFlags::NO_WRAP).target,
            Some(*expected_order.last().unwrap())
        );

        let mut cur = None;
        for &exp in &expected_order {
            let out = sc.traverse_focus(&s, cur, FocusMove::Next, FocusTraverseFlags::NO_WRAP);
            assert_eq!(out.target, Some(exp), "stable document order broken for count={count}");
            cur = out.target;
        }
    }

    // 3. Warm zero-alloc traversal under an active modal overlay.
    let (m1, m2) = {
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let m1 = make_button(&mut tx, Some(1), false);
        let m2 = make_button(&mut tx, None, false);
        tx.set_children(modal, &[m1, m2]);
        tx.set_children(NodeId::ROOT, &[modal]);
        tx.commit_into(&mut changes);
        (m1, m2)
    };
    scene.commit_frame(&store, &changes);
    let _ = scene.traverse_focus(&store, None, FocusMove::Next, FocusTraverseFlags::NONE);
    let (hits, allocs) = count_allocs(|| {
        let mut c = Some(m1);
        let mut n = 0usize;
        for _ in 0..64 {
            let out = scene.traverse_focus(&store, c, FocusMove::Next, FocusTraverseFlags::NONE);
            assert!(out.trapped);
            c = out.target;
            if c == Some(m1) || c == Some(m2) {
                n += 1;
            }
        }
        n
    });
    assert_eq!(hits, 64);
    assert_eq!(allocs, 0, "warm modal traversal must perform 0 heap allocations");
}
