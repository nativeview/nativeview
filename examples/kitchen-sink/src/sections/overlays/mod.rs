//! Section 4: Overlays & Feedback — `Dialog`, `Modal`, `Popover` (with `positioning.rs`
//! placement switcher), `DropdownMenu` wired to real Kitchen Sink actions, `Tooltip`,
//! `ToastProvider`/`ToastViewport` triggers, multi-detent `BottomSheet`, top-layer portal
//! clip escape, and native desktop menu / tray integration.

mod context_menu_card;
mod dialogs_and_sheet;
mod docked_compose_sheet;
mod edge_sheets_card;
mod headless_close_card;
mod hit_area_card;
mod island_toast_card;
mod popover_and_menu;
mod reading_workspace_card;
mod rounded_drawer;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, View};

use self::context_menu_card::ContextMenuShowcaseStage;
use self::dialogs_and_sheet::{ActiveOverlays, DialogsAndSheetRow};
use self::docked_compose_sheet::DockedComposeSheetStage;
use self::edge_sheets_card::EdgeSheetsShowcase;
use self::headless_close_card::HeadlessCloseCard;
use self::hit_area_card::HitAreaCard;
use self::island_toast_card::IslandToastShowcaseCard;
use self::popover_and_menu::PopoverMenuStage;
use self::reading_workspace_card::ReadingWorkspaceShowcaseCard;
use self::rounded_drawer::RoundedDrawerStage;
use crate::i18n_copy::copy;
use crate::sections::desktop_menu_card::DesktopMenuDemoCard;
use crate::sections::portal_clip_card::PortalClipDemoCard;
use crate::sections::{tv_focus_group, DemoStage, SectionHeader};
use crate::shell::AppHandle;

#[component]
pub fn OverlaysSection(handle: AppHandle) -> impl View {
    let toast = use_toast();

    let dialog_open = LocalSignal::new(false);
    let modal_open = LocalSignal::new(false);
    let sheet_open = LocalSignal::new(false);
    let sheet_detent_idx = LocalSignal::new(1usize);
    let sheet_detent_label = LocalSignal::new("Half (50%)".to_owned());
    let sheet_opener = LocalSignal::new("ks-sheet-half");

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        Node(
            test_id: "section-overlays",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Overlays & Feedback", pseudo()),
                subtitle: move || copy(
                    "Focus-trapped Dialog & Modal, anchored Popover, live-wired DropdownMenu, Tooltip, ToastProvider queue, and responsive multi-detent BottomSheet.",
                    pseudo(),
                ),
                tag: "8 Overlays",
            )

            // Toast Notification Triggers
            DemoStage(
                test_id: "ks-toasts-card",
                title: move || Some(copy("ToastProvider & ToastViewport", pseudo())),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        move || copy("Stackable non-blocking status notifications in the top layer.", pseudo()),
                        class: "text-xs text-muted-foreground",
                    )
                    Badge(
                        label: move || format!("Active Toasts: {}", toast.items().len()),
                        variant: BadgeVariant::Accent,
                    )
                }
                Node(
                    with: tv_focus_group("ks-toasts-shelf"),
                    style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                ) {
                    Button(
                        test_id: "ks-toast-info",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Sync Ready")
                                    .with_description("Binary snapshot persisted in < 1ms.")
                                    .with_variant(ToastVariant::Info),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Info Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-success",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Build Verified")
                                    .with_description("Zero Clippy warnings across native & wasm32.")
                                    .with_variant(ToastVariant::Success),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Success Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-warning",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("High Memory Budget")
                                    .with_description("Approaching 85% of viewport texture cache.")
                                    .with_variant(ToastVariant::Warning),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Warning Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-error",
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Connection Interrupted")
                                    .with_description("Hot-reload socket reconnecting with backoff.")
                                    .with_variant(ToastVariant::Danger),
                            );
                        },
                    ) {
                        Text(move || copy("Fire Error Toast", pseudo()))
                    }
                    Button(
                        test_id: "ks-toast-clear",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| toast.clear(),
                    ) {
                        Text(move || copy("Clear Toasts", pseudo()))
                    }
                }
            }

            IslandToastShowcaseCard(pseudo: pseudo)

            DialogsAndSheetRow(
                pseudo: pseudo,
                dialog_open: dialog_open,
                modal_open: modal_open,
                sheet_open: sheet_open,
                sheet_detent_idx: sheet_detent_idx,
                sheet_detent_label: sheet_detent_label,
                sheet_opener: sheet_opener,
            )

            EdgeSheetsShowcase(handle: handle, pseudo: pseudo)

            ReadingWorkspaceShowcaseCard(pseudo: pseudo)

            DockedComposeSheetStage(pseudo: pseudo)

            RoundedDrawerStage(pseudo: pseudo)

            PopoverMenuStage(handle: handle)

            ContextMenuShowcaseStage(handle: handle)

            PortalClipDemoCard(pseudo: pseudo)

            HeadlessCloseCard(pseudo: pseudo)
            HitAreaCard(pseudo: pseudo)

            DesktopMenuDemoCard(handle: handle)

            ActiveOverlays(
                pseudo: pseudo,
                dialog_open: dialog_open,
                modal_open: modal_open,
                sheet_open: sheet_open,
                sheet_detent_idx: sheet_detent_idx,
                sheet_detent_label: sheet_detent_label,
                sheet_opener: sheet_opener,
            )
        }
    }
}
