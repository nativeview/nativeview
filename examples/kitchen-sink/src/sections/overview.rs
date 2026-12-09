//! Section 1: Overview & Primitives — interactive Counter widget, `Button` variants/sizes,
//! `:hover`/`:active`/`:focus-visible` + `CursorKind` showcase, `IconButton`, `Badge`, `Card`,
//! `Separator`, and `Row`/`Col`/`Stack`.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_tables::CursorKind;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col,
    IconButton, Orientation, ScaledRow, Separator, Stack,
};
use nativeview_view::{component, table_fn, view, View};

use crate::i18n_copy::copy;
use crate::sections::focus_shortcuts_card::FocusAndShortcutsCard;
use crate::sections::styling_card::StylingShowcaseCard;
use crate::sections::{
    responsive_two_col, responsive_two_col_cell, tv_focus_group, SectionHeader,
};
use crate::shell::AppHandle;

const CURSOR_DEMOS: [(&str, CursorKind); 6] = [
    ("Pointer", CursorKind::Pointer),
    ("Grab", CursorKind::Grab),
    ("Text", CursorKind::Text),
    ("ColResize", CursorKind::ColResize),
    ("NotAllowed", CursorKind::NotAllowed),
    ("Crosshair", CursorKind::Crosshair),
];

#[component]
pub fn OverviewSection(handle: AppHandle) -> impl View {
    let last_action = LocalSignal::new("Ready — click any control".to_owned());
    let loading_btn = LocalSignal::new(false);

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        Node(
            test_id: "section-overview",
            class: "w-full flex-col gap-4",
        ) {
            SectionHeader(
                title: move || copy("Overview & Primitives", pseudo()),
                subtitle: move || copy(
                    "Core nativeview-ui building blocks: fine-grained signals, Button/IconButton matrices, pseudo-states + CursorKind, ScopedTheme & StylePreset recipes, Badges, Cards, Separators, and Flex Stack/Row/Col.",
                    pseudo(),
                ),
                tag: "9 Primitives",
            )

            // Interactive Counter + Quick Telemetry Row
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-counter-card",
                        variant: CardVariant::Elevated,
                        class: "p-4 gap-3",
                    ) {
                        ScaledRow(
                            justify: "space-between",
                            align: "center",
                            stacked_align: FlexAlign::FlexStart,
                        ) {
                            Text(
                                move || copy("INTERACTIVE COUNTER", pseudo()),
                                class: "text-xs font-bold uppercase text-accent-foreground",
                            )
                            Badge(
                                label: "Persisted Snapshot",
                                variant: BadgeVariant::Success,
                            )
                        }
                        Text(
                            move || format!("Count: {}", handle.read_state().counter),
                            test_id: "ks-counter-value",
                            class: "text-3xl font-bold text-foreground",
                        )
                        Node(
                            with: tv_focus_group("ks-counter-shelf"),
                            class: "flex-row flex-wrap gap-2",
                        ) {
                            Button(
                                id: "ks-counter-inc",
                                test_id: "ks-counter-inc",
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Md,
                                on_press: move |()| {
                                    handle.update(|st| st.counter += 1);
                                    last_action.set("Incremented counter".to_owned());
                                },
                            ) {
                                Text(move || copy("Increment +", pseudo()))
                            }
                            Button(
                                test_id: "ks-counter-dec",
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Md,
                                on_press: move |()| {
                                    handle.update(|st| st.counter -= 1);
                                    last_action.set("Decremented counter".to_owned());
                                },
                            ) {
                                Text(move || copy("Decrement -", pseudo()))
                            }
                            Button(
                                test_id: "ks-counter-reset",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Md,
                                on_press: move |()| {
                                    handle.update(|st| st.counter = 0);
                                    last_action.set("Reset counter to 0".to_owned());
                                },
                            ) {
                                Text(move || copy("Reset", pseudo()))
                            }
                        }
                    }
                }

                // Interaction States (:hover / :active / :focus-visible / group-hover) & CursorKind
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-cursor-card",
                        variant: CardVariant::Outlined,
                        class: "p-4 gap-3",
                    ) {
                        Text(
                            move || copy("Pseudo-States & CursorKind", pseudo()),
                            class: "text-lg font-bold text-foreground",
                        )
                        Node(
                            test_id: "ks-hover-demo",
                            class: "group px-3.5 py-3 rounded-[10px] bg-subtle border border-border cursor-pointer hover:bg-primary hover:border-primary active:opacity-85 focus-visible:border-2 focus-visible:border-ring transition-all duration-150",
                            with: table_fn(|tx, node| {
                                tx.edit::<Interaction>(node).focusable(true);
                            }),
                            on_press: move |_| {
                                last_action.set("Activated interactive pseudo-state tile".to_owned());
                            },
                        ) {
                            Text(
                                move || copy(
                                    "Hover, press, or focus me (:hover / :active / :focus-visible)",
                                    pseudo(),
                                ),
                                class: "text-sm font-semibold text-foreground group-hover:text-primary-foreground",
                            )
                        }
                        Node(class: "flex-row flex-wrap gap-1.5") {
                            for demo in CURSOR_DEMOS key |&(l, _)| l {
                                CursorChip(
                                    label: demo.peek().0,
                                    cursor_kind: demo.peek().1,
                                )
                            }
                        }
                    }
                }
            }

            // ScopedTheme, StylePreset, RecipeTheme & Compile-Time Recipes Showcase
            StylingShowcaseCard(pseudo: pseudo)

            // Button Variants, Sizes, States & IconButton Matrix
            Card(
                test_id: "ks-buttons-card",
                variant: CardVariant::Outlined,
                class: "p-4 gap-3",
            ) {
                ScaledRow(justify: "space-between", align: "center") {
                    Text(
                        move || copy("Button & IconButton Matrix", pseudo()),
                        class: "text-lg font-bold text-foreground",
                    )
                    Text(
                        move || last_action.get(),
                        test_id: "ks-last-action",
                        class: "text-sm text-muted-foreground",
                    )
                }

                // All 5 ButtonVariants
                Node(
                    with: tv_focus_group("ks-buttons-shelf"),
                    class: "flex-row flex-wrap gap-2 items-center",
                ) {
                    Button(
                        test_id: "ks-btn-primary",
                        variant: ButtonVariant::Primary,
                        on_press: move |()| last_action.set("Pressed Primary".to_owned()),
                    ) {
                        Text(move || copy("Primary", pseudo()))
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| last_action.set("Pressed Secondary".to_owned()),
                    ) {
                        Text(move || copy("Secondary", pseudo()))
                    }
                    Button(
                        variant: ButtonVariant::Outline,
                        on_press: move |()| last_action.set("Pressed Outline".to_owned()),
                    ) {
                        Text(move || copy("Outline", pseudo()))
                    }
                    Button(
                        variant: ButtonVariant::Ghost,
                        on_press: move |()| last_action.set("Pressed Ghost".to_owned()),
                    ) {
                        Text(move || copy("Ghost", pseudo()))
                    }
                    Button(
                        variant: ButtonVariant::Destructive,
                        on_press: move |()| last_action.set("Pressed Destructive".to_owned()),
                    ) {
                        Text(move || copy("Destructive", pseudo()))
                    }
                    Button(
                        test_id: "ks-btn-disabled",
                        variant: ButtonVariant::Primary,
                        disabled: true,
                    ) {
                        Text(move || copy("Disabled", pseudo()))
                    }
                    Button(
                        test_id: "ks-loading-btn",
                        variant: ButtonVariant::Secondary,
                        loading: loading_btn,
                        on_press: move |()| {
                            let next = !loading_btn.peek();
                            loading_btn.set(next);
                            last_action.set(if next {
                                "Loading state ON".to_owned()
                            } else {
                                "Loading state OFF".to_owned()
                            });
                        },
                    ) {
                        Text(move || copy("Toggle Loading", pseudo()))
                    }
                }

                Separator()

                // Sizes + IconButtons
                Node(
                    with: tv_focus_group("ks-sizes-shelf"),
                    class: "flex-row flex-wrap gap-2.5 items-center",
                ) {
                    Button(
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| last_action.set("Size Sm".to_owned()),
                    ) {
                        Text("Small (Sm)")
                    }
                    Button(
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Md,
                        on_press: move |()| last_action.set("Size Md".to_owned()),
                    ) {
                        Text("Medium (Md)")
                    }
                    Button(
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Lg,
                        on_press: move |()| last_action.set("Size Lg".to_owned()),
                    ) {
                        Text("Large (Lg)")
                    }
                    Separator(orientation: Orientation::Vertical, margin: 4.0)
                    IconButton(
                        accessibility_label: "Add item",
                        icon: "+",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| last_action.set("IconButton +".to_owned()),
                    )
                    IconButton(
                        accessibility_label: "Refresh view",
                        icon: "↻",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Md,
                        on_press: move |()| last_action.set("IconButton ↻".to_owned()),
                    )
                    IconButton(
                        accessibility_label: "Delete item",
                        icon: "×",
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Md,
                        on_press: move |()| last_action.set("IconButton ×".to_owned()),
                    )
                    IconButton(
                        accessibility_label: "Settings",
                        icon: "⚙",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Lg,
                        on_press: move |()| last_action.set("IconButton ⚙".to_owned()),
                    )
                }
            }

            // Dynamic Type 100%–300% & Adaptive ScaledRow Showcase
            Card(
                test_id: "ks-dynamic-type-card",
                variant: CardVariant::Elevated,
                class: "p-4 gap-3",
            ) {
                ScaledRow(
                    justify: "space-between",
                    align: "center",
                    stacked_align: FlexAlign::FlexStart,
                ) {
                    Text(
                        move || copy("Dynamic Type & Adaptive Reflow", pseudo()),
                        class: "text-lg font-bold text-foreground",
                    )
                    Badge(
                        test_id: "ks-text-scale-readout",
                        label: move || {
                            let pct = (use_theme().text_scale * 100.0).round() as u32;
                            format!("Scale: {pct}%")
                        },
                        variant: move || {
                            if use_theme().text_scale >= 1.5 {
                                BadgeVariant::Warning
                            } else {
                                BadgeVariant::Accent
                            }
                        },
                    )
                }
                Node(class: "w-full flex-col gap-2.5 p-3 rounded-md bg-subtle border border-border") {
                    ScaledRow(test_id: "ks-scaled-row-demo") {
                        Text(
                            move || copy("Preferred Reading Scale", pseudo()),
                            test_id: "ks-scaled-row-label",
                            class: "text-sm font-semibold text-muted-foreground",
                        )
                        Text(
                            move || {
                                let theme = use_theme();
                                let scale = theme.text_scale;
                                let pct = (scale * 100.0).round() as u32;
                                let body_sz = theme.typography.body.size;
                                if scale >= 1.5 {
                                    format!("{pct}% · Body {body_sz:.0}px · Stacked (Column)")
                                } else {
                                    format!("{pct}% · Body {body_sz:.0}px · Inline (Row)")
                                }
                            },
                            test_id: "ks-scaled-row-value",
                            class: "text-base font-bold text-foreground",
                        )
                    }
                    Separator(margin: 0.0)
                    ScaledRow(
                        test_id: "ks-scaled-row-action",
                        stacked_align: FlexAlign::FlexStart,
                    ) {
                        Text(
                            move || copy(
                                "ScaledRow switches horizontal pairs to vertical columns at ≥ 150% so labels never clip or collide.",
                                pseudo(),
                            ),
                            class: "text-sm text-muted-foreground",
                        )
                        Badge(
                            label: move || {
                                if use_theme().text_scale >= 1.5 {
                                    "Column Mode"
                                } else {
                                    "Row Mode"
                                }
                            },
                            variant: BadgeVariant::Neutral,
                        )
                    }
                }
            }

            // Badges + Card Variants + Stack/Row/Col
            Card(
                test_id: "ks-badges-cards",
                variant: CardVariant::Subtle,
                class: "p-4 gap-3",
            ) {
                Text(
                    move || copy("Badges, Cards & Stack / Row / Col", pseudo()),
                    class: "text-lg font-bold text-foreground",
                )
                Node(class: "flex-row flex-wrap gap-2") {
                    Badge(label: "Neutral", variant: BadgeVariant::Neutral)
                    Badge(label: "Accent", variant: BadgeVariant::Accent)
                    Badge(label: "Success", variant: BadgeVariant::Success)
                    Badge(label: "Warning", variant: BadgeVariant::Warning)
                    Badge(label: "Danger", variant: BadgeVariant::Danger)
                }
                Separator()
                Node(style: move || responsive_two_col(use_theme().text_scale)) {
                    Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                        Card(variant: CardVariant::Elevated, class: "p-3 gap-1.5") {
                            Text("CardVariant::Elevated", class: "text-sm font-bold text-foreground")
                            Text("Elevated surface with theme-aware shadow.", class: "text-xs text-muted-foreground")
                        }
                    }
                    Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                        Card(variant: CardVariant::Outlined, class: "p-3 gap-1.5") {
                            Text("CardVariant::Outlined", class: "text-sm font-bold text-foreground")
                            Text("Crisp 1px semantic border container.", class: "text-xs text-muted-foreground")
                        }
                    }
                    Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                        Card(variant: CardVariant::Subtle, class: "p-3 gap-1.5") {
                            Text("CardVariant::Subtle", class: "text-sm font-bold text-foreground")
                            Text("Low-contrast recessed surface.", class: "text-xs text-muted-foreground")
                        }
                    }
                }
                Stack(direction: Orientation::Vertical, gap: 8.0) {
                    Col(gap: 6.0) {
                        Text(
                            "Row / Col / Stack Flex Primitives",
                            class: "text-sm font-semibold text-muted-foreground",
                        )
                        Node(class: "flex-row flex-wrap gap-2 w-full") {
                            for idx in [1u32, 2, 3] key |&i| i {
                                Node(class: "px-3 py-2 rounded-md bg-subtle border border-border") {
                                    Text(
                                        move || format!("Stack Item #{}", idx.get()),
                                        class: "text-sm text-foreground",
                                    )
                                }
                            }
                        }
                    }
                }
            }

            // Tier-1 Unmount Focus Recovery & Declarative Shortcut Registry showcase
            FocusAndShortcutsCard(pseudo: pseudo)
        }
    }
}

#[component]
fn CursorChip(label: &'static str, cursor_kind: CursorKind) -> impl View {
    view! {
        Node(
            class: "px-2.5 py-1.5 rounded-md bg-subtle border border-border",
            style: TypedStyle::new().cursor(cursor_kind),
        ) {
            Text(label, class: "text-xs text-muted-foreground")
        }
    }
}
