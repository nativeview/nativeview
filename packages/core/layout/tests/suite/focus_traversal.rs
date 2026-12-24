//! In-depth + zero-allocation tests for `FocusTraversalPolicy` and `TabOrderPolicy` on
//! `LaidOutScene`.

use nativeview_abi::InteractionEvent;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    FocusMove, FocusTraversalOutcome, FocusTraverseFlags, LaidOutScene, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, Display, FlexDirection, Interaction, Layout,
    Overflow, Overlay, OverlayFlags, OverlayLayer, PointerEvents, Position, Scroll, TextContent,
    Visibility, Visual,
};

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

/// Focus moving into a modal declared inside a scrolled page scrolls the modal's own content and
/// never the page behind it; without the open modal the same page does scroll.
#[test]
fn scroll_into_view_stops_at_an_open_top_layer_root() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (page, page_button, modal, last_in_modal) = {
        let mut tx = store.tx();
        let page = tx.create();
        tx.edit::<Layout>(page)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(page).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(page);
        let page_button = make_button(&mut tx, None, false);
        let filler = tx.create();
        tx.edit::<Layout>(filler)
            .width(Length::points(400.0))
            .height(Length::points(2000.0))
            .flex_shrink(0.0);
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .position(Position::Fixed)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(modal).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(modal);
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let in_modal: Vec<_> = (0..6).map(|_| make_button(&mut tx, None, false)).collect();
        tx.set_children(modal, &in_modal);
        tx.set_children(page, &[page_button, filler, modal]);
        tx.set_children(NodeId::ROOT, &[page]);
        tx.commit_into(&mut changes);
        (page, page_button, modal, in_modal[5])
    };
    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);
    scene.set_scroll_offset_clamped(&store, page, 0.0, 700.0);

    let first = scene.traverse_focus(&store, None, FocusMove::First, FocusTraverseFlags::SCROLL_INTO_VIEW);
    assert!(first.trapped);
    assert!(!first.scrolled, "the first control of the modal is already visible");
    assert_eq!(scene.scroll_offset(page), (0.0, 700.0));

    let last = scene.traverse_focus(&store, first.target, FocusMove::Last, FocusTraverseFlags::SCROLL_INTO_VIEW);
    assert_eq!(last.target, Some(last_in_modal));
    assert_eq!(scene.last_focus_scroll_dirty(), &[modal], "only the modal's own content scrolls");
    assert_eq!(scene.scroll_offset(page), (0.0, 700.0));

    // The root itself is the target when the modal has nothing else to focus.
    let rect = scene.layout_of(modal).unwrap();
    let below = LayoutRect { y: rect.y + 5000.0, ..rect };
    let moved = scene.scroll_into_view_box_with_transform(
        &store, modal, below, below, |_, base| base,
        |scene, id, x, y| {
            let (cx, cy, _) = scene.set_scroll_offset_clamped(&store, id, x, y);
            (cx, cy)
        },
        None,
    );
    assert!(!moved);
    assert_eq!(scene.scroll_offset(page), (0.0, 700.0));

    let mut closed = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::empty());
        tx.edit::<Layout>(modal).display(Display::None);
        tx.commit_into(&mut closed);
    }
    scene.commit_frame(&store, &closed);
    let back = scene.traverse_focus(&store, None, FocusMove::First, FocusTraverseFlags::SCROLL_INTO_VIEW);
    assert_eq!(back.target, Some(page_button));
    assert_eq!(scene.scroll_offset(page), (0.0, 0.0), "ordinary page focus still scrolls the page");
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

#[test]
fn tab_reaches_and_scrolls_clipped_box_and_inline_children_into_view() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (scroller, first_btn, inline_link, bottom_btn) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(220.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller);

        let first_btn = make_button(&mut tx, None, false);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(200.0))
            .height(Length::points(220.0))
            .flex_shrink(0.0);

        let para = tx.create();
        tx.edit::<Layout>(para)
            .width(Length::points(200.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(para).text("");
        let pre = tx.create();
        tx.edit::<TextContent>(pre).text("Read ");
        let inline_link = tx.create();
        tx.edit::<Interaction>(inline_link).focusable(true);
        tx.edit::<TextContent>(inline_link).text("more");
        tx.set_children(para, &[pre, inline_link]);

        let spacer2 = tx.create();
        tx.edit::<Layout>(spacer2)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);

        let bottom_btn = make_button(&mut tx, None, false);
        tx.set_children(scroller, &[first_btn, spacer, para, spacer2, bottom_btn]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, first_btn, inline_link, bottom_btn)
    };

    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_offset(scroller), (0.0, 0.0));

    // Tab from first_btn -> inline_link scrolled outside clip viewport: reachable and scrolled into view.
    let to_link = scene.traverse_focus(
        &store,
        Some(first_btn),
        FocusMove::Next,
        FocusTraverseFlags::SCROLL_INTO_VIEW | FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(to_link.target, Some(inline_link));
    assert!(to_link.scrolled, "inline focusable link scrolled outside clip must auto-scroll");
    let (_, sy_link) = scene.scroll_offset(scroller);
    assert!(sy_link > 100.0, "scroll_y should advance to reveal clipped inline link, got {sy_link}");

    // Tab from inline_link -> bottom_btn further down: reachable and scrolled further.
    let to_bottom = scene.traverse_focus(
        &store,
        Some(inline_link),
        FocusMove::Next,
        FocusTraverseFlags::SCROLL_INTO_VIEW | FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(to_bottom.target, Some(bottom_btn));
    assert!(to_bottom.scrolled);
    let (_, sy_bottom) = scene.scroll_offset(scroller);
    assert!(sy_bottom > sy_link, "scroll_y should advance to bottom_btn, got {sy_bottom}");

    // Shift+Tab back to first_btn scrolls container back to the top.
    let back_to_link = scene.traverse_focus(
        &store,
        Some(bottom_btn),
        FocusMove::Prev,
        FocusTraverseFlags::SCROLL_INTO_VIEW | FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(back_to_link.target, Some(inline_link));
    let back_to_first = scene.traverse_focus(
        &store,
        Some(inline_link),
        FocusMove::Prev,
        FocusTraverseFlags::SCROLL_INTO_VIEW | FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(back_to_first.target, Some(first_btn));
    assert!(back_to_first.scrolled);
    assert!(scene.scroll_offset(scroller).1 < 1.0, "Shift+Tab back to first_btn scrolls to top");
}

#[test]
fn hidden_and_pointer_events_none_children_never_intercept_hit_tests() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (behind, vis_restored, pe_auto_child) = {
        let mut tx = store.tx();
        let stage = tx.create();
        tx.edit::<Layout>(stage)
            .width(Length::points(300.0))
            .height(Length::points(200.0));

        // Underlying target covering (0,0)-(300,200).
        let behind = tx.create();
        tx.edit::<Layout>(behind)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Interaction>(behind).listen(InteractionEvent::Press);

        // 1. display: none overlay child covering (0,0)-(100,100) with a pressable child inside.
        let disp_none = tx.create();
        tx.edit::<Layout>(disp_none)
            .display(Display::None)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(disp_none).listen(InteractionEvent::Press);
        let disp_none_child = tx.create();
        tx.edit::<Layout>(disp_none_child)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(disp_none_child).listen(InteractionEvent::Press);
        tx.set_children(disp_none, &[disp_none_child]);

        // 2. visibility: hidden overlay child covering (100,0)-(200,100) with a visible sub-child on right half.
        let vis_hidden = tx.create();
        tx.edit::<Layout>(vis_hidden)
            .position(Position::Absolute)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(vis_hidden).visibility(Visibility::Hidden);
        tx.edit::<Interaction>(vis_hidden).listen(InteractionEvent::Press);
        let vis_restored = tx.create();
        tx.edit::<Layout>(vis_restored)
            .position(Position::Absolute)
            .inset_left(Length::points(50.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(vis_restored).visibility(Visibility::Visible);
        tx.edit::<Interaction>(vis_restored).listen(InteractionEvent::Press);
        tx.set_children(vis_hidden, &[vis_restored]);

        // 3. pointer_events: none overlay child covering (200,0)-(300,100) with a pointer_events: auto child on right half.
        let pe_none = tx.create();
        tx.edit::<Layout>(pe_none)
            .position(Position::Absolute)
            .inset_left(Length::points(200.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(pe_none)
            .listen(InteractionEvent::Press)
            .pointer_events(Some(PointerEvents::None));
        let pe_auto_child = tx.create();
        tx.edit::<Layout>(pe_auto_child)
            .position(Position::Absolute)
            .inset_left(Length::points(50.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(pe_auto_child)
            .listen(InteractionEvent::Press)
            .pointer_events(Some(PointerEvents::Auto));
        tx.set_children(pe_none, &[pe_auto_child]);

        tx.set_children(stage, &[behind, disp_none, vis_hidden, pe_none]);
        tx.set_children(NodeId::ROOT, &[stage]);
        tx.commit_into(&mut changes);
        (behind, vis_restored, pe_auto_child)
    };

    let mut scene = make_scene();
    scene.commit_frame(&store, &changes);

    // display: none subtree passes through to `behind`.
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(behind));
    assert_eq!(scene.hit_test_painted(&store, 50.0, 50.0), Some(behind));
    // visibility: hidden parent passes through to `behind`, while visibility: visible child still hits.
    assert_eq!(scene.hit_test(&store, 120.0, 50.0), Some(behind));
    assert_eq!(scene.hit_test_painted(&store, 120.0, 50.0), Some(behind));
    assert_eq!(scene.hit_test(&store, 175.0, 50.0), Some(vis_restored));
    // pointer_events: none parent passes through to `behind`, while pointer_events: auto child still hits.
    assert_eq!(scene.hit_test(&store, 220.0, 50.0), Some(behind));
    assert_eq!(scene.hit_test_painted(&store, 220.0, 50.0), Some(behind));
    assert_eq!(scene.hit_test(&store, 275.0, 50.0), Some(pe_auto_child));
}
