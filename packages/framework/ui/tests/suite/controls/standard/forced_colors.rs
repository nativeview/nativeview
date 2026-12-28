//! Forced-colors parity regression tests for `Slider` and `RangeSlider` (border reservation,
//! thumb borders, disabled ancestry, zero/equal-endpoint fill suppression, and Web SSR/base-reset
//! CSS system color mapping; `GaugeWebSystem` circular ring forced-colors rules are verified in
//! `packages/modules/gauge/web` and live Chrome CDP checks).

use nativeview_backend_web::{WebBackend, NV_BASE_RESET_CSS};
use nativeview_tables::tables::{DebugId, Display, Interaction, Layout, Visual};
use nativeview_ui::prelude::*;
use nativeview_view::view;

use crate::common::UiHarness;

#[test]
fn slider_and_range_slider_reserve_forced_colors_borders_and_suppress_zero_length_fills() {
    let h = UiHarness::new(|| {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    Slider(test_id: "fc-slider", label: "Volume", value: 60.0)
                    Slider(test_id: "fc-slider-zero", label: "Muted", value: 0.0)
                    Slider(
                        test_id: "fc-fluid",
                        label: "Brightness",
                        value: 45.0,
                        style: SliderStyle::Fluid,
                    )
                    RangeSlider(test_id: "fc-range", label: "Price", low: 25.0, high: 75.0)
                    RangeSlider(test_id: "fc-range-eq", label: "Equal", low: 50.0, high: 50.0)
                    RangeSlider(
                        test_id: "fc-range-dis",
                        label: "Disabled range",
                        low: 20.0,
                        high: 80.0,
                        disabled: true,
                    )
                    Skeleton(test_id: "fc-skeleton", variant: SkeletonVariant::Rect)
                }
            }
        }
    });

    let store = h.surface.store();
    let mut visible_fills = 0usize;
    let mut suppressed_fills = 0usize;
    let mut rail_count = 0usize;
    let mut thumb_count = 0usize;
    let mut skeleton_lines = 0usize;

    for id in store.live_nodes() {
        let slot = store.try_row::<DebugId>(id).map(|d| d.slot());
        match slot {
            Some("skeleton-line") => {
                skeleton_lines += 1;
                let vis = store.try_row::<Visual>(id).expect("skeleton-line has Visual row");
                assert!(
                    vis.border_width() >= 1.0,
                    "skeleton-line #{:?} must reserve >= 1px border for Forced Colors",
                    id
                );
            }
            Some("slider-fill" | "range-slider-fill") => {
                let hidden = store
                    .try_row::<Layout>(id)
                    .is_some_and(|l| l.display() == Display::None);
                if hidden {
                    suppressed_fills += 1;
                } else {
                    visible_fills += 1;
                    let vis = store.try_row::<Visual>(id).expect("visible fill has Visual row");
                    assert!(
                        vis.border_width() >= 1.0,
                        "non-zero slider fill #{:?} must reserve >= 1px border for Forced Colors",
                        id
                    );
                }
            }
            Some("slider-rail" | "range-slider-rail") => {
                rail_count += 1;
                let vis = store.try_row::<Visual>(id).expect("rail has Visual row");
                assert!(
                    vis.border_width() >= 1.0,
                    "slider rail #{:?} must reserve >= 1px border for Forced Colors",
                    id
                );
            }
            Some("slider-thumb" | "range-slider-thumb-low" | "range-slider-thumb-high") => {
                thumb_count += 1;
                let vis = store.try_row::<Visual>(id).expect("thumb has Visual row");
                assert!(
                    vis.border_width() >= 2.0,
                    "slider thumb #{:?} must reserve >= 2px border for Forced Colors",
                    id
                );
            }
            _ => {}
        }
    }

    assert_eq!(
        suppressed_fills, 2,
        "zero-value Slider and equal-endpoint RangeSlider must suppress fill paint (Display::None)"
    );
    assert!(visible_fills >= 4, "expected >= 4 visible fills, saw {visible_fills}");
    assert!(rail_count >= 6, "expected >= 6 rails, saw {rail_count}");
    assert!(thumb_count >= 8, "expected >= 8 slider/range thumbs, saw {thumb_count}");
    assert!(skeleton_lines >= 1, "expected >= 1 skeleton-line, saw {skeleton_lines}");

    // Disabled RangeSlider track carries Interaction::disabled so forced-colors GrayText cascades.
    let dis_track = h.find("fc-range-dis-track");
    assert!(
        store
            .try_row::<Interaction>(dis_track)
            .is_some_and(|i| i.disabled()),
        "disabled range-slider-track must set Interaction::disabled for forced-colors GrayText"
    );

    // Render full Web SSR bundle and verify forced-colors slots + NV_BASE_RESET_CSS rules.
    let web = WebBackend::new();
    let ssr = web.render_ssr(store);
    assert!(ssr.html.contains("data-slot=\"slider-fill\""));
    assert!(ssr.html.contains("data-slot=\"range-slider-fill\""));
    assert!(ssr.html.contains("data-slot=\"slider-thumb\""));
    assert!(ssr.html.contains("data-slot=\"range-slider-thumb-low\""));
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(.nv[data-slot=\"slider-fill\"],.nv[data-slot=\"range-slider-fill\"]){forced-color-adjust:none!important;background:Highlight!important;border-color:Highlight!important}"
        ),
        "base reset CSS missing forced-colors Highlight slider fill"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"slider-fill\"],.nv[aria-disabled=\"true\"] .nv[data-slot=\"range-slider-fill\"]){background:GrayText!important;border-color:GrayText!important}"
        ),
        "base reset CSS missing disabled GrayText slider fill override"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(.nv[data-slot=\"spinner-ring\"]){forced-color-adjust:none!important;border-color:CanvasText!important;border-top-color:Highlight!important}"
        ),
        "base reset CSS missing forced-colors Spinner ring arc"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(.nv[data-slot=\"skeleton-line\"]){border-color:GrayText!important}"
        ),
        "base reset CSS missing forced-colors Skeleton outline"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(.nv[data-slot=\"hold-to-confirm-fill\"]){forced-color-adjust:none!important;opacity:1!important;background:transparent!important;border-bottom:3px solid Highlight!important;border-inline-end-color:Highlight!important}"
        ),
        "base reset CSS missing opaque forced-colors HoldToConfirm progress indicator"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"hold-to-confirm-fill\"]){background:transparent!important;border-color:GrayText!important}"
        ),
        "base reset CSS missing disabled GrayText HoldToConfirm progress override"
    );
}
