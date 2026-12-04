//! Integration tests for `nativeview_style::TypedStyle` (`TypedStyleAdaptiveExt`) and
//! `nativeview_view` (`AdaptiveNodeExt` / `AdaptivePaintModifier`) override semantics.

use std::hint::black_box;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, SemanticTone, SystemColor,
    TypedStyleAdaptiveExt,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::{NodeStore, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Typography, Visual};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_view::{Node, ReactiveSurface, Text};

nativeview_test_support::install_counting_allocator!();

#[test]
fn typed_style_adaptive_merge_clone_and_zero_alloc_fixed() {
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]).len());
    assert!(probe >= 1);

    let (fixed, allocs) = count_allocs(|| {
        TypedStyle::new()
            .bg_adaptive(ColorRgba::WHITE)
            .color_adaptive(ColorRgba::BLACK)
            .border_adaptive(1.0, ColorRgba::rgb(226, 232, 240))
    });
    assert_eq!(allocs, 0, "fixed-color adaptive builders must be 0-alloc");
    assert!(!fixed.has_extension());
    assert!(fixed.adaptive_paint().is_none());

    let light_bg = ColorRgba::rgb(255, 255, 255);
    let dark_bg = ColorRgba::rgb(18, 18, 22);
    let base = TypedStyle::new()
        .bg_adaptive(AdaptiveColor::pair_with_tone(
            light_bg,
            dark_bg,
            SemanticTone::Emphasis,
        ))
        .color_adaptive(SystemColor::LabelPrimary)
        .border_color_adaptive(SystemColor::BorderSubtle);

    // Arc-backed StyleExtension cloning performs 0 heap allocations.
    let (cloned, clone_allocs) = count_allocs(|| base.clone());
    assert_eq!(clone_allocs, 0, "TypedStyle::clone with StyleExtension must be 0-alloc");
    assert_eq!(base, cloned);

    // Overwriting bg with a fixed color clears only bg on the copy-on-write extension.
    let merged = base.merge_opt(Some(&TypedStyle::new().bg(ColorRgba::rgb(250, 204, 21))));
    let ap = merged.adaptive_paint().expect("fg/border still adaptive");
    assert!(!ap.has_bg());
    assert_eq!(ap.fg_system, SystemColor::LabelPrimary);
    assert_eq!(ap.border_system, SystemColor::BorderSubtle);

    // Clearing all remaining channels prunes the extension to None.
    let all_fixed = merged
        .color(ColorRgba::BLACK)
        .border_color(ColorRgba::WHITE);
    assert!(all_fixed.adaptive_paint().is_none());
    assert!(!all_fixed.has_extension());
}

#[test]
fn standalone_bg_adaptive_overrides_reactive_style_and_survives_clear_from() {
    let style_sig_slot = std::rc::Rc::new(std::cell::RefCell::new(None::<LocalSignal<TypedStyle>>));
    let slot_for_mount = std::rc::Rc::clone(&style_sig_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let style_sig = LocalSignal::new(
            TypedStyle::new()
                .bg_adaptive(SystemColor::SurfaceCanvas)
                .color_adaptive(SystemColor::LabelPrimary)
                .border_color_adaptive(SystemColor::BorderStrong),
        );
        *slot_for_mount.borrow_mut() = Some(style_sig);
        Node::new()
            .test_id("card")
            .style(style_sig)
            .bg_adaptive(AdaptiveColor::pair_with_tone(
                ColorRgba::rgb(240, 249, 255),
                ColorRgba::rgb(12, 74, 110),
                SemanticTone::Accent,
            ))
            .child(Text("hello").test_id("lbl").color_adaptive(SystemColor::Info))
    });

    surface.reconcile(FrameId(1));
    let card = surface.store().get_by_test_id("card").unwrap();
    let lbl = surface.store().get_by_test_id("lbl").unwrap();

    // Frame 1: standalone `.bg_adaptive` wins for bg, while reactive `.style` supplies fg & border.
    let vis = surface.store().try_row::<Visual>(card).unwrap();
    assert_eq!(vis.background(), Rgba::rgb(240, 249, 255));
    let ap = surface
        .store()
        .try_row::<AdaptivePaint>(card)
        .expect("AdaptivePaint present on card");
    assert_eq!(ap.bg_system(), SystemColor::None);
    assert_eq!(ap.bg_tone(), SemanticTone::Accent);
    assert_eq!(ap.dark_bg(), Some(Rgba::rgb(12, 74, 110)));
    assert_eq!(ap.fg_system(), SystemColor::LabelPrimary);
    assert_eq!(ap.border_system(), SystemColor::BorderStrong);

    let lbl_ap = surface
        .store()
        .try_row::<AdaptivePaint>(lbl)
        .expect("TextView color_adaptive attached AdaptivePaint");
    assert_eq!(lbl_ap.fg_system(), SystemColor::Info);

    // Frame 2: reactive `.style` changes bg + fg -> standalone bg MUST NOT be clobbered, while fg updates!
    let style_sig = style_sig_slot.borrow().expect("signal installed");
    surface.run_in_runtime(|| {
        style_sig.set(
            TypedStyle::new()
                .bg_adaptive(SystemColor::Danger)
                .color_adaptive(SystemColor::Success),
        );
    });
    surface.reconcile(FrameId(2));

    let vis = surface.store().try_row::<Visual>(card).unwrap();
    assert_eq!(vis.background(), Rgba::rgb(240, 249, 255));
    let ap = surface.store().try_row::<AdaptivePaint>(card).unwrap();
    assert_eq!(ap.bg_system(), SystemColor::None);
    assert_eq!(ap.bg_tone(), SemanticTone::Accent);
    assert_eq!(ap.dark_bg(), Some(Rgba::rgb(12, 74, 110)));
    assert_eq!(ap.fg_system(), SystemColor::Success);
    assert_eq!(ap.border_system(), SystemColor::None);

    // Frame 3: reactive `.style` drops all adaptive extensions (switches to plain Fixed style),
    // invoking `StyleExtension::clear_from(..., override_color_channels)` -> MUST preserve standalone
    // bg channel while clearing non-overridden fg channel!
    surface.run_in_runtime(|| {
        style_sig.set(TypedStyle::new().color(ColorRgba::BLACK));
    });
    surface.reconcile(FrameId(3));

    let ap = surface
        .store()
        .try_row::<AdaptivePaint>(card)
        .expect("standalone bg_adaptive row MUST survive clear_from");
    assert_eq!(ap.bg_system(), SystemColor::None);
    assert_eq!(ap.bg_tone(), SemanticTone::Accent);
    assert_eq!(ap.dark_bg(), Some(Rgba::rgb(12, 74, 110)));
    assert_eq!(ap.fg_system(), SystemColor::None);
    assert_eq!(ap.fg_tone(), SemanticTone::Default);
    assert_eq!(ap.dark_fg(), None);
    assert_eq!(ap.border_system(), SystemColor::None);
    assert_eq!(
        surface.store().try_row::<Typography>(card).unwrap().color(),
        Rgba::BLACK
    );
}

#[test]
fn static_style_overridden_by_fixed_bg_adaptive_attaches_no_adaptive_row_when_only_bg_was_adaptive()
{
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .test_id("box")
            .style(TypedStyle::new().bg_adaptive(SystemColor::SurfaceBase))
            .bg_adaptive(ColorRgba::rgb(10, 20, 30))
    });
    surface.reconcile(FrameId(1));
    let node = surface.store().get_by_test_id("box").unwrap();
    assert_eq!(
        surface.store().try_row::<Visual>(node).unwrap().background(),
        Rgba::rgb(10, 20, 30)
    );
    assert!(
        !surface.store().has::<AdaptivePaint>(node),
        "fixed standalone bg_adaptive overriding bg-only adaptive style must not allocate AdaptivePaint"
    );
}

#[test]
fn reactive_adaptive_modifier_updates_and_clears_channel() {
    let color_slot = std::rc::Rc::new(std::cell::RefCell::new(None::<LocalSignal<AdaptiveColor>>));
    let slot_clone = std::rc::Rc::clone(&color_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let bg = LocalSignal::new(AdaptiveColor::system(SystemColor::Accent));
        *slot_clone.borrow_mut() = Some(bg);
        Node::new().test_id("chip").bg_adaptive(bg)
    });
    surface.reconcile(FrameId(1));
    let chip = surface.store().get_by_test_id("chip").unwrap();
    assert_eq!(
        surface.store().try_row::<AdaptivePaint>(chip).unwrap().bg_system(),
        SystemColor::Accent
    );

    let bg = color_slot.borrow().expect("signal installed");
    surface.run_in_runtime(|| bg.set(AdaptiveColor::fixed(ColorRgba::rgb(1, 2, 3))));
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().try_row::<Visual>(chip).unwrap().background(),
        Rgba::rgb(1, 2, 3)
    );
    let ap = surface.store().try_row::<AdaptivePaint>(chip).unwrap();
    assert_eq!(ap.bg_system(), SystemColor::None);
    assert_eq!(ap.dark_bg(), None);

    // Sanity check direct clear_from with override_color_channels == 0 detaches row completely.
    let mut store = NodeStore::new();
    let style = TypedStyle::new().bg_adaptive(SystemColor::SurfaceBase);
    let mut tx = store.tx();
    let n = tx.create();
    style.apply_to_tx(&mut tx, n);
    tx.commit_into(&mut Default::default());
    assert!(store.has::<AdaptivePaint>(n));

    let mut tx = store.tx();
    style.clear_diff_from(None, &mut tx, n, None);
    tx.commit_into(&mut Default::default());
    assert!(!store.has::<AdaptivePaint>(n));
}
