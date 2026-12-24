//! Wave 4 editorial typography, quiet hairline `Badge`, `AttributedText` typography props, and
//! live OS Light/Dark `ThemeProvider(config: ...)` switching tests.

use nativeview_abi::{ColorRgba, ColorScheme, FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::RuntimeApp;
use nativeview_store::Length;
use nativeview_tables::tables::{Typography, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

#[component]
fn EditorialSurface() -> impl View {
    view! {
        ThemeProvider(config: ThemeConfig::new(Skin::Editorial)) {
            Node(
                test_id: "editorial-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::new().bg(t.surface.canvas).color(t.text.primary)
                },
            ) {
                Badge(
                    label: "ARCHIVAL",
                    variant: BadgeVariant::Hairline,
                    test_id: "hairline-badge",
                )
                Badge(
                    label: "VERIFIED",
                    variant: BadgeVariant::Success,
                    subtle: true,
                    test_id: "subtle-success-badge",
                )
                AttributedText(
                    font_family: FontStack::Serif.css(),
                    font_size: 16.0,
                    line_height_ratio: 1.72,
                    letter_spacing: 0.25,
                    test_id: "editorial-prose",
                ) {
                    TextSpan(text: "Section 1. ", bold: true)
                    TextSpan(text: "Editorial serif body prose.", italic: true)
                }
            }
        }
    }
}

#[test]
fn theme_provider_config_follows_live_os_color_scheme_and_editorial_controls_write_tokens() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || EditorialSurface::builder().build());

    // Start in Light polarity -> Warm Alabaster Manuscript.
    let _ = app.set_color_scheme(ColorScheme::Light);
    let _ = app.render_frame(FrameId(1));

    {
        let store = app.surface().store();
        let root = store.get_by_test_id("editorial-root").expect("root");
        let root_bg = ColorRgba::from(store.try_row::<Visual>(root).expect("visual").background());
        assert_eq!(root_bg, ColorRgba::rgb(0xF0, 0xED, 0xE6));

        // AttributedText wires font_family, line_height_ratio, and letter_spacing onto Typography.
        let prose = store.get_by_test_id("editorial-prose").expect("prose");
        let typo = store.try_row::<Typography>(prose).expect("prose Typography");
        assert_eq!(store.text_res(typo.font_family()), FontStack::Serif.css());
        assert_eq!(typo.font_size(), 16.0);
        assert_eq!(typo.line_height(), Length::percent(172.0));
        assert_eq!(typo.letter_spacing(), 0.25);

        // Hairline Badge applies 1px hairline border, subtle surface tint, and tracked caption text.
        let hb = store.get_by_test_id("hairline-badge").expect("hairline badge");
        let hb_vis = store.try_row::<Visual>(hb).expect("badge visual");
        assert_eq!(hb_vis.border_width(), 1.0);
        assert_eq!(ColorRgba::from(hb_vis.border_color()), ColorRgba::rgb(0xE2, 0xDD, 0xD3));
        let hb_text = store.children(hb)[0];
        let hb_typo = store.try_row::<Typography>(hb_text).expect("badge text typo");
        assert_eq!(hb_typo.letter_spacing(), 0.8);
        assert_eq!(hb_typo.font_weight(), 500);

        // Subtle semantic Badge uses whisper-quiet forest tint instead of heavy solid fill.
        let sb = store.get_by_test_id("subtle-success-badge").expect("subtle badge");
        let sb_vis = store.try_row::<Visual>(sb).expect("subtle visual");
        assert_eq!(ColorRgba::from(sb_vis.background()), ColorRgba::rgb(0xEF, 0xF5, 0xF2));
        let sb_text = store.children(sb)[0];
        assert_eq!(
            ColorRgba::from(
                store
                    .try_row::<Typography>(sb_text)
                    .expect("subtle badge text")
                    .color(),
            ),
            ColorRgba::rgb(0x1D, 0x5A, 0x46)
        );
    }

    // Live OS switch to Dark polarity -> Archival Obsidian without remounting!
    assert!(app.set_color_scheme(ColorScheme::Dark));
    let _ = app.render_frame(FrameId(2));

    {
        let store = app.surface().store();
        let root = store.get_by_test_id("editorial-root").expect("root");
        let root_bg = ColorRgba::from(store.try_row::<Visual>(root).expect("visual").background());
        assert_eq!(root_bg, ColorRgba::rgb(0x0D, 0x0D, 0x0C));

        let sb = store.get_by_test_id("subtle-success-badge").expect("subtle badge");
        let sb_vis = store.try_row::<Visual>(sb).expect("subtle visual");
        assert_eq!(ColorRgba::from(sb_vis.background()), ColorRgba::rgb(0x14, 0x22, 0x1C));
    }

    // Switching back to Light restores Warm Alabaster cleanly.
    assert!(app.set_color_scheme(ColorScheme::Light));
    let _ = app.render_frame(FrameId(3));
    {
        let store = app.surface().store();
        let root = store.get_by_test_id("editorial-root").expect("root");
        let root_bg = ColorRgba::from(store.try_row::<Visual>(root).expect("visual").background());
        assert_eq!(root_bg, ColorRgba::rgb(0xF0, 0xED, 0xE6));
    }
}
