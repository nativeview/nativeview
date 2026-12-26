//! `module-media-picker`: photos of the device for something that is for sale.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_app::use_direct_host;
use nativeview_media_picker::{DirectMediaPickerClient, MediaFilter, MediaPickerOptions, PickedMedia};
use nativeview_reactive::{LocalSignal, ReadSignal, SharedSignal, create_effect, untrack, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Image, ImageFit, ImageSrc, use_theme};
use nativeview_view::{For, View, component, view};

const MOST: usize = 4;

#[component]
pub fn ListingPhotos() -> impl View {
    let host = use_direct_host();
    let photos = LocalSignal::new(Vec::<PickedMedia>::new());

    let answer = SharedSignal::new(None::<Result<Vec<PickedMedia>, NvModStatus>>);
    let answered = use_shared_signal(&answer);
    create_effect(move || {
        // Closing the picker answers with no photos.
        if let Some(Ok(picked)) = answered.get() {
            untrack(|| photos.with_mut(|photos| photos.extend(picked)));
        }
    });

    let add = move |()| {
        let Some(picker) = host.client::<DirectMediaPickerClient>() else { return };
        let answer = answer.clone();
        let options = MediaPickerOptions {
            filter: MediaFilter::Images,
            max_selection: (MOST - photos.peek().len()) as u32,
            ordered_selection: true,
            include_thumbnails: false,
            preselected_asset_ids: Vec::new(),
        };
        picker.pick_media(options, Box::new(move |picked| _ = answer.set(Some(picked))));
    };

    let tile = move |photo: ReadSignal<PickedMedia>| {
        let photo = photo.peek();
        let id = photo.asset_id.clone();
        view! {
            Node(style: TypedStyle::col().align_items(FlexAlign::Center).gap(4.0)) {
                Image(
                    test_id: format!("photo-{id}"),
                    src: ImageSrc::Url(photo.uri_or_path),
                    alt: "Photo of the chair",
                    fit: ImageFit::Cover,
                    nv_style: move || TypedStyle::new()
                        .width_px(136.0)
                        .height_px(102.0)
                        .radius(10.0)
                        .bg(use_theme().surface.sunken),
                )
                Button(
                    label: "Remove",
                    test_id: format!("photo-{id}-remove"),
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    on_press: move |()| photos.with_mut(|photos| photos.retain(|photo| photo.asset_id != id)),
                )
            }
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(300.0).max_width_pct(100.0).gap(14.0)) {
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                Node(style: TypedStyle::col().gap(2.0)) {
                    Text(
                        "Oak chair, $45",
                        style: move || TypedStyle::new()
                            .font_size(17.0)
                            .font_weight(600)
                            .color(use_theme().text.primary),
                    )
                    Text(
                        move || match photos.get().len() {
                            0 => "No photos yet".to_owned(),
                            count => format!("{count} of {MOST} photos"),
                        },
                        test_id: "photo-count",
                        style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.secondary),
                    )
                }
                Button(
                    label: "Add photos",
                    test_id: "photo-add",
                    disabled: move || photos.get().len() >= MOST,
                    on_press: add,
                )
            }
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(12.0)) {
                {For::new(move || photos.get(), |photo: &PickedMedia| photo.asset_id.clone(), tile)}
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("media_picker.rs"), "demo")
}

#[component]
pub fn ModuleMediaPickerDemo() -> impl View {
    DemoPanel::new("pg-mod-media-picker-root").demo(ListingPhotos::new()).build()
}
