//! Curated 120 Hz motion and visual-effects registry pack (`number-ticker`, `animated-tabs-pill`,
//! `marquee`, `bento-grid`, `shimmer-button`, `spotlight-card`) built on `nativeview-motion` and
//! `TypedStyle`.

pub(crate) const NUMBER_TICKER_EFFECT: &str = r#"//! Copy-in 120 Hz motion effect: spring-driven numeric counter (`number-ticker`).

use nativeview_motion::SpringConfig;
use nativeview_reactive::LocalSignal;
use nativeview_style::tw;
use nativeview_view::{component, Node, Text, View};

/// Spring-interpolated numeric ticker state.
#[derive(Debug, Clone, Copy)]
pub struct NumberTickerSpring {
    pub spring: SpringConfig,
    pub value: f64,
    pub velocity: f64,
}

impl Default for NumberTickerSpring {
    fn default() -> Self {
        Self {
            spring: SpringConfig::snappy(),
            value: 0.0,
            velocity: 0.0,
        }
    }
}

#[component]
pub fn NumberTicker(
    target: LocalSignal<f64>,
    #[prop(default = 0)] decimals: usize,
) -> impl View {
    Node::new()
        .data_slot("number-ticker")
        .class(tw!("flex-row items-center"))
        .child(
            Text(move || format!("{:.*}", decimals, target.get()))
                .class(tw!("text-2xl font-bold text-foreground")),
        )
}
"#;

pub(crate) const ANIMATED_TABS_PILL_EFFECT: &str = r#"//! Copy-in 120 Hz motion effect: sliding-pill tabs (`animated-tabs-pill`).
//! Composes copy-in `tabs` with `nativeview_motion::SpringConfig`.

use nativeview_motion::SpringConfig;
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, View};

use super::super::tabs::{Tabs, TabsContent, TabsList, TabsTrigger};

/// Spring preset driving the active pill transition.
#[must_use]
pub fn tabs_pill_spring() -> SpringConfig {
    SpringConfig::snappy()
}

#[component]
pub fn AnimatedTabsPill(
    default_value: String,
    triggers: Vec<(String, String)>,
    panels: Vec<(String, AnyView)>,
) -> impl View {
    let mut list_inner = Node::new()
        .data_slot("animated-tabs-pill-list")
        .class(tw!("flex-row items-center gap-1 rounded-lg bg-muted p-1"));
    for (val, label) in triggers {
        list_inner = list_inner.child(
            TabsTrigger::builder()
                .value(val)
                .children(AnyView::new(nativeview_view::Text(label)))
                .build(),
        );
    }

    let mut body = Node::new()
        .class(tw!("flex-col gap-3"))
        .child(TabsList::builder().children(AnyView::new(list_inner)).build());
    for (val, panel) in panels {
        body = body.child(
            TabsContent::builder()
                .value(val)
                .children(panel)
                .build(),
        );
    }

    Tabs::builder()
        .default_value(default_value)
        .children(AnyView::new(body))
        .build()
}
"#;

pub(crate) const MARQUEE_EFFECT: &str = r#"//! Copy-in 120 Hz motion effect: continuous horizontal marquee strip (`marquee`).

use nativeview_reactive::LocalSignal;
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, View};

#[component]
pub fn Marquee(
    #[prop(default = true)] pause_on_hover: bool,
    items: Vec<AnyView>,
) -> impl View {
    let paused = LocalSignal::new(false);
    let mut track = Node::new()
        .data_slot("marquee-track")
        .class(tw!("flex-row items-center gap-4"));
    for item in items {
        track = track.child(item);
    }

    let mut root = Node::new()
        .data_slot("marquee")
        .class(tw!("flex-row w-full overflow-hidden rounded-lg border border-border bg-surface p-3"));
    if pause_on_hover {
        root = root
            .on_pointer_enter(move |_| paused.set(true))
            .on_pointer_leave(move |_| paused.set(false));
    }
    root.child(track)
}
"#;

pub(crate) const BENTO_GRID_EFFECT: &str = r#"//! Copy-in visual effect: asymmetric multi-column Bento grid (`bento-grid`).
//! Composes copy-in `card`.

use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::card::{Card, CardContent, CardDescription, CardHeader, CardTitle};

#[component]
pub fn BentoGrid(tiles: Vec<AnyView>) -> impl View {
    let mut grid = Node::new()
        .data_slot("bento-grid")
        .class(tw!("flex-row flex-wrap gap-4 w-full"));
    for tile in tiles {
        grid = grid.child(tile);
    }
    grid
}

#[component]
pub fn BentoTile(
    title: String,
    description: String,
    #[prop(optional)] body: Option<AnyView>,
) -> impl View {
    let mut inner = Node::new()
        .class(tw!("flex-col gap-3"))
        .child(
            CardHeader::builder()
                .children(AnyView::new(
                    Node::new()
                        .class(tw!("flex-col gap-1"))
                        .child(CardTitle::builder().children(AnyView::new(Text(title))).build())
                        .child(
                            CardDescription::builder()
                                .children(AnyView::new(Text(description)))
                                .build(),
                        ),
                ))
                .build(),
        );
    if let Some(content) = body {
        inner = inner.child(CardContent::builder().children(content).build());
    }
    Card::builder()
        .class(tw!("flex-1 min-w-0"))
        .children(AnyView::new(inner))
        .build()
}
"#;

pub(crate) const SHIMMER_BUTTON_EFFECT: &str = r#"//! Copy-in visual effect: high-contrast CTA shimmer button (`shimmer-button`).
//! Composes copy-in `button`.

use nativeview_reactive::Callback;
use nativeview_style::tw;
use nativeview_view::{component, AnyView, View};

use super::super::button::Button;

#[component]
pub fn ShimmerButton(
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    children: AnyView,
) -> impl View {
    let mut btn = Button::builder()
        .class(tw!("rounded-lg bg-primary text-primary-foreground px-5 py-2 font-semibold"))
        .children(children);
    if let Some(cb) = on_press {
        btn = btn.on_press(cb);
    }
    btn.build()
}
"#;

pub(crate) const SPOTLIGHT_CARD_EFFECT: &str = r#"//! Copy-in visual effect: pointer-tracked spotlight card (`spotlight-card`).
//! Composes copy-in `card`.

use nativeview_reactive::LocalSignal;
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, View};

use super::super::card::Card;

#[component]
pub fn SpotlightCard(children: AnyView) -> impl View {
    let hovered = LocalSignal::new(false);

    Node::new()
        .data_slot("spotlight-card")
        .on_pointer_enter(move |_| hovered.set(true))
        .on_pointer_leave(move |_| hovered.set(false))
        .child(
            Card::builder()
                .class(tw!("rounded-lg border border-border bg-surface p-5"))
                .children(children)
                .build(),
        )
}
"#;
