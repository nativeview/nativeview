//! Compiled source for the code blocks on `docs/content/guides/styling.mdx`.

use nativeview_reactive::LocalSignal;
use nativeview_style::{EdgeStripeSide, SemanticColor, TypedStyle, tw};
use nativeview_ui::prelude::{AttributedText, Button, Spinner, SpinnerSize};
use nativeview_view::{AnyView, Node, Text, View, component, scroll_to, table_effect, view};

// region: fading_edges
#[component]
pub fn TopicStrip() -> impl View {
    let mut row = Node::new().class(tw!(
        "flex-row gap-2 overflow-x-auto scrollbar-none fading-edge-5 scroll-px-5 md:fading-edge-6"
    ));
    for label in ["Overview", "Deployments", "Analytics", "Domains", "Webhooks", "Billing"] {
        row = row.child(
            Node::new()
                .class(tw!("shrink-0 whitespace-nowrap rounded-full border border-border px-3 py-1 text-sm"))
                .child(Text(label)),
        );
    }
    row
}
// endregion: fading_edges

// region: scroll_to
#[component]
pub fn Notes(notes: Vec<String>) -> impl View {
    let taps = LocalSignal::new(0u32);
    let list = Node::new().class(tw!("flex-col gap-2 h-64 overflow-y-auto")).with(table_effect(
        move || taps.get(),
        |tx, node, &taps: &u32| {
            if taps > 0 {
                scroll_to(tx, node, None, Some(0.0));
            }
        },
    ));
    let list = notes.into_iter().fold(list, |list, note| list.child(Text(note)));
    let to_the_start = Button::builder()
        .on_press(move |()| taps.with_mut(|taps| *taps += 1))
        .children(AnyView::new(Text("Back to the start")))
        .build();
    Node::new().class(tw!("flex-col gap-3")).child(list).child(to_the_start)
}
// endregion: scroll_to

// region: flat_rounded_borders
#[component]
pub fn DeploymentNotices() -> impl View {
    view! {
        Node(class: "flex-col gap-3") {
            Node(class: "border-s-4 border-s-primary rounded-xl flex-col gap-1 px-4 py-3 bg-surface") {
                Text("Production deploy", class: "text-sm font-semibold text-foreground")
                Text("Release 2.18 is live in Frankfurt", class: "text-xs text-muted-foreground")
            }

            Node(class: "border-y-4 border-primary rounded-xl flex-col gap-1 px-4 py-3 bg-surface") {
                Text("Scheduled maintenance", class: "text-sm font-semibold text-foreground")
                Text("Sign-in is paused at 03:00 UTC", class: "text-xs text-muted-foreground")
            }

            // This border bends around the corners.
            Node(class: "border-s-4 border-s-primary border-follow-curve rounded-xl flex-col gap-1 px-4 py-3 bg-surface") {
                Text("Preview ready", class: "text-sm font-semibold text-foreground")
                Text("Open the link to try the new checkout", class: "text-xs text-muted-foreground")
            }
        }
    }
}
// endregion: flat_rounded_borders

// region: edge_stripes
#[component]
pub fn InvoiceNotices(overdue: LocalSignal<bool>) -> impl View {
    view! {
        Node(class: "flex-col gap-3") {
            Node(class: "border border-border stripe-s-4 stripe-destructive rounded-xl flex-col gap-1 ps-5 pe-4 py-3 bg-surface") {
                Text("Payment failed", class: "text-sm font-semibold text-foreground")
                Text("Update your card by May 4", class: "text-xs text-muted-foreground")
            }

            // The same stripe from a builder, only while the invoice is overdue.
            Node(
                class: "border border-border rounded-xl flex-col gap-1 ps-5 pe-4 py-3 bg-surface",
                style: move || {
                    if overdue.get() {
                        TypedStyle::new().accent_edge_semantic(EdgeStripeSide::Start, 4.0, SemanticColor::Primary)
                    } else {
                        TypedStyle::new().stripe_none()
                    }
                },
            ) {
                Text("Invoice 1042", class: "text-sm font-semibold text-foreground")
                Text("Due on April 27", class: "text-xs text-muted-foreground")
            }
        }
    }
}
// endregion: edge_stripes

// region: underlines
#[component]
pub fn TravelNotes() -> impl View {
    view! {
        AttributedText {
            Text("Before you travel, read ")
            Text(
                "the packing list",
                class: "underline decoration-2 underline-offset-4 decoration-primary/40 hover:decoration-primary",
            )
            Text(" and ")
            Text("bring cash", class: "line-through decoration-destructive decoration-2")
            Text(" a bank card.")
        }
    }
}
// endregion: underlines

// region: rounded_borders
#[component]
pub fn WorkspaceNotices() -> impl View {
    view! {
        Node(class: "grid grid-cols-1 sm:grid-cols-2 gap-3") {
            Node(class: "border-s-4 border-s-primary rounded-xl flex-col gap-1 px-4 py-3 bg-surface") {
                Text("Production deploy", class: "text-sm font-semibold text-foreground")
                Text("Release 2.18 is live in Frankfurt", class: "text-xs text-muted-foreground")
            }
            Node(class: "border-y-4 border-primary rounded-xl flex-col gap-1 px-4 py-3 bg-surface") {
                Text("Scheduled maintenance", class: "text-sm font-semibold text-foreground")
                Text("Sign-in is paused at 03:00 UTC", class: "text-xs text-muted-foreground")
            }
            Node(class: "border border-border stripe-s-4 stripe-primary rounded-xl flex-col gap-1 ps-5 pe-4 py-3 bg-surface") {
                Text("Invoice overdue", class: "text-sm font-semibold text-foreground")
                Text("Update your card by May 4", class: "text-xs text-muted-foreground")
            }
            Node(class: "border border-border rounded-xl flex-row items-center gap-3 px-4 py-3 bg-surface") {
                Spinner(size: SpinnerSize::Md, label: "Syncing workspace")
                Node(class: "flex-col gap-1") {
                    Text("Syncing workspace", class: "text-sm font-semibold text-foreground")
                    Text("Checking 14 files", class: "text-xs text-muted-foreground")
                }
            }
        }
    }
}
// endregion: rounded_borders
