//! `module-assets`: resolve bundled `asset://` URIs with path-traversal and encoding safety.

use nativeview_docs::{DemoPanel, try_use_docs_state};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_assets::asset_web_url_with_base;
use nativeview_reactive::LocalSignal;
use nativeview_resources::AssetError;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaTriState, FlexWrap, Overflow, TextOverflow, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Image, ImageSrc, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, View, component, view};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Entry {
    slug: &'static str,
    label: &'static str,
    uri: &'static str,
    alt: &'static str,
    has_file: bool,
}

const ENTRIES: [Entry; 5] = [
    Entry {
        slug: "lake",
        label: "Lake",
        uri: "asset://docs/media/lake.jpg",
        alt: "Mountain lake at sunrise",
        has_file: true,
    },
    Entry {
        slug: "dunes",
        label: "Dunes",
        uri: "asset://docs/media/dunes.jpg",
        alt: "Sunlit sand dunes",
        has_file: true,
    },
    Entry {
        slug: "night",
        label: "Night sky",
        uri: "asset://docs/media/night.jpg",
        alt: "Starry night sky over mountains",
        has_file: true,
    },
    Entry {
        slug: "spaces",
        label: "Spaces",
        uri: "asset://docs/media/lake view.jpg",
        alt: "Encoded space filename",
        has_file: false,
    },
    Entry {
        slug: "escape",
        label: "../secrets",
        uri: "asset://../secrets.env",
        alt: "Blocked path traversal",
        has_file: false,
    },
];

fn resolve_entry(entry: Entry, base: &str) -> Result<String, AssetError> {
    asset_web_url_with_base(entry.uri, base, None).unwrap_or(Err(AssetError::NotFound))
}

#[component]
pub fn AssetBrowser(asset_base: String) -> impl View {
    let selected = LocalSignal::new(0_usize);
    let base_for_preview = asset_base.clone();
    let base_for_url = asset_base;

    let chips: Vec<AnyView> = ENTRIES
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            AnyView::new(view! {
                Button(
                    label: entry.label,
                    test_id: format!("asset-pick-{}", entry.slug),
                    aria_pressed: move || Some(AriaTriState::from(selected.get() == idx)),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if selected.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| selected.set(idx),
                )
            })
        })
        .collect();

    let preview = Match::new(
        move || selected.get(),
        move |&idx: &usize| {
            let entry = ENTRIES[idx];
            match resolve_entry(entry, &base_for_preview) {
                Ok(url) if entry.has_file => AnyView::new(view! {
                    Image(
                        src: ImageSrc::Url(url),
                        alt: entry.alt,
                        test_id: "asset-preview-image",
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(176.0)
                            .radius(12.0),
                    )
                }),
                Ok(url) => AnyView::new(view! {
                    Node(
                        test_id: "asset-preview-encoded",
                        style: move || TypedStyle::col()
                            .min_width_px(0.0)
                            .height_px(176.0)
                            .padding(16.0)
                            .gap(6.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .radius(12.0)
                            .overflow_clip()
                            .border(1.0, use_theme().border.default)
                            .background(use_theme().surface.base),
                    ) {
                        Text(
                            "Validated & percent-encoded",
                            style: move || TypedStyle::new()
                                .font_size(14.0)
                                .font_weight(600)
                                .color(use_theme().text.primary),
                        )
                        Text(
                            url,
                            style: move || TypedStyle::new()
                                .max_width_pct(100.0)
                                .font_size(12.0)
                                .white_space(WhiteSpace::NoWrap)
                                .overflow(Overflow::Hidden)
                                .text_overflow(TextOverflow::Ellipsis)
                                .color(use_theme().status.accent.text),
                        )
                    }
                }),
                Err(err) => AnyView::new(view! {
                    Node(
                        test_id: "asset-preview-blocked",
                        style: move || TypedStyle::col()
                            .height_px(176.0)
                            .padding(16.0)
                            .gap(6.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .radius(12.0)
                            .border(1.0, use_theme().status.danger.border)
                            .background(use_theme().status.danger.subtle),
                    ) {
                        Text(
                            "Blocked before touching the network",
                            style: move || TypedStyle::new()
                                .font_size(14.0)
                                .font_weight(600)
                                .color(use_theme().status.danger.text),
                        )
                        Text(
                            format!("{err:?}"),
                            style: move || TypedStyle::new()
                                .font_size(12.0)
                                .color(use_theme().text.secondary),
                        )
                    }
                }),
            }
        },
    );

    view! {
        Node(style: TypedStyle::col().width_px(340.0).max_width_pct(100.0).gap(12.0)) {
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                {chips}
            }
            {preview}
            Node(
                style: move || TypedStyle::col()
                    .min_width_px(0.0)
                    .gap(4.0)
                    .padding_xy(12.0, 10.0)
                    .radius(10.0)
                    .border(1.0, use_theme().border.default)
                    .background(use_theme().surface.subtle),
            ) {
                Text(
                    move || ENTRIES[selected.get()].uri,
                    test_id: "asset-uri",
                    style: move || TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(600)
                        .white_space(WhiteSpace::NoWrap)
                        .overflow(Overflow::Hidden)
                        .text_overflow(TextOverflow::Ellipsis)
                        .color(use_theme().text.primary),
                )
                Text(
                    move || match resolve_entry(ENTRIES[selected.get()], &base_for_url) {
                        Ok(url) => format!("→ {url}"),
                        Err(err) => format!("Rejected ({err:?})"),
                    },
                    test_id: "asset-resolved",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new()
                        .font_size(12.0)
                        .white_space(WhiteSpace::NoWrap)
                        .overflow(Overflow::Hidden)
                        .text_overflow(TextOverflow::Ellipsis)
                        .color(use_theme().text.secondary),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("assets.rs"), "demo")
}

#[component]
pub fn ModuleAssetsDemo() -> impl View {
    let base = match try_use_docs_state() {
        Some(docs) => docs.with_untracked(|state| state.config.resolve_asset_href("/assets/")),
        None => "/assets/".to_owned(),
    };
    DemoPanel::new("pg-mod-assets-root")
        .demo(AssetBrowser::new(base))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_resolver_maps_bundled_photos_encodes_spaces_and_blocks_traversal() {
        assert_eq!(
            resolve_entry(ENTRIES[0], "/assets/").unwrap(),
            "/assets/docs/media/lake.jpg"
        );
        assert_eq!(
            resolve_entry(ENTRIES[3], "/assets/").unwrap(),
            "/assets/docs/media/lake%20view.jpg"
        );
        assert_eq!(
            resolve_entry(ENTRIES[4], "/assets/"),
            Err(AssetError::PathTraversal)
        );
    }
}
