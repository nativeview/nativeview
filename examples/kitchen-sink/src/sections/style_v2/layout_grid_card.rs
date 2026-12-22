//! Pillar 4 showcase: Layout expressions (`calc()`, `clamp()`, viewport/intrinsic units),
//! responsive `grid-cols-[repeat(auto-fit,minmax(120px,1fr))]` tiles, and CSS Grid Level 2
//! 3-column `grid-rows-subgrid` row alignment across uneven card content.

use nativeview_ui::{Badge, BadgeVariant};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

#[component]
pub fn LayoutGridCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();

    view! {
        DemoStage(
            test_id: "ks-style-v2-layout-grid",
            title: move || Some(copy("3. Layout Expressions (calc) & Grid subgrid", pseudo.get())),
            description: move || Some(copy(
                "w-[calc(100%-24px)], intrinsic min/max/fit sizing, auto-fit minmax() tiles, and 3-column grid-rows-subgrid cards aligning uneven titles, bodies, and footers.",
                pseudo.get(),
            )),
        ) {
            // 1. calc() bar + intrinsic width chips
            Node(class: "w-full flex-col gap-2") {
                Node(
                    test_id: "ks-style-v2-calc-bar",
                    class: "w-[calc(100%-24px)] min-h-[clamp(32px,4vh,44px)] flex-row flex-wrap items-center justify-between gap-x-2 gap-y-0.5 px-3 py-1.5 rounded-md bg-primary/15 border border-primary",
                ) {
                    Text(
                        "w-[calc(100%-24px)] · min-h-[clamp(32px,4vh,44px)]",
                        class: "text-xs font-mono font-semibold text-foreground",
                    )
                    Text("24px inset", class: "text-xs text-muted-foreground")
                }

                Node(
                    test_id: "ks-style-v2-intrinsic-row",
                    class: "w-full flex-row flex-wrap items-center gap-2",
                ) {
                    Node(class: "min-w-min px-2.5 py-1 rounded-md bg-surface border border-border") {
                        Text("min-w-min", class: "text-xs font-mono text-foreground")
                    }
                    Node(class: "max-w-max px-2.5 py-1 rounded-md bg-surface border border-border") {
                        Text("max-w-max intrinsic chip", class: "text-xs font-mono text-foreground")
                    }
                    Node(class: "w-fit px-2.5 py-1 rounded-md bg-surface border border-border") {
                        Text("w-fit content width", class: "text-xs font-mono text-foreground")
                    }
                }
            }

            // 2. Auto-fit minmax(120px, 1fr) responsive tile grid
            Node(class: "w-full flex-col gap-1.5") {
                Text(
                    "grid-cols-[repeat(auto-fit,minmax(120px,1fr))]",
                    class: "text-xs font-mono font-semibold text-muted-foreground",
                )
                Node(
                    test_id: "ks-style-v2-autofit-grid",
                    class: "w-full grid grid-cols-[repeat(auto-fit,minmax(120px,1fr))] gap-2.5",
                ) {
                    for idx in [1u8, 2, 3, 4] {
                        Node(
                            class: "flex-col gap-0.5 p-2.5 rounded-lg bg-surface border border-border",
                        ) {
                            Text(format!("Tile {idx}"), class: "text-xs font-semibold text-foreground")
                            Text("minmax(120px, 1fr)", class: "text-xs text-muted-foreground")
                        }
                    }
                }
            }

            // 3. 3-column `grid-rows-subgrid` card row with intentionally uneven header/body lengths
            Node(class: "w-full flex-col gap-1.5") {
                Text(
                    "3-Column grid-rows-subgrid (uneven titles & descriptions align across rows)",
                    class: "text-xs font-mono font-semibold text-muted-foreground",
                )
                Node(
                    test_id: "ks-style-v2-subgrid-row",
                    class: "w-full grid grid-cols-3 gap-3",
                ) {
                    // Card A: 1-line title, short 1-line body
                    Node(
                        test_id: "ks-style-v2-subgrid-card-a",
                        class: "row-span-3 grid grid-rows-subgrid gap-2 p-3 rounded-lg bg-surface border border-border",
                    ) {
                        Text("Compact Plan", class: "text-sm font-semibold text-foreground")
                        Text(
                            "Single-line summary.",
                            class: "text-xs text-muted-foreground",
                        )
                        Node(class: "pt-2 border-t border-border flex-row items-center justify-between") {
                            Badge(label: "Row 3 Aligned", variant: BadgeVariant::Neutral)
                        }
                    }

                    // Card B: 2-line wrapped title, longer 3-line body
                    Node(
                        test_id: "ks-style-v2-subgrid-card-b",
                        class: "row-span-3 grid grid-rows-subgrid gap-2 p-3 rounded-lg bg-surface border border-primary",
                    ) {
                        Text(
                            "Enterprise Multi-Region Workspace Plan",
                            class: "text-sm font-semibold text-foreground",
                        )
                        Text(
                            "Intentionally longer multi-line description so the shared subgrid row 2 stretches every card's body track to match this tallest cell automatically.",
                            class: "text-xs text-muted-foreground",
                        )
                        Node(class: "pt-2 border-t border-border flex-row items-center justify-between") {
                            Badge(label: "Row 3 Aligned", variant: BadgeVariant::Accent)
                        }
                    }

                    // Card C: 1-line title, medium 2-line body
                    Node(
                        test_id: "ks-style-v2-subgrid-card-c",
                        class: "row-span-3 grid grid-rows-subgrid gap-2 p-3 rounded-lg bg-surface border border-border",
                    ) {
                        Text("Team Plan", class: "text-sm font-semibold text-foreground")
                        Text(
                            "Two-line description with shared seats and audit exports.",
                            class: "text-xs text-muted-foreground",
                        )
                        Node(class: "pt-2 border-t border-border flex-row items-center justify-between") {
                            Badge(label: "Row 3 Aligned", variant: BadgeVariant::Success)
                        }
                    }
                }
            }
        }
    }
}
