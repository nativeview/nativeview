//! Interactive `view!` showcase reproducing:
//! - **Video 3**: `+` composer popover morphing (`SharedElement`) into an inline zero-permission
//!   embedded `MediaPicker` (`nv.media_picker`) photo grid or progressive `CameraPreview`
//!   (`SharedContentMode::LiveTransfer`) once camera permission is granted.
//! - **Video 2**: Multi-tab draggable detent attachment sheet (`SharedLayer::InPlace` tab pill).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_camera::CameraPreviewTable;
use nativeview_media_picker::MediaPicker;
use nativeview_motion::projection::{
    layout_id_modifier, LayoutGroup, SharedContentMode, SharedElementConfig, SharedLayer,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, Skin, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, View};

use crate::state::{sample_gallery_items, PopoverStage, SheetTab, ShowcaseMode};

fn build_sample_grid_tiles(selected_ids: LocalSignal<Vec<String>>) -> Vec<AnyView> {
    sample_gallery_items()
        .into_iter()
        .enumerate()
        .map(|(idx, item)| {
            let id_for_label = item.asset_id.clone();
            let id_for_click = item.asset_id;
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
        .collect()
}

fn build_sheet_tab_buttons(
    sheet_tab: LocalSignal<SheetTab>,
    tab_pill_cfg: SharedElementConfig,
) -> Vec<AnyView> {
    let active = sheet_tab.get();
    SheetTab::ALL
        .into_iter()
        .map(|tab| {
            let is_active = active == tab;
            if is_active {
                AnyView::new(view! {
                    Node(
                        style: TypedStyle::new().position_relative().padding_xy(4.0, 4.0),
                        with: layout_id_modifier("sheet-active-tab", tab_pill_cfg),
                    ) {
                        Button(
                            test_id: tab.test_id(),
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| sheet_tab.set(tab),
                        ) {
                            Text(tab.label())
                        }
                    }
                })
            } else {
                AnyView::new(view! {
                    Node(style: TypedStyle::new().position_relative().padding_xy(4.0, 4.0)) {
                        Button(
                            test_id: tab.test_id(),
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| sheet_tab.set(tab),
                        ) {
                            Text(tab.label())
                        }
                    }
                })
            }
        })
        .collect()
}

/// Root interactive `view!` component for the zero-permission media-picker showcase.
#[component]
pub fn MediaPickerShowcaseApp() -> impl View {
    let _group = LayoutGroup::provide("media-picker-showcase");
    let mode = LocalSignal::new(ShowcaseMode::MorphPopover);
    let popover = LocalSignal::new(PopoverStage::Closed);
    let sheet_open = LocalSignal::new(false);
    let sheet_detent = LocalSignal::new(1u8);
    let sheet_tab = LocalSignal::new(SheetTab::Gallery);
    let camera_permission_granted = LocalSignal::new(false);
    let selected_ids: LocalSignal<Vec<String>> = LocalSignal::new(Vec::new());

    let morph_cfg = SharedElementConfig::new().content(SharedContentMode::ScaleCorrect);
    let camera_live_cfg = SharedElementConfig::new().content(SharedContentMode::LiveTransfer);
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

    let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "media-picker-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(20.0)
                        .gap(16.0)
                        .bg(t.surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    Node(style: TypedStyle::row().gap(8.0)) {
                        {mode_tabs}
                    }
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                        Badge(
                            test_id: "badge-camera-mode",
                            variant: move || {
                                if camera_permission_granted.get() {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || {
                                if camera_permission_granted.get() {
                                    "Camera: LiveTransfer Ready".to_owned()
                                } else {
                                    "Zero-Permission Mode".to_owned()
                                }
                            },
                        )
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
                        Badge(
                            test_id: "badge-selected-count",
                            variant: BadgeVariant::Accent,
                            label: move || format!("Selected: {}", selected_ids.get().len()),
                        )
                    }
                }

                Node(
                    style: TypedStyle::col()
                        .flex_grow(1.0)
                        .justify(FlexJustify::FlexEnd)
                        .gap(12.0),
                ) {
                    if mode.get() == ShowcaseMode::MorphPopover {
                        if popover.get() == PopoverStage::Menu {
                            Node(
                                test_id: "popover-menu-card",
                                style: TypedStyle::col()
                                    .width_px(220.0)
                                    .padding(12.0)
                                    .gap(8.0)
                                    .radius(18.0)
                                    .bg(ColorRgba::rgb(31, 34, 42)),
                                with: layout_id_modifier("attachment-morph", morph_cfg),
                            ) {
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
                            Node(
                                test_id: "embedded-photos-card",
                                style: TypedStyle::col()
                                    .width_px(340.0)
                                    .height_px(300.0)
                                    .padding(12.0)
                                    .gap(10.0)
                                    .radius(22.0)
                                    .bg(ColorRgba::rgb(26, 29, 36)),
                                with: (
                                    table_effect(
                                        move || popover.get(),
                                        move |tx, node, _: &PopoverStage| {
                                            tx.edit::<MediaPicker>(node)
                                                .picker_id(nativeview_media_picker::MediaPickerId(1))
                                                .border_radius_dp(18.0)
                                                .interactive(true);
                                        },
                                    ),
                                    layout_id_modifier("attachment-morph", morph_cfg),
                                ),
                            ) {
                                Node(
                                    style: TypedStyle::row()
                                        .justify(FlexJustify::SpaceBetween)
                                        .align(FlexAlign::Center),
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
                                Node(
                                    style: TypedStyle::row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0),
                                ) {
                                    {build_sample_grid_tiles(selected_ids)}
                                }
                            }
                        } else if popover.get() == PopoverStage::InlineCamera {
                            Node(
                                test_id: "inline-camera-card",
                                style: TypedStyle::col()
                                    .width_px(340.0)
                                    .height_px(300.0)
                                    .padding(12.0)
                                    .gap(10.0)
                                    .radius(22.0)
                                    .bg(ColorRgba::rgb(22, 25, 32)),
                                with: (
                                    table_effect(
                                        move || camera_permission_granted.get(),
                                        move |tx, node, &granted| {
                                            tx.edit::<CameraPreviewTable>(node)
                                                .session_id(nativeview_camera::CameraSessionId(if granted { 1 } else { 0 }));
                                        },
                                    ),
                                    layout_id_modifier("attachment-morph", camera_live_cfg),
                                ),
                            ) {
                                Node(
                                    style: TypedStyle::row().justify(FlexJustify::SpaceBetween),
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

                        Node(
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .gap(10.0)
                                .padding(10.0)
                                .radius(24.0),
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
                        if sheet_open.get() {
                            Node(
                                test_id: "detent-sheet-card",
                                style: TypedStyle::col()
                                    .width_pct(100.0)
                                    .height_px(if sheet_detent.get() >= 2 { 420.0 } else { 260.0 })
                                    .padding(14.0)
                                    .gap(12.0)
                                    .radius(24.0)
                                    .bg(ColorRgba::rgb(24, 27, 34)),
                                with: table_effect(
                                    move || (sheet_open.get(), sheet_tab.get()),
                                    move |tx, node, _: &(bool, SheetTab)| {
                                        tx.edit::<MediaPicker>(node)
                                            .picker_id(nativeview_media_picker::MediaPickerId(1))
                                            .border_radius_dp(18.0)
                                            .interactive(true);
                                    },
                                ),
                            ) {
                                Node(
                                    style: TypedStyle::row()
                                        .justify(FlexJustify::SpaceBetween)
                                        .align(FlexAlign::Center),
                                ) {
                                    Text(move || format!("Recents — {}", sheet_tab.get().label()))
                                    Node(style: TypedStyle::row().gap(6.0)) {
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

                                Node(
                                    style: TypedStyle::row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .flex_grow(1.0)
                                        .gap(8.0),
                                ) {
                                    if sheet_tab.get() == SheetTab::Gallery {
                                        {build_sample_grid_tiles(selected_ids)}
                                    } else {
                                        Text(move || format!("{} zero-permission sheet content", sheet_tab.get().label()))
                                    }
                                }

                                Node(
                                    style: TypedStyle::row()
                                        .justify(FlexJustify::SpaceAround)
                                        .gap(6.0),
                                ) {
                                    {build_sheet_tab_buttons(sheet_tab, tab_pill_cfg)}
                                }
                            }
                        }

                        Node(
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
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
