//! Tier-2 portable zero-linker dev component constructor registration for
//! `nativeview-primitives` (`origins` feature only).
//!
//! Registers every concrete `pub #[component]` compiled under the active Cargo feature set
//! without linker sections or `.rlib` dead-stripping (identical on native and `wasm32`).

use core::sync::atomic::{AtomicBool, Ordering};

static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Registers all concrete `nativeview-primitives` components enabled by the active Cargo features
/// into `nativeview_view::origins::template` so Studio's Insert picker and live `NewComponent`
/// templates can instantiate them before they have ever been mounted once.
///
/// Idempotent and thread-safe; subsequent calls are a single relaxed atomic load.
pub fn register_dev_components() {
    if REGISTERED.load(Ordering::Relaxed) || REGISTERED.swap(true, Ordering::AcqRel) {
        return;
    }

    // Core unconditional primitives
    crate::focus::FocusScopeProvider::__nv_register_dev_component();
    crate::presentation::PresentationPolicyProvider::__nv_register_dev_component();
    crate::widgets::forms::dropzone::Root::__nv_register_dev_component();
    crate::widgets::forms::field::Root::__nv_register_dev_component();
    crate::widgets::forms::field::Label::__nv_register_dev_component();
    crate::widgets::forms::field::Control::__nv_register_dev_component();
    crate::widgets::forms::field::Description::__nv_register_dev_component();
    crate::widgets::forms::field::Error::__nv_register_dev_component();
    crate::widgets::rotary_dial::Root::__nv_register_dev_component();
    crate::widgets::selection_area::SelectionArea::__nv_register_dev_component();
    crate::widgets::slider::Root::__nv_register_dev_component();
    crate::widgets::slider::Track::__nv_register_dev_component();
    crate::widgets::slider::Range::__nv_register_dev_component();
    crate::widgets::slider::Thumb::__nv_register_dev_component();

    #[cfg(feature = "button")]
    {
        crate::pressable::Pressable::__nv_register_dev_component();
        crate::widgets::accordion::Root::__nv_register_dev_component();
        crate::widgets::accordion::Item::__nv_register_dev_component();
        crate::widgets::accordion::Trigger::__nv_register_dev_component();
        crate::widgets::accordion::Content::__nv_register_dev_component();
        crate::widgets::collapsible::Root::__nv_register_dev_component();
        crate::widgets::collapsible::Trigger::__nv_register_dev_component();
        crate::widgets::collapsible::Content::__nv_register_dev_component();
        crate::widgets::dialog::Root::__nv_register_dev_component();
        crate::widgets::dialog::Trigger::__nv_register_dev_component();
        crate::widgets::dialog::Backdrop::__nv_register_dev_component();
        crate::widgets::dialog::Content::__nv_register_dev_component();
        crate::widgets::dialog::Title::__nv_register_dev_component();
        crate::widgets::dialog::Description::__nv_register_dev_component();
        crate::widgets::dialog::Close::__nv_register_dev_component();
        crate::widgets::menu::Root::__nv_register_dev_component();
        crate::widgets::menu::Trigger::__nv_register_dev_component();
        crate::widgets::menu::Content::__nv_register_dev_component();
        crate::widgets::menu::Item::__nv_register_dev_component();
        crate::widgets::menu::Separator::__nv_register_dev_component();
        crate::widgets::menu::Sub::__nv_register_dev_component();
        crate::widgets::menu::SubTrigger::__nv_register_dev_component();
        crate::widgets::menu::SubContent::__nv_register_dev_component();
        crate::widgets::overlays::toast::Provider::__nv_register_dev_component();
        crate::widgets::overlays::toast::Viewport::__nv_register_dev_component();
        crate::widgets::overlays::toast::Root::__nv_register_dev_component();
        crate::widgets::overlays::toast::Title::__nv_register_dev_component();
        crate::widgets::overlays::toast::Description::__nv_register_dev_component();
        crate::widgets::overlays::toast::Action::__nv_register_dev_component();
        crate::widgets::overlays::toast::Close::__nv_register_dev_component();
        crate::widgets::popover::Root::__nv_register_dev_component();
        crate::widgets::popover::Trigger::__nv_register_dev_component();
        crate::widgets::popover::Content::__nv_register_dev_component();
        crate::widgets::popover::Close::__nv_register_dev_component();
        crate::widgets::radio_group::Root::__nv_register_dev_component();
        crate::widgets::radio_group::Item::__nv_register_dev_component();
        crate::widgets::radio_group::Indicator::__nv_register_dev_component();
        crate::widgets::select::Root::__nv_register_dev_component();
        crate::widgets::select::Trigger::__nv_register_dev_component();
        crate::widgets::select::Value::__nv_register_dev_component();
        crate::widgets::select::Content::__nv_register_dev_component();
        crate::widgets::select::Item::__nv_register_dev_component();
        crate::widgets::select::ItemIndicator::__nv_register_dev_component();
        crate::widgets::sheet::Root::__nv_register_dev_component();
        crate::widgets::sheet::Trigger::__nv_register_dev_component();
        crate::widgets::sheet::Backdrop::__nv_register_dev_component();
        crate::widgets::sheet::Content::__nv_register_dev_component();
        crate::widgets::sheet::Handle::__nv_register_dev_component();
        crate::widgets::sheet::Title::__nv_register_dev_component();
        crate::widgets::sheet::Description::__nv_register_dev_component();
        crate::widgets::sheet::Close::__nv_register_dev_component();
        crate::widgets::sheet::SheetPresenter::__nv_register_dev_component();
        crate::widgets::switch::Root::__nv_register_dev_component();
        crate::widgets::switch::Thumb::__nv_register_dev_component();
        crate::widgets::tabs::Root::__nv_register_dev_component();
        crate::widgets::tabs::List::__nv_register_dev_component();
        crate::widgets::tabs::Trigger::__nv_register_dev_component();
        crate::widgets::tabs::Panel::__nv_register_dev_component();
    }

    #[cfg(all(feature = "button", feature = "text-input"))]
    {
        crate::widgets::forms::combobox::Item::__nv_register_dev_component();
        crate::widgets::forms::combobox::Empty::__nv_register_dev_component();
        crate::widgets::forms::combobox::Root::__nv_register_dev_component();
        crate::widgets::forms::combobox::Input::__nv_register_dev_component();
        crate::widgets::forms::combobox::Trigger::__nv_register_dev_component();
        crate::widgets::forms::combobox::Content::__nv_register_dev_component();
        crate::widgets::forms::number_field::Root::__nv_register_dev_component();
        crate::widgets::forms::number_field::Input::__nv_register_dev_component();
        crate::widgets::forms::number_field::ScrubArea::__nv_register_dev_component();
        crate::widgets::forms::number_field::Increment::__nv_register_dev_component();
        crate::widgets::forms::number_field::Decrement::__nv_register_dev_component();
        crate::widgets::forms::tag_input::Root::__nv_register_dev_component();
        crate::widgets::forms::tag_input::Input::__nv_register_dev_component();
        crate::widgets::forms::tag_input::TagList::__nv_register_dev_component();
        crate::widgets::forms::tag_input::Tag::__nv_register_dev_component();
        crate::widgets::forms::tag_input::TagRemove::__nv_register_dev_component();
    }

    #[cfg(feature = "checkbox")]
    {
        crate::widgets::checkbox::Root::__nv_register_dev_component();
        crate::widgets::checkbox::Indicator::__nv_register_dev_component();
    }

    #[cfg(feature = "context-menu")]
    {
        crate::widgets::overlays::context_menu::Preview::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Accessory::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Deferred::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Item::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::CheckboxItem::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Group::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Label::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Separator::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Sub::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::SubTrigger::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::SubContent::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Root::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Trigger::__nv_register_dev_component();
        crate::widgets::overlays::context_menu::Content::__nv_register_dev_component();
    }

    #[cfg(feature = "overlays")]
    {
        crate::widgets::hover_card::Group::__nv_register_dev_component();
        crate::widgets::hover_card::Root::__nv_register_dev_component();
        crate::widgets::hover_card::Trigger::__nv_register_dev_component();
        crate::widgets::hover_card::Content::__nv_register_dev_component();
        crate::widgets::tooltip::Group::__nv_register_dev_component();
        crate::widgets::tooltip::Root::__nv_register_dev_component();
        crate::widgets::tooltip::Trigger::__nv_register_dev_component();
        crate::widgets::tooltip::Content::__nv_register_dev_component();
    }

    #[cfg(feature = "text-input")]
    {
        crate::widgets::forms::pin_input::Root::__nv_register_dev_component();
        crate::widgets::forms::pin_input::Group::__nv_register_dev_component();
        crate::widgets::forms::pin_input::Separator::__nv_register_dev_component();
        crate::widgets::forms::pin_input::Slot::__nv_register_dev_component();
    }
}
