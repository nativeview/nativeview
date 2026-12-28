//! Interactive `"fading-scroll-edges"` demo: horizontal scrollable `TabList` and vertical
//! `ScrollArea` (`ThinOverlay`) fading directly into solid, gradient, and patterned backdrops
//! across LTR and RTL layouts with zero telemetry chrome.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaTriState, FlexWrap, ScrollAxes};
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Row, ScrollArea, ScrollAreaScrollbar, TabList,
    TabListVariant, TabTrigger, TabsRoot, use_theme,
};
use nativeview_view::{AnyView, Node, Text, View, component, view};

use super::source::region;

const UI_COMPONENTS_SNIPPETS_RS: &str = include_str!("../../snippets/ui_components.rs");

/// Single-sources the `"fading-scroll-edges"` `Code` tab from `snippets/ui_components.rs`.
pub fn fading_scroll_edges_source() -> String {
    let body = region(UI_COMPONENTS_SNIPPETS_RS, "fading_scroll_edges");
    format!(
        "use nativeview_style::tw;\nuse nativeview_ui::prelude::*;\nuse nativeview_view::{{AnyView, Node, Text, View, component}};\n\n{body}"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackdropKind {
    Solid,
    Gradient,
    Pattern,
}

const DESTINATIONS: &[(&str, &str)] = &[
    ("overview", "Overview"),
    ("deployments", "Deployments"),
    ("analytics", "Analytics"),
    ("domains", "Domains"),
    ("integrations", "Integrations"),
    ("webhooks", "Webhooks"),
    ("billing", "Billing"),
    ("audit-log", "Audit log"),
];

const ACTIVITY_ROWS: &[(&str, &str, &str)] = &[
    ("Production release v2.14.0", "Deployed to iad1, fra1, sin1", "2m ago"),
    ("Rotated webhook signing key", "Orders and billing endpoints updated", "18m ago"),
    ("Verified domain docs.acme.dev", "TLS certificate provisioned automatically", "1h ago"),
    ("Updated API rate limit", "Raised burst quota to 1,200 req/min", "3h ago"),
    ("Invited Maya Lin", "Added to Engineering with write access", "5h ago"),
    ("Enabled edge cache in fra1", "Cache hit ratio reached 94.2%", "Yesterday"),
    ("Exported April invoice", "PDF sent to finance@acme.dev", "2d ago"),
    ("Archived preview branch", "Cleaned up feat/session-tokens", "3d ago"),
    ("Added OIDC identity provider", "SSO enforced for workspace owners", "5d ago"),
    ("Updated webhook retry policy", "Exponential backoff up to 6 attempts", "6d ago"),
];

#[component]
fn ControlGroup(label: &'static str, children: AnyView) -> impl View {
    Node::new()
        .class(tw!("flex-row items-center gap-1.5"))
        .child(Text(label).class(tw!("text-xs font-medium text-muted-foreground")))
        .child(Row::builder().gap(4.0).children(children).build())
}

#[component]
pub fn FadingScrollEdgesDemo() -> impl View {
    let backdrop = LocalSignal::new(BackdropKind::Gradient);
    let direction = LocalSignal::new(LayoutDirection::Ltr);
    let fade_px = LocalSignal::new(28.0f32);

    let triggers: Vec<AnyView> = DESTINATIONS
        .iter()
        .map(|&(val, label)| {
            AnyView::new(
                TabTrigger::builder()
                    .value(val)
                    .test_id(format!("pg-fading-tab-{val}"))
                    .children(AnyView::new(Text(label)))
                    .build(),
            )
        })
        .collect();

    let mut feed_rows = Node::new().class(tw!("flex-col gap-2 py-1 pe-3"));
    for (idx, &(title, detail, time)) in ACTIVITY_ROWS.iter().enumerate() {
        feed_rows = feed_rows.child(
            Node::new()
                .test_id(format!("pg-fading-row-{idx}"))
                .class(tw!(
                    "flex-row items-center justify-between gap-3 rounded-lg border border-border/75 bg-surface/80 px-3 py-2"
                ))
                .child(
                    Node::new()
                        .class(tw!("flex-col gap-0.5 min-w-0"))
                        .child(Text(title).class(tw!("text-sm font-medium text-foreground")))
                        .child(Text(detail).class(tw!("text-xs text-muted-foreground"))),
                )
                .child(Text(time).class(tw!("shrink-0 text-xs text-muted-foreground"))),
        );
    }

    let pattern_overlay = Node::new()
        .class(tw!("absolute inset-0 pointer-events-none flex-col justify-between overflow-hidden"))
        .style(move || {
            let visible = backdrop.get() == BackdropKind::Pattern;
            TypedStyle::new().opacity(if visible { 1.0 } else { 0.0 })
        })
        .children((0..9).map(|row| {
            let mut stripe = Node::new().class(tw!("flex-row w-full flex-1"));
            for col in 0..14 {
                let tinted = (row + col) % 2 == 0;
                stripe = stripe.child(Node::new().style(move || {
                    let theme = use_theme();
                    let cell_bg = if !tinted {
                        ColorRgba::TRANSPARENT
                    } else if theme.is_dark() {
                        ColorRgba::rgba(148, 163, 184, 24)
                    } else {
                        ColorRgba::rgba(15, 23, 42, 14)
                    };
                    TypedStyle::new().flex_1().bg(cell_bg)
                }));
            }
            AnyView::new(stripe)
        }).collect::<Vec<_>>());

    view! {
        Node(
            test_id: "pg-fading-edges-root",
            style: TypedStyle::col()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .padding_xy(16.0, 14.0)
                .gap(12.0),
        ) {
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .max_width_px(560.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0),
            ) {
                ControlGroup(label: "Backdrop") {
                    Button(
                        test_id: "pg-fading-backdrop-solid",
                        label: "Solid",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if backdrop.get() == BackdropKind::Solid { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if backdrop.get() == BackdropKind::Solid { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| backdrop.set(BackdropKind::Solid),
                    )
                    Button(
                        test_id: "pg-fading-backdrop-gradient",
                        label: "Gradient",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if backdrop.get() == BackdropKind::Gradient { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if backdrop.get() == BackdropKind::Gradient { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| backdrop.set(BackdropKind::Gradient),
                    )
                    Button(
                        test_id: "pg-fading-backdrop-pattern",
                        label: "Pattern",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if backdrop.get() == BackdropKind::Pattern { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if backdrop.get() == BackdropKind::Pattern { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| backdrop.set(BackdropKind::Pattern),
                    )
                }
                ControlGroup(label: "Direction") {
                    Button(
                        test_id: "pg-fading-dir-ltr",
                        label: "LTR",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if direction.get() == LayoutDirection::Ltr { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if direction.get() == LayoutDirection::Ltr { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| direction.set(LayoutDirection::Ltr),
                    )
                    Button(
                        test_id: "pg-fading-dir-rtl",
                        label: "RTL",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if direction.get() == LayoutDirection::Rtl { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if direction.get() == LayoutDirection::Rtl { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| direction.set(LayoutDirection::Rtl),
                    )
                }
                ControlGroup(label: "Fade") {
                    Button(
                        test_id: "pg-fading-len-0",
                        label: "Off",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if fade_px.get() == 0.0 { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if fade_px.get() == 0.0 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| fade_px.set(0.0),
                    )
                    Button(
                        test_id: "pg-fading-len-16",
                        label: "16 px",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if fade_px.get() == 16.0 { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if fade_px.get() == 16.0 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| fade_px.set(16.0),
                    )
                    Button(
                        test_id: "pg-fading-len-28",
                        label: "28 px",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if fade_px.get() == 28.0 { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if fade_px.get() == 28.0 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| fade_px.set(28.0),
                    )
                }
            }

            Node(
                test_id: "pg-fading-stage",
                class: tw!("relative overflow-hidden rounded-xl border border-border"),
                style: move || {
                    let theme = use_theme();
                    let base = TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(560.0)
                        .padding(14.0)
                        .gap(12.0)
                        .direction(direction.get());
                    match backdrop.get() {
                        BackdropKind::Solid => base.bg(theme.surface.subtle),
                        BackdropKind::Gradient => {
                            let stops = if theme.is_dark() {
                                vec![
                                    GradientStop::new(0.0, ColorRgba::rgb(24, 34, 56)),
                                    GradientStop::new(0.5, ColorRgba::rgb(34, 28, 54)),
                                    GradientStop::new(1.0, ColorRgba::rgb(20, 40, 44)),
                                ]
                            } else {
                                vec![
                                    GradientStop::new(0.0, ColorRgba::rgb(224, 236, 255)),
                                    GradientStop::new(0.5, ColorRgba::rgb(239, 230, 252)),
                                    GradientStop::new(1.0, ColorRgba::rgb(220, 245, 240)),
                                ]
                            };
                            base.linear_gradient(135.0, stops)
                        }
                        BackdropKind::Pattern => base.bg(theme.surface.subtle),
                    }
                },
            ) {
                {pattern_overlay}
                Node(class: tw!("relative z-10 flex-col w-full gap-3")) {
                    TabsRoot(
                        default_value: "overview",
                        id_prefix: "pg-fading-tabs",
                        has_panels: false,
                    ) {
                        TabList(
                            test_id: "pg-fading-tablist",
                            variant: TabListVariant::Plain,
                            scrollable: true,
                            fading_edge_length: move || Some(fade_px.get()),
                            class: tw!("bg-transparent border-transparent"),
                        ) {
                            {AnyView::new(triggers)}
                        }
                    }
                    ScrollArea(
                        test_id: "pg-fading-scroll-area",
                        axes: ScrollAxes::Vertical,
                        scrollbars: ScrollAreaScrollbar::ThinOverlay,
                        fading_edge_length: move || fade_px.get(),
                        scroll_padding: move || fade_px.get(),
                        direction: move || Some(direction.get()),
                        class: tw!("w-full h-[220px]"),
                    ) {
                        {feed_rows}
                    }
                }
            }
        }
    }
}
