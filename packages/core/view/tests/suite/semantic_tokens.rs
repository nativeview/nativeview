//! Slice S7 store-native semantic token palette (`TokenTable`), zero-effect pure-semantic
//! `StyleSpec::Semantic` mounting, `CountingAlloc` zero-alloc 1,000-node flip, and nested
//! `ScopedTheme` disposal cleanup tests.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, SemanticColor, StyleSpec, ThemeOverride, ThemeValues};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[test]
fn thousand_pure_semantic_nodes_flip_in_o1_with_zero_per_node_effects_and_zero_allocs() {
    let spec = tw!("bg-card text-card-foreground border border-border");
    assert!(
        matches!(spec, StyleSpec::ConstPacked(cp) if cp.has_semantic_colors()),
        "pure semantic-color tw! must lower to AOT StyleSpec::ConstPacked, got {spec:?}"
    );
    assert!(
        spec.is_pure_semantic(),
        "pure semantic-color ConstPacked tw! must report is_pure_semantic()"
    );

    let theme_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let first_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let last_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let (tsh, frh, lrh) = (
        Rc::clone(&theme_sig_h),
        Rc::clone(&first_ref_h),
        Rc::clone(&last_ref_h),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme_sig = LocalSignal::new(ThemeValues::light());
        let (first_ref, last_ref) = (use_node_ref(), use_node_ref());
        *tsh.borrow_mut() = Some(theme_sig);
        *frh.borrow_mut() = Some(first_ref);
        *lrh.borrow_mut() = Some(last_ref);
        ScopedTheme::new(theme_sig).child(LazyChildren::new(move || {
            let mut container = Node::new();
            for i in 0..1000usize {
                let mut item = Node::new().class(spec.clone());
                if i == 0 {
                    item = item.node_ref(first_ref);
                } else if i == 999 {
                    item = item.node_ref(last_ref);
                }
                container = container.child(item);
            }
            container
        }))
    });

    let changes = surface.reconcile(FrameId(1)).clone();
    assert!(
        !changes.suppress_transitions,
        "initial mount must not suppress frame-0 @starting-style transitions"
    );
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    headless.commit(surface.store(), &changes).expect("commit frame 1");

    let first = surface
        .run_in_runtime(|| first_ref_h.borrow().expect("first").get())
        .expect("mounted");
    let last = surface
        .run_in_runtime(|| last_ref_h.borrow().expect("last").get())
        .expect("mounted");
    let (light, dark) = (ThemeValues::light(), ThemeValues::dark());

    let eff_first_light = headless.effective_visual(surface.store(), first);
    assert_eq!(eff_first_light.background, light.color(SemanticColor::Card));
    assert_eq!(eff_first_light.text_color, light.color(SemanticColor::CardForeground));
    assert_eq!(eff_first_light.border_color, light.color(SemanticColor::Border));

    // Flip Light -> Dark: O(1) store palette update, ZERO per-node `touched` writes, ZERO table
    // mutations, ZERO relayout!
    let sig = theme_sig_h.borrow().expect("theme sig");
    surface.run_in_runtime(|| sig.set(dark.clone()));
    let changes = surface.reconcile(FrameId(2));
    assert!(changes.tokens_changed);
    assert!(
        changes.suppress_transitions,
        "theme polarity/skin switch must suppress transitions for the switch frame"
    );
    assert!(changes.touched.is_empty());
    assert!(changes.tables().is_empty());
    assert!(!changes.needs_layout());

    // Subsequent clean frame has `suppress_transitions == false`.
    let clean = surface.reconcile(FrameId(20));
    assert!(!clean.suppress_transitions);

    let eff_first_dark = headless.effective_visual(surface.store(), first);
    let eff_last_dark = headless.effective_visual(surface.store(), last);
    assert_eq!(eff_first_dark.background, dark.color(SemanticColor::Card));
    assert_eq!(eff_first_dark.text_color, dark.color(SemanticColor::CardForeground));
    assert_eq!(eff_first_dark.border_color, dark.color(SemanticColor::Border));
    assert_eq!(eff_last_dark.background, dark.color(SemanticColor::Card));

    // Steady-state 1,000-node semantic theme flip must allocate 0 bytes.
    surface.run_in_runtime(|| sig.set(light.clone()));
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| sig.set(dark.clone()));
    surface.reconcile(FrameId(4));

    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| sig.set(light.clone()));
        surface.reconcile(FrameId(5));
        surface.run_in_runtime(|| sig.set(dark.clone()));
        surface.reconcile(FrameId(6));
    });
    assert_eq!(
        allocs, 0,
        "steady-state 1,000-node store-native semantic theme flip must allocate 0 bytes"
    );
}

#[test]
fn nested_scoped_theme_registers_and_cleans_up_store_palette_on_unmount() {
    let show_h: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::new(RefCell::new(None));
    let sh = Rc::clone(&show_h);
    let accent = ColorRgba::rgb(0xFF, 0x33, 0x66);
    let spec = tw!("bg-primary text-primary-foreground");

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = LocalSignal::new(true);
        *sh.borrow_mut() = Some(show);
        ScopedTheme::new(ThemeValues::light()).child(
            Node::new().test_id("outer").class(spec.clone()).child(
                Show::new(show, move || {
                    ScopedTheme::with_override(
                        ThemeOverride::new().color(SemanticColor::Primary, accent),
                    )
                    .theme_id("promo-card")
                    .child(Node::new().test_id("inner").class(spec.clone()))
                }),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let outer = surface.store().find_by_test_id("outer").expect("outer");
    let inner = surface.store().find_by_test_id("inner").expect("inner");
    assert_eq!(surface.store().tokens().node_theme_attr(inner), Some("promo-card"));
    assert_eq!(
        surface.store().resolve_semantic_color(
            outer,
            surface.store().semantic_color_bindings(outer).expect("outer bindings").background,
        ),
        Some(ThemeValues::light().color(SemanticColor::Primary))
    );
    assert_eq!(
        surface.store().resolve_semantic_color(
            inner,
            surface.store().semantic_color_bindings(inner).expect("inner bindings").background,
        ),
        Some(accent)
    );

    // Unmount nested ScopedTheme: its store palette is released cleanly.
    let show = show_h.borrow().expect("show");
    surface.run_in_runtime(|| show.set(false));
    let changes = surface.reconcile(FrameId(2));
    assert!(changes.tokens_changed);
    assert_eq!(surface.store().tokens().scoped_palettes().count(), 0);
    assert!(!surface.store().tokens().has_scoped_nodes());
}

#[test]
fn const_packed_reactive_toggle_unbinds_semantic_colors_and_respects_overrides() {
    let active_h: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::new(RefCell::new(None));
    let theme_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let ah = Rc::clone(&active_h);
    let th = Rc::clone(&theme_h);
    let explicit_bg = ColorRgba::rgb(0x10, 0xB9, 0x81);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active = LocalSignal::new(true);
        let theme_sig = LocalSignal::new(ThemeValues::light());
        *ah.borrow_mut() = Some(active);
        *th.borrow_mut() = Some(theme_sig);
        ScopedTheme::new(theme_sig).child(
            Node::new()
                .child(Node::new().test_id("toggle").class(move || {
                    if active.get() {
                        tw!("bg-card text-card-foreground border border-border")
                    } else {
                        tw!("bg-red-500 text-white")
                    }
                }))
                .child(
                    Node::new()
                        .test_id("overridden")
                        .class(tw!("bg-card text-card-foreground border border-border"))
                        .bg(explicit_bg),
                ),
        )
    });

    let changes = surface.reconcile(FrameId(1)).clone();
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    headless.commit(surface.store(), &changes).expect("frame 1");

    let toggle = surface.store().find_by_test_id("toggle").expect("toggle");
    let overridden = surface.store().find_by_test_id("overridden").expect("overridden");
    let (light, dark) = (ThemeValues::light(), ThemeValues::dark());

    // Initial state: semantic bindings attached; explicit .bg() override wins on `overridden`.
    let eff = headless.effective_visual(surface.store(), toggle);
    assert_eq!(eff.background, light.color(SemanticColor::Card));
    assert_eq!(eff.text_color, light.color(SemanticColor::CardForeground));
    assert_eq!(eff.border_color, light.color(SemanticColor::Border));
    assert_eq!(eff.border_width, 1.0);

    let eff_ov = headless.effective_visual(surface.store(), overridden);
    assert_eq!(eff_ov.background, explicit_bg);
    assert_eq!(eff_ov.border_color, light.color(SemanticColor::Border));

    // Flip Light -> Dark while active: `toggle` updates natively, `overridden` keeps explicit bg.
    let theme_sig = theme_h.borrow().expect("theme");
    surface.run_in_runtime(|| theme_sig.set(dark.clone()));
    surface.reconcile(FrameId(2));
    assert_eq!(
        headless.effective_visual(surface.store(), toggle).background,
        dark.color(SemanticColor::Card)
    );
    assert_eq!(
        headless.effective_visual(surface.store(), overridden).background,
        explicit_bg
    );

    // Switch reactive class to concrete `bg-red-500 text-white`: semantic bindings MUST unbind
    // and dropped `border` width must clear to 0.0!
    let active_sig = active_h.borrow().expect("active");
    surface.run_in_runtime(|| active_sig.set(false));
    surface.reconcile(FrameId(3));

    assert!(
        surface.store().semantic_color_bindings(toggle).is_none(),
        "switching from semantic ConstPacked to concrete bg-red-500 must unbind all semantic slots"
    );
    let eff_red = headless.effective_visual(surface.store(), toggle);
    assert_eq!(eff_red.background, ColorRgba::rgb(0xEF, 0x44, 0x44));
    assert_eq!(eff_red.text_color, ColorRgba::WHITE);
    assert_eq!(eff_red.border_width, 0.0);

    // Flipping Dark -> Light now must NOT touch `toggle` (remains bg-red-500).
    surface.run_in_runtime(|| theme_sig.set(light.clone()));
    surface.reconcile(FrameId(4));
    assert_eq!(
        headless.effective_visual(surface.store(), toggle).background,
        ColorRgba::rgb(0xEF, 0x44, 0x44)
    );
}

#[test]
fn nested_scoped_theme_mounts_const_packed_with_inner_palette_on_frame_one() {
    use nativeview_store::Rgba;
    use nativeview_tables::tables::{Typography, Visual};

    let inner_bg = ColorRgba::rgb(0xE1, 0x1D, 0x48);
    let inner_fg = ColorRgba::rgb(0xFE, 0xF0, 0x8A);
    let spec = tw!("bg-primary text-primary-foreground");

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ScopedTheme::new(ThemeValues::light()).child(
            Node::new().test_id("outer").class(spec.clone()).child(
                ScopedTheme::with_override(
                    ThemeOverride::new()
                        .color(SemanticColor::Primary, inner_bg)
                        .color(SemanticColor::PrimaryForeground, inner_fg),
                )
                .child(
                    Node::new()
                        .test_id("inner-static")
                        .class(spec.clone())
                        .child(Node::new().test_id("inner-dyn").class(move || spec.clone())),
                ),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let outer = surface.store().find_by_test_id("outer").expect("outer");
    let inner_static = surface.store().find_by_test_id("inner-static").expect("inner-static");
    let inner_dyn = surface.store().find_by_test_id("inner-dyn").expect("inner-dyn");

    // Frame-1 raw Visual::background & Typography::color words on both static and reactive
    // ConstPacked children inside the nested ScopedTheme MUST match the inner override palette,
    // NOT the outer parent's Light palette!
    let outer_primary = Rgba::from(ThemeValues::light().color(SemanticColor::Primary));
    assert_eq!(surface.store().row::<Visual>(outer).background(), outer_primary);
    assert_eq!(
        surface.store().row::<Visual>(inner_static).background(),
        Rgba::from(inner_bg),
        "static ConstPacked child inside nested ScopedTheme must write inner palette on frame 1"
    );
    assert_eq!(
        surface.store().row::<Typography>(inner_static).color(),
        Rgba::from(inner_fg),
        "static ConstPacked text inside nested ScopedTheme must write inner palette on frame 1"
    );
    assert_eq!(
        surface.store().row::<Visual>(inner_dyn).background(),
        Rgba::from(inner_bg),
        "reactive ConstPacked child inside nested ScopedTheme must write inner palette on frame 1"
    );
    assert_eq!(
        surface.store().row::<Typography>(inner_dyn).color(),
        Rgba::from(inner_fg),
        "reactive ConstPacked text inside nested ScopedTheme must write inner palette on frame 1"
    );
}

#[test]
fn nested_scoped_theme_binds_palette_through_anchored_view_siblings_and_show() {
    use nativeview_view::{view, AnchoredView};

    let theme_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let show_h: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::new(RefCell::new(None));
    let th = Rc::clone(&theme_h);
    let sh = Rc::clone(&show_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let inner_theme = LocalSignal::new(ThemeValues::light());
        let show_extra = LocalSignal::new(false);
        *th.borrow_mut() = Some(inner_theme);
        *sh.borrow_mut() = Some(show_extra);

        let explicit_anchored = ScopedTheme::new(inner_theme)
            .theme_id("explicit-anchor")
            .child(AnchoredView::new(
                0xDEAD_BEEF,
                Node::new()
                    .test_id("explicit-anchored-child")
                    .class(tw!("bg-background text-foreground")),
            ));

        let macro_tree = view! {
            Node(test_id: "outer", class: "bg-background") {
                ScopedTheme(theme: inner_theme, theme_id: "anchored-preview") {
                    Node(test_id: "anchored-child", class: "bg-background text-foreground")
                    Node(test_id: "sibling-child", class: "bg-card text-card-foreground")
                    if show_extra.get() {
                        Node(test_id: "show-child", class: "bg-primary text-primary-foreground")
                    }
                }
            }
        };

        ScopedTheme::new(ThemeValues::light()).child((macro_tree, explicit_anchored))
    });

    surface.reconcile(FrameId(1));
    let explicit = surface
        .store()
        .find_by_test_id("explicit-anchored-child")
        .expect("explicit-anchored");
    let anchored = surface.store().find_by_test_id("anchored-child").expect("anchored");
    let sibling = surface.store().find_by_test_id("sibling-child").expect("sibling");
    assert_eq!(
        surface.store().tokens().node_theme_attr(explicit),
        Some("explicit-anchor"),
        "explicit AnchoredView inside nested ScopedTheme must not swallow token palette binding"
    );
    assert_eq!(
        surface.store().tokens().node_theme_attr(anchored),
        Some("anchored-preview"),
        "view! macro AnchoredView inside nested ScopedTheme must not swallow token palette binding"
    );
    assert_eq!(
        surface.store().tokens().node_theme_attr(sibling),
        Some("anchored-preview"),
        "every direct sibling root inside nested ScopedTheme must bind the scoped palette"
    );

    // Flip inner ScopedTheme to Dark AND toggle Show(true) dynamically.
    let inner_sig = theme_h.borrow().expect("inner_theme");
    let show_sig = show_h.borrow().expect("show_extra");
    let dark = ThemeValues::dark();
    surface.run_in_runtime(|| {
        inner_sig.set(dark.clone());
        show_sig.set(true);
    });
    let changes = surface.reconcile(FrameId(2));
    assert!(changes.tokens_changed);

    let show_child = surface.store().find_by_test_id("show-child").expect("show-child");
    assert_eq!(
        surface.store().tokens().node_theme_attr(show_child),
        Some("anchored-preview"),
        "dynamic Show branch directly inside ScopedTheme must bind the scoped palette"
    );
    for (name, id, slot) in [
        ("explicit", explicit, SemanticColor::Background),
        ("anchored", anchored, SemanticColor::Background),
        ("sibling", sibling, SemanticColor::Card),
        ("show", show_child, SemanticColor::Primary),
    ] {
        let b = surface.store().semantic_color_bindings(id).expect(name);
        assert_eq!(
            surface.store().resolve_semantic_color(id, b.background),
            Some(dark.color(slot)),
            "{name} must resolve updated Dark palette through nested ScopedTheme"
        );
    }
    // Outer remains Light.
    let outer = surface.store().find_by_test_id("outer").expect("outer");
    let outer_b = surface.store().semantic_color_bindings(outer).expect("outer bindings");
    assert_eq!(
        surface.store().resolve_semantic_color(outer, outer_b.background),
        Some(ThemeValues::light().color(SemanticColor::Background))
    );
}

#[test]
fn nested_scoped_theme_propagates_palette_through_for_range_switch_lazy_and_progressive() {
    use nativeview_view::{For, ForKeyed, KeepAliveSwitch, LazyView, MountBudget, ProgressiveMount};

    let items_h: Rc<RefCell<Option<LocalSignal<Vec<u32>>>>> = Rc::new(RefCell::new(None));
    let range_h: Rc<RefCell<Option<LocalSignal<std::ops::Range<usize>>>>> =
        Rc::new(RefCell::new(None));
    let tab_h: Rc<RefCell<Option<LocalSignal<u8>>>> = Rc::new(RefCell::new(None));
    let theme_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));

    let ih = Rc::clone(&items_h);
    let rh = Rc::clone(&range_h);
    let tbh = Rc::clone(&tab_h);
    let th = Rc::clone(&theme_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![1u32]);
        let range = LocalSignal::new(0..1usize);
        let tab = LocalSignal::new(0u8);
        let inner_theme = LocalSignal::new(ThemeValues::light());
        *ih.borrow_mut() = Some(items);
        *rh.borrow_mut() = Some(range);
        *tbh.borrow_mut() = Some(tab);
        *th.borrow_mut() = Some(inner_theme);

        ScopedTheme::new(ThemeValues::light()).child(
            Node::new().test_id("outer-cf").class(tw!("bg-background")).child(
                ScopedTheme::new(inner_theme)
                    .theme_id("cf-preview")
                    .child((
                        For::new(items, |k| *k, |item| {
                            Node::new()
                                .test_id(format!("for-item-{item}"))
                                .class(tw!("bg-card"))
                        }),
                        ForKeyed::range(range, |idx| {
                            Node::new()
                                .test_id(format!("range-item-{idx}"))
                                .class(tw!("bg-primary"))
                        }),
                        KeepAliveSwitch::new(tab, |&k: &u8| {
                            Node::new()
                                .test_id(format!("switch-tab-{k}"))
                                .class(tw!("bg-background"))
                        }),
                        LazyView::new(|| async {
                            Node::new()
                                .test_id("lazy-resolved")
                                .class(tw!("bg-primary"))
                        }),
                        ProgressiveMount::new(vec![0u8, 1], |v, _| {
                            Node::new()
                                .test_id(format!("prog-item-{v}"))
                                .class(tw!("bg-card"))
                        })
                        .budget(MountBudget::EAGER),
                    )),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    // Drive the spawned LazyView async task so its resolved view mounts cleanly.
    let _ = surface.poll_work(std::task::Waker::noop());
    surface.reconcile(FrameId(2));

    let dark = ThemeValues::dark();
    let inner_sig = theme_h.borrow().expect("inner_theme");
    let items_sig = items_h.borrow().expect("items");
    let range_sig = range_h.borrow().expect("range");
    let tab_sig = tab_h.borrow().expect("tab");
    surface.run_in_runtime(|| {
        inner_sig.set(dark.clone());
        items_sig.set(vec![1, 2]);
        range_sig.set(0..2);
        tab_sig.set(1);
    });
    surface.reconcile(FrameId(3));

    for (tid, slot) in [
        ("for-item-1", SemanticColor::Card),
        ("for-item-2", SemanticColor::Card),
        ("range-item-0", SemanticColor::Primary),
        ("range-item-1", SemanticColor::Primary),
        ("switch-tab-1", SemanticColor::Background),
        ("lazy-resolved", SemanticColor::Primary),
        ("prog-item-0", SemanticColor::Card),
        ("prog-item-1", SemanticColor::Card),
    ] {
        let id = surface
            .store()
            .find_by_test_id(tid)
            .unwrap_or_else(|| panic!("missing `{tid}`"));
        let b = surface.store().semantic_color_bindings(id).expect(tid);
        assert_eq!(
            surface.store().resolve_semantic_color(id, b.background),
            Some(dark.color(slot)),
            "`{tid}` must resolve nested ScopedTheme Dark palette (not outer Light)"
        );
    }
    // Check explicit `data-nv-theme` binding on direct roots of each control-flow primitive.
    for tid in ["for-item-2", "range-item-1", "lazy-resolved", "prog-item-1"] {
        let id = surface.store().find_by_test_id(tid).expect(tid);
        assert_eq!(
            surface.store().tokens().node_theme_attr(id),
            Some("cf-preview"),
            "`{tid}` must carry scoped data-nv-theme attribute"
        );
    }
    // KeepAliveSwitch wraps its slot in a visibility Node which carries the scoped palette.
    let switch_child = surface.store().find_by_test_id("switch-tab-1").expect("switch-tab-1");
    let switch_wrapper = surface.store().parent(switch_child).expect("switch wrapper");
    assert_eq!(
        surface.store().tokens().node_theme_attr(switch_wrapper),
        Some("cf-preview"),
        "KeepAliveSwitch wrapper must carry scoped data-nv-theme attribute"
    );
}
