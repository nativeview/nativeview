//! Live interactive Spring & Controls Hero instrument (`Live` | `Rust`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::tokens::{card_radius, control_radius};
use nativeview_docs::{DocsState, focusable_mod, syntax_color, use_docs_state};
use nativeview_mdx::highlight_code;
use nativeview_motion::value::{use_motion_value, with_spring};
use nativeview_motion::{NodeMotionExt, SpringPreset, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::{TypedStyle, tw};
use nativeview_svg::Svg;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, TextAlign, WhiteSpace};
use nativeview_ui::{
    NativeSlider, Orientation, Separator, Switch, TabList, TabPanel, TabTrigger, TabsRoot,
    TabsSlots, accent_indicator, use_theme, with_pressable_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Show, Text, View, component, table_effect};

use crate::landing::typo;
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
                        typo::small(&theme)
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
                        let theme = state.theme();
                        typo::small(&theme)
                            .min_width_px(18.0)
                            .font_family(theme.typography.code.family.css())
                            .color(theme.text.tertiary)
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
                let theme = state.theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(3.0)
                    .padding(12.0)
                    .radius(card_radius(&theme))
                    .bg(theme.surface.sunken)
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
                    .with(focusable_mod())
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
                                .radius(control_radius(&theme))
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
                        typo::small(&theme)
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
                            .radius(control_radius(&theme))
                            .bg(theme.surface.sunken)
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
                            .radius(card_radius(&theme))
                            .bg(theme.surface.sunken)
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
                                    typo::small(&theme)
                                        .font_family(theme.typography.code.family.css())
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
                                    .with(focusable_mod())
                                    .style(move || {
                                        let theme = use_theme();
                                        let fill = theme.status.accent.solid;
                                        with_pressable_states(
                                            TypedStyle::new()
                                                .padding_xy(10.0, 4.0)
                                                .radius(control_radius(&theme))
                                                .bg(fill),
                                            &theme,
                                            fill,
                                            false,
                                        )
                                    })
                                    .on_press(move |_| fire_impulse())
                                    .child(Text("Impulse").style(move || {
                                        let theme = use_theme();
                                        typo::small(&theme)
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
                        let theme = use_theme();
                        typo::small(&theme)
                            .min_width_px(64.0)
                            .flex_shrink(0.0)
                            .white_space(WhiteSpace::NoWrap)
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
                                typo::small(&theme)
                                    .width_px(32.0)
                                    .font_family(theme.typography.code.family.css())
                                    .text_align(TextAlign::Right)
                                    .color(theme.text.primary)
                            }),
                    ),
            )
            .child(
                Switch::new()
                    .test_id("hero-reduced-toggle")
                    .checked(move || reduced.get())
                    .label("Reduce motion")
                    .on_change(move |v: bool| reduced.set(v)),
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

    let underline = || {
        Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(10.0)
                .inset_right_px(10.0)
                .inset_bottom_px(0.0)
                .height_px(2.0)
                .radius(1.0)
                .bg(accent_indicator(&theme))
        })
    };

    let trigger_style = move || {
        let theme = state.theme();
        let hover = theme.state.hover;
        let active = theme.state.active;
        let focus = theme.border.focus;
        Some(
            TypedStyle::new()
                .position_relative()
                .padding_xy(10.0, 9.0)
                .bg(ColorRgba::TRANSPARENT)
                .border(0.0, ColorRgba::TRANSPARENT)
                .radius(0.0)
                .on_hover_with(|s| s.bg(hover))
                .on_active_with(|s| s.bg(active))
                .on_focus_visible_with(|s| s.outline(2.0, focus).outline_offset(-2.0)),
        )
    };

    let tabs: [(&'static str, &'static str, &'static str); 2] = [
        ("live", "Live", "hero-tab-live"),
        ("code", "Rust", "hero-tab-code"),
    ];
    let tab_triggers: Vec<AnyView> = tabs
        .into_iter()
        .map(|(id, label, tid)| {
            let is_sel = move || active_tab.get() == id;
            AnyView::new(
                TabTrigger::new(id)
                    .test_id(tid)
                    .nv_style(trigger_style)
                    .children((
                        Text(label).style(move || {
                            let theme = state.theme();
                            let active = is_sel();
                            typo::small(&theme)
                                .font_weight(if active { 600 } else { 500 })
                                .color(if active {
                                    theme.text.primary
                                } else {
                                    theme.text.secondary
                                })
                        }),
                        Show::new(is_sel, underline),
                    )),
            )
        })
        .collect();

    let panel_style = TypedStyle::new()
        .width_pct(100.0)
        .padding(0.0)
        .gap(0.0)
        .bg(ColorRgba::TRANSPARENT)
        .border(0.0, ColorRgba::TRANSPARENT)
        .radius(0.0);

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
                .radius(card_radius(&theme))
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .child(
            TabsRoot::new()
                .slots(TabsSlots {
                    list: tw!("w-auto p-0 gap-1 bg-transparent border-0 rounded-none"),
                    trigger: tw!("min-h-7 px-2.5 py-1 border-0 rounded-none bg-transparent focus-visible:ring-0 focus-visible:ring-offset-0"),
                    trigger_label: tw!("font-medium text-muted-foreground"),
                    panel: tw!("p-0 bg-transparent border-0 rounded-none"),
                    ..Default::default()
                })
                .value(move || Some(active_tab.get()))
                .default_value("live")
                .id_prefix("hero-demo")
                .nv_style(TypedStyle::new().width_pct(100.0).gap(0.0))
                .on_change(move |next: String| {
                    active_tab.set(if next == "code" { "code" } else { "live" });
                })
                .children((
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .padding_x(8.0),
                        )
                        .child(
                            TabList::new()
                                .accessibility_label("Demo view")
                                .nv_style(
                                    TypedStyle::new()
                                        .width_auto()
                                        .flex_shrink(0.0)
                                        .padding(0.0)
                                        .gap(4.0)
                                        .bg(ColorRgba::TRANSPARENT)
                                        .border(0.0, ColorRgba::TRANSPARENT)
                                        .radius(0.0),
                                )
                                .children(tab_triggers),
                        ),
                    Separator::new(),
                    Node::new()
                        .test_id("hero-preview-body")
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .padding_xy(14.0, 12.0)
                                .flex_col(),
                        )
                        .children((
                            TabPanel::new("live")
                                .nv_style(panel_style.clone())
                                .children(move || {
                                    render_live_panel(preset, stiffness, reduced, detent_right)
                                }),
                            TabPanel::new("code")
                                .nv_style(panel_style)
                                .children(move || render_code_panel(state)),
                        )),
                )),
        )
}
