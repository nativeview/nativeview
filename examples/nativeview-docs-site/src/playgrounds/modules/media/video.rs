//! `module-video`: a clip with the player's own controls.

use nativeview_docs::{DemoPanel, demo_choice};

use super::media_url;
use crate::playgrounds::source::region;

// region: demo
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_video::{VideoPlayer, VideoResizeMode};
use nativeview_view::modifier::table_effect;
use nativeview_view::{AriaProps, Node, View, component};

#[component]
pub fn Clip(video: String, poster: String, fit: LocalSignal<VideoResizeMode>) -> impl View {
    Node::new()
        .test_id("clip-player")
        .aria(AriaProps::new().label("Sunset over a lake"))
        .with(table_effect(
            move || fit.get(),
            move |tx, node, &fit| {
                tx.edit::<VideoPlayer>(node)
                    .initial_src(&video)
                    .poster_uri(&poster)
                    .controls(true)
                    .fit(fit);
            },
        ))
        .style(|| {
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(300.0)
                .radius(12.0)
                .overflow_clip()
                .bg(use_theme().surface.sunken)
        })
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("video.rs"), "demo")
}

#[component]
pub fn ModuleVideoDemo() -> impl View {
    const FITS: [(VideoResizeMode, &str, &str); 2] =
        [(VideoResizeMode::Cover, "cover", "Cover"), (VideoResizeMode::Contain, "contain", "Contain")];
    let fit = LocalSignal::new(VideoResizeMode::Cover);
    DemoPanel::new("pg-mod-video-root")
        .control(demo_choice("pg-mod-video-fit", "Fit", &FITS, move || fit.get(), move |f| fit.set(f)))
        .demo(Clip::new(media_url("sunset.mp4"), media_url("lake.jpg"), fit))
        .fill()
        .build()
}
