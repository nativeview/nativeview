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
    parse_svg_path_data, Paint, StrokeCap, StrokeJoin, Svg, SvgPicture, VectorShape,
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
