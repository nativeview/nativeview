//! Apple Mail-style Docked Compose Sheet showcase (`SheetDock` + `use_sheet_dock` + `Sheet`):
//! - Tap **New Message** to open a compose sheet.
//! - Drag the sheet downward (or press **Dock**) to morph it directly into the bottom docked sheet lip.
//! - Tap the docked sheet lip to spring the draft back up from `sourceFrame` while preserving draft text.
//! - Runs native `_UISheetAnimationController` on iOS (when SPI is enabled) and the cross-platform
//!   spring morph engine on Web, Skia, macOS, Android, GTK, Qt, Windows, and Flutter.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    host_supports_native_docked_sheet, use_sheet_dock, use_window_safe_area_insets, Badge,
    BadgeVariant, Button, ButtonSize, ButtonVariant, Input, Sheet, SheetDetent, SheetDock,
    SheetEdge,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

#[component]
pub(super) fn DockedComposeSheetStage(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let has_draft = LocalSignal::new(false);
    let open = LocalSignal::new(false);
    let recipient = LocalSignal::new("design@nativeview.org".to_owned());
    let subject = LocalSignal::new(String::new());
    let body = LocalSignal::new(
        "Drag this sheet downward or tap Dock to minimize it into the bottom docked sheet lip, then tap it to spring it back open."
            .to_owned(),
    );
    let compose_dock = use_sheet_dock("ks-mail-compose-draft");

    let display_title = move || {
        let s = subject.get();
        if s.trim().is_empty() {
            "New Message".to_owned()
        } else {
            s
        }
    };

    view! {
        DemoStage(
            test_id: "ks-docked-sheet-card",
            title: move || Some(copy("Docked Sheet Transition (Mail Compose)", pseudo.get())),
            description: "Drag the sheet down to dock it into a bottom-anchored sheet lip, then tap the docked bar to expand it back from its source frame. Uses _UISheetAnimationController on iOS and the cross-platform spring morph everywhere else.",
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    Button(
                        id: "ks-docked-compose-open",
                        test_id: "ks-docked-compose-open",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            has_draft.set(true);
                            open.set(true);
                        },
                    ) {
                        Text(move || {
                            if has_draft.get() && !open.get() {
                                copy("Resume Docked Draft", pseudo.get())
                            } else {
                                copy("New Message", pseudo.get())
                            }
                        })
                    }
                    if has_draft.get() {
                        Button(
                            test_id: "ks-docked-compose-discard-inline",
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                compose_dock.set_docked(false);
                                open.set(false);
                                has_draft.set(false);
                                subject.set(String::new());
                            },
                        ) {
                            Text("Discard Draft")
                        }
                    }
                }
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                    Badge(
                        test_id: "ks-docked-compose-engine",
                        label: move || {
                            if host_supports_native_docked_sheet() {
                                "iOS _UISheetAnimationController"
                            } else {
                                "Cross-Platform Spring Morph"
                            }
                        },
                        variant: BadgeVariant::Accent,
                    )
                    Badge(
                        test_id: "ks-docked-compose-state",
                        label: move || {
                            if open.get() {
                                "Open"
                            } else if has_draft.get() {
                                "Docked"
                            } else {
                                "Idle"
                            }
                        },
                        variant: BadgeVariant::Neutral,
                    )
                }
            }
        }

        if has_draft.get() {
            SheetDock(
                dock: compose_dock,
                floating: true,
                corner_radius: 24.0,
                test_id: "ks-docked-compose-pill",
                accessibility_label: move || format!("Resume docked {} draft", display_title()),
                on_press: move |()| open.set(true),
            ) {
                Text(display_title, class: "text-sm font-semibold text-foreground")
            }
        }

        Sheet(
            test_id: "ks-docked-compose-sheet",
            open: open,
            edge: SheetEdge::Bottom,
            dock: compose_dock,
            detents: vec![SheetDetent::Full],
            show_handle: None,
            previous_focus: "ks-docked-compose-open",
            title: display_title,
            close_label: "Discard",
            close_test_id: "ks-docked-compose-close",
            dock_preview: move || {
                view! {
                    Node(
                        style: move || {
                            let safe = use_window_safe_area_insets();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .padding_insets(EdgeInsets {
                                    top: 15.0,
                                    right: 20.0,
                                    bottom: safe.bottom.max(15.0),
                                    left: 20.0,
                                })
                        },
                    ) {
                        Text(display_title, class: "text-sm font-semibold text-foreground")
                    }
                }
            },
            on_open_change: move |next: bool| open.set(next),
            on_dock: move |()| {
                has_draft.set(true);
                open.set(false);
            },
            on_close: move |()| {
                compose_dock.set_docked(false);
                open.set(false);
                has_draft.set(false);
                subject.set(String::new());
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .gap(12.0)
                    .padding(16.0)
                    .width_pct(100.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    Text(
                        "Drag down to dock into the bottom bar.",
                        class: "flex-1 min-w-0 text-xs text-muted-foreground",
                    )
                    Node(style: TypedStyle::new().flex_shrink(0.0)) {
                        Button(
                            test_id: "ks-docked-compose-minimize",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| compose_dock.minimize(),
                        ) {
                            Text("Dock")
                        }
                    }
                }
                Input(
                    test_id: "ks-docked-compose-to",
                    value: recipient,
                    placeholder: "To",
                    accessibility_label: "Recipient",
                    on_change: move |v: String| recipient.set(v),
                )
                Input(
                    test_id: "ks-docked-compose-subject",
                    value: subject,
                    placeholder: "Subject (updates docked bar title)",
                    accessibility_label: "Subject",
                    on_change: move |v: String| subject.set(v),
                )
                Input(
                    test_id: "ks-docked-compose-body",
                    value: body,
                    multiline: true,
                    placeholder: "Message body...",
                    accessibility_label: "Message body",
                    on_change: move |v: String| body.set(v),
                )
            }
        }
    }
}
