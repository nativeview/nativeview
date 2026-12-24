//! Row 4b (`SliderStyle::Fluid` showcase: volume with flanking icon nudge, bidirectional neutral
//! balance, and stepped tick snapping) for Kitchen Sink's [`super::NativeControlsCard`].

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{themed_icon, NativeSlider, Slider, SliderStyle};
use nativeview_view::{component, view, AnyView, Prop, View};

use super::rows::ComparisonRow;
use crate::i18n_copy::copy;
use crate::icons;
use crate::sections::caption_muted_style;

#[component]
pub(super) fn FluidSliderRow(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let fluid_volume = LocalSignal::new(65.0_f64);
    let fluid_balance = LocalSignal::new(15.0_f64);
    let fluid_ticks = LocalSignal::new(50.0_f64);
    let fluid_stretch = LocalSignal::new(0.0_f64);

    view! {
        ComparisonRow(
            title: move || copy("4b. Fluid Slider (Volume + Neutral Balance + Ticks)", pseudo.get()),
            detail: move || {
                format!(
                    "vol={} · bal={:+} · ticks={} · stretch={:+.1}px",
                    fluid_volume.get().round() as i64,
                    fluid_balance.get().round() as i64,
                    fluid_ticks.get().round() as i64,
                    fluid_stretch.get(),
                )
            },
            pseudo: pseudo,
            native_col: AnyView::new(view! {
                Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0)) {
                    Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(4.0)) {
                        Text(
                            move || copy("Fluid volume (drag past 0/100 to stretch)", pseudo.get()),
                            style: caption_muted_style,
                        )
                        NativeSlider(
                            test_id: "ks-native-fluid-volume",
                            value: fluid_volume,
                            min: 0.0,
                            max: 100.0,
                            style: SliderStyle::Fluid,
                            label: move || Some(copy("Fluid volume", pseudo.get())),
                            on_change: move |v: f64| fluid_volume.set(v),
                            on_stretch: move |px: f64| fluid_stretch.set(px),
                            nv_style: TypedStyle::new().width_pct(100.0),
                        )
                    }
                    Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(4.0)) {
                        Text(
                            move || copy("Stereo balance (neutral 0)", pseudo.get()),
                            style: caption_muted_style,
                        )
                        NativeSlider(
                            test_id: "ks-native-fluid-balance",
                            value: fluid_balance,
                            min: -50.0,
                            max: 50.0,
                            neutral_value: 0.0,
                            style: SliderStyle::Fluid,
                            label: move || Some(copy("Stereo balance", pseudo.get())),
                            on_change: move |v: f64| fluid_balance.set(v),
                            on_stretch: move |px: f64| fluid_stretch.set(px),
                            nv_style: TypedStyle::new().width_pct(100.0),
                        )
                    }
                    Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(4.0)) {
                        Text(
                            move || copy("Stepped ticks (5 stops)", pseudo.get()),
                            style: caption_muted_style,
                        )
                        NativeSlider(
                            test_id: "ks-native-fluid-ticks",
                            value: fluid_ticks,
                            min: 0.0,
                            max: 100.0,
                            tick_count: 5u16,
                            snap_to_ticks: true,
                            style: SliderStyle::Fluid,
                            label: move || Some(copy("Stepped ticks", pseudo.get())),
                            on_change: move |v: f64| fluid_ticks.set(v),
                            on_stretch: move |px: f64| fluid_stretch.set(px),
                            nv_style: TypedStyle::new().width_pct(100.0),
                        )
                    }
                }
            }),
            styled_col: AnyView::new(view! {
                Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0)) {
                    Slider(
                        test_id: "ks-styled-fluid-volume",
                        value: fluid_volume,
                        min: 0.0,
                        max: 100.0,
                        step: 0.0,
                        style: SliderStyle::Fluid,
                        label: move || Some(copy("Fluid volume", pseudo.get())),
                        show_value: true,
                        leading: AnyView::new(themed_icon(icons::VOLUME_LOW, 16.0, |t| t.text.secondary)),
                        trailing: AnyView::new(themed_icon(icons::VOLUME_HIGH, 16.0, |t| t.text.secondary)),
                        on_change: move |v: f64| fluid_volume.set(v),
                        on_stretch: move |px: f64| fluid_stretch.set(px),
                    )
                    Slider(
                        test_id: "ks-styled-fluid-balance",
                        value: fluid_balance,
                        min: -50.0,
                        max: 50.0,
                        step: 0.0,
                        neutral_value: 0.0,
                        style: SliderStyle::Fluid,
                        label: move || Some(copy("Stereo balance", pseudo.get())),
                        show_value: true,
                        on_change: move |v: f64| fluid_balance.set(v),
                        on_stretch: move |px: f64| fluid_stretch.set(px),
                    )
                    Slider(
                        test_id: "ks-styled-fluid-ticks",
                        value: fluid_ticks,
                        min: 0.0,
                        max: 100.0,
                        tick_count: 5u16,
                        snap_to_ticks: true,
                        style: SliderStyle::Fluid,
                        label: move || Some(copy("Stepped ticks (5 stops)", pseudo.get())),
                        show_value: true,
                        on_change: move |v: f64| fluid_ticks.set(v),
                        on_stretch: move |px: f64| fluid_stretch.set(px),
                    )
                }
            }),
        )
    }
}
