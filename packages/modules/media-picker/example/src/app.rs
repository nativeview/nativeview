//! Interactive `view!` showcase reproducing:
//! - **Video 3**: `+` composer popover morphing (`SharedElement`) into an inline zero-permission
//!   embedded `MediaPicker` (`nv.media_picker`) photo grid or progressive `CameraPreview`
//!   (`SharedContentMode::LiveTransfer`) once camera permission is granted.
//! - **Video 2**: Multi-tab draggable detent attachment sheet (`nativeview_motion::drag` with
//!   closed / half / full detents and `SharedLayer::InPlace` tab indicator).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_camera::CameraPreviewTable;
use nativeview_media_picker::MediaPicker;
use nativeview_motion::{
    LayoutGroup, SharedContentMode, SharedElementConfig, SharedLayer, ViewMotionExt as _,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Visual};
use nativeview_ui::{
    use_theme, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, View};

use crate::state::{sample_gallery_items, PopoverStage, SheetTab, ShowcaseMode};

/// Root interactive `view!` component for the zero-permission media-picker showcase.
#[component]
pub fn MediaPickerShowcaseApp() -> impl View {
    let mode = LocalSignal::new(ShowcaseMode::MorphPopover);
    let popover = LocalSignal::new(PopoverStage::Closed);
    let sheet_open = LocalSignal::new(false);
    let sheet_detent = LocalSignal::new(1u8); // 0=closed, 1=half, 2=full
    let sheet_tab = LocalSignal::new(SheetTab::Gallery);
    let camera_permission_granted = LocalSignal::new(false);
    let selected_ids: LocalSignal<Vec<String>> = LocalSignal::new(Vec::new());
    let sample_items = sample_gallery_items();

    let embedded_picker_mod = table_effect(
        move || (popover.get(), sheet_open.get(), sheet_tab.get()),
        move |tx, node, _| {
            tx.edit::<MediaPicker>(node)
                .picker_id(1)
                .border_radius_dp(18.0)
                .interactive(true);
        },
    );

    let camera_preview_mod = table_effect(
        move || camera_permission_granted.get(),
        move |tx, node, &granted| {
            tx.edit::<CameraPreviewTable>(node)
                .session_id(if granted { 1 } else { 0 });
        },
    );

    let morph_cfg = SharedElementConfig::new()
        .content(SharedContentMode::ScaleCorrect)
        .layer(SharedLayer::Top);

    let camera_live_cfg = SharedElementConfig::new()
        .content(SharedContentMode::LiveTransfer)
        .layer(SharedLayer::Top);

    let tab_pill_cfg = SharedElementConfig::new()
        .content(SharedContentMode::ScaleCorrect)
        .layer(SharedLayer::InPlace);

    let mode_tabs: Vec<AnyView> = [
        (ShowcaseMode::MorphPopover, "Video 3: + Morph Popover", "mode-morph-popover"),
        (ShowcaseMode::DetentSheet, "Video 2: Detent Sheet", "mode-detent-sheet"),
    ]
    .into_iter()
    .map(|(m, label, tid)| {
        AnyView::new(view! {
            Button(
                test_id: tid,
                size: ButtonSize::Sm,
                variant: move || if mode.get() == m { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                on_press: move |()| mode.set(m),
            ) {
                Text(label)
            }
        })
    })
    .collect();

    let sample_grid_tiles: Vec<AnyView> = sample_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let id = item.asset_id.clone();
            let id_for_label = id.clone();
            let id_for_click = id.clone();
            let tid = format!("sample-photo-{}", idx + 1);
            AnyView::new(view! {
                Button(
                    test_id: tid,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if selected_ids.get().contains(&id_for_label) {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| {
                        let mut cur = selected_ids.get();
                        if let Some(pos) = cur.iter().position(|x| x == &id_for_click) {
                            cur.remove(pos);
                        } else {
                            cur.push(id_for_click.clone());
                        }
                        selected_ids.set(cur);
                    },
                ) {
                    Text(format!("Photo {}", idx + 1))
                }
            })
        })
        .collect();

    let sheet_tab_buttons: Vec<AnyView> = SheetTab::ALL
        .into_iter()
        .map(|tab| {
            AnyView::new(view! {
                Box(
                    style: TypedStyle::new().position_relative().padding_xy(4.0, 4.0),
                ) {
                    Button(
                        test_id: tab.test_id(),
                        size: ButtonSize::Sm,
                        variant: move || if sheet_tab.get() == tab { ButtonVariant::Primary } else { ButtonVariant::Ghost },
                        on_press: move |()| sheet_tab.set(tab),
                    ) {
                        Text(tab.label())
                    }
                    .layout_id_with(
                        if sheet_tab.get() == tab { "sheet-active-tab" } else { "" },
                        tab_pill_cfg,
                    )
                }
            })
        })
        .collect();

    view! {
        ThemeProvider(config: ThemeConfig::new().appearance(Appearance::Dark)) {
            LayoutGroup(id: "media-picker-showcase") {
                Box(
                    test_id: "media-picker-showcase-root",
                    style: {
                        let theme = use_theme();
                        TypedStyle::new()
                            .flex_col()
                            .width_percent(100.0)
                            .height_percent(100.0)
                            .padding(20.0)
                            .gap(16.0)
                            .bg(theme.colors.bg)
                    },
                ) {
                    // Header + mode switcher + camera permission toggle
                    Box(
                        style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(12.0),
                    ) {
                        Box(style: TypedStyle::new().flex_row().gap(8.0)) {
                            {mode_tabs}
                        }
                        Box(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0)) {
                            Badge(
                                variant: move || {
                                    if camera_permission_granted.get() {
                                        BadgeVariant::Success
                                    } else {
                                        BadgeVariant::Secondary
                                    }
                                },
                            ) {
                                Text(move || {
                                    if camera_permission_granted.get() {
                                        "Camera: LiveTransfer Ready"
                                    } else {
                                        "Zero-Permission Mode"
                                    }
                                })
                            }
                            Button(
                                test_id: "toggle-camera-permission",
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Outline,
                                on_press: move |()| camera_permission_granted.set(!camera_permission_granted.get()),
                            ) {
                                Text(move || {
                                    if camera_permission_granted.get() {
                                        "Revoke Camera Perm"
                                    } else {
                                        "Grant Camera Perm"
                                    }
                                })
                            }
                            Badge(variant: BadgeVariant::Default) {
                                Text(move || format!("Selected: {}", selected_ids.get().len()))
                            }
                        }
                    }

                    // Stage: Video 3 (+ Popover Morph) or Video 2 (Detent Sheet)
                    Box(
                        style: TypedStyle::new()
                            .flex_col()
                            .flex_grow(1.0)
                            .justify_content(FlexJustify::FlexEnd)
                            .gap(12.0),
                    ) {
                        if mode.get() == ShowcaseMode::MorphPopover {
                            // Video 3 morphing surface above composer
                            if popover.get() == PopoverStage::Menu {
                                Box(
                                    test_id: "popover-menu-card",
                                    style: TypedStyle::new()
                                        .flex_col()
                                        .width(220.0)
                                        .padding(12.0)
                                        .gap(8.0)
                                        .rounded(18.0),
                                )
                                .with(table_effect(|| (), |tx, n, _| {
                                    tx.edit::<Visual>(n)
                                        .background(0xFF1F222A)
                                        .border_radius(18.0);
                                }))
                                .layout_id_with("attachment-morph", morph_cfg) {
                                    Button(
                                        test_id: "menu-camera",
                                        size: ButtonSize::Sm,
                                        variant: ButtonVariant::Ghost,
                                        on_press: move |()| popover.set(PopoverStage::InlineCamera),
                                    ) {
                                        Text("Camera")
                                    }
                                    Button(
                                        test_id: "menu-photos",
                                        size: ButtonSize::Sm,
                                        variant: ButtonVariant::Ghost,
                                        on_press: move |()| popover.set(PopoverStage::EmbeddedPhotos),
                                    ) {
                                        Text("Photos (Zero-Perm)")
                                    }
                                    Button(
                                        test_id: "menu-files",
                                        size: ButtonSize::Sm,
                                        variant: ButtonVariant::Ghost,
                                        on_press: move |()| popover.set(PopoverStage::Closed),
                                    ) {
                                        Text("Files")
                                    }
                                }
                            } else if popover.get() == PopoverStage::EmbeddedPhotos {
                                Box(
                                    test_id: "embedded-photos-card",
                                    style: TypedStyle::new()
                                        .flex_col()
                                        .width(340.0)
                                        .height(300.0)
                                        .padding(12.0)
                                        .gap(10.0)
                                        .rounded(22.0),
                                )
                                .with(embedded_picker_mod.clone())
                                .layout_id_with("attachment-morph", morph_cfg) {
                                    Box(
                                        style: TypedStyle::new()
                                            .flex_row()
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .align_items(FlexAlign::Center),
                                    ) {
                                        Button(
                                            test_id: "photos-back",
                                            size: ButtonSize::Sm,
                                            variant: ButtonVariant::Ghost,
                                            on_press: move |()| popover.set(PopoverStage::Menu),
                                        ) {
                                            Text("Back")
                                        }
                                        Text("Embedded Photos (nv.media_picker)")
                                    }
                                    Box(
                                        style: TypedStyle::new()
                                            .flex_row()
                                            .flex_wrap(FlexWrap::Wrap)
                                            .gap(8.0),
                                    ) {
                                        {sample_grid_tiles.clone()}
                                    }
                                }
                            } else if popover.get() == PopoverStage::InlineCamera {
                                Box(
                                    test_id: "inline-camera-card",
                                    style: TypedStyle::new()
                                        .flex_col()
                                        .width(340.0)
                                        .height(300.0)
                                        .padding(12.0)
                                        .gap(10.0)
                                        .rounded(22.0),
                                )
                                .with(camera_preview_mod.clone())
                                .layout_id_with("attachment-morph", camera_live_cfg) {
                                    Box(
                                        style: TypedStyle::new()
                                            .flex_row()
                                            .justify_content(FlexJustify::SpaceBetween),
                                    ) {
                                        Button(
                                            test_id: "camera-back",
                                            size: ButtonSize::Sm,
                                            variant: ButtonVariant::Ghost,
                                            on_press: move |()| popover.set(PopoverStage::Menu),
                                        ) {
                                            Text("Back")
                                        }
                                        Text(move || {
                                            if camera_permission_granted.get() {
                                                "Live CameraPreview (LiveTransfer)"
                                            } else {
                                                "System Camera Sheet (Zero-Perm)"
                                            }
                                        })
                                    }
                                }
                            }

                            // Composer bar with `+` button
                            Box(
                                style: TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(10.0)
                                    .padding(10.0)
                                    .rounded(24.0),
                            ) {
                                Button(
                                    test_id: "composer-plus-btn",
                                    size: ButtonSize::Md,
                                    variant: ButtonVariant::Primary,
                                    on_press: move |()| {
                                        popover.set(if popover.get() == PopoverStage::Closed {
                                            PopoverStage::Menu
                                        } else {
                                            PopoverStage::Closed
                                        });
                                    },
                                ) {
                                    Text("+")
                                }
                                Text("Ask anything...")
                            }
                        } else {
                            // Video 2: Multi-tab detent attachment sheet
                            if sheet_open.get() {
                                Box(
                                    test_id: "detent-sheet-card",
                                    style: TypedStyle::new()
                                        .flex_col()
                                        .width_percent(100.0)
                                        .height(if sheet_detent.get() >= 2 { 420.0 } else { 260.0 })
                                        .padding(14.0)
                                        .gap(12.0)
                                        .rounded(24.0),
                                )
                                .with(embedded_picker_mod) {
                                    Box(
                                        style: TypedStyle::new()
                                            .flex_row()
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .align_items(FlexAlign::Center),
                                    ) {
                                        Text(move || format!("Recents — {}", sheet_tab.get().label()))
                                        Box(style: TypedStyle::new().flex_row().gap(6.0)) {
                                            Button(
                                                test_id: "sheet-detent-toggle",
                                                size: ButtonSize::Sm,
                                                variant: ButtonVariant::Outline,
                                                on_press: move |()| {
                                                    sheet_detent.set(if sheet_detent.get() == 1 { 2 } else { 1 });
                                                },
                                            ) {
                                                Text(move || if sheet_detent.get() == 1 { "Expand" } else { "Half" })
                                            }
                                            Button(
                                                test_id: "sheet-close",
                                                size: ButtonSize::Sm,
                                                variant: ButtonVariant::Ghost,
                                                on_press: move |()| sheet_open.set(false),
                                            ) {
                                                Text("Close")
                                            }
                                        }
                                    }

                                    Box(
                                        style: TypedStyle::new()
                                            .flex_row()
                                            .flex_wrap(FlexWrap::Wrap)
                                            .flex_grow(1.0)
                                            .gap(8.0),
                                    ) {
                                        if sheet_tab.get() == SheetTab::Gallery {
                                            {sample_grid_tiles}
                                        } else {
                                            Text(move || format!("{} zero-permission sheet content", sheet_tab.get().label()))
                                        }
                                    }

                                    Box(
                                        style: TypedStyle::new()
                                            .flex_row()
                                            .justify_content(FlexJustify::SpaceAround)
                                            .gap(6.0),
                                    ) {
                                        {sheet_tab_buttons}
                                    }
                                }
                            }

                            Box(
                                style: TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(10.0)
                                    .padding(10.0),
                            ) {
                                Button(
                                    test_id: "composer-paperclip-btn",
                                    size: ButtonSize::Md,
                                    variant: ButtonVariant::Primary,
                                    on_press: move |()| sheet_open.set(!sheet_open.get()),
                                ) {
                                    Text("Attach")
                                }
                                Text("Message")
                            }
                        }
                    }
                }
            }
        }
    }
}
