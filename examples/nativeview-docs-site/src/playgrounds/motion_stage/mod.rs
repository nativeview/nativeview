//! Interactive spring physics & FLIP layout stage for `/docs/modules/motion` (`module-motion`).
//!
//! Frameless by design: fills 100% of its host container (desktop sticky Interactive Stage
//! ~420–480 px wide, or mobile inline) with no outer card, border, or title.

mod adaptive;
mod curve;
mod flip;
mod rail;

use std::cell::Cell;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::state::try_use_stage_context;
use nativeview_docs::try_use_docs_state;
use nativeview_motion::projection::{LayoutGroup, layout_id_modifier};
use nativeview_motion::value::{
    ColorMapping, Extrapolation, ScalarMapping, use_derived_color, use_derived_scalar,
    use_motion_value, with_spring,
};
use nativeview_motion::{
    MotionPreference, MotionValue, MotionValues, ReducedMotionSharedMode, SharedElementConfig,
    SharedLayer, SpringPreset, SpringSpec,
};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::Svg;
use nativeview_tables::tables::{AriaRole, BoxShadow, FlexWrap, Overflow, TextAlign};
use nativeview_ui::{Accent, NativeSlider, Orientation, use_theme, with_alpha};
use nativeview_view::{AnyView, AriaProps, Node, Show, Text, View, component, table_effect};

use adaptive::{MotionChapter, apply_motion_command, chapter_bar};
pub(crate) use curve::{CURVE_H, build_response_curve_svg, format_readout};
use curve::DETENTS;
use flip::flip_section;
use rail::spring_rail;

/// Signal hues of the stage (accent presets of the theme): reduced motion on, settled.
const AMBER: ColorRgba = Accent::AMBER.srgb();
const EMERALD: ColorRgba = Accent::EMERALD.srgb();

/// Verified source code shown in the Code tab for `module-motion`.
pub const MODULE_MOTION_SOURCE: &str = r#"use nativeview_motion::projection::LayoutGroup;
use nativeview_motion::value::{use_motion_value, use_spring, with_spring};
use nativeview_motion::{
    DecaySpec, DragAxis, DragConfig, NodeMotionExt, RubberBandSpec, SpringPreset, SpringSpec,
};
use nativeview_reactive::LocalSignal;
use nativeview_view::{component, ForKeyed, Node, View};

#[component]
pub fn MotionStage() -> impl View {
    LayoutGroup::provide("motion-stage");
    let puck_x = use_motion_value(0.0);
    let trail_x = use_spring(puck_x, SpringSpec::gentle());
    let order = LocalSignal::new(vec![0usize, 1, 2, 3]);

    let drag = DragConfig::new()
        .axis(DragAxis::X)
        .bounds_x(-84.0, 84.0)
        .snap_points_x([-84.0, 0.0, 84.0])
        .elastic(Some(RubberBandSpec::apple()))
        .momentum(Some(DecaySpec::apple()))
        .spring(SpringSpec::snappy());

    Node::new()
        .child(Node::new().motion_x(trail_x))
        .child(
            Node::new()
                .drag(drag, puck_x, use_motion_value(0.0))
                .on_press(move |_| {
                    let target = if puck_x.get() > 0.0 { -84.0 } else { 84.0 };
                    puck_x.animate(with_spring(target, SpringSpec::snappy()));
                }),
        )
        .child(ForKeyed::new(
            move || order.get(),
            |_| Node::new().layout().layout_spring(SpringSpec::snappy()),
        ))
}"#;

pub(super) fn action_pill(
    test_id: &'static str,
    label: impl Fn() -> String + 'static,
    active: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .aria(AriaProps::new().role(AriaRole::Button))
            .style(move || {
                let theme = use_theme();
                let is_on = active();
                let amber = AMBER;
                TypedStyle::row()
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .gap(5.0)
                    .padding_xy(8.0, 4.0)
                    .radius(999.0)
                    .bg(if is_on {
                        with_alpha(amber, if theme.is_dark() { 38 } else { 28 })
                    } else {
                        theme.surface.sunken
                    })
                    .border(
                        1.0,
                        if is_on { with_alpha(amber, 140) } else { theme.border.default },
                    )
            })
            .on_press(move |_| on_press())
            .child(Text(label).style(move || {
                let theme = use_theme();
                TypedStyle::new().font_size(11.0).font_weight(600).color(theme.text.primary)
            })),
    )
}

fn reduced_motion_pill(
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    AnyView::new(
        Node::new()
            .test_id("pg-mod-motion-reduced")
            .aria(AriaProps::new().role(AriaRole::Button).label("Toggle reduced motion"))
            .style(move || {
                let theme = use_theme();
                let is_on = active();
                let amber = AMBER;
                TypedStyle::row()
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .gap(5.0)
                    .padding_xy(8.0, 4.5)
                    .radius(999.0)
                    .bg(if is_on {
                        with_alpha(amber, if theme.is_dark() { 38 } else { 28 })
                    } else {
                        theme.surface.sunken
                    })
                    .border(
                        1.0,
                        if is_on { with_alpha(amber, 140) } else { theme.border.default },
                    )
            })
            .on_press(move |_| on_press())
            .child(Node::new().style(move || {
                let dot = if active() { AMBER } else { EMERALD };
                TypedStyle::new().width_px(6.0).height_px(6.0).radius(3.0).bg(dot)
            }))
            .child(
                Text(move || if active() { "Reduced" } else { "Motion" }).style(move || {
                    let theme = use_theme();
                    TypedStyle::new().font_size(11.0).font_weight(600).color(theme.text.primary)
                }),
            ),
    )
}

fn preset_tab_bar(
    stiffness: LocalSignal<f64>,
    damping: LocalSignal<f64>,
    mass: LocalSignal<f64>,
    detent_idx: LocalSignal<usize>,
    puck_x: MotionValue<f32>,
) -> AnyView {
    let tabs: Vec<AnyView> = SpringPreset::ALL
        .into_iter()
        .map(|choice| {
            let is_active = move || {
                SpringPreset::matching(
                    stiffness.get() as f32,
                    damping.get() as f32,
                    mass.get() as f32,
                ) == Some(choice)
            };
            AnyView::new(
                Node::new()
                    .test_id(format!("pg-mod-motion-preset-{}", choice.id()))
                    .aria(AriaProps::new().role(AriaRole::Tab).label(choice.label()))
                    .style(
                        TypedStyle::row()
                            .position_relative()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .padding_xy(7.5, 4.5)
                            .radius(6.5),
                    )
                    .on_press(move |_| {
                        let s = choice.spec();
                        stiffness.set(f64::from(s.stiffness));
                        damping.set(f64::from(s.damping));
                        mass.set(f64::from(s.mass));
                        let next = if detent_idx.peek() == 2 { 0 } else { 2 };
                        detent_idx.set(next);
                        puck_x.animate(with_spring(DETENTS[next], s).reduced_motion_instant(true));
                    })
                    .child(Show::new(is_active, || {
                        Node::new()
                            .test_id("pg-mod-motion-preset-pill")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .position_absolute()
                                    .inset_top_px(0.0)
                                    .inset_right_px(0.0)
                                    .inset_bottom_px(0.0)
                                    .inset_left_px(0.0)
                                    .radius(6.5)
                                    .bg(theme.surface.raised)
                                    .border(1.0, theme.border.default)
                                    .box_shadows([BoxShadow::new(
                                        0.0,
                                        1.0,
                                        2.0,
                                        Rgba::new(0, 0, 0, if theme.is_dark() { 60 } else { 18 }),
                                    )])
                            })
                            .with(layout_id_modifier(
                                "motion-preset-pill",
                                SharedElementConfig::new()
                                    .layer(SharedLayer::InPlace)
                                    .reduced_motion(ReducedMotionSharedMode::CrossFade),
                            ))
                    }))
                    .child(Text(choice.label()).style(move || {
                        let theme = use_theme();
                        let active = is_active();
                        TypedStyle::new()
                            .position_relative()
                            .z_index(1)
                            .font_size(11.5)
                            .font_weight(if active { 600 } else { 500 })
                            .color(if active { theme.text.primary } else { theme.text.secondary })
                    })),
            )
        })
        .collect();

    AnyView::new(
        Node::new()
            .test_id("pg-mod-motion-presets")
            .aria(AriaProps::new().role(AriaRole::TabList).label("Spring presets"))
            .style(move || {
                let theme = use_theme();
                TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .gap(2.0)
                    .padding(3.0)
                    .radius(9.0)
                    .bg(theme.surface.sunken)
                    .border(1.0, theme.border.subtle)
            })
            .children(tabs),
    )
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    test_id: &'static str,
    val_test_id: &'static str,
    label: &'static str,
    value: LocalSignal<f64>,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    on_commit_impulse: impl Fn() + Copy + 'static,
) -> AnyView {
    AnyView::new(
        Node::new()
            .style(
                TypedStyle::row()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .align_items(FlexAlign::Center)
                    .gap(8.0),
            )
            .child(Text(label).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_px(56.0)
                    .flex_shrink(0.0)
                    .font_size(11.5)
                    .font_weight(500)
                    .color(theme.text.secondary)
            }))
            .child(
                NativeSlider::new(value)
                    .min(min)
                    .max(max)
                    .step(step)
                    .orientation(Orientation::Horizontal)
                    .label(label)
                    .on_change(move |v: f64| value.set(v))
                    .on_commit(move |v: f64| {
                        value.set(v);
                        on_commit_impulse();
                    })
                    .test_id(test_id)
                    .nv_style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0)),
            )
            .child(
                Text(move || {
                    if decimals == 0 {
                        format!("{:.0}", value.get())
                    } else {
                        format!("{:.1}", value.get())
                    }
                })
                .test_id(val_test_id)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(32.0)
                        .flex_shrink(0.0)
                        .font_size(11.5)
                        .font_weight(600)
                        .font_family(theme.typography.code.family.css())
                        .text_align(TextAlign::Right)
                        .color(theme.text.primary)
                }),
            ),
    )
}

/// Interactive Motion stage (`module-motion`): draggable spring lab with closed-form response
/// curve, live stiffness/damping/mass tuning, FLIP chip grid with shared elements, and
/// reduced-motion parity.
#[component]
pub fn MotionStageDemo() -> impl View {
    LayoutGroup::provide("motion-stage");

    let initial = SpringPreset::Snappy.spec();
    let stiffness = LocalSignal::new(f64::from(initial.stiffness));
    let damping = LocalSignal::new(f64::from(initial.damping));
    let mass = LocalSignal::new(f64::from(initial.mass));
    let detent_idx = LocalSignal::new(1usize);
    let local_reduced = LocalSignal::new(false);
    let chip_order = LocalSignal::new(vec![0usize, 1, 2, 3]);
    let expanded_chip = LocalSignal::new(None::<usize>);

    let docs_state = try_use_docs_state();
    let stage_ctx = try_use_stage_context();
    let is_reduced = move || docs_state.map_or_else(|| local_reduced.get(), |s| s.reduced_motion());
    let chapter = move || {
        let slug = stage_ctx.and_then(|c| c.chapter_slug());
        MotionChapter::from_slug(slug.as_deref())
    };
    let last_chapter = Cell::new(MotionChapter::Overview);
    create_effect(move || {
        let next = chapter();
        if last_chapter.replace(next) != next {
            expanded_chip.set(next.focus_chip());
        }
    });
    let current_spec = move || {
        SpringSpec::new(stiffness.get() as f32, damping.get() as f32, mass.get() as f32)
    };
    let current_preset = move || {
        SpringPreset::matching(stiffness.get() as f32, damping.get() as f32, mass.get() as f32)
    };

    let puck_x = use_motion_value(0.0);
    let puck_y = use_motion_value(0.0);
    let puck_scale = use_derived_scalar(
        puck_x,
        ScalarMapping::interpolate(&[DETENTS[0], 0.0, DETENTS[2]], &[0.94, 1.0, 0.94], Extrapolation::Clamp),
    );
    let puck_tint = use_derived_color(
        puck_x,
        ColorMapping::interpolate(
            &DETENTS,
            &[Accent::INDIGO.srgb(), Accent::BLUE.srgb(), EMERALD],
            Extrapolation::Clamp,
        ),
    );

    // Docs pages own the process-wide preference through `DocsState`; a standalone stage
    // borrows it and hands the previous value back on unmount.
    if docs_state.is_none() {
        let prior = MotionValues::global().with_arena_ref(|a| a.preference());
        on_cleanup(move || MotionValues::global().set_preference(prior));
    }
    create_effect(move || {
        MotionValues::global().set_preference(MotionPreference::from_reduced_motion(is_reduced()));
    });

    let last_cmd_seq = Cell::new(stage_ctx.map_or(0, |c| c.latest_command_seq()));
    create_effect(move || {
        let Some(ctx) = stage_ctx else { return };
        let Some(cmd) = ctx.last_command() else { return };
        if cmd.seq == last_cmd_seq.get() || !cmd.matches_stage("motion") {
            return;
        }
        last_cmd_seq.set(cmd.seq);
        if let Some(msg) = apply_motion_command(
            &cmd,
            stiffness,
            damping,
            mass,
            detent_idx,
            puck_x,
            chip_order,
            expanded_chip,
            docs_state,
            local_reduced,
        ) {
            ctx.set_feedback(msg);
        }
    });

    let fire_impulse = move || {
        let next = if detent_idx.peek() == 2 { 0 } else { 2 };
        detent_idx.set(next);
        let spec = SpringSpec::new(
            stiffness.peek() as f32,
            damping.peek() as f32,
            mass.peek() as f32,
        );
        puck_x.animate(with_spring(DETENTS[next], spec).reduced_motion_instant(true));
    };

    let top_bar = AnyView::new(
        Node::new()
            .style(
                TypedStyle::row()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            )
            .child(preset_tab_bar(stiffness, damping, mass, detent_idx, puck_x))
            .child(reduced_motion_pill(is_reduced, move || {
                if let Some(s) = docs_state {
                    s.set_reduced_motion(!s.reduced_motion());
                } else {
                    local_reduced.set(!local_reduced.peek());
                }
            })),
    );

    let curve_svg = Node::new()
        .test_id("pg-mod-motion-curve")
        .with(table_effect(
            move || build_response_curve_svg(current_spec(), is_reduced(), &use_theme()),
            |tx, node, pic| {
                tx.edit::<Svg>(node).picture(Some(pic)).tint(None);
            },
        ))
        .style(TypedStyle::new().width_pct(100.0).height_px(CURVE_H));

    let spring_well = AnyView::new(
        Node::new()
            .test_id("pg-mod-motion-well")
            .style(move || {
                let theme = use_theme();
                TypedStyle::col()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .gap(5.0)
                    .padding(8.0)
                    .radius(10.0)
                    .bg(theme.surface.sunken)
                    .border(1.0, theme.border.subtle)
            })
            .child(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(8.0),
                    )
                    .child(
                        Text(move || format_readout(current_preset(), current_spec(), is_reduced()))
                            .test_id("pg-mod-motion-readout")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .font_weight(500)
                                    .font_family(theme.typography.code.family.css())
                                    .color(theme.text.secondary)
                            }),
                    )
                    .child(
                        Node::new()
                            .test_id("pg-mod-motion-trigger")
                            .aria(AriaProps::new().role(AriaRole::Button).label("Trigger spring impulse"))
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::row()
                                    .align_items(FlexAlign::Center)
                                    .padding_xy(9.0, 3.5)
                                    .radius(999.0)
                                    .bg(theme.status.accent.solid)
                            })
                            .on_press(move |_| fire_impulse())
                            .child(Text("Impulse").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .font_weight(600)
                                    .color(theme.text.on_accent)
                            })),
                    ),
            )
            .child(spring_rail(
                stiffness, damping, mass, detent_idx, puck_x, puck_y, puck_scale, puck_tint, fire_impulse,
            ))
            .child(curve_svg),
    );

    let sliders = AnyView::new(
        Node::new()
            .test_id("pg-mod-motion-sliders")
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(3.0))
            .child(slider_row(
                "pg-mod-motion-stiffness", "pg-mod-motion-stiffness-val", "Stiffness",
                stiffness, 50.0, 800.0, 10.0, 0, fire_impulse,
            ))
            .child(slider_row(
                "pg-mod-motion-damping", "pg-mod-motion-damping-val", "Damping",
                damping, 4.0, 60.0, 1.0, 0, fire_impulse,
            ))
            .child(slider_row(
                "pg-mod-motion-mass", "pg-mod-motion-mass-val", "Mass",
                mass, 0.5, 3.0, 0.1, 1, fire_impulse,
            )),
    );

    let flip = flip_section(chip_order, expanded_chip, current_spec, is_reduced);
    let chapter_header = chapter_bar(chapter);

    Node::new()
        .test_id("pg-mod-motion-root")
        .style(
            TypedStyle::col()
                .width_pct(100.0)
                .min_width_px(0.0)
                .padding(10.0)
                .gap(8.0)
                .overflow_mode(Overflow::Hidden),
        )
        .children(vec![chapter_header, top_bar, spring_well, sliders, flip])
}
