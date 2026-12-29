//! `module-widgets`: previews a real `WidgetDomain` + `#[widget_action]` hydration widget across
//! `WidgetFamily` sizes with `WidgetWebSystem` privacy redaction, tinted accentable styling, and
//! interactive actions.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_codec::NvCodec;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaTriState, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};
use nativeview_widgets::{WidgetDomain, WidgetFamily, widget_action};
use nativeview_widgets_view::{
    provide_widget_domain, widget_press_action_for_domain, widget_style,
};

const MAX_CUPS: u32 = 12;

fn preview_dims(family: WidgetFamily) -> (f32, f32, f32) {
    #[cfg(feature = "web")]
    {
        let d = nativeview_widgets_web::dimensions_for_family(family);
        (d.width_px, d.height_px, d.corner_radius_px)
    }
    #[cfg(not(feature = "web"))]
    match family {
        WidgetFamily::SystemSmall => (170.0, 170.0, 22.0),
        WidgetFamily::SystemMedium => (364.0, 170.0, 22.0),
        WidgetFamily::SystemLarge => (364.0, 382.0, 22.0),
        WidgetFamily::SystemExtraLarge => (715.0, 382.0, 24.0),
        WidgetFamily::AccessoryCircular => (76.0, 76.0, 38.0),
        WidgetFamily::AccessoryRectangular => (172.0, 76.0, 16.0),
        WidgetFamily::AccessoryInline => (240.0, 24.0, 6.0),
        _ => (364.0, 170.0, 22.0),
    }
}

fn family_badge(family: WidgetFamily) -> &'static str {
    match family {
        WidgetFamily::SystemSmall => "Small",
        WidgetFamily::SystemMedium => "Medium",
        WidgetFamily::AccessoryRectangular => "Lock Screen",
        _ => "Widget",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
struct HydrationDomain {
    cups: u32,
    goal: u32,
}

impl Default for HydrationDomain {
    fn default() -> Self {
        Self { cups: 5, goal: 8 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
enum HydrationOp {
    Add(u32),
    Reset,
}

impl WidgetDomain for HydrationDomain {
    type Op = HydrationOp;

    fn apply(&mut self, op: &Self::Op) {
        match op {
            HydrationOp::Add(delta) => self.cups = (self.cups + *delta).min(MAX_CUPS),
            HydrationOp::Reset => self.cups = 0,
        }
    }
}

#[widget_action(name = "docs.v1.hydration_add", reload = "hydration")]
fn add_cup(delta: u32) -> HydrationOp {
    HydrationOp::Add(delta)
}

#[widget_action(name = "docs.v1.hydration_reset", reload = "hydration")]
fn reset_cups() -> HydrationOp {
    HydrationOp::Reset
}

#[component]
pub fn HydrationWidgetPreview(family: LocalSignal<WidgetFamily>) -> impl View {
    let domain = LocalSignal::new(HydrationDomain::default());
    provide_widget_domain(domain);
    let redacted = LocalSignal::new(false);
    let tinted = LocalSignal::new(false);

    view! {
        Node(style: TypedStyle::col().align_items(FlexAlign::Center).gap(12.0).width_pct(100.0)) {
            Node(
                test_id: "widget-frame",
                style: move || {
                    let t = use_theme();
                    let fam = family.get();
                    let (dims_w, dims_h, dims_r) = preview_dims(fam);
                    let width = dims_w.min(316.0);
                    let compact = fam == WidgetFamily::AccessoryRectangular;
                    let bg = if tinted.get() {
                        if t.is_dark() { ColorRgba::rgb(28, 36, 54) } else { ColorRgba::rgb(235, 241, 255) }
                    } else {
                        t.surface.subtle
                    };
                    TypedStyle::col()
                        .width_px(width)
                        .max_width_pct(100.0)
                        .min_height_px(dims_h.min(170.0))
                        .padding_xy(if compact { 12.0 } else { 14.0 }, if compact { 8.0 } else { 14.0 })
                        .radius(dims_r)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(if compact { 4.0 } else { 10.0 })
                        .background(bg)
                        .border(1.0, if tinted.get() { t.status.accent.border } else { t.border.default })
                },
                with: widget_style().container_relative_shape(),
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        "Hydration",
                        test_id: "widget-title",
                        with: widget_style().accentable(),
                        style: move || {
                            let t = use_theme();
                            let color = if tinted.get() { t.status.accent.text } else { t.text.secondary };
                            TypedStyle::new()
                                .font_size(if family.get() == WidgetFamily::AccessoryRectangular { 11.5 } else { 12.0 })
                                .font_weight(600)
                                .white_space(WhiteSpace::NoWrap)
                                .color(color)
                        },
                    )
                    Text(
                        move || family_badge(family.get()),
                        test_id: "widget-family",
                        style: move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .white_space(WhiteSpace::NoWrap)
                                .color(use_theme().text.secondary)
                        },
                    )
                }

                {nativeview_view::Show::new(
                    move || family.get() != WidgetFamily::AccessoryRectangular,
                    move || {
                        view! {
                            Node(
                                test_id: "widget-progress-track",
                                style: move || {
                                    let t = use_theme();
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .height_px(6.0)
                                        .radius(3.0)
                                        .overflow_clip()
                                        .background(if t.is_dark() {
                                            ColorRgba::rgba(255, 255, 255, 24)
                                        } else {
                                            ColorRgba::rgba(0, 0, 0, 18)
                                        })
                                },
                            ) {
                                Node(
                                    with: widget_style().accentable(),
                                    style: move || {
                                        let t = use_theme();
                                        let d = domain.get();
                                        let pct = if redacted.get() {
                                            0.0
                                        } else {
                                            ((d.cups as f32 / d.goal.max(1) as f32) * 100.0).clamp(0.0, 100.0)
                                        };
                                        TypedStyle::new()
                                            .width_pct(pct)
                                            .height_pct(100.0)
                                            .radius(3.0)
                                            .background(t.status.accent.border)
                                    },
                                )
                            }
                        }
                    },
                )}

                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Node(style: move || {
                        if family.get() == WidgetFamily::AccessoryRectangular {
                            TypedStyle::row().align_items(FlexAlign::Baseline).gap(4.0)
                        } else {
                            TypedStyle::col().gap(1.0)
                        }
                    }) {
                        Text(
                            move || {
                                let d = domain.get();
                                if redacted.get() {
                                    "•• / ••".to_owned()
                                } else {
                                    format!("{} / {}", d.cups, d.goal)
                                }
                            },
                            test_id: "widget-count",
                            aria: AriaProps::new().live(AriaLive::Polite),
                            with: widget_style().privacy_sensitive().monospaced_digit().accentable(),
                            style: move || {
                                let t = use_theme();
                                let color = if redacted.get() {
                                    t.text.secondary
                                } else if tinted.get() {
                                    t.status.accent.text
                                } else {
                                    t.text.primary
                                };
                                TypedStyle::new()
                                    .font_size(if family.get() == WidgetFamily::AccessoryRectangular { 16.0 } else { 20.0 })
                                    .font_weight(700)
                                    .tabular_nums()
                                    .white_space(WhiteSpace::NoWrap)
                                    .color(color)
                            },
                        )
                        Text(
                            "cups",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(11.5)
                                    .white_space(WhiteSpace::NoWrap)
                                    .color(use_theme().text.secondary)
                            },
                        )
                    }
                    Node(style: TypedStyle::new().flex_shrink(0.0)) {
                        Button(
                            label: "+1",
                            accessibility_label: "Log one cup",
                            test_id: "widget-add",
                            size: ButtonSize::Sm,
                            disabled: move || domain.get().cups >= MAX_CUPS,
                            nv_style: TypedStyle::new().min_width_px(40.0),
                            with: || widget_press_action_for_domain::<HydrationDomain>(add_cup(1)),
                        )
                    }
                }
            }

            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::Center).gap(8.0).flex_wrap(FlexWrap::Wrap)) {
                Button(
                    label: "Lock Screen privacy",
                    test_id: "widget-privacy",
                    aria_pressed: move || Some(AriaTriState::from(redacted.get())),
                    size: ButtonSize::Sm,
                    variant: move || if redacted.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| redacted.set(!redacted.peek()),
                )
                Button(
                    label: "Tinted mode",
                    test_id: "widget-tint",
                    aria_pressed: move || Some(AriaTriState::from(tinted.get())),
                    size: ButtonSize::Sm,
                    variant: move || if tinted.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| tinted.set(!tinted.peek()),
                )
                Button(
                    label: "Reset",
                    test_id: "widget-reset",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || domain.get().cups == 0,
                    with: || widget_press_action_for_domain::<HydrationDomain>(reset_cups()),
                )
            }
        }
    }
}
// endregion: demo

const FAMILIES: [(WidgetFamily, &str, &str); 3] = [
    (WidgetFamily::SystemSmall, "small", "Small"),
    (WidgetFamily::SystemMedium, "medium", "Medium"),
    (WidgetFamily::AccessoryRectangular, "lock-screen", "Lock Screen"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("widgets.rs"), "demo")
}

#[component]
pub fn ModuleWidgetsDemo() -> impl View {
    let family = LocalSignal::new(WidgetFamily::SystemSmall);
    DemoPanel::new("pg-mod-widgets-root")
        .control(demo_choice(
            "pg-mod-widgets-family",
            "Family",
            &FAMILIES,
            move || family.get(),
            move |f| family.set(f),
        ))
        .demo(HydrationWidgetPreview::new(family))
        .build()
}
