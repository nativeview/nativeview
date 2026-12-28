//! Shared `view!` UI for the standalone `nativeview-assets` showcase.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_image::{ImageFit, ImageSrc};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::Image;
use nativeview_view::{View, component, view};

use crate::state::{PRESETS, evaluate_uri};

/// Stable `test_id` for the root showcase card.
pub const ASSETS_SURFACE: &str = "assets-surface";

fn chip_style(active: bool, rejected: bool) -> TypedStyle {
    let (bg, border) = if active {
        if rejected {
            (ColorRgba::rgb(127, 29, 29), ColorRgba::rgb(248, 113, 113))
        } else {
            (ColorRgba::rgb(14, 116, 144), ColorRgba::rgb(56, 189, 248))
        }
    } else {
        (ColorRgba::rgb(15, 23, 42), ColorRgba::rgb(71, 85, 105))
    };
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .padding_xy(10.0, 6.0)
        .bg(bg)
        .border(1.0, border)
        .radius(6.0)
        .color(ColorRgba::rgb(248, 250, 252))
        .font_size(12.0)
        .font_weight(600)
}

#[component]
fn PresetChip(idx: usize, active_idx: LocalSignal<usize>) -> impl View {
    let preset = PRESETS[idx];
    let is_rejected = evaluate_uri(preset.uri).web_url.is_err();

    view! {
        Node(
            test_id: format!("preset-{}", preset.id),
            style: move || chip_style(active_idx.get() == idx, is_rejected),
            on_press: move |_| active_idx.set(idx),
        ) {
            Text(preset.label)
        }
    }
}

/// Interactive `nativeview-assets` showcase root component.
#[component]
pub fn ShowcaseApp() -> impl View {
    let active_idx = LocalSignal::new(0usize);

    let root_style = TypedStyle::new()
        .flex_col()
        .gap(12.0)
        .padding(18.0)
        .width_px(720.0)
        .bg(ColorRgba::rgb(15, 23, 42))
        .border(1.0, ColorRgba::rgb(51, 65, 85))
        .radius(14.0);

    view! {
        Node(test_id: ASSETS_SURFACE, style: root_style) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center),
            ) {
                Text(
                    "NativeView Assets Showcase (asset:// Policy & Bundle Resolution)",
                    style: TypedStyle::new()
                        .color(ColorRgba::rgb(248, 250, 252))
                        .font_size(17.0)
                        .font_weight(700),
                )
            }

            Node(style: TypedStyle::card_panel(14.0, 10.0, 10.0, ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(51, 65, 85))) {
                Text(
                    "Select an asset:// URI preset (valid bundled paths vs rejected traversal/NUL probes)",
                    style: TypedStyle::new()
                        .color(ColorRgba::rgb(148, 163, 184))
                        .font_size(12.0)
                        .font_weight(600),
                )
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .gap(8.0)
                        .align_items(FlexAlign::Center),
                ) {
                    PresetChip(idx: 0usize, active_idx: active_idx)
                    PresetChip(idx: 1usize, active_idx: active_idx)
                    PresetChip(idx: 2usize, active_idx: active_idx)
                }
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .gap(8.0)
                        .align_items(FlexAlign::Center),
                ) {
                    PresetChip(idx: 3usize, active_idx: active_idx)
                    PresetChip(idx: 4usize, active_idx: active_idx)
                    PresetChip(idx: 5usize, active_idx: active_idx)
                }
            }

            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .gap(12.0)
                    .align_items(FlexAlign::Stretch),
            ) {
                Node(
                    style: TypedStyle::card_panel(14.0, 10.0, 10.0, ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(51, 65, 85))
                        .width_px(210.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center),
                ) {
                    Text(
                        "Rendered Image Preview",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(148, 163, 184))
                            .font_size(12.0)
                            .font_weight(600),
                    )
                    Image(
                        test_id: "asset-preview-image",
                        src: move || ImageSrc::Url(PRESETS[active_idx.get()].uri.to_string()),
                        alt: move || PRESETS[active_idx.get()].label.to_string(),
                        fit: ImageFit::Contain,
                        intrinsic_width: Some(160u16),
                        intrinsic_height: Some(96u16),
                        nv_style: TypedStyle::new()
                            .width_px(160.0)
                            .height_px(96.0)
                            .bg(ColorRgba::rgb(2, 6, 23))
                            .border(1.0, ColorRgba::rgb(71, 85, 105))
                            .radius(8.0),
                    )
                }

                Node(style: TypedStyle::card_panel(14.0, 10.0, 10.0, ColorRgba::rgb(30, 41, 59), ColorRgba::rgb(51, 65, 85)).flex_grow(1.0)) {
                    Text(
                        move || format!("URI: {}", PRESETS[active_idx.get()].uri),
                        test_id: "probe-uri",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(248, 250, 252))
                            .font_size(13.0)
                            .font_weight(600),
                    )
                    Text(
                        move || {
                            let probe = evaluate_uri(PRESETS[active_idx.get()].uri);
                            format!(
                                "strip_asset_scheme: {}",
                                probe.stripped.as_deref().unwrap_or("(none)")
                            )
                        },
                        test_id: "probe-stripped",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(148, 163, 184))
                            .font_size(12.0),
                    )
                    Text(
                        move || {
                            let probe = evaluate_uri(PRESETS[active_idx.get()].uri);
                            match probe.web_url {
                                Ok(url) => format!("asset_web_url: OK -> {url}"),
                                Err(err) => format!("asset_web_url: {err}"),
                            }
                        },
                        test_id: "probe-web-url",
                        style: move || {
                            let ok = evaluate_uri(PRESETS[active_idx.get()].uri).web_url.is_ok();
                            TypedStyle::new()
                                .color(if ok {
                                    ColorRgba::rgb(52, 211, 153)
                                } else {
                                    ColorRgba::rgb(248, 113, 113)
                                })
                                .font_size(12.0)
                                .font_weight(600)
                        },
                    )
                    Text(
                        move || PRESETS[active_idx.get()].note,
                        test_id: "probe-note",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(203, 213, 225))
                            .font_size(12.0),
                    )
                }
            }

            Node(
                test_id: "telemetry-bar",
                style: TypedStyle::new()
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .padding_xy(12.0, 8.0)
                    .bg(ColorRgba::rgb(2, 6, 23))
                    .border(1.0, ColorRgba::rgb(51, 65, 85))
                    .radius(8.0),
            ) {
                Text(
                    move || {
                        let preset = PRESETS[active_idx.get()];
                        let status = if evaluate_uri(preset.uri).web_url.is_ok() {
                            "VALID"
                        } else {
                            "REJECTED"
                        };
                        format!("Preset: {} | Status: {status}", preset.id)
                    },
                    test_id: "telemetry-status",
                    style: TypedStyle::new()
                        .color(ColorRgba::rgb(56, 189, 248))
                        .font_size(12.0)
                        .font_weight(600),
                )
                Text(
                    "Scheme: asset:// | Web Base: assets/",
                    style: TypedStyle::new()
                        .color(ColorRgba::rgb(148, 163, 184))
                        .font_size(12.0),
                )
            }
        }
    }
}
