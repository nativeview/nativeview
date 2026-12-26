//! `module-animated-icons`: the actions below a post.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::FlexAlign;
use nativeview_lottie::LottieAsset;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaTriState;
use nativeview_ui::{
    AnimatedIcon, AnimatedIconSource, AnimatedIconTrigger, IconButton, IconRenderingMode, IconSize,
};
use nativeview_view::{View, component, view};

/// A button whose icon plays forward when it turns on and back when it turns off.
#[component]
fn ToggleIcon(
    label: &'static str,
    icon: LottieAsset,
    color: LocalSignal<IconRenderingMode>,
    test_id: &'static str,
) -> impl View {
    let on = LocalSignal::new(false);

    view! {
        IconButton(
            accessibility_label: label,
            aria_pressed: move || Some(AriaTriState::from(on.get())),
            test_id: test_id,
            nv_style: TypedStyle::new().width_px(64.0).height_px(64.0),
            on_press: move |()| on.set(!on.peek()),
        ) {
            AnimatedIcon(
                icon: AnimatedIconSource::from(icon),
                size: IconSize::Px(44.0),
                rendering_mode: color,
                trigger: move || AnimatedIconTrigger::Active(on.get()),
            )
        }
    }
}

#[component]
pub fn PostActions(
    like: LottieAsset,
    save: LottieAsset,
    follow: LottieAsset,
    color: LocalSignal<IconRenderingMode>,
) -> impl View {
    view! {
        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(16.0)) {
            ToggleIcon(label: "Like", icon: like, color: color, test_id: "post-like")
            ToggleIcon(label: "Save", icon: save, color: color, test_id: "post-save")
            ToggleIcon(label: "Follow", icon: follow, color: color, test_id: "post-follow")
        }
    }
}
// endregion: demo

macro_rules! signature_icon {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packages/modules/animated-icons/catalog/signature/",
            $name,
            ".json"
        ))
    };
}

const LIKE: &str = signature_icon!("heart");
const SAVE: &str = signature_icon!("bookmark");
const FOLLOW: &str = signature_icon!("bell");

pub(super) fn source() -> &'static str {
    region(include_str!("animated_icons.rs"), "demo")
}

fn post_actions(color: LocalSignal<IconRenderingMode>) -> Option<PostActions> {
    let icon = |json| LottieAsset::from_json(json).ok();
    Some(PostActions::new(icon(LIKE)?, icon(SAVE)?, icon(FOLLOW)?, color))
}

#[component]
pub fn ModuleAnimatedIconsDemo() -> impl View {
    const COLORS: [(IconRenderingMode, &str, &str); 3] = [
        (IconRenderingMode::Multicolor, "multicolor", "Multicolor"),
        (IconRenderingMode::Monochrome, "monochrome", "Text color"),
        (IconRenderingMode::Hierarchical, "hierarchical", "Shades"),
    ];
    let color = LocalSignal::new(IconRenderingMode::Multicolor);
    DemoPanel::new("pg-mod-animated-icons-root")
        .control(demo_choice("pg-mod-animated-icons-color", "Color", &COLORS, move || color.get(), move |c| color.set(c)))
        .demo(post_actions(color))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_compile() {
        for json in [LIKE, SAVE, FOLLOW] {
            assert!(LottieAsset::from_json(json).is_ok());
        }
    }
}
