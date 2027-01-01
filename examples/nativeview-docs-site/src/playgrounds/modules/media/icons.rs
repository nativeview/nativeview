//! `module-icons`: finding an icon of a pack by name.

use nativeview_docs::{DemoPanel, demo_toggle};
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;
use nativeview_ui::{IconFlags, OwnedIconPack};

use crate::playgrounds::source::file_region;

// region: demo
use std::sync::Arc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{Icon, IconRegistry, IconSize, IconSource, Input, provide_icon_registry, use_theme};
use nativeview_view::{AnyView, Match, View, component, view};

/// Names in the pack `app` that contain `query`, or the closest ones when it has a typo.
fn find_icons(icons: &IconRegistry, query: &str) -> Vec<String> {
    let query = query.trim().to_lowercase();
    let mut names = icons.list_pack_names("app");
    names.sort();
    names.retain(|name| name.contains(&query));
    if names.is_empty() { icons.suggest("app", &query, 3) } else { names }
}

#[component]
fn IconTile(name: String) -> impl View {
    let (test_id, icon) = (format!("icon-{name}"), IconSource::from(format!("app:{name}")));
    view! {
        Node(
            test_id: test_id,
            style: TypedStyle::col().width_pct(25.0).align_items(FlexAlign::Center).gap(6.0).padding_y(10.0),
        ) {
            // Arrows point the other way in right-to-left layouts.
            Icon(icon: icon, size: IconSize::Lg)
            Text(
                name,
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
            )
        }
    }
}

#[component]
pub fn IconPicker(icons: Arc<IconRegistry>, right_to_left: LocalSignal<bool>) -> impl View {
    let query = LocalSignal::new(String::new());
    provide_icon_registry(Arc::clone(&icons));

    let results = Match::new(
        move || find_icons(&icons, &query.get()),
        |names: &Vec<String>| {
            if names.is_empty() {
                return AnyView::new(view! { Text("No icon with this name.") });
            }
            let tiles: Vec<AnyView> = names.iter().map(|name| AnyView::new(IconTile::new(name.clone()))).collect();
            AnyView::new(tiles)
        },
    );

    view! {
        Node(
            style: move || TypedStyle::col()
                .width_pct(100.0)
                .gap(12.0)
                .color(use_theme().text.primary)
                .direction(if right_to_left.get() { LayoutDirection::Rtl } else { LayoutDirection::Ltr }),
        ) {
            Input(
                test_id: "find-icon",
                label: "Find an icon",
                placeholder: "arrow",
                value: move || query.get(),
                on_change: move |text: String| query.set(text),
            )
            Node(
                test_id: "icon-results",
                style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).min_height_px(200.0),
            ) {
                {results}
            }
        }
    }
}
// endregion: demo

const ICONS: [(&str, SvgPicture, IconFlags); 12] = [
    ("arrow-left", svg_picture!("../../packages/framework/docs/assets/icons/arrow-left.svg"), IconFlags::MIRROR_RTL),
    ("arrow-right", svg_picture!("../../packages/framework/docs/assets/icons/arrow-right.svg"), IconFlags::MIRROR_RTL),
    ("book-open", svg_picture!("../../packages/framework/docs/assets/icons/book-open.svg"), IconFlags::NONE),
    ("check", svg_picture!("../../packages/framework/docs/assets/icons/check.svg"), IconFlags::NONE),
    ("copy", svg_picture!("../../packages/framework/docs/assets/icons/copy.svg"), IconFlags::NONE),
    ("link", svg_picture!("../../packages/framework/docs/assets/icons/link.svg"), IconFlags::NONE),
    ("menu", svg_picture!("../../packages/framework/docs/assets/icons/menu.svg"), IconFlags::NONE),
    ("moon", svg_picture!("../../packages/framework/docs/assets/icons/moon.svg"), IconFlags::NONE),
    ("pencil", svg_picture!("../../packages/framework/docs/assets/icons/pencil.svg"), IconFlags::NONE),
    ("search", svg_picture!("../../packages/framework/docs/assets/icons/search.svg"), IconFlags::NONE),
    ("smartphone", svg_picture!("../../packages/framework/docs/assets/icons/smartphone.svg"), IconFlags::NONE),
    ("sun", svg_picture!("../../packages/framework/docs/assets/icons/sun.svg"), IconFlags::NONE),
];

pub(super) fn source() -> &'static str {
    file_region(file!(), "demo")
}

fn registry() -> Option<Arc<IconRegistry>> {
    let mut pack = nativeview_icons::IconPackBuilder::new("app").license_spdx("ISC");
    for (name, picture, flags) in &ICONS {
        pack.add_icon(*name, picture, *flags).ok()?;
    }
    let registry = IconRegistry::new();
    registry.mount_pack(OwnedIconPack::from_bytes(pack.build().ok()?).ok()?);
    Some(Arc::new(registry))
}

#[component]
pub fn ModuleIconsDemo() -> impl View {
    let right_to_left = LocalSignal::new(false);
    DemoPanel::new("pg-mod-icons-root")
        .control(demo_toggle("pg-mod-icons-rtl", "Right to left", right_to_left))
        .demo(registry().map(|icons| IconPicker::new(icons, right_to_left)))
        .fill()
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_names_and_forgives_typos() {
        let icons = registry().expect("the pack");
        assert_eq!(find_icons(&icons, "").len(), ICONS.len());
        assert_eq!(find_icons(&icons, " Arrow "), ["arrow-left", "arrow-right"]);
        assert_eq!(find_icons(&icons, "serch"), ["search"]);
        assert!(find_icons(&icons, "zzzzzzzzzz").is_empty());
    }
}
