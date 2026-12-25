//! `module-image`: one photo as the cover and the avatar of a profile.

use nativeview_docs::{DemoPanel, demo_choice};

use super::media_url;
use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Image, ImageFit, ImageSrc, ObjectPosition, ViewBox, use_theme};
use nativeview_view::{View, component, view};

#[component]
pub fn ProfileHeader(
    photo: String,
    fit: LocalSignal<ImageFit>,
    position: LocalSignal<ObjectPosition>,
) -> impl View {
    let src = ImageSrc::Url(photo);
    let avatar = src.clone();

    view! {
        Node(style: TypedStyle::col().width_pct(100.0).align_items(FlexAlign::Center)) {
            Image(
                test_id: "profile-cover",
                src: src,
                alt: "A lake between mountains at sunset",
                fit: fit,
                position: position,
                nv_style: move || TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(180.0)
                    .radius(12.0)
                    .bg(use_theme().surface.sunken),
            )
            Image(
                test_id: "profile-avatar",
                src: avatar,
                alt: "Profile picture",
                // Only the part around the sun.
                view_box: ViewBox::new(0.5, 0.2, 0.32, 0.48),
                nv_style: move || TypedStyle::new()
                    .position_relative()
                    .width_px(88.0)
                    .height_px(88.0)
                    .margin_top(-44.0)
                    .radius(44.0)
                    .border(4.0, use_theme().surface.base),
            )
            Text(
                "Mara Lind",
                style: move || TypedStyle::new()
                    .margin_top(8.0)
                    .font_size(18.0)
                    .font_weight(600)
                    .color(use_theme().text.primary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("image.rs"), "demo")
}

#[component]
pub fn ModuleImageDemo() -> impl View {
    const FITS: [(ImageFit, &str, &str); 3] = [
        (ImageFit::Cover, "cover", "Cover"),
        (ImageFit::Contain, "contain", "Contain"),
        (ImageFit::Fill, "fill", "Fill"),
    ];
    const POSITIONS: [(ObjectPosition, &str, &str); 3] = [
        (ObjectPosition::TOP, "top", "Top"),
        (ObjectPosition::CENTER, "center", "Center"),
        (ObjectPosition::BOTTOM, "bottom", "Bottom"),
    ];
    let fit = LocalSignal::new(ImageFit::Cover);
    let position = LocalSignal::new(ObjectPosition::CENTER);
    DemoPanel::new("pg-mod-image-root")
        .control(demo_choice("pg-mod-image-fit", "Fit", &FITS, move || fit.get(), move |f| fit.set(f)))
        .control(demo_choice("pg-mod-image-position", "Position", &POSITIONS, move || position.get(), move |p| position.set(p)))
        .demo(ProfileHeader::new(media_url("lake.jpg"), fit, position))
        .fill()
        .build()
}
