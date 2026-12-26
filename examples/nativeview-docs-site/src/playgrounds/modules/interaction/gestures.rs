//! `module-gestures`: photos to swipe through, pinch, and like with a double tap.

use nativeview_docs::DemoPanel;

use crate::playgrounds::modules::media::media_url;
use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_gestures::PanConfig;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_motion::value::{use_motion_value, with_delay, with_sequence, with_spring};
use nativeview_motion::{MotionValue, NodeMotionExt, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;
use nativeview_tables::tables::AriaTriState;
use nativeview_ui::{Icon, IconButton, IconSize, IconSource, Image, ImageSrc, use_theme};
use nativeview_view::{AnyView, View, component, view};

const PREVIOUS: SvgPicture = svg_picture!("assets/media/chevron-left.svg");
const NEXT: SvgPicture = svg_picture!("assets/media/chevron-right.svg");
const HEART: SvgPicture = svg_picture!("assets/media/heart.svg");
const HEART_FILLED: SvgPicture = svg_picture!("assets/media/heart-filled.svg");

const SIZE: (f32, f32) = (300.0, 200.0);

/// The photo to show when a finger lets go: a quick flick is enough, a slow drag has to go
/// halfway.
fn photo_after(current: usize, count: usize, moved: f32, velocity: f32) -> usize {
    let expected = moved + velocity * 0.2;
    if expected < -SIZE.0 / 2.0 {
        (current + 1).min(count - 1)
    } else if expected > SIZE.0 / 2.0 {
        current.saturating_sub(1)
    } else {
        current
    }
}

/// How far the photos follow the finger: past the first and the last one they resist.
fn follow(current: usize, count: usize, moved: f32) -> f32 {
    let at_end = (current == 0 && moved > 0.0) || (current + 1 == count && moved < 0.0);
    if at_end { moved * 0.25 } else { moved }
}

#[component]
pub fn PhotoAlbum(photos: Vec<(String, &'static str)>) -> impl View {
    let count = photos.len();
    let current = LocalSignal::new(0usize);
    let liked = LocalSignal::new(vec![false; count]);
    let x = use_motion_value(0.0);
    let heart = use_motion_value(0.0);
    let zooms: Vec<MotionValue<f32>> = photos.iter().map(|_| use_motion_value(1.0)).collect();

    let show = move |photo: usize| {
        current.set(photo);
        x.animate(with_spring(-(photo as f32) * SIZE.0, SpringSpec::snappy()));
    };
    // Only sideways, so the page still scrolls up and down.
    let drag = Gesture::pan()
        .config(|_| PanConfig::horizontal())
        .on_update(move |pan| {
            let photo = current.peek();
            x.set(-(photo as f32) * SIZE.0 + follow(photo, count, pan.translation_x));
        })
        .on_end(move |pan| show(photo_after(current.peek(), count, pan.translation_x, pan.velocity_x)))
        .on_cancel(move |_| show(current.peek()));
    let pinch = {
        let zooms = zooms.clone();
        let zoom = move || zooms[current.peek()];
        let end = zoom.clone();
        Gesture::pinch()
            .on_update(move |pinch| zoom().set(pinch.scale.clamp(0.8, 3.0)))
            .on_finalize(move |_| end().animate(with_spring(1.0, SpringSpec::snappy())))
    };
    let like = move |like: bool| {
        let mut all = liked.peek();
        all[current.peek()] = like;
        liked.set(all);
    };
    let is_liked = move || liked.get()[current.get()];

    let photos: Vec<AnyView> = photos
        .into_iter()
        .zip(zooms)
        .map(|((url, alt), zoom)| {
            AnyView::new(view! {
                Node(
                    style: TypedStyle::new().width_px(SIZE.0).height_px(SIZE.1).flex_shrink(0.0).overflow_clip(),
                ) {
                    Node(motion_scale: zoom, style: TypedStyle::new().width_px(SIZE.0).height_px(SIZE.1)) {
                        Image(
                            src: ImageSrc::Url(url),
                            alt: alt,
                            nv_style: TypedStyle::new().width_pct(100.0).height_pct(100.0),
                        )
                    }
                }
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(SIZE.0).gap(8.0)) {
            Node(
                test_id: "album",
                on_double_tap: move |_| {
                    like(true);
                    let (grow, shrink) = (SpringSpec::bouncy(), SpringSpec::snappy());
                    heart.animate(with_sequence([
                        with_spring(1.0, grow),
                        with_delay(300, with_spring(0.0, shrink)),
                    ]));
                },
                gesture: drag,
                simultaneous_gesture: pinch,
                style: TypedStyle::new()
                    .position_relative()
                    .width_px(SIZE.0)
                    .height_px(SIZE.1)
                    .radius(12.0)
                    .overflow_clip(),
            ) {
                Node(test_id: "album-photos", motion_x: x, style: TypedStyle::row().width_px(SIZE.0 * count as f32)) {
                    {photos}
                }
                Node(
                    motion_scale: heart,
                    style: TypedStyle::row()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .width_px(SIZE.0)
                        .height_px(SIZE.1)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center),
                ) {
                    Icon(icon: IconSource::from(HEART_FILLED), size: IconSize::Px(88.0), tint: ColorRgba::WHITE)
                }
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                IconButton(
                    accessibility_label: "Previous photo",
                    test_id: "album-previous",
                    disabled: move || current.get() == 0,
                    on_press: move |()| show(current.peek().saturating_sub(1)),
                ) {
                    Icon(icon: IconSource::from(PREVIOUS))
                }
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0)) {
                    IconButton(
                        accessibility_label: "Like",
                        aria_pressed: move || Some(AriaTriState::from(is_liked())),
                        test_id: "album-like",
                        on_press: move |()| like(!liked.peek()[current.peek()]),
                    ) {
                        Icon(icon: move || IconSource::from(if is_liked() { HEART_FILLED } else { HEART }))
                    }
                    Text(
                        move || format!("{} of {count}", current.get() + 1),
                        test_id: "album-position",
                        style: move || TypedStyle::new().font_size(14.0).color(use_theme().text.secondary),
                    )
                }
                IconButton(
                    accessibility_label: "Next photo",
                    test_id: "album-next",
                    disabled: move || current.get() + 1 == count,
                    on_press: move |()| show((current.peek() + 1).min(count - 1)),
                ) {
                    Icon(icon: IconSource::from(NEXT))
                }
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("gestures.rs"), "demo")
}

#[component]
pub fn ModuleGesturesDemo() -> impl View {
    let photos = vec![
        (media_url("lake.jpg"), "A lake between mountains at sunset"),
        (media_url("dunes.jpg"), "Sand dunes with a cactus in the morning"),
        (media_url("night.jpg"), "A hut in the snow under northern lights"),
    ];
    DemoPanel::new("pg-mod-gestures-root").demo(PhotoAlbum::new(photos)).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flick_or_a_long_drag_changes_the_photo() {
        assert_eq!(photo_after(0, 3, -40.0, -900.0), 1, "a short, quick flick");
        assert_eq!(photo_after(0, 3, -160.0, 0.0), 1, "a slow drag past the middle");
        assert_eq!(photo_after(1, 3, 160.0, 0.0), 0);
        assert_eq!(photo_after(1, 3, -60.0, 0.0), 1, "a short, slow drag goes back");
        assert_eq!(photo_after(1, 3, -200.0, 900.0), 1, "flicked back before letting go");
    }

    #[test]
    fn the_album_ends_at_the_first_and_the_last_photo() {
        assert_eq!(photo_after(0, 3, 300.0, 2_000.0), 0);
        assert_eq!(photo_after(2, 3, -300.0, -2_000.0), 2);
        assert_eq!(follow(0, 3, 200.0), 50.0);
        assert_eq!(follow(2, 3, -200.0), -50.0);
        assert_eq!(follow(0, 3, -100.0), -100.0);
        assert_eq!(follow(1, 3, 100.0), 100.0);
    }
}
