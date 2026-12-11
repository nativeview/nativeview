//! FLIP layout chip grid and shared-element focus indicator for the Motion stage.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::projection::{
    layout_id_modifier, read_layout_projection, write_layout_projection,
};
use nativeview_motion::{
    LayoutAnimMode, NodeMotionExt, ReducedMotionSharedMode, SharedElementConfig, SharedLayer,
    SpringSpec, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{use_theme, with_alpha};
use nativeview_view::{AnyView, AriaProps, ForKeyed, Node, Show, Text, table_effect};

use super::action_pill;

struct FlipChipSpec {
    label: &'static str,
    detail: &'static str,
    swatch: ColorRgba,
}

const FLIP_CHIPS: [FlipChipSpec; 4] = [
    FlipChipSpec {
        label: "Spring",
        detail: "Closed-form damped oscillator",
        swatch: ColorRgba::rgb(59, 130, 246),
    },
    FlipChipSpec {
        label: "Decay",
        detail: "Momentum fling + rubber band",
        swatch: ColorRgba::rgb(16, 185, 129),
    },
    FlipChipSpec {
        label: "FLIP",
        detail: "Compositor bounds projection",
        swatch: ColorRgba::rgb(168, 85, 247),
    },
    FlipChipSpec {
        label: "Group",
        detail: "Scoped layout_id handoff",
        swatch: ColorRgba::rgb(245, 158, 11),
    },
];

fn expanded_chip_label(expanded: Option<usize>) -> String {
    expanded
        .and_then(|id| FLIP_CHIPS.get(id))
        .map(|chip| format!("Expanded: {}", chip.label))
        .unwrap_or_default()
}

/// Renders the FLIP reorder & expand chip section driven by `current_spec` and `is_reduced`.
pub(super) fn flip_section(
    chip_order: LocalSignal<Vec<usize>>,
    expanded_chip: LocalSignal<Option<usize>>,
    current_spec: impl Fn() -> SpringSpec + Copy + 'static,
    is_reduced: impl Fn() -> bool + Copy + 'static,
) -> AnyView {
    let header = Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .min_width_px(0.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(8.0).min_width_px(0.0).flex_shrink(1.0))
                .child(Text("FLIP Layout").style(move || {
                    let theme = use_theme();
                    TypedStyle::new().font_size(11.5).font_weight(600).color(theme.text.primary)
                }))
                .child(Show::new(
                    move || expanded_chip.get().is_some(),
                    move || {
                        Text(move || expanded_chip_label(expanded_chip.get()))
                            .test_id("pg-mod-motion-flip-status")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(10.5)
                                    .font_family(theme.typography.code.family.css())
                                    .color(theme.text.secondary)
                            })
                    },
                )),
        )
        .child(action_pill(
            "pg-mod-motion-reorder",
            || "Reorder".to_owned(),
            || false,
            move || chip_order.with_mut(|v| v.rotate_right(1)),
        ));

    let grid = Node::new()
        .test_id("pg-mod-motion-grid")
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_wrap(FlexWrap::Wrap)
                .gap(6.0),
        )
        .child(ForKeyed::new(
            move || chip_order.get(),
            move |id: usize| {
                let chip = &FLIP_CHIPS[id];
                let (swatch, label, detail) = (chip.swatch, chip.label, chip.detail);

                Node::new()
                    .test_id(format!("pg-mod-motion-chip-{id}"))
                    .aria(AriaProps::new().role(AriaRole::Button).label(format!("Toggle {label}")))
                    .layout()
                    .with(table_effect(
                        move || (current_spec(), is_reduced()),
                        |tx, node, &(spec, reduced)| {
                            let mut p = read_layout_projection(tx.store(), node).unwrap_or_default();
                            p.mode = if reduced { LayoutAnimMode::None } else { LayoutAnimMode::Bounds };
                            p.spring = Some(spec.with_rest_thresholds(0.05, 0.5));
                            write_layout_projection(tx, node, Some(p));
                        },
                    ))
                    .transition(move || {
                        let t = if is_reduced() {
                            TransitionSpec::new(TransitionProperty::BackgroundColor, 0)
                        } else {
                            TransitionSpec::spring(TransitionProperty::BackgroundColor, current_spec())
                                .reduced_motion_instant(true)
                        };
                        Transitions::new([t])
                    })
                    .on_press(move |_| {
                        let next = if expanded_chip.peek() == Some(id) { None } else { Some(id) };
                        expanded_chip.set(next);
                    })
                    .style(move || {
                        let theme = use_theme();
                        let expanded = expanded_chip.get();
                        let is_open = expanded == Some(id);
                        let (width_pct, min_w) = match expanded {
                            None => (48.0, 120.0),
                            Some(_) if is_open => (100.0, 120.0),
                            Some(_) => (30.0, 78.0),
                        };
                        TypedStyle::col()
                            .position_relative()
                            .width_pct(width_pct)
                            .flex_grow(1.0)
                            .min_width_px(min_w)
                            .padding_xy(9.0, 6.0)
                            .gap(2.0)
                            .radius(9.0)
                            .bg(if is_open {
                                with_alpha(swatch, if theme.is_dark() { 34 } else { 22 })
                            } else {
                                theme.surface.sunken
                            })
                            .border(
                                1.0,
                                if is_open { with_alpha(swatch, 140) } else { theme.border.subtle },
                            )
                    })
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::row()
                                    .width_pct(100.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(6.0),
                            )
                            .child(
                                Node::new()
                                    .style(TypedStyle::row().align_items(FlexAlign::Center).gap(7.0))
                                    .child(Node::new().layout_preserve_aspect().style(
                                        TypedStyle::new()
                                            .width_px(8.0)
                                            .height_px(8.0)
                                            .radius(4.0)
                                            .flex_shrink(0.0)
                                            .bg(swatch),
                                    ))
                                    .child(Text(label).style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .font_weight(600)
                                            .color(theme.text.primary)
                                    })),
                            )
                            .child(Show::new(
                                move || expanded_chip.get() == Some(id),
                                move || {
                                    Node::new()
                                        .test_id("pg-mod-motion-chip-focus")
                                        .with(layout_id_modifier(
                                            "motion-chip-focus",
                                            SharedElementConfig::new()
                                                .layer(SharedLayer::InPlace)
                                                .reduced_motion(ReducedMotionSharedMode::CrossFade),
                                        ))
                                        .style(
                                            TypedStyle::row()
                                                .align_items(FlexAlign::Center)
                                                .padding_xy(6.0, 2.0)
                                                .radius(999.0)
                                                .bg(with_alpha(swatch, 48)),
                                        )
                                        .child(Text("Active").style(move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(10.0)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        }))
                                },
                            )),
                    )
                    .child(Show::new(
                        move || expanded_chip.get() == Some(id),
                        move || {
                            Text(detail).style(move || {
                                let theme = use_theme();
                                TypedStyle::new().font_size(11.0).color(theme.text.secondary)
                            })
                        },
                    ))
            },
        ));

    AnyView::new(
        Node::new()
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(6.0))
            .child(header)
            .child(grid),
    )
}
