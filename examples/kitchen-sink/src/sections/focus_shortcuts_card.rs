//! Tier-1 Unmount Focus Recovery & Declarative Shortcut Registry interactive demo card
//! rendered inside Kitchen Sink's Overview section and exercised by Chrome CDP E2E.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_shortcut, use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Dialog, Input, ModFlags, PhysicalKeyCode, ShortcutHint, ShortcutSpec,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell};

const INITIAL_ROWS: [(u32, &str); 3] = [(0, "Alpha"), (1, "Beta"), (2, "Gamma")];

#[component]
pub fn FocusAndShortcutsCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let rows = LocalSignal::new(INITIAL_ROWS.to_vec());
    let cmdk_hits = LocalSignal::new(0u32);
    let slash_hits = LocalSignal::new(0u32);
    let input_value = LocalSignal::new(String::new());
    let modal_open = LocalSignal::new(false);

    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            let next = cmdk_hits.peek() + 1;
            cmdk_hits.set(next);
        },
    );
    use_shortcut(
        ShortcutSpec::logical_char(ModFlags::EMPTY, '/'),
        move || {
            let next = slash_hits.peek() + 1;
            slash_hits.set(next);
        },
    );

    view! {
        Node(
            test_id: "ks-tier1-focus-shortcuts",
            style: move || responsive_two_col(use_theme().text_scale),
        ) {
            // Left: Unmount Focus Recovery list
            Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                Card(
                    test_id: "ks-focus-recovery-card",
                    variant: CardVariant::Outlined,
                    padding: 16.0,
                    gap: 12.0,
                ) {
                    Node(
                        style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Text(
                            move || copy("Unmount Focus Recovery", pseudo.get()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Badge(label: "Tier-1 Focus", variant: BadgeVariant::Accent)
                    }

                    Text(
                        move || copy(
                            "Focus a Remove button via keyboard and press Enter: focus lands on the adjacent surviving row with :focus-visible preserved.",
                            pseudo.get(),
                        ),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .color(theme.text.tertiary)
                        },
                    )

                    Node(
                        test_id: "ks-recovery-list",
                        style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0),
                    ) {
                        for row in rows key |&(row_id, _)| row_id {
                            Node(
                                test_id: format!("ks-recovery-row-{}", row.peek().0),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .gap(8.0)
                                        .padding_xy(10.0, 8.0)
                                        .radius(8.0)
                                        .bg(theme.surface.subtle)
                                        .border(1.0, theme.border.default)
                                },
                            ) {
                                Text(
                                    move || format!("Row {}", row.get().1),
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .font_weight(600)
                                            .color(theme.text.primary)
                                    },
                                )
                                Button(
                                    id: format!("ks-recovery-remove-{}", row.peek().0),
                                    test_id: format!("ks-recovery-remove-{}", row.peek().0),
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        let row_id = row.peek().0;
                                        rows.with_mut(|list| list.retain(|&(id, _)| id != row_id));
                                    },
                                ) {
                                    Text(move || copy("Remove", pseudo.get()))
                                }
                            }
                        }
                    }

                    Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            id: "ks-recovery-reset",
                            test_id: "ks-recovery-reset",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| rows.set(INITIAL_ROWS.to_vec()),
                        ) {
                            Text(move || copy("Reset Rows", pseudo.get()))
                        }
                    }
                }
            }

            // Right: Store-backed Declarative Shortcut Registry + Scoped Modal
            Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                Card(
                    test_id: "ks-shortcuts-card",
                    variant: CardVariant::Outlined,
                    padding: 16.0,
                    gap: 12.0,
                ) {
                    Node(
                        style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Text(
                            move || copy("Declarative Shortcuts", pseudo.get()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        ) {
                            ShortcutHint(
                                spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
                                test_id: "ks-shortcut-hint-cmdk",
                            )
                            ShortcutHint(
                                spec: ShortcutSpec::logical_char(ModFlags::EMPTY, '/'),
                                test_id: "ks-shortcut-hint-slash",
                            )
                        }
                    }

                    Text(
                        move || format!("cmdk={} slash={}", cmdk_hits.get(), slash_hits.get()),
                        test_id: "ks-shortcut-status",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(600)
                                .color(theme.text.primary)
                        },
                    )

                    Input(
                        id: "ks-shortcut-input",
                        test_id: "ks-shortcut-input",
                        value: input_value,
                        placeholder: move || Some(copy("Focus here and press / (suppressed)...", pseudo.get())),
                        accessibility_label: "Shortcut suppression test input",
                        on_change: move |v: String| input_value.set(v),
                    )

                    Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            id: "ks-shortcut-modal-open",
                            test_id: "ks-shortcut-modal-open",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| modal_open.set(true),
                        ) {
                            Text(move || copy("Open Scoped Modal", pseudo.get()))
                        }
                    }

                    Dialog(
                        open: modal_open,
                        keep_mounted: true,
                        test_id: "ks-shortcut-modal",
                        title: "Modal Shortcut Scope",
                        description: "Background shortcuts are blocked while this modal is open. Press Escape to close and restore focus.",
                        previous_focus: "ks-shortcut-modal-open",
                        close_on_escape: true,
                        close_on_backdrop: true,
                        on_open_change: move |next: bool| modal_open.set(next),
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::FlexEnd)
                                .gap(8.0),
                        ) {
                            Button(
                                id: "ks-shortcut-modal-close",
                                test_id: "ks-shortcut-modal-close",
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                on_press: move |()| modal_open.set(false),
                            ) {
                                Text(move || copy("Close Modal", pseudo.get()))
                            }
                        }
                    }
                }
            }
        }
    }
}
