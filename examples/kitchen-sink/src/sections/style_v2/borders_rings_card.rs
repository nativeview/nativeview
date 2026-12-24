//! Pillar 5a showcase (S7): Composable corners (`rounded-t-2xl hover:corner-scoop`,
//! `corner-squircle`, logical `rounded-s-xl`), per-side borders & styles, decoupled rings +
//! outlines (`ring-*` + `outline-*` + `ring-inset`), and `divide-y-2 divide-dashed` with dynamic
//! first-item hide proving `NOT_FIRST_CHILD` updates.

use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, StyleSpec};
use nativeview_ui::{Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

const DIVIDE_ITEM_HIDDEN: StyleSpec = tw!("hidden");
const DIVIDE_ITEM_VISIBLE: StyleSpec = tw!("px-3 py-2");

#[component]
pub fn BordersRingsCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let hide_first = LocalSignal::new(false);

    view! {
        DemoStage(
            test_id: "ks-style-v2-borders-rings",
            title: move || Some(copy("4. Composable Corners, Per-Side Borders, Rings & divide-*", pseudo.get())),
            description: move || Some(copy(
                "Scalar corner composition (rounded-* + corner-squircle/scoop), per-side widths/styles, decoupled ring + outline, and divide-y-2 with dynamic NOT_FIRST_CHILD updates.",
                pseudo.get(),
            )),
        ) {
            // 1. Composable corners row
            Node(class: "w-full flex-row flex-wrap items-center gap-3") {
                Node(
                    test_id: "ks-style-v2-corner-scoop",
                    class: "px-3.5 py-2.5 rounded-t-2xl hover:corner-scoop bg-surface border-2 border-primary cursor-pointer",
                ) {
                    Text(
                        "rounded-t-2xl hover:corner-scoop",
                        class: "text-xs font-mono font-semibold text-foreground",
                    )
                }
                Node(
                    test_id: "ks-style-v2-corner-squircle",
                    class: "px-3.5 py-2.5 rounded-2xl corner-squircle bg-surface border-2 border-border",
                ) {
                    Text(
                        "rounded-2xl corner-squircle",
                        class: "text-xs font-mono font-semibold text-foreground",
                    )
                }
                Node(
                    test_id: "ks-style-v2-corner-logical",
                    class: "px-3.5 py-2.5 rounded-s-xl bg-surface border-2 border-border",
                ) {
                    Text(
                        "rounded-s-xl (logical)",
                        class: "text-xs font-mono font-semibold text-foreground",
                    )
                }
            }

            // 2. Per-side borders + border styles
            Node(class: "w-full flex-row flex-wrap items-center gap-3") {
                Node(
                    test_id: "ks-style-v2-per-side-border",
                    class: "px-3.5 py-2 rounded-md bg-surface border-t-4 border-r-2 border-b-4 border-l-2 border-t-primary border-r-border border-b-primary border-l-muted-foreground",
                ) {
                    Text(
                        "border-t-4 border-r-2 border-b-4 border-l-2",
                        class: "text-xs font-mono text-foreground",
                    )
                }
                Node(class: "px-3 py-1.5 rounded-md bg-surface border-2 border-solid border-border") {
                    Text("solid", class: "text-xs font-mono text-foreground")
                }
                Node(class: "px-3 py-1.5 rounded-md bg-surface border-2 border-dashed border-primary") {
                    Text("dashed", class: "text-xs font-mono text-foreground")
                }
                Node(class: "px-3 py-1.5 rounded-md bg-surface border-2 border-dotted border-primary") {
                    Text("dotted", class: "text-xs font-mono text-foreground")
                }
                Node(class: "px-3 py-1.5 rounded-md bg-surface border-4 border-double border-primary") {
                    Text("double", class: "text-xs font-mono text-foreground")
                }
            }

            // 3. Decoupled rings & outlines
            Node(class: "w-full flex-row flex-wrap items-center gap-5 py-1.5") {
                Node(
                    test_id: "ks-style-v2-ring-outline",
                    class: "px-3.5 py-2 rounded-lg bg-surface border border-border ring-2 ring-offset-2 ring-primary outline-2 outline-dashed outline-muted-foreground outline-offset-4",
                ) {
                    Text(
                        "ring-2 ring-offset-2 + outline-2 outline-dashed",
                        class: "text-xs font-mono font-semibold text-foreground",
                    )
                }
                Node(
                    test_id: "ks-style-v2-ring-inset",
                    class: "px-3.5 py-2 rounded-lg bg-surface ring-2 ring-inset ring-primary",
                ) {
                    Text(
                        "ring-2 ring-inset ring-primary",
                        class: "text-xs font-mono font-semibold text-foreground",
                    )
                }
            }

            // 4. `divide-y-2 divide-dashed divide-border` with toggleable hidden first item
            Node(class: "w-full flex-col gap-2") {
                Node(class: "flex-row items-center justify-between gap-2") {
                    Text(
                        "divide-y-2 divide-dashed divide-border (NOT_FIRST_CHILD)",
                        class: "text-xs font-mono font-semibold text-muted-foreground",
                    )
                    Button(
                        test_id: "ks-style-v2-divide-toggle",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| hide_first.set(!hide_first.peek()),
                    ) {
                        Text(move || if hide_first.get() { "Show 1st Item" } else { "Hide 1st Item" })
                    }
                }
                Node(
                    test_id: "ks-style-v2-divide-list",
                    class: "w-full flex-col rounded-lg bg-surface border border-border divide-y-2 divide-dashed divide-border",
                ) {
                    Node(
                        test_id: "ks-style-v2-divide-item-1",
                        class: move || {
                            if hide_first.get() {
                                DIVIDE_ITEM_HIDDEN
                            } else {
                                DIVIDE_ITEM_VISIBLE
                            }
                        },
                    ) {
                        Text("Item 1 — toggle hidden to verify Item 2 drops its top divider", class: "text-xs text-foreground")
                    }
                    Node(class: "px-3 py-2") {
                        Text("Item 2 — becomes first visible child when Item 1 is hidden", class: "text-xs text-foreground")
                    }
                    Node(class: "px-3 py-2") {
                        Text("Item 3 — keeps dashed top divider", class: "text-xs text-foreground")
                    }
                }
            }
        }
    }
}
