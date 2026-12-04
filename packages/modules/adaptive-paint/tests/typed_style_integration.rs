//! Integration tests for `AdaptiveStyleExt` and `StyleExtension` on `nativeview_dioxus::TypedStyle`.

use std::hint::black_box;

use dioxus_core::{AttributeValue, ElementId, IntoAttributeValue, WriteMutations};
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptivePaint, AdaptiveStyleExt, SemanticTone, SystemColor,
};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{NvMutationWriter, TypedStyle};
use nativeview_store::Rgba;
use nativeview_tables::tables::{Typography, Visual};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn adaptive_color_builders_merge_apply_and_clear_lifecycle() {
    let light_bg = ColorRgba::rgb(255, 255, 255);
    let dark_bg = ColorRgba::rgb(18, 18, 22);
    let light_fg = ColorRgba::rgb(15, 23, 42);
    let dark_fg = ColorRgba::rgb(241, 245, 249);
    let light_border = ColorRgba::rgb(226, 232, 240);
    let dark_border = ColorRgba::rgb(51, 65, 85);

    // 1. Dynamic pairs + SystemColor builders populate both Light snapshot and AdaptivePaintSpec.
    let base = TypedStyle::new()
        .bg_adaptive(AdaptiveColor::pair_with_tone(
            light_bg,
            dark_bg,
            SemanticTone::Emphasis,
        ))
        .color_adaptive(SystemColor::LabelPrimary)
        .border_adaptive(
            1.0,
            AdaptiveColor::system_with_fallbacks(
                SystemColor::BorderSubtle,
                light_border,
                dark_border,
            ),
        );

    let ap = base.adaptive_paint().expect("adaptive paint present");
    assert_eq!(ap.bg_system, SystemColor::None);
    assert_eq!(ap.bg_tone, SemanticTone::Emphasis);
    assert_eq!(ap.dark_bg, Some(dark_bg));
    assert_eq!(ap.fg_system, SystemColor::LabelPrimary);
    assert_eq!(ap.border_system, SystemColor::BorderSubtle);
    assert_eq!(ap.dark_border, Some(dark_border));
    assert_eq!(base.style().background, light_bg);
    assert_eq!(base.style().border_color, light_border);

    // 2. merge_opt: overriding `bg` with a Fixed color clears bg's adaptive channel while keeping fg/border.
    let fixed_override = TypedStyle::new().bg(ColorRgba::rgb(250, 204, 21));
    assert!(fixed_override.adaptive_paint().is_none());
    let merged = base.clone().merge_opt(Some(&fixed_override));
    assert_eq!(merged.style().background, ColorRgba::rgb(250, 204, 21));
    let merged_ap = merged.adaptive_paint().expect("fg/border still adaptive");
    assert_eq!(merged_ap.bg_system, SystemColor::None);
    assert_eq!(merged_ap.bg_tone, SemanticTone::Default);
    assert_eq!(merged_ap.dark_bg, None);
    assert_eq!(merged_ap.fg_system, SystemColor::LabelPrimary);
    assert_eq!(merged_ap.border_system, SystemColor::BorderSubtle);

    // 3. Overriding all remaining channels with Fixed drops `adaptive_paint` back to `None`.
    let all_fixed = merged.merge_opt(Some(
        &TypedStyle::new()
            .color(light_fg)
            .border_color(light_border),
    ));
    assert!(all_fixed.adaptive_paint().is_none());

    // 4. Direct builder overwrite from adaptive -> fixed also clears `adaptive_paint`.
    let overwritten = TypedStyle::new()
        .bg_adaptive(SystemColor::SurfaceBase)
        .bg(ColorRgba::WHITE);
    assert!(overwritten.adaptive_paint().is_none());

    // 5. Apply -> update -> revert to Fixed -> clear_diff_from in NodeStore.
    let mut writer = NvMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| {
        tx.create_placeholder(ElementId(1));
        tx.set_attribute(
            NV_TYPED_STYLE_ATTR,
            None,
            &base.clone().into_value(),
            ElementId(1),
        );
        tx.append_children(ElementId(0), 1);
    });
    let node = writer.resolve_el(ElementId(1)).unwrap();
    let row = writer
        .store()
        .try_row::<AdaptivePaint>(node)
        .expect("AdaptivePaint attached");
    assert_eq!(row.bg_system(), SystemColor::None);
    assert_eq!(row.bg_tone(), SemanticTone::Emphasis);
    assert_eq!(row.dark_bg(), Some(Rgba::from(dark_bg)));
    assert_eq!(row.fg_system(), SystemColor::LabelPrimary);
    assert_eq!(row.border_system(), SystemColor::BorderSubtle);
    assert_eq!(row.dark_border(), Some(Rgba::from(dark_border)));

    // Updating to a different adaptive subset (only fg Dynamic) resets bg/border fields cleanly.
    let fg_only = TypedStyle::new().color_adaptive(AdaptiveColor::pair(light_fg, dark_fg));
    writer.with_transaction(|tx| {
        tx.set_attribute(
            NV_TYPED_STYLE_ATTR,
            None,
            &fg_only.into_value(),
            ElementId(1),
        );
    });
    let row = writer
        .store()
        .try_row::<AdaptivePaint>(node)
        .expect("AdaptivePaint retained");
    assert_eq!(row.bg_system(), SystemColor::None);
    assert_eq!(row.bg_tone(), SemanticTone::Default);
    assert_eq!(row.dark_bg(), None);
    assert_eq!(row.fg_system(), SystemColor::None);
    assert_eq!(row.fg_tone(), SemanticTone::Default);
    assert_eq!(row.dark_fg(), Some(Rgba::from(dark_fg)));
    assert_eq!(row.border_system(), SystemColor::None);
    assert_eq!(row.dark_border(), None);

    // Switching to a Fixed style detaches AdaptivePaint completely.
    let fixed_only = TypedStyle::new().color(ColorRgba::BLACK);
    writer.with_transaction(|tx| {
        tx.set_attribute(
            NV_TYPED_STYLE_ATTR,
            None,
            &fixed_only.into_value(),
            ElementId(1),
        );
    });
    assert!(
        !writer.store().has::<AdaptivePaint>(node),
        "switching from adaptive to fixed must detach AdaptivePaint"
    );
    assert_eq!(
        writer.store().try_row::<Typography>(node).unwrap().color(),
        Rgba::BLACK
    );

    // Re-attach adaptive and remove nv_style (`AttributeValue::None`) -> detaches AdaptivePaint.
    writer.with_transaction(|tx| {
        tx.set_attribute(
            NV_TYPED_STYLE_ATTR,
            None,
            &base.into_value(),
            ElementId(1),
        );
    });
    assert!(writer.store().has::<AdaptivePaint>(node));
    writer.with_transaction(|tx| {
        tx.set_attribute(
            NV_TYPED_STYLE_ATTR,
            None,
            &AttributeValue::None,
            ElementId(1),
        );
    });
    assert!(
        !writer.store().has::<AdaptivePaint>(node),
        "clearing nv_style must detach AdaptivePaint"
    );
}

#[test]
fn fixed_color_adaptive_builders_zero_alloc_and_zero_adaptive_paint_rows() {
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]).len());
    assert!(probe >= 1, "CountingAlloc positive control must observe allocations");

    // 1. Building a fixed-color style through `bg_adaptive` / `color_adaptive` / `border_adaptive`
    //    must perform 0 heap allocations and attach no `StyleExtension`.
    let (style_a, build_allocs) = count_allocs(|| {
        TypedStyle::new()
            .bg_adaptive(ColorRgba::WHITE)
            .color_adaptive(ColorRgba::BLACK)
            .border_adaptive(1.0, ColorRgba::rgb(226, 232, 240))
    });
    assert_eq!(
        build_allocs, 0,
        "fixed-color bg_adaptive/color_adaptive/border_adaptive must perform 0 heap allocs"
    );
    assert!(!style_a.has_extension());
    assert!(style_a.adaptive_paint().is_none());

    let mut writer = NvMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| {
        tx.create_placeholder(ElementId(1));
        tx.append_children(ElementId(0), 1);
    });
    let attr_a = style_a.into_value();
    let attr_b = TypedStyle::new()
        .bg_adaptive(ColorRgba::rgb(248, 250, 252))
        .color_adaptive(ColorRgba::rgb(15, 23, 42))
        .border_adaptive(2.0, ColorRgba::rgb(148, 163, 184))
        .into_value();

    // Warm node tables and writer caches.
    for _ in 0..2 {
        writer.with_transaction(|tx| {
            tx.set_attribute(NV_TYPED_STYLE_ATTR, None, &attr_a, ElementId(1));
        });
        writer.with_transaction(|tx| {
            tx.set_attribute(NV_TYPED_STYLE_ATTR, None, &attr_b, ElementId(1));
        });
    }

    // 2. Steady-state commit through `NvMutationWriter` performs 0 heap allocations and creates
    //    0 `AdaptivePaint` rows.
    let (_, apply_allocs) = count_allocs(|| {
        writer.with_transaction(|tx| {
            tx.set_attribute(NV_TYPED_STYLE_ATTR, None, &attr_a, ElementId(1));
        });
    });
    assert_eq!(
        apply_allocs, 0,
        "applying fixed-color adaptive builders through NvMutationWriter must perform 0 heap allocs"
    );

    let node = writer.resolve_el(ElementId(1)).expect("element bound");
    assert!(
        !writer.store().has::<AdaptivePaint>(node),
        "fixed-color adaptive builders must never attach an AdaptivePaint row"
    );
    let vis = writer.store().try_row::<Visual>(node).expect("Visual row");
    assert_eq!(vis.background(), Rgba::WHITE);
    assert_eq!(vis.border_width(), 1.0);
    assert_eq!(vis.border_color(), Rgba::rgb(226, 232, 240));
    assert_eq!(
        writer.store().try_row::<Typography>(node).expect("Typography row").color(),
        Rgba::BLACK
    );
}
