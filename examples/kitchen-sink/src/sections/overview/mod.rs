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

pub mod styling_card;
pub mod theme_studio_card;

use crate::i18n_copy::copy;
use crate::sections::focus_shortcuts_card::FocusAndShortcutsCard;
use crate::sections::lists_card::ListsCard;
use crate::sections::truncation_card::TruncationCard;
use crate::sections::typography_card::TypographyCard;
use crate::sections::{
    responsive_two_col, responsive_two_col_cell, tv_focus_group, DemoStage, SectionHeader,
};
use crate::shell::AppHandle;

use styling_card::StylingShowcaseCard;
use theme_studio_card::ThemeStudioCard;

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
                    "Core nativeview-ui building blocks: fine-grained signals, Button/IconButton matrices, pseudo-states + CursorKind, ScopedTheme & Skin recipes, Badges, Cards, Separators, and Flex Stack/Row/Col.",
                    pseudo(),
                ),
                tag: "9 Primitives",
            )

            // Interactive Counter + Pseudo-States Row
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-counter-card",
                        title: move || Some(copy("Interactive Counter", pseudo())),
                    ) {
                        ScaledRow(
                            justify: "space-between",
                            align: "center",
                            stacked_align: FlexAlign::FlexStart,
                        ) {
                            Text(
                                move || format!("Count: {}", handle.read_state().counter),
                                test_id: "ks-counter-value",
                                class: "text-3xl font-bold text-foreground",
                            )
                            Badge(
                                label: "Persisted Snapshot",
                                variant: BadgeVariant::Success,
                            )
                        }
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
                    DemoStage(
                        test_id: "ks-cursor-card",
                        title: move || Some(copy("Pseudo-States & CursorKind", pseudo())),
                    ) {
                        Node(
                            test_id: "ks-hover-demo",
                            class: "group px-3.5 py-3 rounded-[10px] bg-surface border border-border cursor-pointer hover:bg-primary hover:border-primary active:opacity-85 focus-visible:border-2 focus-visible:border-ring transition-all duration-150",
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

            // UiProvider, Skin, RecipeTheme & Compile-Time Recipes Showcase
            StylingShowcaseCard(pseudo: pseudo)

            // Engine-numbered lists: nested, start, reversed, templates, marker colors
            ListsCard(pseudo: pseudo)

            // Line clamps and their text-overflow mark: ellipsis, clip, custom tokens
            TruncationCard(pseudo: pseudo)

            // OpenType features: tabular figures, a superscript-cents balance, fractions, small caps
            TypographyCard(pseudo: pseudo)

            // Button Variants, Sizes, States & IconButton Matrix
            DemoStage(
                test_id: "ks-buttons-card",
                title: move || Some(copy("Button & IconButton Matrix", pseudo())),
            ) {
                ScaledRow(justify: "space-between", align: "center") {
                    Text(
                        move || copy("All five semantic variants, disabled & loading states, sizes, and icon buttons.", pseudo()),
                        class: "text-sm text-muted-foreground",
                    )
                    Text(
                        move || last_action.get(),
                        test_id: "ks-last-action",
                        class: "text-sm font-medium text-foreground",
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
                            loading_btn.set(true);
                            last_action.set("Loading state ON — press Finish Loading to reset".to_owned());
                        },
                    ) {
                        Text(move || {
                            if loading_btn.get() {
                                copy("Loading...", pseudo())
                            } else {
                                copy("Start Loading", pseudo())
                            }
                        })
                    }
                    Button(
                        test_id: "ks-loading-reset",
                        variant: ButtonVariant::Outline,
                        disabled: move || !loading_btn.get(),
                        on_press: move |()| {
                            loading_btn.set(false);
                            last_action.set("Loading state OFF".to_owned());
                        },
                    ) {
                        Text(move || copy("Finish Loading", pseudo()))
                    }
                }

                Separator(margin: 0.0)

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
            DemoStage(
                test_id: "ks-dynamic-type-card",
                title: move || Some(copy("Dynamic Type & Adaptive Reflow", pseudo())),
            ) {
                ScaledRow(
                    justify: "space-between",
                    align: "center",
                    stacked_align: FlexAlign::FlexStart,
                ) {
                    Text(
                        move || copy("Adjust Text Scale in the Workbench popover to inspect adaptive stacking.", pseudo()),
                        class: "text-sm text-muted-foreground",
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
                Separator(margin: 0.0)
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

            // Badges + Card Variants + Stack/Row/Col
            DemoStage(
                test_id: "ks-badges-cards",
                title: move || Some(copy("Badges, Cards & Stack / Row / Col", pseudo())),
            ) {
                Node(class: "flex-row flex-wrap gap-2") {
                    Badge(label: "Neutral", variant: BadgeVariant::Neutral)
                    Badge(label: "Accent", variant: BadgeVariant::Accent)
                    Badge(label: "Success", variant: BadgeVariant::Success)
                    Badge(label: "Warning", variant: BadgeVariant::Warning)
                    Badge(label: "Danger", variant: BadgeVariant::Danger)
                }
                Separator(margin: 0.0)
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
                                Node(class: "px-3 py-2 rounded-md bg-surface border border-border") {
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

            // Interactive Design System & ThemeStudio Showcase
            ThemeStudioCard(pseudo: pseudo)
        }
    }
}

#[component]
fn CursorChip(label: &'static str, cursor_kind: CursorKind) -> impl View {
    view! {
        Node(
            class: "px-2.5 py-1.5 rounded-md bg-surface border border-border",
            style: TypedStyle::new().cursor(cursor_kind),
        ) {
            Text(label, class: "text-xs text-muted-foreground")
        }
    }
}
