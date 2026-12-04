//! Allocation guards for Slice 1C primitives ([INV:bench-and-alloc-guards]):
//! - fixed `ColorRgba` in `TypedSurfaceStyle`/`TypedTextStyle` allocates zero heap memory,
//! - `AdaptiveColor` merge & fixed-override transitions behave cleanly,
//! - `TableAttr::chain_all` allocates 0 times for 0/1 items and 1 time (`Rc<[TableLeaf]>`) for 3+ items.

use std::hint::black_box;

use nativeview_abi::ColorRgba;
use nativeview_dioxus::prelude::*;
use nativeview_store::{NodeId, Transaction};
use nativeview_linking::Link;
use nativeview_tables::tables::Visual;
use nativeview_test_support::count_allocs;
use nativeview_ui::{
    AdaptiveColor, AdaptiveStyleExt, SurfaceStyleExt, SystemColor, TypedSurfaceStyle,
    TypedTextStyle,
};

nativeview_test_support::install_counting_allocator!();

fn link_leaf(href: &'static str) -> TableAttr {
    table_attr::<Link, _>(href, |tx: &mut Transaction<'_>, node: NodeId, h: &&'static str| {
        tx.edit::<Link>(node).href(h);
    })
}

fn z_leaf(z: i32) -> TableAttr {
    table_attr::<Visual, _>(z, |tx: &mut Transaction<'_>, node: NodeId, z: &i32| {
        tx.edit::<Visual>(node).z_index(Some(*z));
    })
}

#[test]
fn counting_allocator_self_check() {
    let (b, allocs) = count_allocs(|| black_box(Box::new(42u8)));
    drop(b);
    assert!(allocs > 0, "CountingAlloc self-check failed");
}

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
    assert_eq!(allocs, 0, "fixed ColorRgba TypedSurfaceStyle/TypedTextStyle must not allocate");
}

#[test]
fn adaptive_color_merge_and_fixed_override_transitions() {
    let mut adaptive = TypedStyle::new()
        .surface(
            TypedSurfaceStyle::<AdaptiveColor>::default()
                .background(SystemColor::SurfaceBase)
                .border_width(1.0)
                .border_color(SystemColor::BorderSubtle)
                .border_radius(8.0),
        )
        .text_style(TypedTextStyle::adaptive(SystemColor::LabelPrimary, 14.0).font_size(15.0));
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
        cleared.is_none() || cleared.is_some_and(|a| a.bg_system == SystemColor::None && a.fg_system == SystemColor::None),
        "fixed override must clear adaptive system channels"
    );
}

#[test]
fn table_attr_chain_all_allocates_zero_for_single_and_once_for_three() {
    let (none_res, none_allocs) = count_allocs(|| TableAttr::chain_all([None, None, None]));
    assert!(none_res.is_none());
    assert_eq!(none_allocs, 0, "chain_all with all None must not allocate");

    let one = link_leaf("nv://only");
    let (one_res, one_allocs) = count_allocs(|| TableAttr::chain_all([None, Some(one), None]));
    assert!(one_res.is_some());
    assert_eq!(one_allocs, 0, "chain_all with one Some must not allocate");

    let a = link_leaf("nv://a");
    let b = z_leaf(1);
    let c = z_leaf(2);
    let (many_res, many_allocs) = count_allocs(|| TableAttr::chain_all([Some(a), Some(b), Some(c)]));
    assert!(many_res.is_some());
    assert_eq!(
        many_allocs, 1,
        "chain_all with 3 leaves must allocate a single Rc<[TableLeaf]> (no intermediate Vec)"
    );
}
