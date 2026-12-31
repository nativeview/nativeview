//! Compiled source for the `MediaHeader` guide section and live demo `Code` tab.

use std::sync::Arc;

use nativeview_image::encode_rgba_png;
use nativeview_reactive::LocalSignal;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, View, component, view};

pub fn sample_cover_png() -> Arc<[u8]> {
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..32u32 {
        for x in 0..32u32 {
            let off = ((y * 32 + x) * 4) as usize;
            rgba[off] = (24 + x * 2).min(255) as u8;
            rgba[off + 1] = (92 + y * 3).min(255) as u8;
            rgba[off + 2] = 216;
            rgba[off + 3] = 255;
        }
    }
    Arc::from(encode_rgba_png(32, 32, &rgba).unwrap_or_default())
}

// region: media_header
#[component]
pub fn AlbumHeader(cover_bytes: Arc<[u8]>) -> impl View {
    let playing = LocalSignal::new(false);
    let saved = LocalSignal::new(false);
    let cover = ImageSrc::EncodedBytes(cover_bytes);

    view! {
        MediaHeader(
            eyebrow: "ALBUM",
            title: "Midnight Horizon",
            subtitle: "Nora Vance • 2026 • 11 tracks",
            artwork_src: cover,
            artwork_alt: "Midnight Horizon cover art",
            actions: AnyView::new(view! {
                Row(gap: 8.0) {
                    Button(
                        label: move || if playing.get() { "Pause" } else { "Play" },
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| playing.set(!playing.get()),
                    )
                    Button(
                        label: move || if saved.get() { "Saved" } else { "Save" },
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| saved.set(!saved.get()),
                    )
                }
            }),
        )
    }
}
// endregion: media_header
