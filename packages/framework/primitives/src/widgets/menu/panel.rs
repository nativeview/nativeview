//! Shared anchored surface for the two cascading menu primitives.

use nativeview_interop::traits::{Locale, try_use_trait};
use nativeview_reactive::{Callback, CopyProp, LocalSignal};
use nativeview_tables::tables::{
    AriaRole, Interaction, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
};
use nativeview_view::{AriaProps, Node, Prop, table_effect};

use crate::overlay::with_overlay_close;

/// Returns `true` when the ambient [`Locale`] trait is right-to-left.
#[inline]
pub(crate) fn is_rtl_locale() -> bool {
    try_use_trait::<Locale>().is_some_and(|l| l.is_rtl())
}

/// Returns `(open_key, close_key)` for cascading submenu keyboard navigation in LTR or RTL.
#[inline]
pub(crate) const fn submenu_arrow_keys(is_rtl: bool) -> (&'static str, &'static str) {
    if is_rtl {
        ("ArrowLeft", "ArrowRight")
    } else {
        ("ArrowRight", "ArrowLeft")
    }
}

/// Returns `true` when `key` is a submenu-close key (`ArrowLeft` in LTR, `ArrowRight` in RTL,
/// or a platform close-request key such as `Escape` / `GoBack`), regardless of auto-repeat state.
#[inline]
pub(crate) fn is_submenu_close_trigger_key(key: &str, is_rtl: bool) -> bool {
    let (_, close_key) = submenu_arrow_keys(is_rtl);
    key == close_key || nativeview_abi::is_close_request_key(key)
}

/// Returns `true` for a non-repeat key that closes one submenu level (`ArrowLeft` in LTR,
/// `ArrowRight` in RTL, or a platform close-request key such as `Escape` / `GoBack`).
#[inline]
pub(crate) fn is_submenu_close_key(key: &str, repeat: bool, is_rtl: bool) -> bool {
    !repeat && is_submenu_close_trigger_key(key, is_rtl)
}

/// Returns `true` for a held auto-repeat press of a submenu-close key (`ArrowLeft`/`ArrowRight`
/// or `Escape`/`GoBack`), which must be consumed so holding never closes extra levels or leaks
/// to ancestors or page scroll.
#[inline]
pub(crate) fn is_submenu_close_repeat(key: &str, repeat: bool, is_rtl: bool) -> bool {
    repeat && is_submenu_close_trigger_key(key, is_rtl)
}

#[cfg(feature = "overlays")]
pub(crate) use crate::hover_intent::is_hover_pointer;
#[cfg(not(feature = "overlays"))]
pub(crate) const fn is_hover_pointer(pointer_type: u8) -> bool {
    pointer_type != nativeview_abi::NV_POINTER_TYPE_TOUCH
}

/// Touch generates an enter before the press. Only an already-held contact
/// scrubbing across the menu should open a panel on enter.
pub(crate) fn opens_on_enter(event: &nativeview_store::ValidatedEvent<'_>) -> bool {
    is_hover_pointer(event.pointer_type()) || event.pointer_buttons() != 0
}

#[cfg(feature = "web-html")]
pub(crate) fn invoker(mods: &mut nativeview_view::ModifierList, id: &str) {
    use nativeview_web_html::{
        ButtonType, HtmlFormControl, HtmlInvoker, HtmlSemantics, PopoverAction, SemanticElement,
    };
    let target = format!("{id}-content");
    mods.push(nativeview_view::table_fn(move |tx, node| {
        // Register the trigger as the browser's invoker too. Otherwise mouseup
        // light-dismisses a hover-opened popover before its click is delivered.
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Button))
            .popover_action(Some(PopoverAction::Show));
        tx.edit::<HtmlFormControl>(node)
            .button_type(Some(ButtonType::Button));
        tx.edit::<HtmlInvoker>(node).popover_target(&target);
    }));
}

// Leave focus and events in the logical tree. Each panel paints and receives hits
// in its own top layer, anchored to the scrolled trigger in the preceding layer.
pub(crate) fn submenu(
    node: Node,
    id: &str,
    anchor: String,
    open: LocalSignal<bool>,
    close: Callback<()>,
) -> Node {
    let node = node
        .debug_id(format!("{id}-content"))
        .aria(AriaProps::new().role(AriaRole::Menu))
        .with(table_effect(
            Prop::Derived(Box::new(is_rtl_locale)),
            move |tx, node, &rtl| {
                tx.edit::<Interaction>(node)
                    .focusable(true)
                    .tab_index(Some(-1))
                    .roving_focus_group(true);
                tx.edit::<Overlay>(node)
                    .layer(OverlayLayer::Menu)
                    .anchor_id(&anchor)
                    .return_focus_id(&anchor)
                    .placement(if rtl {
                        OverlayPlacement::LeftStart
                    } else {
                        OverlayPlacement::RightStart
                    })
                    .options(
                        OverlayFlags::OPEN
                            | OverlayFlags::FLIP
                            | OverlayFlags::SHIFT
                            | OverlayFlags::LIGHT_DISMISS
                            | OverlayFlags::CLOSE_ON_ESCAPE,
                    );
                #[cfg(feature = "web-html")]
                {
                    use nativeview_web_html::{HtmlSemantics, PopoverMode};
                    tx.edit::<HtmlSemantics>(node)
                        .popover(Some(PopoverMode::Auto))
                        .data_nv_open(true);
                }
            },
        ));
    with_overlay_close(node, CopyProp::from_derived(move || open.get()), close)
}
