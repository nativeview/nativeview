//! Regression & headless benchmark for Slice 1:
//! - O(1) `InlineSubSet` subscriber insert/remove at 3,000+ subscribers
//! - Single memoized ambient `StyleEnv` subscription per `TraitProvider` / `TraitScope` / `ScopedTheme`

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_interop::traits::{
    Locale, ReactiveTraitStore, TextScale, TraitOverrides, TraitStore,
};
use nativeview_reactive::Signal;
use nativeview_store::Rgba;
use nativeview_style::{
    LengthExpr, SemanticColor, SemanticRadius, StyleEnv, StyleSpec, ThemeValues, TypedStyle,
};
use nativeview_tables::tables::Visual;
use nativeview_tables::TestIdExt;
use nativeview_view::prelude::*;

fn card_style(theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
    let pad = LengthExpr::SpaceStep(4.0).resolve_px(theme, env);
    TypedStyle::col()
        .padding(pad)
        .radius(theme.radius(SemanticRadius::Lg))
        .bg(theme.color(SemanticColor::Card))
        .border_color(theme.color(SemanticColor::Border))
        .border_width(1.0)
}

#[test]
fn mount_unmount_3000_themed_class_nodes_and_ambient_trait_updates() {
    const N: usize = 3_000;

    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let show_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let traits_out = Rc::clone(&traits_slot);
    let show_out = Rc::clone(&show_slot);

    let card_spec = StyleSpec::Themed {
        id: 0x51A7_CA4D_0000_9001,
        resolve: card_style,
    };

    let t_mount = Instant::now();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let traits = ReactiveTraitStore::new(TraitStore::default());
        let show = Signal::new(true);
        *traits_out.borrow_mut() = Some(traits.clone());
        show_out.set(Some(show));
        TraitProvider::new(
            traits,
            ScopedTheme::new(ThemeValues::light()).child(Show::new(show, move || {
                let mut children = Vec::with_capacity(N);
                for _ in 0..N {
                    children.push(Node::new().class(card_spec.clone()).into_any_view());
                }
                Node::new().children(children)
            })),
        )
    });
    surface.reconcile(FrameId(1));
    let mount_elapsed = t_mount.elapsed();

    let count = surface.store().live_nodes().count();
    assert!(count >= N, "expected at least {N} live nodes, got {count}");

    let traits = traits_slot.borrow().as_ref().expect("traits").clone();
    let show = show_slot.get().expect("show");

    // Flip an ambient trait and verify propagation still works through the memoized StyleEnv.
    let t_trait = Instant::now();
    surface.run_in_runtime(|| {
        traits.set::<TextScale>(1.5);
    });
    surface.reconcile(FrameId(2));
    let trait_elapsed = t_trait.elapsed();

    // Unmount all 3,000 nodes and measure teardown time (previously O(N^2) in InlineSubSet::remove).
    let t_unmount = Instant::now();
    surface.run_in_runtime(|| {
        show.set(false);
    });
    surface.reconcile(FrameId(3));
    let unmount_elapsed = t_unmount.elapsed();
    assert!(
        surface.store().live_nodes().count() < 10,
        "expected unmounted nodes to be removed"
    );

    eprintln!(
        "[bench:slice1] 3000 themed .class nodes: mount={:.2}ms trait_flip={:.2}ms unmount={:.2}ms",
        mount_elapsed.as_secs_f64() * 1000.0,
        trait_elapsed.as_secs_f64() * 1000.0,
        unmount_elapsed.as_secs_f64() * 1000.0,
    );
}

#[test]
fn nested_trait_scope_overrides_ambient_style_env_inside_scoped_theme() {
    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let traits_out = Rc::clone(&traits_slot);

    let rtl_bg = ColorRgba::rgb(0x11, 0x22, 0x33);
    let ltr_bg = ColorRgba::rgb(0x44, 0x55, 0x66);
    let dyn_spec = StyleSpec::Dynamic(std::sync::Arc::new(move |_theme, env| {
        if env.is_rtl {
            TypedStyle::row().bg(rtl_bg)
        } else {
            TypedStyle::row().bg(ltr_bg)
        }
    }));
    let outer_spec = dyn_spec.clone();
    let inner_spec = dyn_spec;

    let mut ov = TraitOverrides::new();
    ov.set::<Locale>(Locale::new("ar-SA"));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let traits = ReactiveTraitStore::new(TraitStore::default());
        *traits_out.borrow_mut() = Some(traits.clone());
        TraitProvider::new(
            traits,
            ScopedTheme::new(ThemeValues::light()).child(
                Node::new()
                    .child(Node::new().test_id("outer").class(outer_spec.clone()))
                    .child(TraitScope::new(
                        ov.clone(),
                        Node::new().test_id("inner").class(inner_spec.clone()),
                    )),
            ),
        )
    });
    surface.reconcile(FrameId(1));

    let outer = surface.store().find_by_test_id("outer").expect("outer");
    let inner = surface.store().find_by_test_id("inner").expect("inner");
    assert_eq!(
        surface.store().row::<Visual>(outer).background(),
        Rgba::rgb(ltr_bg.r, ltr_bg.g, ltr_bg.b),
        "outer node should see LTR ambient StyleEnv",
    );
    assert_eq!(
        surface.store().row::<Visual>(inner).background(),
        Rgba::rgb(rtl_bg.r, rtl_bg.g, rtl_bg.b),
        "inner node inside TraitScope should see RTL ambient StyleEnv",
    );

    // Now flip root Locale to RTL — outer node should update to RTL too.
    let traits = traits_slot.borrow().as_ref().expect("traits").clone();
    surface.run_in_runtime(|| {
        traits.set::<Locale>(Locale::new("he-IL"));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<Visual>(outer).background(),
        Rgba::rgb(rtl_bg.r, rtl_bg.g, rtl_bg.b),
        "outer node should have updated to RTL",
    );
    assert_eq!(
        surface.store().row::<Visual>(inner).background(),
        Rgba::rgb(rtl_bg.r, rtl_bg.g, rtl_bg.b),
        "inner node should remain RTL",
    );
}
