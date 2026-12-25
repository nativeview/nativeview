//! Copy-in visual effect: pointer-tracked spotlight card (`spotlight-card`).
//! Composes `nativeview_ui::Card` with a reactive radial-gradient highlight following pointer
//! coordinates.

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::PointerEvents;
use nativeview_ui::Card;
use nativeview_view::{component, AnyView, Node, View};

/// Surface card with a pointer-tracked radial spotlight highlight.
#[component]
pub fn SpotlightCard(
    #[prop(default = ColorRgba::rgba(99, 102, 241, 48))] spotlight_color: ColorRgba,
    #[prop(default = 0.75)] spotlight_radius: f32,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let hovered = LocalSignal::new(false);
    let pointer_x = LocalSignal::new(0.5f32);
    let pointer_y = LocalSignal::new(0.5f32);

    let glow = Node::new()
        .data_slot("spotlight-glow")
        .style(move || {
            let active = hovered.get();
            let cx = pointer_x.get();
            let cy = pointer_y.get();
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .pointer_events(PointerEvents::None)
                .transition_opacity()
                .duration_ms(180);
            if active {
                base.opacity(1.0).radial_gradient(
                    cx,
                    cy,
                    spotlight_radius,
                    vec![
                        GradientStop::new(0.0, spotlight_color),
                        GradientStop::new(1.0, ColorRgba::TRANSPARENT),
                    ],
                )
            } else {
                base.opacity(0.0)
            }
        });

    Node::new()
        .data_slot("spotlight-card")
        .on_pointer(InteractionEvent::PointerEnter, move |_| hovered.set(true))
        .on_pointer(InteractionEvent::PointerLeave, move |_| hovered.set(false))
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if let (Some(nx), Some(ny)) = (cx.event().target_norm_x(), cx.event().target_norm_y()) {
                pointer_x.set(nx.clamp(0.0, 1.0));
                pointer_y.set(ny.clamp(0.0, 1.0));
            }
            hovered.set(true);
        })
        .child(
            Card::builder()
                .class(
                    tw!("relative overflow-hidden rounded-lg border border-border bg-surface p-5")
                        .merge(class),
                )
                .children(AnyView::new(
                    Node::new()
                        .class(tw!("relative"))
                        .child(glow)
                        .child(Node::new().class(tw!("relative z-10")).child(children)),
                ))
                .build(),
        )
}
