//! Copy-in visual effect: high-contrast CTA shimmer button (`shimmer-button`).
//! Composes `nativeview_ui::Button` with an animated linear-gradient shimmer highlight overlay.

use nativeview_abi::ColorRgba;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::PointerEvents;
use nativeview_ui::Button;
use nativeview_view::{component, use_style_env, AnyView, Node, View};

/// High-contrast CTA button overlaid with a reduced-motion-aware shimmer highlight.
#[component]
pub fn ShimmerButton(
    #[prop(default = 115.0)] shimmer_angle_deg: f32,
    #[prop(default)] class: StyleSpec,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    children: AnyView,
) -> impl View {
    let shimmer_overlay = Node::new()
        .data_slot("shimmer-highlight")
        .style(move || {
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .pointer_events(PointerEvents::None)
                .linear_gradient(
                    shimmer_angle_deg,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgba(255, 255, 255, 0)),
                        GradientStop::new(0.5, ColorRgba::rgba(255, 255, 255, 64)),
                        GradientStop::new(1.0, ColorRgba::rgba(255, 255, 255, 0)),
                    ],
                );
            if use_style_env().reduced_motion {
                base.animate_none()
            } else {
                base.animate_pulse()
            }
        });

    let content = Node::new()
        .data_slot("shimmer-content")
        .class(tw!("relative flex-row items-center justify-center gap-2"))
        .child(shimmer_overlay)
        .child(
            Node::new()
                .class(tw!("relative z-10 flex-row items-center justify-center gap-2"))
                .child(children),
        );

    let mut btn = Button::builder()
        .class(
            tw!("relative overflow-hidden rounded-lg bg-primary text-primary-foreground px-5 py-2 font-semibold")
                .merge(class),
        )
        .children(AnyView::new(content));
    if let Some(cb) = on_press {
        btn = btn.on_press(cb);
    }
    btn.build()
}
