//! `module-media-fit`: choosing the part of a photo that becomes the profile picture.

use nativeview_docs::{DemoPanel, demo_range};

use super::media_url;
use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{Image, ImageSrc, ViewBox};
use nativeview_view::{View, component, view};

/// Size of the photo in pixels, and of its preview.
const PHOTO: (f32, f32) = (1200.0, 800.0);
const PREVIEW: (f32, f32) = (192.0, 128.0);

/// The chosen square: `zoom` 1 is the largest that fits, `x` and `y` place it between 0 and 1.
#[derive(Clone, Copy, PartialEq)]
pub struct Crop {
    pub zoom: f32,
    pub x: f32,
    pub y: f32,
}

impl Crop {
    fn view_box(self) -> ViewBox {
        let (width, height) = PHOTO;
        let side = width.min(height) / self.zoom;
        ViewBox::from_px((width - side) * self.x, (height - side) * self.y, side, side, width, height)
    }
}

#[component]
pub fn ProfilePicture(photo: String, crop: LocalSignal<Crop>) -> impl View {
    let src = ImageSrc::Url(photo);
    let picture = src.clone();
    let frame = move || {
        let [x, y, width, height] =
            crop.get().view_box().resolve(PREVIEW.0, PREVIEW.1).unwrap_or_default();
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(x)
            .inset_top_px(y)
            .width_px(width)
            .height_px(height)
            .border(2.0, ColorRgba::WHITE)
            .radius(2.0)
    };

    view! {
        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(16.0)) {
            Node(style: TypedStyle::new().position_relative().flex_shrink(0.0).width_px(PREVIEW.0).height_px(PREVIEW.1)) {
                Image(
                    src: src,
                    alt: "A lake between mountains at sunset",
                    nv_style: TypedStyle::new().width_px(PREVIEW.0).height_px(PREVIEW.1).radius(8.0),
                )
                Node(test_id: "crop-frame", style: frame)
            }
            Image(
                test_id: "crop-picture",
                src: picture,
                alt: "Profile picture",
                view_box: move || crop.get().view_box(),
                nv_style: TypedStyle::new().flex_shrink(0.0).width_px(80.0).height_px(80.0).radius(40.0),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("media_fit.rs"), "demo")
}

#[component]
pub fn ModuleMediaFitDemo() -> impl View {
    let crop = LocalSignal::new(Crop { zoom: 1.6, x: 0.9, y: 0.4 });
    let set = move |change: fn(&mut Crop, f32), value: f64| {
        let mut next = crop.peek();
        change(&mut next, value as f32);
        crop.set(next);
    };
    DemoPanel::new("pg-mod-media-fit-root")
        .control(demo_range("pg-mod-media-fit-zoom", "Zoom", (1.0, 4.0, 0.1), move || f64::from(crop.get().zoom), move |v| set(|c, v| c.zoom = v, v)))
        .control(demo_range("pg-mod-media-fit-x", "Left to right", (0.0, 1.0, 0.01), move || f64::from(crop.get().x), move |v| set(|c, v| c.x = v, v)))
        .control(demo_range("pg-mod-media-fit-y", "Top to bottom", (0.0, 1.0, 0.01), move || f64::from(crop.get().y), move |v| set(|c, v| c.y = v, v)))
        .demo(ProfilePicture::new(media_url("lake.jpg"), crop))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crop_is_square_and_stays_inside_the_photo() {
        for zoom in [1.0, 1.6, 4.0] {
            for x in [0.0, 0.5, 1.0] {
                for y in [0.0, 0.5, 1.0] {
                    let [left, top, width, height] =
                        Crop { zoom, x, y }.view_box().resolve(PHOTO.0, PHOTO.1).expect("a crop");
                    assert!((width - height).abs() < 0.01 && (width - 800.0 / zoom).abs() < 0.01);
                    assert!(left >= -0.01 && left + width <= PHOTO.0 + 0.01);
                    assert!(top >= -0.01 && top + height <= PHOTO.1 + 0.01);
                }
            }
        }
    }
}
