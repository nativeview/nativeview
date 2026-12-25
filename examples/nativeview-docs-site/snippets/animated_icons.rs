//! Compiled source for the code blocks on `packages/modules/animated-icons/docs/index.mdx`.

// region: toggle
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::AriaTriState;
use nativeview_ui::{AnimatedIcon, AnimatedIconSource, AnimatedIconTrigger, IconButton};
use nativeview_view::{View, component, view};

#[component]
pub fn LikeButton() -> impl View {
    let liked = LocalSignal::new(false);

    view! {
        IconButton(
            test_id: "like",
            accessibility_label: "Like",
            aria_pressed: move || Some(AriaTriState::from(liked.get())),
            on_press: move |()| liked.set(!liked.peek()),
        ) {
            AnimatedIcon(
                icon: AnimatedIconSource::from("signature:heart"),
                trigger: move || AnimatedIconTrigger::Active(liked.get()),
            )
        }
    }
}
// endregion: toggle

// region: pack
use std::sync::Arc;

use nativeview_ui::{AnimatedIconRegistry, OwnedAnimatedIconPack, provide_animated_icon_registry};

/// Call this in your root component with the bytes of `signature.nvapack`.
pub fn provide_icons(pack: Vec<u8>) {
    let icons = AnimatedIconRegistry::new();
    match OwnedAnimatedIconPack::from_bytes(pack) {
        Ok(pack) => icons.mount_pack(pack),
        Err(error) => eprintln!("signature.nvapack: {error}"),
    }
    provide_animated_icon_registry(Arc::new(icons));
}
// endregion: pack
