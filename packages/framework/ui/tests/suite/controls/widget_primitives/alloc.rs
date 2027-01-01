//! Allocation guards for Slice 1C primitives ([INV:bench-and-alloc-guards]):
//! - fixed `ColorRgba` in `TypedSurfaceStyle`/`TypedTextStyle` allocates zero heap memory,
//! - `AdaptiveColor` merge & fixed-override transitions behave cleanly,
//! - `ModifierList` (`SmallVec<[AnyModifier; 2]>`) allocates 0 times when empty and avoids heap
//!   backing spills for up to 2 inline modifiers.

use std::hint::black_box;

use nativeview_abi::ColorRgba;
use nativeview_linking::Link;
use nativeview_store::{NodeId, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{TextAlign, Visual};
use nativeview_test_support::count_allocs;
use nativeview_ui::{
    AdaptiveStyleExt, AdaptiveSurfaceStyleExt, SurfaceStyleExt, SystemColor, TypedSurfaceStyle,
    TypedTextStyle,
};
use nativeview_view::{table_fn, Modifier, ModifierList};

fn link_mod(href: &'static str) -> impl Modifier + 'static {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.edit::<Link>(node).href(href);
    })
}

fn z_mod(z: i32) -> impl Modifier + 'static {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.edit::<Visual>(node).z_index(Some(z));
    })
}

#[test]
fn counting_allocator_self_check() {
    let (b, allocs) = count_allocs(|| black_box(Box::new(42u8)));
    drop(b);
    assert!(allocs > 0, "CountingAlloc self-check failed");
}

/// Not with `origins`: there every write of a style also records its place in the source.
#[cfg(not(feature = "origins"))]
#[test]
fn fixed_surface_and_text_style_allocate_zero() {
    let bg = ColorRgba::rgb(255, 255, 255);
    let border = ColorRgba::rgb(226, 232, 240);
    let fg = ColorRgba::rgb(15, 23, 42);

    // Warm the process-global empty `box_shadows` sentinel once before measuring steady state.
    let _ = black_box(TypedStyle::new().box_shadows(None));

    let (count, allocs) = count_allocs(|| {
        let mut adaptive_hits = 0usize;
        for _ in 0..200 {
            let st = TypedStyle::new()
                .surface(TypedSurfaceStyle {
                    background: black_box(bg),
                    border_width: 1.0,
                    border_color: black_box(border),
                    border_radius: 8.0,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .text_style(TypedTextStyle {
                    color: black_box(fg),
                    font_size: 14.0,
                    font_weight: 500,
                    text_align: TextAlign::Left,
                    opacity: 1.0,
                });
            if black_box(st.adaptive_paint().is_some()) {
                adaptive_hits += 1;
            }
        }
        adaptive_hits
    });
    assert_eq!(count, 0);
    assert_eq!(
        allocs, 0,
        "fixed ColorRgba TypedSurfaceStyle/TypedTextStyle must not allocate"
    );
}

#[test]
fn adaptive_color_merge_and_fixed_override_transitions() {
    let mut adaptive = TypedStyle::new()
        .adaptive_surface(
            TypedSurfaceStyle::adaptive()
                .background(SystemColor::SurfaceBase)
                .border_width(1.0)
                .border_color(SystemColor::BorderSubtle)
                .border_radius(8.0),
        )
        .adaptive_text_style(
            TypedTextStyle::adaptive(SystemColor::LabelPrimary, 14.0).font_size(15.0),
        );
    assert!(adaptive.adaptive_paint().is_some());

    // Merging a fixed surface/text override replaces every channel with fixed ColorRgba.
    let fixed_override = TypedStyle::new()
        .surface(TypedSurfaceStyle {
            background: ColorRgba::rgb(250, 250, 250),
            border_width: 1.0,
            border_color: ColorRgba::rgb(200, 200, 200),
            border_radius: 8.0,
            opacity: 1.0,
            box_shadow: None,
        })
        .text_style(TypedTextStyle {
            color: ColorRgba::rgb(10, 10, 10),
            font_size: 15.0,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });
    adaptive.merge(&fixed_override);
    let cleared = adaptive.adaptive_paint();
    assert!(
        cleared.is_none()
            || cleared.is_some_and(|a| a.bg_system == SystemColor::None
                && a.fg_system == SystemColor::None),
        "fixed override must clear adaptive system channels"
    );
}

#[test]
fn modifier_list_allocates_zero_when_empty_and_stays_inline_up_to_two() {
    let (empty, empty_allocs) = count_allocs(|| black_box(ModifierList::new()));
    assert!(empty.is_empty());
    assert_eq!(empty_allocs, 0, "empty ModifierList must not allocate");

    let (two, two_allocs) = count_allocs(|| {
        black_box(
            ModifierList::new()
                .with(link_mod("nv://a"))
                .with(z_mod(1)),
        )
    });
    assert_eq!(two.len(), 2);
    assert_eq!(
        two_allocs, 2,
        "2 modifiers fit inline in SmallVec<[AnyModifier; 2]> (1 box per AnyModifier, 0 vec spill)"
    );
    drop(two);
}

#[test]
fn docked_sheet_morph_and_spring_step_allocate_zero() {
    use nativeview_tables::tables::Side;
    use nativeview_tables::LayoutDirection;
    use nativeview_ui::{SheetDetent, SheetDockRect, SheetEdge, SheetSnapOutcome, SheetState};

    let open_rect = SheetDockRect::for_open_edge(Side::Bottom, 390.0, 844.0, 776.0, 20.0);
    let dock_rect = SheetDockRect::new(16.0, 770.0, 358.0, 52.0, 26.0);

    let (frames, allocs) = count_allocs(|| {
        let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 844.0)
            .with_dockable(true)
            .with_open_immediate(true);
        st.begin_drag(true);
        let _ = black_box(st.update_drag_2d(LayoutDirection::Ltr, 0.0, 280.0, 0.0));
        let out = black_box(st.end_drag_2d(LayoutDirection::Ltr, 0.0, 850.0, true));
        assert_eq!(out, SheetSnapOutcome::Docked);

        let mut evaluated = 0usize;
        for _ in 0..120 {
            if let Some(f) = st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect) {
                black_box(f);
                evaluated += 1;
            }
            if !st.step(1.0 / 60.0) {
                break;
            }
        }
        st.open_from_dock(0, true);
        for _ in 0..120 {
            if let Some(f) = st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect) {
                black_box(f);
                evaluated += 1;
            }
            if !st.step(1.0 / 60.0) {
                break;
            }
        }
        // Bidirectional interactive drag-up from dock + mid-flight catch reversal = 0 allocs.
        st.dock(false, 0.0);
        st.set_dock_extent_px(dock_rect.height);
        st.begin_drag_from_dock(0);
        let _ = black_box(st.update_drag_2d(LayoutDirection::Ltr, 0.0, -240.0, 0.0));
        if let Some(f) = st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect) {
            black_box(f);
            evaluated += 1;
        }
        let snapped = black_box(st.end_drag_2d(LayoutDirection::Ltr, 0.0, -750.0, true));
        assert!(matches!(snapped, SheetSnapOutcome::Snapped { .. }));
        for _ in 0..8 {
            if let Some(f) = st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect) {
                black_box(f);
                evaluated += 1;
            }
            let _ = st.step(1.0 / 60.0);
        }
        // Mid-flight catch while docking back down.
        st.dock(true, 400.0);
        let _ = st.step(1.0 / 60.0);
        st.begin_drag(true);
        let _ = black_box(st.update_drag_2d(LayoutDirection::Ltr, 0.0, -180.0, 0.0));
        let _ = black_box(st.end_drag_2d(LayoutDirection::Ltr, 0.0, -600.0, true));
        let _ = black_box(nativeview_ui::SheetDockMetrics::from_theme(&nativeview_ui::Theme::DARK));
        evaluated
    });
    assert!(frames >= 20, "expected animated morph frames, got {frames}");
    assert_eq!(
        allocs, 0,
        "SheetState bidirectional drag-to-dock, drag-up, mid-flight catch, SheetDockMetrics, and morph_frame must allocate zero heap memory"
    );
}
