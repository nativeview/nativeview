//! End-to-end tests for the zero-cost `nativeview-ui` [`Icon`] primitive:
//! static `IconDef`, dynamic `StaticIconPack` via `provide_icon_registry`, RTL `mirror_directional`,
//! decorative vs labeled ARIA semantics, and Web SSR output (`SvgWebSystem`).

use crate::common;

use std::sync::Arc;

use common::UiHarness;
use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_icons::{icon_key, IconDef, IconFlags, IconPackBuilder, IconRegistry, StaticIconPack};
use nativeview_store::NodeId;
use nativeview_svg::{
    parse_svg_path_data, FillRule, Paint, StrokeCap, StrokeJoin, Svg, SvgPicture, VectorShape,
};
use nativeview_svg_web::SvgWebSystem;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_ui::{
    provide_icon_registry, Icon, IconSize, IconSource, Theme, ThemeProvider,
};
use nativeview_view::view;

fn make_test_static_pack() -> (StaticIconPack, IconDef) {
    let search = SvgPicture::new(
        (0.0, 0.0, 24.0, 24.0),
        vec![VectorShape::stroked(
            parse_svg_path_data("M11 3 A8 8 0 1 0 11 19 A8 8 0 1 0 11 3 Z M21 21 L16.7 16.7"),
            Paint::CURRENT_COLOR,
            2.0,
        )],
    );
    let arrow = SvgPicture::new(
        (0.0, 0.0, 24.0, 24.0),
        vec![VectorShape::stroked(
            parse_svg_path_data("M5 12 H19 M12 5 L19 12 L12 19"),
            Paint::CURRENT_COLOR,
            2.0,
        )
        .with_stroke_cap(StrokeCap::Butt)
        .with_stroke_join(StrokeJoin::Miter)],
    );
    let mut b = IconPackBuilder::new("lucide").license_spdx("ISC");
    b.add_icon("search", &search, IconFlags::NONE).expect("add");
    b.add_icon("arrow-right", &arrow, IconFlags::MIRROR_RTL)
        .expect("add");
    let bytes = b.build().expect("build");
    let words_vec: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect();
    let static_words: &'static [u32] = Box::leak(words_vec.into_boxed_slice());
    let pack = StaticIconPack::from_static_words_const(static_words, "lucide");
    let (search_words, search_flags) = pack.get_words(icon_key("lucide:search")).expect("hit");
    let static_pic: &'static SvgPicture =
        Box::leak(Box::new(SvgPicture::from_static_words_const(search_words)));
    let def = IconDef::new("lucide:search", static_pic, search_flags);
    (pack, def)
}

fn find_svg_nodes(store: &nativeview_store::NodeStore) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store.try_row::<Svg>(id).is_some() {
            out.push(id);
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

#[test]
fn icon_renders_static_and_dynamic_packs_with_a11y_rtl_and_web_ssr() {
    let (pack, search_def) = make_test_static_pack();
    let registry = Arc::new(IconRegistry::new());
    registry.mount_static_pack(pack);
    let reg_for_view = Arc::clone(&registry);

    let harness = UiHarness::new(move || {
        provide_icon_registry(Arc::clone(&reg_for_view));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Icon(icon: IconSource::Def(search_def), size: IconSize::Md)
                Icon(
                    icon: IconSource::from("lucide:arrow-right"),
                    size: IconSize::Lg,
                    tint: ColorRgba::rgb(37, 99, 235),
                    label: "Next page",
                )
            }
        }
    });

    let store = harness.surface.store();
    let svg_nodes = find_svg_nodes(store);
    assert_eq!(svg_nodes.len(), 2, "expected 2 Icon LeafNodes");

    // 1. Decorative static IconDef: aria-hidden, untinted currentColor, non-mirrored.
    let first = svg_nodes[0];
    let first_svg = store.try_row::<Svg>(first).expect("first svg");
    assert!(!first_svg.mirror_directional());
    assert!(first_svg.tint().is_none());
    assert!(store.resource::<SvgPicture>(first_svg.picture()).is_some());
    let first_a11y = store.try_row::<Accessibility>(first).expect("first a11y");
    assert!(first_a11y.hidden(), "decorative Icon without label must be aria-hidden");

    // 2. Labeled dynamic StaticIconPack icon: role=img, aria-label, tinted, auto RTL mirrored.
    let second = svg_nodes[1];
    let second_svg = store.try_row::<Svg>(second).expect("second svg");
    assert!(
        second_svg.mirror_directional(),
        "directional arrow-right icon must auto-enable mirror_directional"
    );
    assert!(second_svg.tint().is_some());
    assert!(store.resource::<SvgPicture>(second_svg.picture()).is_some());
    let second_a11y = store.try_row::<Accessibility>(second).expect("second a11y");
    assert!(!second_a11y.hidden(), "labeled Icon must not be aria-hidden");
    assert_eq!(second_a11y.role(), Some(AriaRole::Image));
    assert_eq!(second_a11y.label(), "Next page");

    // 3. Web SSR renders both icons with `currentColor`, exact stroke caps/joins, and RTL attr.
    let mut web = WebBackend::new();
    web.register_table_system(SvgWebSystem);
    let ssr = web.render_ssr(store);
    assert!(
        ssr.html.contains(r#"data-nv-mirror="directional""#),
        "expected directional mirror attr in SSR: {}",
        ssr.html
    );
    assert!(
        ssr.html.contains(r#"stroke-linecap="round""#),
        "expected Lucide search round cap in SSR: {}",
        ssr.html
    );
    assert!(
        ssr.html.contains(r#"stroke-linecap="butt""#)
            && ssr.html.contains(r#"stroke-linejoin="miter""#),
        "expected arrow-right butt/miter caps/joins in SSR: {}",
        ssr.html
    );
    assert!(
        ssr.style_css.contains("--nv-svg-tint:#2563eb;"),
        "expected explicit tint CSS custom property: {}",
        ssr.style_css
    );
}

#[test]
fn icon_source_from_linear_gradient_paths_renders_gradient_and_rejects_invalid_inputs() {
    let heart_path = "M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z";
    let stops = [
        (0.0_f32, ColorRgba::rgb(255, 59, 92)),
        (0.5_f32, ColorRgba::rgb(255, 112, 166)),
        (1.0_f32, ColorRgba::rgb(255, 159, 67)),
    ];

    let source = IconSource::from_linear_gradient_paths(
        24.0,
        24.0,
        (2.0, 3.0),
        (22.0, 21.0),
        &stops,
        &[heart_path],
    )
    .expect("valid linear-gradient icon source");

    let IconSource::Picture { ref picture, mirror_rtl } = source else {
        panic!("expected IconSource::Picture");
    };
    assert!(!mirror_rtl);
    assert_eq!(picture.view_box, (0.0, 0.0, 24.0, 24.0));
    assert_eq!(picture.shape_count(), 1);
    assert!(!picture.has_current_color(), "fixed gradient fill must not be currentColor");

    let html = picture.to_inline_svg_html(48.0, 48.0, None);
    assert!(html.contains("<linearGradient"), "expected <linearGradient in SVG HTML: {html}");
    assert!(html.contains("x1=\"2\" y1=\"3\" x2=\"22\" y2=\"21\""), "expected gradient coords: {html}");
    assert!(html.contains("#ff3b5c"), "expected first stop color: {html}");
    assert!(html.contains("#ff70a6"), "expected middle stop color: {html}");
    assert!(html.contains("#ff9f43"), "expected last stop color: {html}");
    assert!(html.contains("fill=\"url(#"), "expected gradient url() fill: {html}");

    // Mount through `Icon` and verify flat resource encoding + Web SSR output.
    let src_for_view = source.clone();
    let harness = UiHarness::new(move || {
        let src = src_for_view.clone();
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Icon(icon: src, size: IconSize::Xl)
            }
        }
    });
    let mut web = WebBackend::new();
    web.register_table_system(SvgWebSystem);
    let ssr = web.render_ssr(harness.surface.store());
    assert!(
        ssr.html.contains("<linearGradient"),
        "expected <linearGradient in mounted Icon SSR: {}",
        ssr.html
    );

    // Invalid inputs must return None.
    assert!(IconSource::from_linear_gradient_paths(0.0, 24.0, (0.0, 0.0), (24.0, 24.0), &stops, &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, -1.0, (0.0, 0.0), (24.0, 24.0), &stops, &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(f32::NAN, 24.0, (0.0, 0.0), (24.0, 24.0), &stops, &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, f32::INFINITY, (0.0, 0.0), (24.0, 24.0), &stops, &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (f32::NAN, 0.0), (24.0, 24.0), &stops, &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (0.0, 0.0), (24.0, f32::INFINITY), &stops, &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (0.0, 0.0), (24.0, 24.0), &stops, &[]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (0.0, 0.0), (24.0, 24.0), &stops, &[""]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (0.0, 0.0), (24.0, 24.0), &stops, &["not-a-path"]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (0.0, 0.0), (24.0, 24.0), &[], &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(24.0, 24.0, (0.0, 0.0), (24.0, 24.0), &stops[..1], &[heart_path]).is_none());
    assert!(IconSource::from_linear_gradient_paths(
        24.0,
        24.0,
        (0.0, 0.0),
        (24.0, 24.0),
        &[(f32::NAN, ColorRgba::BLACK), (1.0, ColorRgba::WHITE)],
        &[heart_path],
    )
    .is_none());
}

#[test]
fn icon_source_from_filled_current_color_paths_uses_even_odd_and_validates_inputs() {
    // Compound silhouette: outer 20x20 box with a concentric 8x8 interior cutout.
    let compound = "M2 2 H22 V22 H2 Z M8 8 H16 V16 H8 Z";
    let source = IconSource::from_filled_current_color_paths(24.0, 24.0, &[compound])
        .expect("valid compound currentColor filled icon");

    let IconSource::Picture { ref picture, mirror_rtl } = source else {
        panic!("expected IconSource::Picture");
    };
    assert!(!mirror_rtl);
    assert_eq!(picture.view_box, (0.0, 0.0, 24.0, 24.0));
    assert_eq!(picture.shape_count(), 1);
    assert!(picture.has_current_color(), "must inherit currentColor");
    assert_eq!(
        picture.shapes().first().expect("shape").fill_rule,
        FillRule::EvenOdd
    );

    let html = picture.to_inline_svg_html(24.0, 24.0, None);
    assert!(
        html.contains(r#"fill-rule="evenodd""#),
        "expected fill-rule=evenodd in inline SVG: {html}"
    );
    assert!(
        html.contains(r#"fill="currentColor""#),
        "expected currentColor fill in inline SVG: {html}"
    );

    let src_for_view = source.clone();
    let harness = UiHarness::new(move || {
        let src = src_for_view.clone();
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Icon(
                    icon: src,
                    size: IconSize::Md,
                    tint: ColorRgba::rgb(0x55, 0x35, 0xEE),
                )
            }
        }
    });
    let mut web = WebBackend::new();
    web.register_table_system(SvgWebSystem);
    let ssr = web.render_ssr(harness.surface.store());
    assert!(ssr.html.contains(r#"fill-rule="evenodd""#), "SSR HTML: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-svg-tint:#5535ee;"), "SSR CSS: {}", ssr.style_css);

    assert!(IconSource::from_filled_current_color_paths(0.0, 24.0, &[compound]).is_none());
    assert!(IconSource::from_filled_current_color_paths(24.0, -2.0, &[compound]).is_none());
    assert!(IconSource::from_filled_current_color_paths(f32::NAN, 24.0, &[compound]).is_none());
    assert!(IconSource::from_filled_current_color_paths(24.0, f32::INFINITY, &[compound]).is_none());
    assert!(IconSource::from_filled_current_color_paths(24.0, 24.0, &[]).is_none());
    assert!(IconSource::from_filled_current_color_paths(24.0, 24.0, &[""]).is_none());
    assert!(IconSource::from_filled_current_color_paths(24.0, 24.0, &["invalid"]).is_none());
    assert!(IconSource::from_filled_current_color_paths(24.0, 24.0, &[compound, ""]).is_none());
}
