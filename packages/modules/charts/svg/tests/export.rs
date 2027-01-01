//! Exercise the public layout, plugin dispatch and export boundary with all three leaves.
#![cfg(test)]

use nativeview_abi::SurfaceId;
use nativeview_backend_svg::SvgBackend;
use nativeview_charts::{Chart, ChartColorSlot, ChartPalette, ChartSeries, ChartSpec};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_image::{Image, ImageFit, ImageSampling, ImageSrc, encode_rgba_png};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{install_counting_allocator, measure_allocs};
install_counting_allocator!();

fn export(edit: impl FnOnce(&mut Transaction<'_>, NodeId)) -> String {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    for id in [NodeId::ROOT, node] {
        tx.edit::<Layout>(id)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
    }
    tx.set_children(NodeId::ROOT, &[node]);
    edit(&mut tx, node);
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    nativeview_charts_svg::register_on(&mut backend);
    nativeview_gauge_svg::register_on(&mut backend);
    nativeview_image_svg::register_on(&mut backend);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 120.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();
    let opts = nativeview_backend_svg::SvgExportOptions::default().with_id_prefix("doc-");
    let mut svg = backend.export_svg_with_options(&store, opts);
    let first = svg.clone();
    svg.clear();
    let (_, stats) =
        measure_allocs(|| backend.export_svg_into_with_options(&store, opts, &mut svg));
    assert_eq!(stats.allocs, 0, "warm export should reuse its buffers");
    assert_eq!(svg, first);
    usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    svg
}

#[test]
fn image_uses_natural_size_and_shared_position_for_all_fit_modes() {
    let source = ImageSrc::EncodedBytes(
        encode_rgba_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255])
            .unwrap()
            .into(),
    );
    for (fit, rect) in [
        (ImageFit::Contain, r#"x="0" y="10" width="120" height="60""#),
        (ImageFit::Cover, r#"x="-40" y="0" width="160" height="80""#),
        (ImageFit::Fill, r#"x="0" y="0" width="120" height="80""#),
        (ImageFit::None, r#"x="118" y="39.5" width="2" height="1""#),
        (
            ImageFit::ScaleDown,
            r#"x="118" y="39.5" width="2" height="1""#,
        ),
    ] {
        let svg = export(|tx, node| {
            tx.edit::<Image>(node)
                .src(Some(&source))
                .fit(fit)
                .position_x(1.0)
                .sampling(ImageSampling::Nearest)
                .alt("a & <b>");
        });
        assert!(
            svg.contains(rect) && svg.contains("href=\"data:image/png;base64,"),
            "{fit:?} {svg}"
        );
        assert!(svg.contains("<title>a &amp; &lt;b&gt;</title>"));
        assert!(svg.contains("image-rendering=\"pixelated\""));
        assert!(svg.contains("clip-path="));
    }
}

#[test]
fn cropped_inline_rgba_uses_a_portable_png_and_external_or_invalid_sources_are_omitted() {
    let image = |uri: &str| {
        export(|tx, node| {
            tx.edit::<Image>(node)
                .src(Some(&ImageSrc::Url(uri.into())))
                .fit(ImageFit::Contain)
                .view_x(0.5)
                .view_w(0.5)
                .tint(Some(Rgba::new(1, 2, 3, 128)));
        })
    };
    let svg = image("data:image/rgba;width=2;height=1;base64,/wAA/wAA//8=");
    assert!(
        svg.contains(r#"<image x="-60" y="0" width="160" height="80""#),
        "{svg}"
    );
    let payload = svg
        .split_once("data:image/png;base64,")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let png = nativeview_image::decode_base64(payload).unwrap();
    assert_eq!(
        nativeview_image::decode_png(&png).unwrap().rgba(),
        &[1, 2, 3, 128, 1, 2, 3, 128]
    );
    for bad in [
        "https://example.org/a.png",
        "file:///tmp/a",
        "data:image/png;base64,!!!",
        "javascript:alert(0)",
    ] {
        let svg = image(bad);
        assert!(!svg.contains("<image ") && !svg.contains(bad), "{svg}");
    }
}

#[test]
fn chart_embeds_the_standalone_palette_and_escapes_the_accessible_title() {
    let spec = ChartSpec::sparkline().series(ChartSeries::from_ys(
        "a",
        ChartColorSlot::Series0,
        [1.0, 5.0, 3.0],
    ));
    let mut palette = ChartPalette::DEFAULT_LIGHT;
    palette.series[0] = Rgba::rgb(17, 34, 51);
    let svg = export(|tx, node| {
        tx.edit::<Chart>(node)
            .spec(Some(&spec))
            .palette(Some(&palette))
            .aria_label("A < B");
    });
    assert!(svg.contains("<title>A &lt; B</title>"));
    assert!(
        svg.contains("#112233") && (svg.contains("<polyline") || svg.contains("<path")),
        "{svg}"
    );
    assert!(!svg.contains("var(") && !svg.contains("<image "));
}

#[test]
fn gauge_normalizes_ranges_clamps_endpoints_and_paints_both_styles() {
    let gauge = |style, value| {
        export(|tx, node| {
            tx.edit::<Gauge>(node)
                .style(style)
                .value(value)
                .min(10.0)
                .max(30.0)
                .label("A & B")
                .value_text("50%")
                .tint(Some(Rgba::rgb(17, 34, 51)));
        })
    };
    for style in [GaugeStyle::Circular, GaugeStyle::CircularCapacity] {
        let svg = gauge(style, 20.0);
        assert!(svg.contains("<title>A &amp; B</title>"));
        assert_eq!(svg.matches("<circle ").count(), 2);
        assert!(
            svg.contains("stroke-dasharray=") && svg.contains("rotate(-90 60 40)"),
            "{svg}"
        );
        assert!(!svg.contains("<text "));
        assert_eq!(gauge(style, -1.0).matches("<circle ").count(), 1);
        assert!(!gauge(style, 90.0).contains("stroke-dasharray="));
    }
    for style in [GaugeStyle::Linear, GaugeStyle::LinearCapacity] {
        let svg = gauge(style, 20.0);
        assert!(
            svg.contains(r##"width="60" height="8" rx="4" fill="#112233""##),
            "{svg}"
        );
        assert!(!svg.contains("<circle "));
    }
}

#[test]
fn treemap_ids_and_references_are_scoped_after_cache_lookup() {
    use nativeview_charts::{ChartTreemapGroup, ChartTreemapItem};
    let spec = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("One", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("Two", 1.0, ChartColorSlot::Series1).hatched(true),
        ]),
    );
    let svg = export(|tx, node| {
        tx.edit::<Chart>(node).spec(Some(&spec));
    });
    let id = svg
        .split_once("<pattern id=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    assert!(id.starts_with("doc-n"), "{svg}");
    assert!(svg.contains(&format!("url(#{id})")), "{svg}");
    assert!(!svg.contains("url(#nv-ch-") && !svg.contains(" id=\"nv-ch-"));
}

#[test]
fn rtl_linear_gauges_fill_from_the_right() {
    let svg = export(|tx, node| {
        tx.edit::<Layout>(node)
            .direction(nativeview_tables::tables::Direction::Rtl);
        tx.edit::<Gauge>(node)
            .style(GaugeStyle::Linear)
            .min(0.0)
            .max(4.0)
            .value(1.0);
    });
    assert!(
        svg.contains(r#"<rect x="90" y="36" width="30" height="8""#),
        "{svg}"
    );
}
