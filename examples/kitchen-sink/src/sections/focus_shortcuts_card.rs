//! Tier-1 Unmount Focus Recovery & Declarative Shortcut Registry interactive demo card
//! rendered inside Kitchen Sink's Overview section and exercised by Chrome CDP E2E.

use nativeview_reactive::LocalSignal;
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
                    class: "p-4 gap-3",
                ) {
                    Node(class: "w-full flex-row flex-wrap justify-between items-center gap-2") {
                        Text(
                            move || copy("Unmount Focus Recovery", pseudo.get()),
                            class: "text-sm font-bold text-foreground",
                        )
                        Badge(label: "Tier-1 Focus", variant: BadgeVariant::Accent)
                    }

                    Text(
                        move || copy(
                            "Focus a Remove button via keyboard and press Enter: focus lands on the adjacent surviving row with :focus-visible preserved.",
                            pseudo.get(),
                        ),
                        class: "text-xs text-muted-foreground",
                    )

                    Node(
                        test_id: "ks-recovery-list",
                        class: "w-full flex-col gap-2",
                    ) {
                        for row in rows key |&(row_id, _)| row_id {
                            Node(
                                test_id: format!("ks-recovery-row-{}", row.peek().0),
                                class: "w-full flex-row flex-wrap items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-subtle border border-border",
                            ) {
                                Text(
                                    move || format!("Row {}", row.get().1),
                                    class: "text-sm font-semibold text-foreground",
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

                    Node(class: "flex-row flex-wrap gap-2") {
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
                    class: "p-4 gap-3",
                ) {
                    Node(class: "w-full flex-row flex-wrap justify-between items-center gap-2") {
                        Text(
                            move || copy("Declarative Shortcuts", pseudo.get()),
                            class: "text-sm font-bold text-foreground",
                        )
                        Node(class: "flex-row flex-wrap items-center gap-1.5") {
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
                        class: "text-sm font-semibold text-foreground",
                    )

                    Input(
                        id: "ks-shortcut-input",
                        test_id: "ks-shortcut-input",
                        value: input_value,
                        placeholder: move || Some(copy("Focus here and press / (suppressed)...", pseudo.get())),
                        accessibility_label: "Shortcut suppression test input",
                        on_change: move |v: String| input_value.set(v),
                    )

                    Node(class: "flex-row flex-wrap gap-2") {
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
                        Node(class: "w-full flex-row justify-end gap-2") {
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
