use nativeview_tables::tables::UserSelect;

use super::*;

#[test]
fn cross_paragraph_drag_word_triple_click_and_select_all() {
    let mut ctrl = SelectionController::new();
    ctrl.register_paragraph("p0", "Hello world");
    ctrl.register_paragraph("p1", "NativeView engine");
    ctrl.register_paragraph("p2", "Cross platform");

    // Forward drag across 3 paragraphs.
    ctrl.begin_drag(SelectionPoint::new(0, 6));
    ctrl.update_drag(SelectionPoint::new(2, 5));
    ctrl.end_drag();
    assert_eq!(ctrl.selected_text(), "world\nNativeView engine\nCross");

    // Backward drag normalizes start <= end.
    ctrl.begin_drag(SelectionPoint::new(1, 10));
    ctrl.update_drag(SelectionPoint::new(0, 6));
    ctrl.end_drag();
    assert_eq!(ctrl.selected_text(), "world\nNativeView");

    // Double-click word selection.
    ctrl.select_word_at(SelectionPoint::new(1, 4));
    assert_eq!(ctrl.selected_text(), "NativeView");

    // Triple-click paragraph selection.
    ctrl.select_paragraph(2);
    assert_eq!(ctrl.selected_text(), "Cross platform");

    // Select all & clear.
    ctrl.select_all();
    assert_eq!(
        ctrl.selected_text(),
        "Hello world\nNativeView engine\nCross platform"
    );
    ctrl.clear();
    assert!(ctrl.range().is_none());
    assert_eq!(ctrl.selected_text(), "");
}

#[test]
fn user_select_none_islands_and_all_atomic_selection() {
    let mut ctrl = SelectionController::new();
    ctrl.register_paragraph_with_options("p0", "Alpha beta", None, UserSelect::Text);
    ctrl.register_paragraph_with_options("p1", "Badge UI", None, UserSelect::None);
    ctrl.register_paragraph_with_options("p2", "TOKEN-9942", None, UserSelect::All);
    ctrl.register_paragraph_with_options("p3", "Gamma delta", None, UserSelect::Text);

    // Dragging directly on a `user_select: none` island does nothing.
    ctrl.begin_drag(SelectionPoint::new(1, 2));
    assert!(ctrl.range().is_none());

    // Clicking inside `user_select: all` selects the entire paragraph atomically.
    ctrl.begin_drag(SelectionPoint::new(2, 3));
    ctrl.end_drag();
    assert_eq!(ctrl.selected_text(), "TOKEN-9942");

    // Dragging across `p0 -> p3` omits the `p1` (`none`) island cleanly.
    ctrl.begin_drag(SelectionPoint::new(0, 6));
    ctrl.update_drag(SelectionPoint::new(3, 5));
    ctrl.end_drag();
    assert_eq!(ctrl.selected_text(), "beta\nTOKEN-9942\nGamma");
    assert!(ctrl.paragraph_byte_range(1).is_none());

    // Select-all omits `p1`.
    ctrl.select_all();
    assert_eq!(ctrl.selected_text(), "Alpha beta\nTOKEN-9942\nGamma delta");
}

#[test]
fn touch_handle_drag_crossing_and_keyboard_extension() {
    let mut ctrl = SelectionController::new();
    ctrl.register_paragraph("p0", "Hello world");
    ctrl.register_paragraph_with_options("p1", "Skip me", None, UserSelect::None);
    ctrl.register_paragraph("p2", "Second line");

    ctrl.select_word_at(SelectionPoint::new(0, 1));
    assert_eq!(ctrl.selected_text(), "Hello");

    // Drag start handle past end handle -> seamless crossing inversion.
    assert!(ctrl.begin_handle_drag(true));
    assert!(ctrl.show_touch_handles());
    ctrl.update_drag(SelectionPoint::new(0, 11));
    ctrl.end_drag();
    assert_eq!(ctrl.selected_text(), " world");

    // Keyboard Shift+ArrowRight crosses over `user_select: none` into `p2`.
    assert!(ctrl.extend_by_key("ArrowRight", true, false, false));
    assert!(ctrl.extend_by_key("ArrowRight", true, true, false));
    assert_eq!(ctrl.selected_text(), " world\nSecond");

    // Shift+ArrowLeft steps back by word.
    assert!(ctrl.extend_by_key("ArrowLeft", true, true, false));
    assert_eq!(ctrl.selected_text(), " world\n");
}

#[test]
fn find_in_page_case_wrap_scroll_and_zero_alloc_lookup() {
    let mut ctrl = SelectionController::new();
    ctrl.register_paragraph("p0", "Apple apple APPLE");
    ctrl.register_paragraph("p1", "Banana orange");
    ctrl.register_paragraph("p2", "Green apple pie");

    let mut find = FindInPageController::new();
    find.open();
    find.set_query("apple", ctrl.paragraphs());
    assert_eq!(find.match_count(), 4);
    assert_eq!(find.current_match_display(), Some((1, 4)));
    assert_eq!(find.matches_for_paragraph(0).len(), 3);
    assert_eq!(find.matches_for_paragraph(1).len(), 0);
    assert_eq!(find.matches_for_paragraph(2).len(), 1);

    // Wrap-around next and prev.
    let m2 = find.next_match().expect("2");
    assert_eq!(m2.start_byte, 6);
    assert_eq!(find.current_match_display(), Some((2, 4)));
    let _ = find.next_match();
    let m4 = find.next_match().expect("4");
    assert_eq!(m4.paragraph, 2);
    assert_eq!(find.current_match_display(), Some((4, 4)));
    let wrapped = find.next_match().expect("wrap 1");
    assert_eq!(wrapped.paragraph, 0);
    assert_eq!(wrapped.start_byte, 0);
    let back = find.prev_match().expect("wrap 4");
    assert_eq!(back.paragraph, 2);

    // Case-sensitive narrows to lowercase "apple" only; active match on p2 survives as 2 of 2.
    find.set_case_sensitive(true, ctrl.paragraphs());
    assert_eq!(find.match_count(), 2);
    assert_eq!(find.current_match_display(), Some((2, 2)));

    // Sync active match to selection for copy.
    assert!(find.select_active_match(&mut ctrl));
    assert_eq!(ctrl.selected_text(), "apple");

    // Esc dismiss hides find bar.
    find.dismiss();
    assert!(!find.is_open());

    // Zero steady-state heap allocations on per-paragraph scroll lookups.
    for _ in 0..32 {
        let slice = find.matches_for_paragraph(0);
        assert_eq!(slice.len(), 1);
    }
}

#[test]
fn find_in_page_unicode_case_expansion_and_doc_revision_refresh() {
    let mut ctrl = SelectionController::new();
    // Turkish dotted capital 'İ' (2 bytes UTF-8) lowercases to 'i' + combining dot above (3 bytes).
    ctrl.register_paragraph("p0", "İstanbul city and İstanbul port");

    let mut find = FindInPageController::new();
    find.open();
    find.set_query("istanbul", ctrl.paragraphs());
    // Exact lowercase query without combining mark does not falsely panic or slice mid-char.
    for m in find.matches_for_paragraph(0) {
        assert!(ctrl.paragraphs()[0].text.is_char_boundary(m.start_byte));
        assert!(ctrl.paragraphs()[0].text.is_char_boundary(m.end_byte));
    }

    // Searching with exact folded form "i\u{307}stanbul" maps back to valid UTF-8 boundaries in "İstanbul".
    find.set_query("i\u{307}stanbul", ctrl.paragraphs());
    assert_eq!(find.match_count(), 2);
    let m0 = find.matches_for_paragraph(0)[0];
    assert_eq!(
        &ctrl.paragraphs()[0].text[m0.start_byte..m0.end_byte],
        "İstanbul"
    );

    // Mutating paragraph text while keeping the same query refreshes cached matches cleanly.
    ctrl.set_paragraphs(Vec::new());
    ctrl.register_paragraph("p0", "İstanbul only once");
    find.set_query("i\u{307}stanbul", ctrl.paragraphs());
    assert_eq!(find.match_count(), 1);
}

#[cfg(feature = "overlays")]
#[test]
fn selection_area_auto_registers_paragraphs_and_syncs_highlights_on_mount() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_layout::TextHighlights;
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::Visual;
    use nativeview_tables::tables::{Accessibility, ColorSchemeHint, TextContent};
    use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface, Text};

    let captured_sel: Rc<RefCell<Option<SelectionHandle>>> = Rc::new(RefCell::new(None));
    let captured_find: Rc<RefCell<Option<FindInPageHandle>>> = Rc::new(RefCell::new(None));
    let scrolled: Rc<RefCell<Vec<FindScrollTarget>>> = Rc::new(RefCell::new(Vec::new()));
    let c_sel = Rc::clone(&captured_sel);
    let c_find = Rc::clone(&captured_find);
    let c_scroll = Rc::clone(&scrolled);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let s1 = Rc::clone(&c_sel);
        let f1 = Rc::clone(&c_find);
        let scroll_cb = Rc::clone(&c_scroll);
        let reentrant_sel = Rc::clone(&c_sel);
        let reentrant_find = Rc::clone(&c_find);
        SelectionArea::builder()
            .nv_style(TypedStyle::new().color_scheme(ColorSchemeHint::Dark))
            .on_scroll_to_match(move |t: FindScrollTarget| {
                // Reentrant reads of both handles inside on_scroll_to_match must not panic.
                if let Some(h) = reentrant_sel.borrow().as_ref() {
                    let _ = h.selected_text();
                }
                if let Some(f) = reentrant_find.borrow().as_ref() {
                    let _ = f.with(FindInPageController::match_count);
                }
                scroll_cb.borrow_mut().push(t);
            })
            .children(AnyView::new(LazyChildren::new(move || {
                *s1.borrow_mut() = use_selection_controller();
                *f1.borrow_mut() = use_find_in_page();
                Node::new().child(Text("Dark selectable paragraph")).child(
                    Node::new()
                        .style(|| TypedStyle::new().color_scheme(ColorSchemeHint::Light))
                        .child(Text("Light apple paragraph")),
                )
            })))
            .build()
    });

    // Frame 1: mount & auto-discover rendered TextContent descendants.
    let _ = surface.reconcile(FrameId(1));
    let sel = captured_sel
        .borrow()
        .clone()
        .expect("mounted SelectionHandle");
    let find = captured_find
        .borrow()
        .clone()
        .expect("mounted FindInPageHandle");
    surface.run_in_runtime(|| {
        assert_eq!(sel.with(|s| s.paragraphs().len()), 2);
        sel.with_mut(SelectionController::select_all);
        find.with_mut(FindInPageController::open);
        assert_eq!(find.set_query("apple", &sel), 1);
    });
    let _ = surface.reconcile(FrameId(2));

    // Verify published TextHighlight spans & nested Light-inside-Dark polarity override.
    let mut text_nodes = Vec::new();
    let mut stack = vec![nativeview_store::NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if surface.store().try_row::<TextContent>(id).is_some() {
            text_nodes.push(id);
        }
        for &c in surface.store().children(id).iter().rev() {
            stack.push(c);
        }
    }
    assert_eq!(text_nodes.len(), 2);
    let hl0 = surface
        .store()
        .try_row::<Visual>(text_nodes[0])
        .expect("hl0")
        .text_highlights();
    let hl1 = surface
        .store()
        .try_row::<Visual>(text_nodes[1])
        .expect("hl1")
        .text_highlights();
    let v0 = surface.store().resource::<TextHighlights>(hl0).expect("v0");
    let v1 = surface.store().resource::<TextHighlights>(hl1).expect("v1");
    assert_eq!(v0.len(), 1);
    assert_eq!(v1.len(), 2);
    assert!(
        v0.iter().next().expect("s0").is_dark(),
        "dark parent text resolves dark tint"
    );
    assert!(
        !v1.iter().next().expect("s1").is_dark(),
        "nested Light child overrides dark parent"
    );
    assert_eq!(
        scrolled.borrow().len(),
        1,
        "active find match triggers reentrant scroll reveal once"
    );

    // Dismissing Find clears stale live-region a11y status on the SelectionArea root.
    surface.run_in_runtime(|| {
        find.with_mut(FindInPageController::dismiss);
    });
    let _ = surface.reconcile(FrameId(3));
    let area_node = surface.store().children(nativeview_store::NodeId::ROOT)[0];
    let a11y = surface
        .store()
        .try_row::<Accessibility>(area_node)
        .expect("a11y");
    assert_eq!(a11y.live(), None);
    assert_eq!(a11y.value_text(), "");
}

#[cfg(feature = "overlays")]
#[test]
fn find_in_page_scroll_active_match_into_view_moves_scroll_offset() {
    use nativeview_engine::{LayoutRect, Viewport};
    use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Layout, Overflow, Scroll, ScrollAxes};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, target_node) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        let sc = tx.create();
        tx.append_child(NodeId::ROOT, sc);
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<nativeview_tables::tables::Visual>(sc)
            .overflow_y(Overflow::Scroll);
        let spacer = tx.create();
        tx.append_child(sc, spacer);
        tx.edit::<Layout>(spacer)
            .width(Length::points(200.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);
        let target = tx.create();
        tx.append_child(sc, target);
        tx.edit::<Layout>(target)
            .width(Length::points(200.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.commit_into(&mut changes);
        (sc, target)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 100.0,
        scale_factor: 1.0,
    });
    let _ = scene.commit_frame(&store, &changes);
    let mut sel = SelectionController::new();
    sel.register_paragraph_with_options(
        "p0",
        "Target needle match",
        Some(target_node),
        UserSelect::Text,
    );
    let mut find = FindInPageController::new();
    find.open();
    find.set_query("needle", sel.paragraphs());
    let mut scrolled_ids = Vec::new();
    let moved = find.scroll_active_match_into_view(
        &store,
        &mut scene,
        sel.paragraphs(),
        Some(LayoutRect {
            x: 40.0,
            y: 4.0,
            width: 48.0,
            height: 18.0,
        }),
        Some(&mut scrolled_ids),
    );
    assert!(
        moved,
        "scroll_active_match_into_view must scroll overflowing container"
    );
    assert!(scrolled_ids.contains(&scroller));
    assert!(scene.scroll_offset(scroller).1 > 0.0);
}

#[cfg(feature = "overlays")]
#[test]
fn nested_selection_areas_stay_isolated() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface, Text};

    let outer_sel: Rc<RefCell<Option<SelectionHandle>>> = Rc::new(RefCell::new(None));
    let inner_sel: Rc<RefCell<Option<SelectionHandle>>> = Rc::new(RefCell::new(None));
    let o_cap = Rc::clone(&outer_sel);
    let i_cap = Rc::clone(&inner_sel);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let o1 = Rc::clone(&o_cap);
        let i1 = Rc::clone(&i_cap);
        SelectionArea::builder()
            .children(AnyView::new(LazyChildren::new(move || {
                *o1.borrow_mut() = use_selection_controller();
                let i2 = Rc::clone(&i1);
                Node::new()
                    .child(Text("Outer alpha"))
                    .child(
                        SelectionArea::builder()
                            .children(AnyView::new(LazyChildren::new(move || {
                                *i2.borrow_mut() = use_selection_controller();
                                Node::new().child(Text("Inner secret"))
                            })))
                            .build(),
                    )
                    .child(Text("Outer beta"))
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let outer = outer_sel.borrow().clone().expect("outer");
    let inner = inner_sel.borrow().clone().expect("inner");
    surface.run_in_runtime(|| {
        outer.with_mut(SelectionController::select_all);
        inner.with_mut(SelectionController::select_all);
        assert_eq!(outer.selected_text(), "Outer alpha\nOuter beta");
        assert_eq!(inner.selected_text(), "Inner secret");
    });
}

#[cfg(feature = "overlays")]
#[test]
fn selection_area_reconciles_descendant_text_and_tree_mutations_automatically() {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::LocalSignal;
    use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface, Show, Text};
    use std::{cell::RefCell, rc::Rc};

    let (c_sel, c_find): (
        Rc<RefCell<Option<SelectionHandle>>>,
        Rc<RefCell<Option<FindInPageHandle>>>,
    ) = Default::default();
    let (c_show, c_text): (
        Rc<RefCell<Option<LocalSignal<bool>>>>,
        Rc<RefCell<Option<LocalSignal<&'static str>>>>,
    ) = Default::default();
    let (s0, f0, sh0, t0) = (
        Rc::clone(&c_sel),
        Rc::clone(&c_find),
        Rc::clone(&c_show),
        Rc::clone(&c_text),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (show_extra, p1_text) = (LocalSignal::new(false), LocalSignal::new("Initial apple"));
        *sh0.borrow_mut() = Some(show_extra);
        *t0.borrow_mut() = Some(p1_text);
        let (s1, f1) = (Rc::clone(&s0), Rc::clone(&f0));
        SelectionArea::builder()
            .children(AnyView::new(LazyChildren::new(move || {
                *s1.borrow_mut() = use_selection_controller();
                *f1.borrow_mut() = use_find_in_page();
                Node::new()
                    .child(Show::new(
                        move || show_extra.get(),
                        || Text("Inserted prefix"),
                    ))
                    .child(Text(move || p1_text.get()))
                    .child(Text("Tail apple"))
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let (sel, find, show_extra, p1_text) = (
        c_sel.borrow().clone().expect("sel"),
        c_find.borrow().clone().expect("find"),
        c_show.borrow().expect("show"),
        c_text.borrow().expect("text"),
    );
    surface.run_in_runtime(|| {
        assert_eq!(sel.with(|s| s.paragraphs().len()), 2);
        sel.with_mut(|s| {
            s.begin_drag(SelectionPoint::new(0, 8));
            s.update_drag(SelectionPoint::new(0, 13));
            s.end_drag();
        });
        assert_eq!(sel.selected_text(), "apple");
        find.with_mut(FindInPageController::open);
        assert_eq!(find.set_query("apple", &sel), 2);
    });
    let _ = surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        show_extra.set(true);
        p1_text.set("Updated apple");
    });
    let _ = surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| {
        assert_eq!(sel.with(|s| s.paragraphs().len()), 3);
        assert_eq!(sel.selected_text(), "apple");
        assert_eq!(find.with(FindInPageController::match_count), 2);
        show_extra.set(false);
        p1_text.set("No match here");
    });
    let _ = surface.reconcile(FrameId(4));
    surface.run_in_runtime(|| {
        assert_eq!(sel.with(|s| s.paragraphs().len()), 2);
        assert_eq!(find.with(FindInPageController::match_count), 1);
    });
}

#[cfg(feature = "overlays")]
fn pump_headless(
    surf: &mut nativeview_view::ReactiveSurface,
    bk: &mut nativeview_backend_headless::HeadlessBackend,
    f: u64,
) {
    use nativeview_engine::StoreBackend;
    assert!(surf.commit_to(nativeview_abi::FrameId(f), bk).is_ok());
    let mut b = nativeview_abi::EventBatchBuf::new();
    let _ = bk.drain_events(&mut b);
    if !b.is_empty() {
        let _ = surf.dispatch_events(b.as_validated());
    }
}

#[cfg(feature = "overlays")]
fn find_by_test_id(store: &nativeview_store::NodeStore, target: &str) -> nativeview_store::NodeId {
    let mut stack = vec![nativeview_store::NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<nativeview_tables::tables::DebugId>(id)
            .is_some_and(|d| d.test_id() == target)
        {
            return id;
        }
        for &c in store.children(id) {
            stack.push(c);
        }
    }
    panic!("missing test_id {target}");
}

#[cfg(feature = "overlays")]
#[test]
fn selection_area_mounted_find_scrolls_overflowing_container_without_callback() {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{Scroll, ScrollAxes};
    use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface, ScrollProps, Text};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (c_sel, c_find): (
        Rc<RefCell<Option<SelectionHandle>>>,
        Rc<RefCell<Option<FindInPageHandle>>>,
    ) = Default::default();
    let (s0, f0) = (Rc::clone(&c_sel), Rc::clone(&c_find));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (s1, f1) = (Rc::clone(&s0), Rc::clone(&f0));
        Node::new()
            .test_id("find-scroller")
            .style(TypedStyle::col().width_px(200.0).height_px(100.0))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .with(crate::into_view::ScrollIntoViewContainer)
            .child(
                SelectionArea::builder()
                    .nv_style(TypedStyle::col().width_px(200.0).flex_shrink(0.0))
                    .children(AnyView::new(LazyChildren::new(move || {
                        *s1.borrow_mut() = use_selection_controller();
                        *f1.borrow_mut() = use_find_in_page();
                        Node::new()
                            .style(TypedStyle::col().width_px(200.0).flex_shrink(0.0))
                            .child(
                                Node::new().style(
                                    TypedStyle::col()
                                        .width_px(200.0)
                                        .height_px(300.0)
                                        .flex_shrink(0.0),
                                ),
                            )
                            .child(
                                Node::new()
                                    .style(
                                        TypedStyle::col()
                                            .width_px(200.0)
                                            .height_px(40.0)
                                            .flex_shrink(0.0),
                                    )
                                    .child(Text("Findable needle target")),
                            )
                    })))
                    .build(),
            )
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );
    for f in 1..=2 {
        pump_headless(&mut surface, &mut backend, f);
    }
    let (sel, find) = (
        c_sel.borrow().clone().expect("sel"),
        c_find.borrow().clone().expect("find"),
    );
    surface.run_in_runtime(|| {
        find.with_mut(FindInPageController::open);
        assert_eq!(find.set_query("needle", &sel), 1);
    });
    for f in 3..=5 {
        pump_headless(&mut surface, &mut backend, f);
    }
    let req_y = surface
        .store()
        .row::<Scroll>(find_by_test_id(surface.store(), "find-scroller"))
        .requested_scroll_y();
    assert!(
        req_y.is_some_and(|y| y > 0.0),
        "mounted Find must scroll overflowing container automatically; got {req_y:?}"
    );
}

#[cfg(feature = "overlays")]
#[test]
fn selection_area_reconciles_child_reorder_eligibility_visibility_and_scheme_same_frame() {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_layout::TextHighlights;
    use nativeview_reactive::LocalSignal;
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::Visual;
    use nativeview_tables::tables::{ColorSchemeHint, Visibility};
    use nativeview_view::{AnyView, ForKeyed, LazyChildren, Node, ReactiveSurface, Text};
    use std::cell::RefCell;
    use std::rc::Rc;

    let c_sel: Rc<RefCell<Option<SelectionHandle>>> = Default::default();
    let order_cell: Rc<RefCell<Option<LocalSignal<Vec<u32>>>>> = Default::default();
    let us_cell: Rc<RefCell<Option<LocalSignal<UserSelect>>>> = Default::default();
    let vis_cell: Rc<RefCell<Option<LocalSignal<Visibility>>>> = Default::default();
    let cs_cell: Rc<RefCell<Option<LocalSignal<ColorSchemeHint>>>> = Default::default();
    let (cs1, co, cus, cv, ccs) = (
        Rc::clone(&c_sel),
        Rc::clone(&order_cell),
        Rc::clone(&us_cell),
        Rc::clone(&vis_cell),
        Rc::clone(&cs_cell),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (order, us, vis, scheme) = (
            LocalSignal::new(vec![1u32, 2u32]),
            LocalSignal::new(UserSelect::Text),
            LocalSignal::new(Visibility::Visible),
            LocalSignal::new(ColorSchemeHint::Light),
        );
        *co.borrow_mut() = Some(order);
        *cus.borrow_mut() = Some(us);
        *cv.borrow_mut() = Some(vis);
        *ccs.borrow_mut() = Some(scheme);
        let s1 = Rc::clone(&cs1);
        SelectionArea::builder()
            .nv_style(nativeview_view::OptProp::Derived(Box::new(move || {
                Some(TypedStyle::new().color_scheme(scheme.get()))
            })))
            .children(AnyView::new(LazyChildren::new(move || {
                *s1.borrow_mut() = use_selection_controller();
                Node::new().child(ForKeyed::new(
                    move || order.get(),
                    move |k| {
                        Node::new()
                            .style(move || {
                                let mut st = TypedStyle::new();
                                if k == 1 {
                                    st = st.user_select(us.get()).visibility(vis.get());
                                }
                                st
                            })
                            .child(Text(if k == 1 { "First" } else { "Second" }))
                    },
                ))
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let sel = c_sel.borrow().clone().expect("sel");
    let (order, us, vis, scheme) = (
        order_cell.borrow().expect("o"),
        us_cell.borrow().expect("u"),
        vis_cell.borrow().expect("v"),
        cs_cell.borrow().expect("c"),
    );
    // 1. Pure child reorder with unchanged text & NO selection/find writes reconciles same frame.
    surface.run_in_runtime(|| {
        order.set(vec![2, 1]);
    });
    let _ = surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        let texts: Vec<String> =
            sel.with(|s| s.paragraphs().iter().map(|p| p.text.clone()).collect());
        assert_eq!(texts, vec!["Second", "First"]);
        sel.with_mut(SelectionController::select_all);
    });
    let _ = surface.reconcile(FrameId(3));
    // 2. Switching scheme Light -> Dark without modifying text updates highlight dark flag.
    surface.run_in_runtime(|| {
        scheme.set(ColorSchemeHint::Dark);
    });
    let _ = surface.reconcile(FrameId(4));
    let p_nodes: Vec<_> = surface
        .run_in_runtime(|| sel.with(|s| s.paragraphs().iter().filter_map(|p| p.node_id).collect()));
    let hl_dark = surface
        .store()
        .try_row::<Visual>(p_nodes[0])
        .expect("hl")
        .text_highlights();
    assert!(
        surface
            .store()
            .resource::<TextHighlights>(hl_dark)
            .expect("v")
            .iter()
            .next()
            .expect("s")
            .is_dark()
    );
    // 3. Switching user_select -> None without modifying text drops highlight on First.
    surface.run_in_runtime(|| {
        us.set(UserSelect::None);
    });
    let _ = surface.reconcile(FrameId(5));
    assert!(
        surface
            .store()
            .try_row::<Visual>(p_nodes[1])
            .is_none_or(|v| v.text_highlights().is_none()),
        "user_select: none must drop highlight"
    );
    // 4. Hiding First via Visibility::Hidden drops it from selectable paragraphs without text change.
    surface.run_in_runtime(|| {
        us.set(UserSelect::Text);
        vis.set(Visibility::Hidden);
    });
    let _ = surface.reconcile(FrameId(6));
    surface.run_in_runtime(|| {
        assert_eq!(sel.with(|s| s.paragraphs().len()), 1);
    });
}

#[cfg(feature = "overlays")]
#[test]
fn selection_area_mounted_find_scrolls_distinct_matches_inside_one_tall_paragraph() {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{Scroll, ScrollAxes};
    use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface, ScrollProps, Text};
    use std::{cell::RefCell, rc::Rc};

    let mut tall = String::from("needle top");
    for i in 0..24 {
        tall.push_str(&format!("\nfiller line {i}"));
    }
    tall.push_str("\nneedle bottom");
    let (c_sel, c_find): (
        Rc<RefCell<Option<SelectionHandle>>>,
        Rc<RefCell<Option<FindInPageHandle>>>,
    ) = Default::default();
    let (s0, f0) = (Rc::clone(&c_sel), Rc::clone(&c_find));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (s1, f1, body) = (Rc::clone(&s0), Rc::clone(&f0), tall.clone());
        Node::new()
            .test_id("tall-scroller")
            .style(TypedStyle::col().width_px(200.0).height_px(100.0))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .with(crate::into_view::ScrollIntoViewContainer)
            .child(
                SelectionArea::builder()
                    .nv_style(TypedStyle::col().width_px(200.0).flex_shrink(0.0))
                    .children(AnyView::new(LazyChildren::new(move || {
                        *s1.borrow_mut() = use_selection_controller();
                        *f1.borrow_mut() = use_find_in_page();
                        Node::new()
                            .style(
                                TypedStyle::col()
                                    .width_px(200.0)
                                    .height_px(600.0)
                                    .flex_shrink(0.0),
                            )
                            .child(Text(body.clone()))
                    })))
                    .build(),
            )
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );
    for f in 1..=2 {
        pump_headless(&mut surface, &mut backend, f);
    }
    let (sel, find) = (
        c_sel.borrow().clone().expect("s"),
        c_find.borrow().clone().expect("f"),
    );
    surface.run_in_runtime(|| {
        find.with_mut(FindInPageController::open);
        assert_eq!(find.set_query("needle", &sel), 2);
    });
    for f in 3..=4 {
        pump_headless(&mut surface, &mut backend, f);
    }
    let sc_id = find_by_test_id(surface.store(), "tall-scroller");
    let y1 = surface
        .store()
        .row::<Scroll>(sc_id)
        .requested_scroll_y()
        .unwrap_or(0.0);
    surface.run_in_runtime(|| {
        assert!(find.next_match().is_some());
    });
    for f in 5..=6 {
        pump_headless(&mut surface, &mut backend, f);
    }
    let y2 = surface
        .store()
        .row::<Scroll>(sc_id)
        .requested_scroll_y()
        .expect("scrolled to bottom match");
    assert!(
        y2 > y1 + 100.0,
        "second match inside tall paragraph must scroll deeper ({y1} -> {y2})"
    );

    // Soft-wrapped paragraph with an independent proportional TextMeasurer (char_w = 0.9*fs, line_h = 1.5*fs,
    // distinct from HeuristicTextMeasurer's 0.58/1.35) proving real shaped geometry drives scroll reveal.
    struct WidePropMeasurer;
    impl nativeview_layout::TextMeasurer for WidePropMeasurer {
        fn measure(
            &self,
            text: &str,
            style: &nativeview_layout::TextStyle<&str>,
            max_w: Option<f32>,
        ) -> (f32, f32) {
            let tl = self.text_layout(text, style, &[], max_w);
            let w = tl
                .clusters
                .iter()
                .map(|c| c.x + c.width)
                .fold(0.0f32, f32::max);
            let h = tl.lines.last().map_or(0.0, |l| l.y + l.height);
            (w.max(1.0), h.max(1.0))
        }
        fn text_layout(
            &self,
            text: &str,
            style: &nativeview_layout::TextStyle<&str>,
            _: &[nativeview_layout::StyledRange],
            max_w: Option<f32>,
        ) -> nativeview_layout::TextLayout {
            let fs = style.font_size.max(1.0);
            let (cw, lh, mw) = (fs * 0.9, fs * 1.5, max_w.unwrap_or(f32::INFINITY));
            let mut tl = nativeview_layout::TextLayout::default();
            let (mut li, mut x, mut open) = (0u32, 0.0f32, false);
            for (pos, g) in nativeview_engine::editing::grapheme_indices(text) {
                if x > 0.0 && x + cw > mw {
                    li += 1;
                    x = 0.0;
                    open = false;
                }
                if !open {
                    tl.lines.push(nativeview_layout::TextLine {
                        start: pos,
                        end: pos,
                        y: li as f32 * lh,
                        height: lh,
                        rtl: false,
                        clusters: tl.clusters.len()..tl.clusters.len(),
                    });
                    open = true;
                }
                tl.clusters.push(nativeview_layout::TextCluster {
                    start: pos,
                    end: pos + g.len(),
                    x,
                    width: cw,
                    rtl: false,
                });
                if let Some(l) = tl.lines.last_mut() {
                    l.end = pos + g.len();
                    l.clusters.end = tl.clusters.len();
                }
                x += cw;
            }
            tl
        }
    }
    let meas: std::sync::Arc<dyn nativeview_layout::TextMeasurer> =
        std::sync::Arc::new(WidePropMeasurer);
    let mut wrapped = String::from("needle alpha");
    for _ in 0..24 {
        wrapped.push_str(" softwrap word");
    }
    wrapped.push_str(" needle omega");
    let (w_sel, w_find): (
        Rc<RefCell<Option<SelectionHandle>>>,
        Rc<RefCell<Option<FindInPageHandle>>>,
    ) = Default::default();
    let (ws0, wf0, wbody) = (Rc::clone(&w_sel), Rc::clone(&w_find), wrapped.clone());
    let mut wsurf = ReactiveSurface::new(SurfaceId::ROOT, move || {
        // Note: NO manual `provide_context` — `HeadlessBackend::set_text_measurer` is wired
        // automatically through `StoreBackend::host_text_measurer` -> `ReactiveSurface::commit_to`.
        let (s1, f1, body) = (Rc::clone(&ws0), Rc::clone(&wf0), wbody.clone());
        Node::new()
            .test_id("wrap-scroller")
            .style(TypedStyle::col().width_px(140.0).height_px(80.0))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .with(crate::into_view::ScrollIntoViewContainer)
            .child(
                SelectionArea::builder()
                    .nv_style(
                        TypedStyle::col()
                            .width_px(140.0)
                            .font_size(18.0)
                            .flex_shrink(0.0),
                    )
                    .children(AnyView::new(LazyChildren::new(move || {
                        *s1.borrow_mut() = use_selection_controller();
                        *f1.borrow_mut() = use_find_in_page();
                        Node::new()
                            .style(TypedStyle::col().flex_shrink(0.0))
                            .child(Text(body.clone()))
                    })))
                    .build(),
            )
    });
    let mut wbk = HeadlessBackend::new();
    wbk.set_text_measurer(std::sync::Arc::clone(&meas));
    wbk.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 140.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );
    for f in 1..=2 {
        pump_headless(&mut wsurf, &mut wbk, f);
    }
    let (ws, wf) = (
        w_sel.borrow().clone().expect("ws"),
        w_find.borrow().clone().expect("wf"),
    );
    wsurf.run_in_runtime(|| {
        wf.with_mut(FindInPageController::open);
        assert_eq!(wf.set_query("needle", &ws), 2);
    });
    for f in 3..=4 {
        pump_headless(&mut wsurf, &mut wbk, f);
    }
    let wsc = find_by_test_id(wsurf.store(), "wrap-scroller");
    let second_match = wsurf.run_in_runtime(|| wf.next_match().expect("second wrapped match"));
    for f in 5..=6 {
        pump_headless(&mut wsurf, &mut wbk, f);
    }
    let wy2 = wsurf
        .store()
        .row::<Scroll>(wsc)
        .requested_scroll_y()
        .expect("scrolled to wrapped match");
    // Independent oracle directly from WidePropMeasurer (never calling RangeRevealCache!).
    let st18 = nativeview_layout::TextStyle::<&str> {
        font_size: 18.0,
        ..Default::default()
    };
    let oracle = meas
        .text_layout(&wrapped, &st18, &[], Some(140.0))
        .boxes(&wrapped, second_match.start_byte..second_match.end_byte);
    let heur = nativeview_layout::TextMeasurer::text_layout(
        &nativeview_layout::HeuristicTextMeasurer,
        &wrapped,
        &st18,
        &[],
        Some(140.0),
    )
    .boxes(&wrapped, second_match.start_byte..second_match.end_byte);
    assert!(
        !oracle.is_empty(),
        "independent oracle must produce at least one rect"
    );
    assert!(
        (oracle[0].y - heur[0].y).abs() > 100.0,
        "proportional oracle must diverge from heuristic"
    );
    for r in &oracle {
        assert!(
            r.y >= wy2 - 1.0 && r.y + r.height <= wy2 + 81.0,
            "every independent oracle rect {r:?} must lie inside scrolled viewport [{wy2}, {}]",
            wy2 + 80.0
        );
    }
}
