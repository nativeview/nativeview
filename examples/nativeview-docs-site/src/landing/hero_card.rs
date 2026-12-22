//! Live interactive Spring & Controls Hero instrument (`Live` | `Rust`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::{DocsState, syntax_color, use_docs_state};
use nativeview_mdx::highlight_code;
use nativeview_motion::value::{use_motion_value, with_spring};
use nativeview_motion::{NodeMotionExt, SpringPreset, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::Svg;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, TextAlign, WhiteSpace};
use nativeview_ui::{NativeSlider, Orientation, use_theme, with_pressable_states, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component, table_effect};

use crate::playgrounds::motion_stage::{
    CURVE_H, build_response_curve_svg, format_readout,
};

const HERO_RUST_SAMPLE: &str = r#"#[component]
pub fn SpringControl() -> impl View {
    let x = use_motion_value(0.0);
    let spec = SpringSpec::snappy();

    Node::new()
        .motion_x(x)
        .on_press(move |_| {
            x.animate(with_spring(84.0, spec));
        })
        .child(Text("Impulse"))
}"#;

const PRESETS: [(&str, &str, SpringPreset); 3] = [
    ("hero-preset-snappy", "Snappy", SpringPreset::Snappy),
    ("hero-preset-bouncy", "Bouncy", SpringPreset::Bouncy),
    ("hero-preset-gentle", "Gentle", SpringPreset::Gentle),
];

fn matched_preset(spec: SpringSpec) -> Option<SpringPreset> {
    SpringPreset::matching(spec.stiffness, spec.damping, spec.mass)
        .filter(|p| PRESETS.iter().any(|(_, _, q)| q == p))
}

fn render_code_panel(state: DocsState) -> AnyView {
    let highlighted = highlight_code(Some("rust"), HERO_RUST_SAMPLE, &[]);
    let line_views: Vec<AnyView> = highlighted
        .into_iter()
        .map(|line| {
            let tok_views: Vec<AnyView> = line
                .tokens
                .into_iter()
                .map(|tok| {
                    let kind = tok.kind;
                    AnyView::new(Text(tok.text).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_family(theme.typography.code.family.css())
                            .color(syntax_color(&theme.syntax, kind))
                    }))
                })
                .collect();
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(10.0),
                    )
                    .child(Text(line.line_no.to_string()).style(move || {
                        TypedStyle::new()
                            .min_width_px(18.0)
                            .font_size(11.0)
                            .font_family("monospace")
                            .color(state.theme().text.tertiary)
                            .text_align(TextAlign::Right)
                    }))
                    .child(
                        Node::new()
                            .test_id("docs-code-tokens")
                            .style(TypedStyle::new().flex_row().flex_grow(1.0))
                            .children(tok_views),
                    ),
            )
        })
        .collect();
    AnyView::new(
        Node::new()
            .test_id("hero-panel-code")
            .style(move || {
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(3.0)
                    .padding(12.0)
                    .radius(8.0)
                    .bg(state.theme().surface.sunken)
            })
            .children(line_views),
    )
}

fn render_live_panel(
    preset: LocalSignal<SpringPreset>,
    stiffness: LocalSignal<f64>,
    reduced: LocalSignal<bool>,
    detent_right: LocalSignal<bool>,
) -> AnyView {
    let puck_x = use_motion_value(if detent_right.peek() { 56.0 } else { -56.0 });
    let current_spec = move || {
        let base = preset.get().spec();
        SpringSpec::new(stiffness.get() as f32, base.damping, base.mass)
    };
    let active_preset = move || matched_preset(current_spec());
    let fire_impulse = move || {
        let to_right = !detent_right.peek();
        detent_right.set(to_right);
        let target = if to_right { 56.0 } else { -56.0 };
        let spec = current_spec();
        if reduced.peek() {
            puck_x.set(target);
        } else {
            puck_x.animate(with_spring(target, spec).reduced_motion_instant(true));
        }
    };

    let preset_buttons: Vec<AnyView> = PRESETS
        .into_iter()
        .map(|(tid, label, p)| {
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
                        Some(if active_preset() == Some(p) {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .style(move || {
                        let theme = use_theme();
                        let active = active_preset() == Some(p);
                        let bg = if active {
                            theme.surface.base
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        with_pressable_states(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .padding_xy(10.0, 5.0)
                                .radius(6.0)
                                .bg(bg)
                                .border(
                                    1.0,
                                    if active {
                                        theme.border.strong
                                    } else {
                                        ColorRgba::TRANSPARENT
                                    },
                                ),
                            &theme,
                            bg,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        preset.set(p);
                        stiffness.set(f64::from(p.spec().stiffness));
                        fire_impulse();
                    })
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        let active = active_preset() == Some(p);
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(if active { 600 } else { 500 })
                            .color(if active {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    let curve_svg = Node::new()
        .test_id("hero-spring-curve")
        .with(table_effect(
            move || build_response_curve_svg(current_spec(), reduced.get(), &use_theme()),
            |tx, node, pic| {
                tx.edit::<Svg>(node).picture(Some(pic)).tint(None);
            },
        ))
        .style(TypedStyle::new().width_pct(100.0).height_px(CURVE_H));

    AnyView::new(
        Node::new()
            .test_id("hero-panel-live")
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0))
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .gap(4.0)
                            .padding(3.0)
                            .radius(8.0)
                            .bg(theme.surface.sunken)
                            .border(1.0, theme.border.subtle)
                    })
                    .children(preset_buttons),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(8.0)
                            .padding(12.0)
                            .radius(10.0)
                            .bg(theme.surface.sunken)
                            .border(1.0, theme.border.subtle)
                    })
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(8.0),
                            )
                            .child(
                                Text(move || {
                                    format_readout(
                                        active_preset(),
                                        current_spec(),
                                        reduced.get(),
                                    )
                                })
                                .test_id("hero-readout")
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(11.5)
                                        .font_family(theme.typography.code.family.css())
                                        .color(theme.text.secondary)
                                }),
                            )
                            .child(
                                Node::new()
                                    .test_id("hero-impulse")
                                    .aria(
                                        AriaProps::new()
                                            .role(AriaRole::Button)
                                            .label("Trigger spring impulse"),
                                    )
                                    .style(move || {
                                        let theme = use_theme();
                                        let fill = theme.status.accent.solid;
                                        with_pressable_states(
                                            TypedStyle::new()
                                                .padding_xy(10.0, 4.0)
                                                .radius(999.0)
                                                .bg(fill),
                                            &theme,
                                            fill,
                                            false,
                                        )
                                    })
                                    .on_press(move |_| fire_impulse())
                                    .child(Text("Impulse").style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(11.5)
                                            .font_weight(600)
                                            .color(theme.text.on_accent)
                                    })),
                            ),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .height_px(34.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center),
                            )
                            .child(
                                Node::new()
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .position_relative()
                                            .width_px(164.0)
                                            .height_px(4.0)
                                            .radius(2.0)
                                            .flex_row()
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::Center)
                                            .bg(theme.border.default)
                                    })
                                    .child(
                                        Node::new()
                                            .test_id("hero-spring-puck")
                                            .motion_x(puck_x)
                                            .style(move || {
                                                let theme = use_theme();
                                                TypedStyle::new()
                                                    .width_px(24.0)
                                                    .height_px(24.0)
                                                    .radius(12.0)
                                                    .bg(theme.status.accent.solid)
                                                    .border(2.0, theme.surface.base)
                                            }),
                                    ),
                            ),
                    )
                    .child(curve_svg),
            )
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(10.0),
                    )
                    .child(Text("Stiffness").style(move || {
                        TypedStyle::new()
                            .min_width_px(64.0)
                            .flex_shrink(0.0)
                            .white_space(WhiteSpace::NoWrap)
                            .font_size(12.0)
                            .color(use_theme().text.secondary)
                    }))
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                            .child(
                                NativeSlider::new(move || stiffness.get())
                                    .test_id("hero-stiffness-slider")
                                    .min(100.0)
                                    .max(700.0)
                                    .step(10.0)
                                    .orientation(Orientation::Horizontal)
                                    .on_change(move |v| stiffness.set(v)),
                            ),
                    )
                    .child(
                        Text(move || format!("{:.0}", stiffness.get()))
                            .test_id("hero-stiffness-val")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .width_px(32.0)
                                    .font_size(11.5)
                                    .font_family(theme.typography.code.family.css())
                                    .text_align(TextAlign::Right)
                                    .color(theme.text.primary)
                            }),
                    ),
            )
            .child(
                Node::new()
                    .test_id("hero-reduced-toggle")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Switch)
                            .label("Reduce motion")
                            .checked(move || {
                                Some(if reduced.get() {
                                    AriaTriState::True
                                } else {
                                    AriaTriState::False
                                })
                            }),
                    )
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .padding_xy(8.0, 5.0)
                                .radius(8.0)
                                .cursor(CursorKind::Pointer),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| reduced.set(!reduced.peek()))
                    .child(Text("Reduce motion").style(move || {
                        TypedStyle::new()
                            .font_size(12.5)
                            .font_weight(500)
                            .color(use_theme().text.primary)
                    }))
                    .child(
                        Node::new()
                            .style(move || {
                                let theme = use_theme();
                                let on = reduced.get();
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(if on {
                                        FlexJustify::FlexEnd
                                    } else {
                                        FlexJustify::FlexStart
                                    })
                                    .width_px(32.0)
                                    .height_px(18.0)
                                    .padding(2.0)
                                    .radius(999.0)
                                    .bg(if on {
                                        theme.text.primary
                                    } else {
                                        theme.state.active
                                    })
                                    .border(
                                        1.0,
                                        if on {
                                            theme.text.primary
                                        } else {
                                            theme.border.strong
                                        },
                                    )
                            })
                            .child(Node::new().style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .width_px(12.0)
                                    .height_px(12.0)
                                    .radius(999.0)
                                    .bg(if reduced.get() {
                                        theme.surface.base
                                    } else {
                                        theme.text.secondary
                                    })
                            })),
                    ),
            ),
    )
}

/// Interactive Hero instrument card: real live Spring & Native Controls demo plus Rust source tab.
#[component]
pub(crate) fn HeroInteractiveCard() -> impl View {
    let state = use_docs_state();
    let active_tab = LocalSignal::new("live");
    let preset = LocalSignal::new(SpringPreset::Snappy);
    let stiffness = LocalSignal::new(f64::from(SpringPreset::Snappy.spec().stiffness));
    let reduced = LocalSignal::new(false);
    let detent_right = LocalSignal::new(false);

    let tabs: [(&'static str, &'static str, &'static str); 2] = [
        ("live", "Live", "hero-tab-live"),
        ("code", "Rust", "hero-tab-code"),
    ];
    let tab_buttons: Vec<AnyView> = tabs
        .into_iter()
        .map(|(id, label, tid)| {
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Tab).selected(move || {
                        Some(if active_tab.get() == id {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .style(move || {
                        let theme = state.theme();
                        let active = active_tab.get() == id;
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .padding_xy(9.0, 4.0)
                                .radius(6.0)
                                .bg(if active {
                                    theme.state.active
                                } else {
                                    ColorRgba::TRANSPARENT
                                }),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| active_tab.set(id))
                    .child(Text(label).style(move || {
                        let theme = state.theme();
                        let active = active_tab.get() == id;
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(if active { 600 } else { 500 })
                            .color(if active {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    Node::new()
        .test_id("landing-hero-preview")
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .max_width_px(500.0)
                .flex_col()
                .radius(14.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0)
                        .padding_xy(14.0, 10.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(7.0)
                                .height_px(7.0)
                                .radius(999.0)
                                .bg(state.theme().status.success.text)
                        }))
                        .child(Text("Spring & Controls").style(move || {
                            TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        })),
                )
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::TabList).label("Demo view"))
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(2.0))
                        .children(tab_buttons),
                ),
        )
        .child(
            Node::new()
                .test_id("hero-preview-body")
                .style(TypedStyle::new().width_pct(100.0).padding_xy(14.0, 12.0).flex_col())
                .child(Match::new(
                    move || active_tab.get(),
                    move |tab: &&'static str| match *tab {
                        "code" => render_code_panel(state),
                        _ => render_live_panel(preset, stiffness, reduced, detent_right),
                    },
                )),
        )
}
