//! Slice S7 store-native semantic token palette (`TokenTable`), zero-effect pure-semantic
//! `StyleSpec::Semantic` mounting, `CountingAlloc` zero-alloc 1,000-node flip, and nested
//! `ScopedTheme` disposal cleanup tests.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, SemanticColor, ThemeOverride, ThemeValues};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[test]
fn thousand_pure_semantic_nodes_flip_in_o1_with_zero_per_node_effects_and_zero_allocs() {
    let spec = tw!("bg-card text-card-foreground border border-border");
    assert!(
        spec.is_pure_semantic(),
        "pure semantic-color tw! must lower to StyleSpec::Semantic"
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
