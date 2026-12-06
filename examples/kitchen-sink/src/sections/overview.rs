//! Section 1: Overview & Primitives — interactive Counter widget, `Button` variants/sizes,
//! `:hover`/`:active`/`:focus-visible` + `CursorKind` showcase, `IconButton`, `Badge`, `Card`,
//! `Separator`, and `Row`/`Col`/`Stack`.

use nativeview_abi::FlexAlign;
use nativeview_motion::{write_transitions, TransitionSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_tables::{CursorKind, FlexWrap, StylePatchExt};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col,
    IconButton, Orientation, ScaledRow, Separator, Stack,
};
use nativeview_view::{component, table_fn, view, View};

use crate::i18n_copy::copy;
use crate::sections::focus_shortcuts_card::FocusAndShortcutsCard;
use crate::sections::{
    caption_muted_style, responsive_two_col, responsive_two_col_cell, title_text_style,
    tv_focus_group, ui_bold_style, ui_muted_style, ui_text_style, SectionHeader,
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
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Overview & Primitives", pseudo()),
                subtitle: move || copy(
                    "Core nativeview-ui building blocks: fine-grained signals, Button/IconButton matrices, pseudo-states + CursorKind, Badges, Cards, Separators, and Flex Stack/Row/Col.",
                    pseudo(),
                ),
                tag: "8 Primitives",
            )

            // Interactive Counter + Quick Telemetry Row
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-counter-card",
                        variant: CardVariant::Elevated,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        ScaledRow(
                            justify: "space-between",
                            align: "center",
                            stacked_align: FlexAlign::FlexStart,
                        ) {
                            Text(
                                move || copy("INTERACTIVE COUNTER", pseudo()),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .line_height_ratio(theme.typography.caption.line_height)
                                        .font_weight(700)
                                        .color(theme.status.accent.text)
                                },
                            )
                            Badge(
                                label: "Persisted Snapshot",
                                variant: BadgeVariant::Success,
                            )
                        }
                        Text(
                            move || format!("Count: {}", handle.read_state().counter),
                            test_id: "ks-counter-value",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.display_sm.size)
                                    .line_height_ratio(theme.typography.display_sm.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Node(
                            with: tv_focus_group("ks-counter-shelf"),
                            style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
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

                // Interaction States (:hover / :active / :focus-visible) & CursorKind
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-cursor-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        Text(
                            move || copy("Pseudo-States & CursorKind", pseudo()),
                            style: title_text_style,
                        )
                        Node(
                            test_id: "ks-hover-demo",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .padding_xy(14.0, 12.0)
                                    .radius(10.0)
                                    .bg(theme.surface.subtle)
                                    .border(1.0, theme.border.default)
                                    .cursor(CursorKind::Pointer)
                                    .on_hover_with(|patch| {
                                        patch
                                            .bg(theme.status.accent.solid)
                                            .border(1.0, theme.status.accent.text)
                                    })
                                    .on_active_with(|patch| patch.opacity(0.85))
                                    .on_focus_visible_with(|patch| {
                                        patch.border(2.0, theme.border.focus)
                                    })
                            },
                            with: table_fn(|tx, node| {
                                tx.edit::<Interaction>(node).focusable(true);
                                write_transitions(tx, node, &[TransitionSpec::all(150)]);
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
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                        }
                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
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

            // Button Variants, Sizes, States & IconButton Matrix
            Card(
                test_id: "ks-buttons-card",
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 12.0,
            ) {
                ScaledRow(justify: "space-between", align: "center") {
                    Text(
                        move || copy("Button & IconButton Matrix", pseudo()),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.title.size)
                                .line_height_ratio(theme.typography.title.line_height)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Text(
                        move || last_action.get(),
                        test_id: "ks-last-action",
                        style: ui_muted_style,
                    )
                }

                // All 5 ButtonVariants
                Node(
                    with: tv_focus_group("ks-buttons-shelf"),
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0)
                        .align_items(FlexAlign::Center),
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
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0)
                        .align_items(FlexAlign::Center),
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
                padding: 16.0,
                gap: 12.0,
            ) {
                ScaledRow(
                    justify: "space-between",
                    align: "center",
                    stacked_align: FlexAlign::FlexStart,
                ) {
                    Text(
                        move || copy("Dynamic Type & Adaptive Reflow", pseudo()),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.title.size)
                                .line_height_ratio(theme.typography.title.line_height)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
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
                Node(style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(10.0)
                        .padding(12.0)
                        .radius(theme.radius.md)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default)
                }) {
                    ScaledRow(test_id: "ks-scaled-row-demo") {
                        Text(
                            move || copy("Preferred Reading Scale", pseudo()),
                            test_id: "ks-scaled-row-label",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .font_weight(600)
                                    .color(theme.text.secondary)
                            },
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
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .line_height_ratio(theme.typography.body.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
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
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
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
                padding: 16.0,
                gap: 12.0,
            ) {
                Text(
                    move || copy("Badges, Cards & Stack / Row / Col", pseudo()),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.title.size)
                            .line_height_ratio(theme.typography.title.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    Badge(label: "Neutral", variant: BadgeVariant::Neutral)
                    Badge(label: "Accent", variant: BadgeVariant::Accent)
                    Badge(label: "Success", variant: BadgeVariant::Success)
                    Badge(label: "Warning", variant: BadgeVariant::Warning)
                    Badge(label: "Danger", variant: BadgeVariant::Danger)
                }
                Separator()
                Node(style: move || responsive_two_col(use_theme().text_scale)) {
                    Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                        Card(variant: CardVariant::Elevated, padding: 12.0, gap: 6.0) {
                            Text(
                                "CardVariant::Elevated",
                                style: ui_bold_style,
                            )
                            Text(
                                "Elevated surface with theme-aware shadow.",
                                style: caption_muted_style,
                            )
                        }
                    }
                    Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                        Card(variant: CardVariant::Outlined, padding: 12.0, gap: 6.0) {
                            Text(
                                "CardVariant::Outlined",
                                style: ui_bold_style,
                            )
                            Text(
                                "Crisp 1px semantic border container.",
                                style: caption_muted_style,
                            )
                        }
                    }
                    Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                        Card(variant: CardVariant::Subtle, padding: 12.0, gap: 6.0) {
                            Text(
                                "CardVariant::Subtle",
                                style: ui_bold_style,
                            )
                            Text(
                                "Low-contrast recessed surface.",
                                style: caption_muted_style,
                            )
                        }
                    }
                }
                Stack(direction: Orientation::Vertical, gap: 8.0) {
                    Col(gap: 6.0) {
                        Text(
                            "Row / Col / Stack Flex Primitives",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .font_weight(600)
                                    .color(theme.text.secondary)
                            },
                        )
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0)
                                .width_pct(100.0),
                        ) {
                            for idx in [1u32, 2, 3] key |&i| i {
                                Node(style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .padding_xy(12.0, 8.0)
                                        .radius(6.0)
                                        .bg(theme.surface.subtle)
                                        .border(1.0, theme.border.default)
                                }) {
                                    Text(
                                        move || format!("Stack Item #{}", idx.get()),
                                        style: ui_text_style,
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
        Node(style: move || {
            let theme = use_theme();
            TypedStyle::new()
                .padding_xy(10.0, 6.0)
                .radius(6.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.default)
                .cursor(cursor_kind)
        }) {
            Text(
                label,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.secondary)
                },
            )
        }
    }
}
