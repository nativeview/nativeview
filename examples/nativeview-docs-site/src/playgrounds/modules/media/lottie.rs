//! `module-lottie`: the check mark of a finished payment.

use nativeview_docs::{DemoPanel, demo_range};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::FlexAlign;
use nativeview_lottie::{LottieAsset, LottieLoopMode, LottieView};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonVariant, use_theme};
use nativeview_view::{View, component, view};

const CHECK: &str = include_str!("../../../../assets/media/check.json");

/// `progress` holds the animation at a point between 0 and 1; `None` plays it.
#[component]
pub fn PaymentDone(check: LottieAsset, progress: LocalSignal<Option<f32>>) -> impl View {
    let plays = LocalSignal::new(0u32);

    view! {
        Node(style: TypedStyle::col().align_items(FlexAlign::Center).gap(12.0)) {
            LottieView(
                asset: check,
                loop_mode: LottieLoopMode::Once,
                reduced_motion_frame: 60.0,
                progress: progress,
                play_seq: plays,
                test_id: Some("payment-check"),
                style: Some(TypedStyle::new().width_px(120.0).height_px(120.0)),
            )
            Text(
                "Payment received",
                style: move || TypedStyle::new().font_size(18.0).font_weight(600).color(use_theme().text.primary),
            )
            Button(
                variant: ButtonVariant::Secondary,
                test_id: "payment-replay",
                on_press: move |()| {
                    progress.set(None);
                    plays.set(plays.peek() + 1);
                },
            ) {
                Text("Play again")
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("lottie.rs"), "demo")
}

#[component]
pub fn ModuleLottieDemo() -> impl View {
    let progress = LocalSignal::new(None);
    DemoPanel::new("pg-mod-lottie-root")
        .control(demo_range(
            "pg-mod-lottie-progress",
            "Progress",
            (0.0, 1.0, 0.01),
            move || f64::from(progress.get().unwrap_or(1.0)),
            move |v| progress.set(Some(v as f32)),
        ))
        .demo(LottieAsset::from_json(CHECK).ok().map(|check| PaymentDone::new(check, progress)))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_mark_compiles() {
        let asset = LottieAsset::from_json(CHECK).expect("check.json");
        assert_eq!((asset.header().width, asset.header().out_frame), (200.0, 60.0));
    }
}
