//! Playgrounds of the media modules (`animated-icons`, `icons`, `image`, `lottie`, `media-fit`, `video`), in the `pg_media` chunk, and the files
//! demos load (`assets/media/`, served as `/assets/docs/media/`).

mod animated_icons;
mod icons;
mod image;
mod lottie;
#[path = "fit.rs"]
mod media_fit;
mod video;

use crate::playgrounds::source::demo_source;
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry, try_use_docs_state};
use nativeview_view::{AnyView, define_split_view};

/// URL of `assets/media/<file>` on this site.
pub(crate) fn media_url(file: &str) -> String {
    let path = format!("/assets/docs/media/{file}");
    match try_use_docs_state() {
        Some(docs) => docs.with_untracked(|state| state.config.resolve_asset_href(&path)),
        None => path,
    }
}

const IMAGE: u8 = 0;
const LOTTIE: u8 = 1;
const VIDEO: u8 = 2;
const ANIMATED_ICONS: u8 = 3;
const ICONS: u8 = 4;
const MEDIA_FIT: u8 = 5;

define_split_view!(
    pg_media_split,
    "pg_media",
    |kind: u8| match kind {
        IMAGE => AnyView::new(image::ModuleImageDemo::new()),
        LOTTIE => AnyView::new(lottie::ModuleLottieDemo::new()),
        VIDEO => AnyView::new(video::ModuleVideoDemo::new()),
        ANIMATED_ICONS => AnyView::new(animated_icons::ModuleAnimatedIconsDemo::new()),
        ICONS => AnyView::new(icons::ModuleIconsDemo::new()),
        MEDIA_FIT => AnyView::new(media_fit::ModuleMediaFitDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_media", |reg| {
            nativeview_slider_web::register(reg);
            nativeview_checkbox_web::register(reg);
            // Starts the page's player, which gives a connected `<video>` its source.
            let _ = nativeview_video_web::web_video();
            nativeview_video_web::register_video_web_tables(reg);
            reg.register(nativeview_lottie_web::LottieWebSystem::new());
        });
        let _ = cx;
    }
);

pub(super) fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new("module-animated-icons", "Animated Icons", demo_source(animated_icons::FILE))
            .with_description("Turn the actions of a post on and off, and change how their icons are colored.")
            .with_default_height(240),
        || pg_media_split(ANIMATED_ICONS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-icons", "Icons", demo_source(icons::FILE))
            .with_description("Find an icon by name, also with a typo, and see the arrows turn around from right to left.")
            .with_default_height(400),
        || pg_media_split(ICONS),
    );
    reg.register_split(
        PlaygroundMeta::new("module-media-fit", "Media Fit", demo_source(media_fit::FILE))
            .with_description("Choose the part of a photo that becomes the profile picture.")
            .with_default_height(320),
        || pg_media_split(MEDIA_FIT),
    );
    reg.register_split(
        PlaygroundMeta::new("module-image", "Image", demo_source(image::FILE))
            .with_description("Change how the cover photo fills its frame and which part stays visible.")
            .with_default_height(380),
        || pg_media_split(IMAGE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-lottie", "Lottie", demo_source(lottie::FILE))
            .with_description("Play the check mark again, or drag through it.")
            .with_default_height(320),
        || pg_media_split(LOTTIE),
    );
    reg.register_split(
        PlaygroundMeta::new("module-video", "Video", demo_source(video::FILE))
            .with_description("Play a short clip and change how it fills its frame.")
            .with_default_height(400),
        || pg_media_split(VIDEO),
    );
}
