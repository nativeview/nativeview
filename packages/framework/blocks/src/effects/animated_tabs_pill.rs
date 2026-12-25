//! Copy-in 120 Hz motion effect: sliding-pill tabs (`animated-tabs-pill`).
//! Composes `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel}` with `nativeview_motion::SpringSpec`.

use nativeview_abi::Dimension;
use nativeview_motion::SpringSpec;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{tw, SemanticColor, TypedStyle};
use nativeview_tables::tables::PointerEvents;
use nativeview_ui::{TabList, TabPanel, TabTrigger, TabsRoot};
use nativeview_view::{component, AnyView, ChildrenFn, Node, Text, View};

/// Spring preset driving the active pill transition.
#[must_use]
pub const fn tabs_pill_spring() -> SpringSpec {
    SpringSpec::snappy()
}

/// Sliding-pill tab bar built directly on [`TabsRoot`], [`TabList`], [`TabTrigger`], and
/// [`TabPanel`].
#[component]
pub fn AnimatedTabsPill(
    default_value: String,
    triggers: Vec<(String, String)>,
    panels: Vec<(String, ChildrenFn)>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
) -> impl View {
    let active = LocalSignal::new(default_value.clone());
    let trigger_values: Vec<String> = triggers.iter().map(|(v, _)| v.clone()).collect();
    let count = trigger_values.len().max(1);
    let slot_pct = 100.0 / (count as f32);
    let pill_spring = tabs_pill_spring();

    let pill = Node::new()
        .data_slot("animated-tabs-pill-indicator")
        .style(move || {
            let cur = active.get();
            let idx = trigger_values.iter().position(|v| *v == cur).unwrap_or(0);
            let left_pct = (idx as f32) * slot_pct;
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left(Dimension::Percent(left_pct))
                .width_pct(slot_pct)
                .radius(6.0)
                .bg_semantic(SemanticColor::Background)
                .pointer_events(PointerEvents::None)
                .transition_all()
                .duration_ms((pill_spring.settle_duration_s() * 1000.0).round() as u32)
                .spring_snappy()
        });

    let mut track = Node::new()
        .data_slot("animated-tabs-pill-track")
        .class(tw!("relative flex-row items-center w-full"))
        .child(pill);
    for (val, label) in triggers {
        track = track.child(
            TabTrigger::builder()
                .value(val)
                .class(tw!("relative z-10 flex-1 items-center justify-center rounded-sm px-3 py-1.5 text-sm font-medium selected:bg-transparent selected:shadow-none"))
                .children(AnyView::new(Text(label)))
                .build(),
        );
    }

    let list_inner = Node::new()
        .data_slot("animated-tabs-pill-list")
        .class(tw!("flex-row items-center w-full rounded-lg bg-muted p-1"))
        .child(track);

    let mut body = Node::new()
        .class(tw!("flex-col gap-3 w-full"))
        .child(
            TabList::builder()
                .class(tw!("w-full p-0 bg-transparent"))
                .children(AnyView::new(list_inner))
                .build(),
        );
    for (val, panel) in panels {
        body = body.child(TabPanel::builder().value(val).children(panel).build());
    }

    TabsRoot::builder()
        .value(move || Some(active.get()))
        .default_value(default_value)
        .on_change(Callback::new(move |next: String| {
            active.set(next.clone());
            if let Some(cb) = on_value_change {
                let _ = cb.try_call(next);
            }
        }))
        .children(AnyView::new(body))
        .build()
}
