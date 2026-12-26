//! `module-adaptive-paint`: a parcel notice that fits light and dark surroundings.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::ColorRgba;
use nativeview_adaptive_paint::{AdaptiveColor, SystemColor, TypedStyleAdaptiveExt};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AlignSelf, ColorSchemeHint};
use nativeview_view::{View, component, view};

/// The shop's own green, once for light and once for dark surroundings.
const BRAND: AdaptiveColor =
    AdaptiveColor::pair(ColorRgba::rgb(209, 250, 229), ColorRgba::rgb(6, 78, 59));

#[component]
pub fn ParcelNotice(appearance: LocalSignal<ColorSchemeHint>) -> impl View {
    view! {
        Node(
            test_id: "parcel-notice",
            style: move || TypedStyle::col()
                .color_scheme(appearance.get())
                .width_pct(100.0)
                .gap(6.0)
                .padding(20.0)
                .radius(12.0)
                .bg_adaptive(SystemColor::SurfaceElevated)
                .border_adaptive(1.0, SystemColor::BorderSubtle),
        ) {
            Text(
                "On its way",
                test_id: "parcel-status",
                style: TypedStyle::new()
                    .align_self(AlignSelf::FlexStart)
                    .padding_xy(10.0, 4.0)
                    .radius(999.0)
                    .font_size(12.0)
                    .font_weight(600)
                    .bg_adaptive(BRAND)
                    .color_adaptive(SystemColor::LabelPrimary),
            )
            Text(
                "Your parcel arrives today",
                test_id: "parcel-title",
                style: TypedStyle::new()
                    .margin_top(6.0)
                    .font_size(18.0)
                    .font_weight(600)
                    .color_adaptive(SystemColor::LabelPrimary),
            )
            Text(
                "Between 14:00 and 16:00. You can leave a note for the driver until noon.",
                style: TypedStyle::new()
                    .font_size(14.0)
                    .line_height_ratio(1.5)
                    .color_adaptive(SystemColor::LabelSecondary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("adaptive_paint.rs"), "demo")
}

#[component]
pub fn ModuleAdaptivePaintDemo() -> impl View {
    const APPEARANCES: [(ColorSchemeHint, &str, &str); 3] = [
        (ColorSchemeHint::Auto, "auto", "Like the page"),
        (ColorSchemeHint::Light, "light", "Light"),
        (ColorSchemeHint::Dark, "dark", "Dark"),
    ];
    let appearance = LocalSignal::new(ColorSchemeHint::Auto);
    DemoPanel::new("pg-mod-adaptive-paint-root")
        .control(demo_choice("pg-mod-adaptive-paint-appearance", "Appearance", &APPEARANCES, move || appearance.get(), move |a| appearance.set(a)))
        .demo(ParcelNotice::new(appearance))
        .fill()
        .build()
}
