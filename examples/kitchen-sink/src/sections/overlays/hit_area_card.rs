//! Hit area card: two identical 16px close buttons, one grown by `hit-outset-3` (12px on every
//! side) without moving anything, an optional outline that shows the grown area, and a small
//! info icon whose hover card stays open while the pointer crosses the gap to it.

use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_ui::{HoverCard, Pressable, Switch, use_theme};
use nativeview_view::{component, AnyView, ChildrenFn, Node, Prop, Show, Text, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

/// The outset of the enlarged button, matching its `hit-outset-3` class.
const OUTSET_PX: f32 = 12.0;

fn glyph_box() -> TypedStyle {
    let edge = 16.0 * use_theme().text_scale;
    TypedStyle::new().width_px(edge).height_px(edge).line_height_ratio(1.0)
}

/// A 16px close glyph button counting its presses into `count`.
fn tiny_button(test_id: &'static str, label: &'static str, extra: StyleSpec, count: LocalSignal<u32>) -> impl View {
    Pressable::builder()
        .test_id(test_id)
        .accessibility_label(label)
        .class(tw!("items-center justify-center rounded-sm bg-muted text-foreground text-xs").merge(extra))
        .nv_style(|| Some(glyph_box()))
        .on_press(move |()| count.set(count.get() + 1))
        .children(AnyView::new(Text("×")))
        .build()
}

/// `button` with its press count, and (for the enlarged one) the dashed ring of its hit area.
fn sample(
    caption: &'static str,
    count_id: &'static str,
    count: LocalSignal<u32>,
    button: impl View + 'static,
    ring: Option<LocalSignal<bool>>,
) -> impl View {
    let ring_view = ring.map(|show| {
        Show::new(move || show.get(), move || {
            Node::new()
                .test_id("ks-hit-ring")
                .class(tw!("absolute border-2 border-accent rounded-sm pointer-events-none"))
                .style(
                    TypedStyle::new()
                        .inset_top_px(-OUTSET_PX)
                        .inset_right_px(-OUTSET_PX)
                        .inset_bottom_px(-OUTSET_PX)
                        .inset_left_px(-OUTSET_PX),
                )
        })
    });
    Node::new().class(tw!("flex-col items-center gap-3 p-4 rounded-md border border-border")).child((
        Node::new().class(tw!("relative")).child((button, ring_view)),
        Text(caption).class(tw!("text-xs text-muted-foreground")),
        Text(move || format!("Presses: {}", count.get())).test_id(count_id).class(tw!("text-xs text-foreground")),
    ))
}

#[component]
pub fn HitAreaCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let plain = LocalSignal::new(0u32);
    let grown = LocalSignal::new(0u32);
    let card_presses = LocalSignal::new(0u32);
    let show_rings = LocalSignal::new(false);
    DemoStage::builder()
        .test_id("ks-hit-area-card")
        .title(move || Some(copy("Hit Area & Reachable Hover Card", pseudo.get())))
        .description(
            "Both buttons are 16×16 at standard text size. The right one has `hit-outset-3`: presses up to 12px outside it \
             still count, and the layout does not move. A neighbour's own box always wins over the \
             grown area.",
        )
        .children(AnyView::new((
            Node::new().class(tw!("flex-row flex-wrap items-start gap-4")).child((
                sample(
                    "No outset",
                    "ks-hit-plain-count",
                    plain,
                    tiny_button("ks-hit-plain", "Close (no outset)", StyleSpec::default(), plain),
                    None,
                ),
                sample(
                    "hit-outset-3",
                    "ks-hit-outset-count",
                    grown,
                    tiny_button("ks-hit-outset", "Close (12px hit outset)", tw!("hit-outset-3"), grown),
                    Some(show_rings),
                ),
                Node::new().class(tw!("flex-col items-start gap-2 p-4 rounded-md border border-border")).child((
                    Text("Hover the ⓘ, then move to the card").class(tw!("text-xs text-muted-foreground")),
                    HoverCard::builder()
                        .test_id("ks-hit-hover-card")
                        .trigger(AnyView::new(
                            Node::new()
                                .class(tw!("items-center justify-center rounded-full text-xs text-foreground hit-outset-2"))
                                .style(glyph_box)
                                .child(Text("ⓘ")),
                        ))
                        .children(ChildrenFn::new(move || {
                            AnyView::new(Node::new().class(tw!("flex-col gap-2 text-sm")).child((
                                Text("The card stays open while the pointer crosses the gap."),
                                Pressable::builder()
                                    .test_id("ks-hit-card-action")
                                    .class(tw!("px-3 py-1 rounded-md border border-border bg-surface text-sm text-foreground"))
                                    .on_press(move |()| card_presses.set(card_presses.get() + 1))
                                    .children(AnyView::new(Text("Action inside the card")))
                                    .build(),
                                Text(move || format!("Card presses: {}", card_presses.get()))
                                    .test_id("ks-hit-card-count")
                                    .class(tw!("text-xs text-muted-foreground")),
                            )))
                        }))
                        .build(),
                )),
            )),
            Node::new().class(tw!("flex-row items-center gap-2")).child((
                Switch::builder()
                    .test_id("ks-hit-rings")
                    .checked(move || show_rings.get())
                    .on_change(move |on: bool| show_rings.set(on))
                    .build(),
                Text("Show the grown hit area").class(tw!("text-sm text-foreground")),
            )),
        )))
        .build()
}
