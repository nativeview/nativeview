//! Tier-1 Unmount Focus Recovery & Declarative Shortcut Registry interactive demo card
//! rendered inside Kitchen Sink's Overview section and exercised by Chrome CDP E2E.

use nativeview_abi::FlexAlign;
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    use_shortcut, use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Dialog, Input, ModFlags, PhysicalKeyCode, ShortcutHint, ShortcutSpec,
};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell};

const INITIAL_ROWS: [(u32, &str); 3] = [(0, "Alpha"), (1, "Beta"), (2, "Gamma")];

#[component]
pub fn FocusAndShortcutsCard(pseudo: bool) -> Element {
    let theme = use_theme();
    let mut rows = use_signal(|| INITIAL_ROWS.to_vec());
    let mut cmdk_hits = use_signal(|| 0u32);
    let mut slash_hits = use_signal(|| 0u32);
    let mut input_value = use_signal(String::new);
    let mut modal_open = use_signal(|| false);

    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            let next = *cmdk_hits.peek() + 1;
            cmdk_hits.set(next);
        },
    );
    use_shortcut(
        ShortcutSpec::logical_char(ModFlags::EMPTY, '/'),
        move || {
            let next = *slash_hits.peek() + 1;
            slash_hits.set(next);
        },
    );

    let text_primary = theme.text.primary;
    let text_muted = theme.text.tertiary;
    let surface_subtle = theme.surface.subtle;
    let border = theme.border.default;
    let text_scale = theme.text_scale;
    let body_size = theme.typography.ui.size;
    let meta_size = theme.typography.label.size;
    let current_rows = rows.read().clone();
    let is_modal_open = *modal_open.read();
    let recovery_desc = copy(
        "Focus a Remove button via keyboard and press Enter: focus lands on the adjacent surviving row with :focus-visible preserved.",
        pseudo,
    );

    rsx! {
        view {
            test_id: "ks-tier1-focus-shortcuts",
            nv_style: responsive_two_col(text_scale),

            // Left: Unmount Focus Recovery list
            view {
                nv_style: responsive_two_col_cell(text_scale),
                Card {
                    test_id: Some("ks-focus-recovery-card".to_owned()),
                    variant: CardVariant::Outlined,
                    padding: Some(16.0),
                    gap: Some(12.0),

                    view {
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(body_size)
                                .font_weight(700)
                                .color(text_primary),
                            "{copy(\"Unmount Focus Recovery\", pseudo)}"
                        }
                        Badge {
                            label: "Tier-1 Focus".to_owned(),
                            variant: BadgeVariant::Accent,
                        }
                    }

                    text {
                        nv_style: TypedStyle::new().font_size(meta_size).color(text_muted),
                        "{recovery_desc}"
                    }

                    view {
                        test_id: "ks-recovery-list",
                        nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0),
                        for (row_id, row_label) in current_rows {
                            view {
                                key: "ks-rec-{row_id}",
                                test_id: format!("ks-recovery-row-{row_id}"),
                                nv_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .flex_wrap(FlexWrap::Wrap)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(8.0)
                                    .padding_xy(10.0, 8.0)
                                    .radius(8.0)
                                    .bg(surface_subtle)
                                    .border(1.0, border),
                                text {
                                    nv_style: TypedStyle::new()
                                        .font_size(body_size)
                                        .font_weight(600)
                                        .color(text_primary),
                                    "Row {row_label}"
                                }
                                Button {
                                    id: Some(format!("ks-recovery-remove-{row_id}")),
                                    test_id: Some(format!("ks-recovery-remove-{row_id}")),
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    on_press: move |_| {
                                        rows.write().retain(|&(id, _)| id != row_id);
                                    },
                                    text { "{copy(\"Remove\", pseudo)}" }
                                }
                            }
                        }
                    }

                    view {
                        nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                        Button {
                            id: Some("ks-recovery-reset".to_owned()),
                            test_id: Some("ks-recovery-reset".to_owned()),
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |_| rows.set(INITIAL_ROWS.to_vec()),
                            text { "{copy(\"Reset Rows\", pseudo)}" }
                        }
                    }
                }
            }

            // Right: Store-backed Declarative Shortcut Registry + Scoped Modal
            view {
                nv_style: responsive_two_col_cell(text_scale),
                Card {
                    test_id: Some("ks-shortcuts-card".to_owned()),
                    variant: CardVariant::Outlined,
                    padding: Some(16.0),
                    gap: Some(12.0),

                    view {
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(body_size)
                                .font_weight(700)
                                .color(text_primary),
                            "{copy(\"Declarative Shortcuts\", pseudo)}"
                        }
                        view {
                            nv_style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                            ShortcutHint {
                                spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
                                test_id: Some("ks-shortcut-hint-cmdk".to_owned()),
                            }
                            ShortcutHint {
                                spec: ShortcutSpec::logical_char(ModFlags::EMPTY, '/'),
                                test_id: Some("ks-shortcut-hint-slash".to_owned()),
                            }
                        }
                    }

                    text {
                        test_id: "ks-shortcut-status",
                        nv_style: TypedStyle::new()
                            .font_size(body_size)
                            .font_weight(600)
                            .color(text_primary),
                        "cmdk={cmdk_hits()} slash={slash_hits()}"
                    }

                    Input {
                        id: Some("ks-shortcut-input".to_owned()),
                        test_id: Some("ks-shortcut-input".to_owned()),
                        value: input_value(),
                        placeholder: Some(copy("Focus here and press / (suppressed)...", pseudo)),
                        accessibility_label: Some("Shortcut suppression test input".to_owned()),
                        on_change: move |v: String| input_value.set(v),
                    }

                    view {
                        nv_style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                        Button {
                            id: Some("ks-shortcut-modal-open".to_owned()),
                            test_id: Some("ks-shortcut-modal-open".to_owned()),
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |_| modal_open.set(true),
                            text { "{copy(\"Open Scoped Modal\", pseudo)}" }
                        }
                    }

                    Dialog {
                        open: is_modal_open,
                        keep_mounted: true,
                        test_id: Some("ks-shortcut-modal".to_owned()),
                        title: Some("Modal Shortcut Scope".to_owned()),
                        description: Some(
                            "Background shortcuts are blocked while this modal is open. Press Escape to close and restore focus.".to_owned(),
                        ),
                        previous_focus: Some("ks-shortcut-modal-open".to_owned()),
                        close_on_escape: true,
                        close_on_backdrop: true,
                        on_open_change: move |next| modal_open.set(next),
                        view {
                            nv_style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::FlexEnd)
                                .gap(8.0),
                            Button {
                                id: Some("ks-shortcut-modal-close".to_owned()),
                                test_id: Some("ks-shortcut-modal-close".to_owned()),
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                on_press: move |_| modal_open.set(false),
                                text { "{copy(\"Close Modal\", pseudo)}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
