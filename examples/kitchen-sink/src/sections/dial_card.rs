//! Dials of the Motion section: one value on a filled arc, a colored scale, a scale filled from its
//! middle, and a ring of dots, moving together when it changes.

use nativeview_abi::{ColorRgba, FlexJustify};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    use_theme, GradientStop, Button, ButtonSize, ButtonVariant, Dial, DialMarker, DialPaint, DialScale, DialShape,
};
use nativeview_view::{component, view, AnyView, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

const SIZE: f32 = 100.0;
const VALUES: [f32; 4] = [72.0, 18.0, 94.0, 45.0];

/// Dials that share one value.
#[component]
pub fn DialCard(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    let step = LocalSignal::new(0usize);
    let value = move || VALUES[step.get() % VALUES.len()];
    let spoken = move || format!("{:.0} percent", value());
    let number = move || {
        AnyView::new(
            TransitionText::new(move || format!("{:.0}", value()), ContentTransition::numeric())
                .value(move || f64::from(value()))
                .style(move || TypedStyle::new().font_size(24.0).font_weight(600).color(use_theme().text.primary)),
        )
    };
    let solid = |pick: fn() -> ColorRgba| move || Some(DialPaint::Solid(pick()));
    let heat = move || {
        let status = use_theme().status;
        Some(DialPaint::Gradient(vec![
            GradientStop::new(0.0, status.success.solid),
            GradientStop::new(0.5, status.warning.solid),
            GradientStop::new(1.0, status.danger.solid),
        ]))
    };

    view! {
        DemoStage(test_id: "ks-dial-card", title: move || copy("Dials", pseudo())) {
            Node(style: row().gap(24.0).justify_content(FlexJustify::SpaceEvenly)) {
                Dial(test_id: "ks-dial-fill", value: value, max: 100.0, size_px: SIZE, label: "Fill", value_text: spoken) {
                    {number()}
                }
                Dial(
                    test_id: "ks-dial-scale",
                    value: value,
                    max: 100.0,
                    size_px: SIZE,
                    track: heat,
                    fill: DialPaint::None,
                    marker: DialMarker::Dot,
                    label: "Colored scale",
                    value_text: spoken,
                ) {
                    {number()}
                }
                Dial(
                    test_id: "ks-dial-origin",
                    value: value,
                    max: 100.0,
                    size_px: SIZE,
                    origin: Some(50.0),
                    fill: solid(|| use_theme().status.success.solid),
                    fill_below: solid(|| use_theme().status.danger.solid),
                    marker: DialMarker::Dot,
                    label: "Change from 50",
                    value_text: spoken,
                ) {
                    {number()}
                }
                Dial(
                    test_id: "ks-dial-dots",
                    value: value,
                    max: 100.0,
                    size_px: SIZE,
                    thickness_px: Some(4.0),
                    shape: DialShape::Ring,
                    scale: DialScale::Dots(48),
                    label: "Dots",
                    value_text: spoken,
                ) {
                    {number()}
                }
            }
            Button(
                test_id: "ks-dial-next",
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                on_press: move |()| step.set(step.peek() + 1),
            ) {
                Text(move || copy("Change value", pseudo()))
            }
        }
    }
}
