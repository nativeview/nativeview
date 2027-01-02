//! Pillar 1 & 2 showcase: compound selectors (`md:hover:*`, `@md/card:hover:*`), named
//! `group/row` + `peer/chk`, dynamic `.data_attr("state", ...)` + `data-[state=open]:*`,
//! bounded `has-[:checked]:*`, state-driven layout/font/color folding, conditional motion,
//! and zero-alloc `.rodata` `ConstPackedStyle` `tw!` switching.

use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AriaProps, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

/// `.rodata` `ConstPackedStyle` variant A (compact neutral pill).
const PILL_COMPACT: StyleSpec =
    tw!("flex-row items-center gap-2 px-3 py-1.5 rounded-md bg-subtle border border-border text-foreground");

/// `.rodata` `ConstPackedStyle` variant B (prominent primary pill).
const PILL_PROMINENT: StyleSpec =
    tw!("flex-row items-center gap-2 px-5 py-2.5 rounded-xl bg-primary border-2 border-ring text-primary-foreground");

#[component]
pub fn SelectorsMotionCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let peer_checked = LocalSignal::new(false);
    let data_open = LocalSignal::new(false);
    let prominent_pill = LocalSignal::new(false);

    view! {
        DemoStage(
            test_id: "ks-style-v2-selectors",
            title: move || Some(copy("1. Compound Selectors & Motion Variants", pseudo.get())),
            description: move || Some(copy(
                "Named group/row & peer/chk, @md/card:hover, dynamic data-[state=open], bounded has-[:checked], state-folded layout/font/color, conditional motion, and .rodata ConstPacked tw! switching.",
                pseudo.get(),
            )),
        ) {
            // @container/card host proving `@md/card:hover:*` + `md:hover:*` + `group/row`
            Node(
                test_id: "ks-style-v2-container-card",
                class: "@container/card w-full flex-col gap-3",
            ) {
                // Row 1: Named `group/row` + compound `@md/card:hover:*` + `md:hover:*` + state-folded layout/font/color + conditional motion
                Node(
                    test_id: "ks-style-v2-group-row",
                    with: nativeview_view::modifier::focusable(),
                    class: "group/row w-full flex-row flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 rounded-lg bg-surface border border-border cursor-pointer hover:bg-subtle md:hover:bg-primary/80 @md/card:hover:border-primary hover:px-6 hover:transition-all duration-300 motion-reduce:transition-none",
                ) {
                    Node(class: "flex-col gap-0.5 min-w-0") {
                        Text(
                            "Hover row: @md/card:hover + group/row + hover:px-6 + hover:font-mono",
                            class: "text-sm font-semibold text-foreground group-hover/row:text-primary-foreground hover:font-mono",
                        )
                        Text(
                            "Conditional motion: hover:transition-all duration-300 motion-reduce:transition-none",
                            class: "text-xs text-muted-foreground group-hover/row:text-primary-foreground",
                        )
                    }
                    Node(
                        class: "px-2 py-0.5 rounded-md bg-subtle border border-border group-hover/row:bg-surface group-hover/row:border-primary",
                    ) {
                        Text(
                            "group-hover/row",
                            class: "text-xs font-medium text-muted-foreground group-hover/row:text-primary",
                        )
                    }
                }

                // Row 2: Named `peer/chk` + `peer-checked/chk:*` + ancestor bounded `has-[:checked]:*`
                Node(
                    test_id: "ks-style-v2-has-checked-box",
                    class: "w-full flex-row flex-wrap items-center justify-between gap-3 p-3 rounded-lg bg-surface border-2 border-border has-[:checked]:border-primary has-[:checked]:bg-primary/10 transition-colors duration-200",
                ) {
                    Node(class: "flex-row flex-wrap items-center gap-3") {
                        Node(
                            test_id: "ks-style-v2-peer-chk",
                            with: nativeview_view::modifier::focusable(),
                            aria: AriaProps::new()
                                .role(AriaRole::Checkbox)
                                .label("Toggle named peer/chk")
                                .checked(move || {
                                    Some(if peer_checked.get() {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }),
                            class: "peer/chk flex-row items-center gap-2 px-3 py-1.5 rounded-md bg-subtle border border-border text-foreground cursor-pointer checked:bg-primary checked:border-primary checked:text-primary-foreground transition-colors duration-150",
                            on_press: move |_| peer_checked.set(!peer_checked.peek()),
                        ) {
                            Text(
                                move || if peer_checked.get() { "[x] peer/chk Checked" } else { "[ ] Check peer/chk" },
                                class: "text-xs font-semibold",
                            )
                        }
                        Node(
                            test_id: "ks-style-v2-peer-target",
                            class: "px-2.5 py-1 rounded-md bg-subtle border border-border text-muted-foreground peer-checked/chk:bg-primary peer-checked/chk:border-primary peer-checked/chk:text-primary-foreground transition-colors duration-150",
                        ) {
                            Text(
                                "peer-checked/chk target",
                                class: "text-xs font-medium",
                            )
                        }
                    }
                    Badge(
                        test_id: "ks-style-v2-has-status",
                        label: move || {
                            if peer_checked.get() {
                                "has-[:checked] active"
                            } else {
                                "has-[:checked] idle"
                            }
                        },
                        variant: move || {
                            if peer_checked.get() {
                                BadgeVariant::Accent
                            } else {
                                BadgeVariant::Neutral
                            }
                        },
                    )
                }

                // Row 3: Dynamic `.data_attr("state", ...)` + `data-[state=open]:*` + `.rodata` ConstPacked toggle
                Node(class: "w-full flex-row flex-wrap items-center justify-between gap-3") {
                    Node(
                        test_id: "ks-style-v2-data-attr-node",
                        with: nativeview_view::modifier::focusable(),
                        class: "flex-row items-center gap-2.5 px-3 py-2 rounded-lg bg-surface border border-border cursor-pointer data-[state=open]:border-2 data-[state=open]:border-primary data-[state=open]:bg-accent transition-colors duration-150",
                        style: move || {
                            TypedStyle::new().data_attr(
                                "state",
                                if data_open.get() { "open" } else { "closed" },
                            )
                        },
                        on_press: move |_| data_open.set(!data_open.peek()),
                    ) {
                        Text(
                            move || {
                                if data_open.get() {
                                    "data-[state=open] (click to close)"
                                } else {
                                    "data-[state=closed] (click to open)"
                                }
                            },
                            class: "text-xs font-semibold text-foreground",
                        )
                    }

                    Node(class: "flex-row flex-wrap items-center gap-2") {
                        Button(
                            test_id: "ks-style-v2-const-toggle",
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            on_press: move |()| prominent_pill.set(!prominent_pill.peek()),
                        ) {
                            Text("Swap ConstPacked tw!")
                        }
                        Node(
                            test_id: "ks-style-v2-const-target",
                            class: move || {
                                if prominent_pill.get() {
                                    PILL_PROMINENT
                                } else {
                                    PILL_COMPACT
                                }
                            },
                        ) {
                            Text(
                                move || {
                                    if prominent_pill.get() {
                                        "ConstPacked: Prominent"
                                    } else {
                                        "ConstPacked: Compact"
                                    }
                                },
                                class: "text-xs font-semibold",
                            )
                        }
                    }
                }
            }
        }
    }
}
