//! Unstyled compound ContextMenu primitive (`context_menu::{Root, Trigger, Content, Item,
//! CheckboxItem, Sub, SubTrigger, SubContent, Group, Label, Separator, Preview,
//! AuxiliaryPreview, Deferred}`) modeled on native `UIContextMenuInteraction` / `UIMenu` /
//! `NSMenu` (`react-native-ios-context-menu`) and Radix ContextMenu.
//!
//! Supports:
//! - Right-click (`InteractionEvent::ContextMenu`) and long-press activation
//! - [`PresentationPolicy`] (`Custom`, `NativePopup`, `Native`) with structured
//!   [`ContextMenuModel`] for native `UIContextMenuInteraction` / `NSMenu` / `HMENU` / `QMenu`
//! - [`MenuActionAttributes`] (`DESTRUCTIVE`, `DISABLED`, `HIDDEN`, `KEEPS_MENU_PRESENTED`)
//! - [`MenuItemState`] (`Off`, `On`, `Mixed`) for checkable items
//! - Nested [`Sub`] submenus and inline [`Group`] sections
//! - [`Deferred`] async menu elements (`UIDeferredMenuElement` equivalent)
//! - [`Preview`] (`PreviewConfig`: `Default` vs `Custom`, `PreviewCommitStyle::{Dismiss, Pop}`)
//! - [`AuxiliaryPreview`] companion reaction bar / toolbar anchored beside the preview

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction, OverlayLayer};
use nativeview_view::{
    component, use_controlled_signal, AnyModifier, AnyView, AriaProps, ChildrenFn,
    ControlledSignal, ModifierList, Node, OptProp, OptTextProp, Prop, Show, TypedEventModifier,
    View,
};

use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close, CloseLatch};
use crate::presentation::{
    use_presentation_mode, PresentationCaps, PresentationMode, PresentationPolicy,
};
use crate::pressable::Pressable;

/// Native `UIMenuElement.Attributes`-compatible bitflags for context menu actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct MenuActionAttributes(u8);

impl MenuActionAttributes {
    /// Standard action with no special attributes.
    pub const NONE: Self = Self(0);
    /// Renders with destructive styling (`UIMenuElement.Attributes.destructive`).
    pub const DESTRUCTIVE: Self = Self(1 << 0);
    /// Prevents activation (`UIMenuElement.Attributes.disabled`).
    pub const DISABLED: Self = Self(1 << 1);
    /// Hides the item from presentation (`UIMenuElement.Attributes.hidden`).
    pub const HIDDEN: Self = Self(1 << 2);
    /// Keeps the menu open after selecting this action (iOS 16+ `keepsMenuPresented`).
    pub const KEEPS_MENU_PRESENTED: Self = Self(1 << 3);

    /// Combines two attribute sets.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `true` when all bits in `flag` are set.
    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }
}

/// Tri-state selection indicator for checkable context menu items (`UIMenuElement.State`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MenuItemState {
    /// Unchecked.
    #[default]
    Off = 0,
    /// Checked (`✓`).
    On = 1,
    /// Mixed / indeterminate (`-`).
    Mixed = 2,
}

/// How the context menu preview commits when tapped (`UIContextMenuInteractionCommitStyle`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PreviewCommitStyle {
    /// Dismisses the context menu without navigating.
    #[default]
    Dismiss = 0,
    /// Pops / expands the preview into the destination view.
    Pop = 1,
}

/// Preview target configuration for native iOS/macOS and custom context menus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewConfig {
    /// Use a custom [`Preview`] subtree instead of the wrapped trigger view.
    pub custom: bool,
    /// Corner radius applied to the lifted preview card (in points).
    pub border_radius: Option<f32>,
    /// Behavior when the user taps the lifted preview.
    pub commit_style: PreviewCommitStyle,
}

impl Default for PreviewConfig {
    fn default() -> Self {
        Self {
            custom: false,
            border_radius: None,
            commit_style: PreviewCommitStyle::Dismiss,
        }
    }
}

/// Lifecycle state for a [`Deferred`] async menu element (`UIDeferredMenuElement`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeferredState {
    /// Not yet requested (menu has not opened).
    #[default]
    Idle,
    /// Menu opened; asynchronous provider is loading items.
    Loading,
    /// Items resolved and ready to display.
    Ready,
    /// Provider failed to load items.
    Error,
}

/// Declarative menu tree node used to project a [`ContextMenuModel`] onto native OS menus
/// (`UIContextMenuInteraction`, `NSMenu`, Win32 `HMENU`, GTK `GMenu`, Qt `QMenu`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextMenuNode {
    /// Leaf clickable or checkable action.
    Action {
        /// Unique action identifier.
        id: String,
        /// Primary title.
        title: String,
        /// Optional subtitle (iOS 15+ `discoverabilityTitle` / `subtitle`).
        subtitle: Option<String>,
        /// Optional platform icon / SF Symbol name.
        icon: Option<String>,
        /// Action attributes (`DESTRUCTIVE`, `DISABLED`, `HIDDEN`, `KEEPS_MENU_PRESENTED`).
        attributes: MenuActionAttributes,
        /// Checkmark state.
        state: MenuItemState,
    },
    /// Nested submenu or inline section (`inline = true` maps to `UIMenu.Options.displayInline`).
    Submenu {
        /// Submenu title.
        title: String,
        /// Whether items render inline separated by dividers instead of a nested drill-down.
        inline: bool,
        /// Child menu nodes.
        children: Vec<ContextMenuNode>,
    },
    /// Async placeholder resolved lazily when the menu opens (`UIDeferredMenuElement`).
    Deferred {
        /// Unique deferred element identifier passed to the loader callback.
        deferred_id: String,
        /// Optional placeholder label shown while loading.
        loading_label: Option<String>,
    },
    /// Visual divider between sections.
    Separator,
}

/// Portable, platform-neutral context menu descriptor backing native menu presentation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ContextMenuModel {
    /// Optional menu header title.
    pub title: Option<String>,
    /// Optional menu subtitle.
    pub subtitle: Option<String>,
    /// Preview configuration.
    pub preview: PreviewConfig,
    /// Top-level menu elements.
    pub items: Vec<ContextMenuNode>,
}

#[derive(Clone)]
struct ContextMenuContext {
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    presentation: PresentationMode,
    preview_config: PreviewConfig,
    content_id: String,
    on_preview_press: Option<Callback<()>>,
}

impl ContextMenuContext {
    fn set_open(&self, next: bool) {
        if next {
            if !untrack(|| self.open.get()) {
                self.open.set(true);
            }
        } else {
            let s = self.open.clone();
            let _ = self.latch.close(move || s.set(false));
        }
    }
}

#[derive(Clone)]
struct SubmenuContext {
    open: LocalSignal<bool>,
}

/// Returns the resolved [`PresentationMode`] for the enclosing [`Root`] context menu.
#[inline]
pub fn use_context_menu_presentation() -> PresentationMode {
    try_use_context::<ContextMenuContext>().map_or(PresentationMode::Custom, |c| c.presentation)
}

/// Returns the active [`PreviewConfig`] for the enclosing [`Root`] context menu.
#[inline]
pub fn use_context_menu_preview_config() -> PreviewConfig {
    try_use_context::<ContextMenuContext>()
        .map_or_else(PreviewConfig::default, |c| c.preview_config)
}

/// Root provider coordinating open state, [`PresentationPolicy`], and [`PreviewConfig`] for a
/// compound ContextMenu.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] preview: PreviewConfig,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_preview_press: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig.clone();
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base = use_instance_id("nv-context-menu", explicit.as_deref());
    let mode = untrack(|| use_presentation_mode(presentation.get(), PresentationCaps::ALL));

    provide_context(ContextMenuContext {
        open: open_sig,
        latch,
        presentation: mode,
        preview_config: preview,
        content_id: format!("{base}-content"),
        on_preview_press,
    });

    children
}

/// Target region that opens the enclosing [`Root`] context menu on right-click / secondary-press.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    if let Some(c) = ctx {
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::ContextMenu,
            listener: Rc::new(move |_| {
                if !untrack(|| dis_copy.get()) {
                    c.set_open(true);
                }
            }),
        }));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("context-menu-trigger")
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Custom lifted preview slot rendered while the context menu is open (mirrors
/// `previewConfig: { previewType: 'CUSTOM' }` in `react-native-ios-context-menu`).
#[component]
pub fn Preview(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let ctx_press = ctx.clone();
        let mut node = Node::new()
            .data_slot("context-menu-preview")
            .class(move || class_copy.get())
            .on_press(move |_| {
                if let Some(c) = ctx_press.as_ref() {
                    if let Some(cb) = c.on_preview_press {
                        let _ = cb.try_call(());
                    }
                    c.set_open(false);
                }
            });
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Companion reaction bar / quick-action slot rendered alongside [`Preview`] while open
/// (mirrors `renderAuxiliaryPreview` in `react-native-ios-context-menu`).
#[component]
pub fn AuxiliaryPreview(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut node = Node::new()
            .data_slot("context-menu-auxiliary-preview")
            .class(move || class_copy.get());
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Popup context menu surface mounted in the popover overlay layer while open (`role="menu"`).
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        let mut cid = None;
        let mut close_hook = None;
        if let Some(c) = ctx.as_ref() {
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            let c_close = c.clone();
            let on_close = Callback::new(move |()| c_close.set_open(false));
            mods.extend_list(overlay_modifiers(
                OverlayLayer::Popover,
                open_copy,
                CopyProp::from_static(true),
                CopyProp::from_static(true),
            ));
            cid = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("context-menu-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .class(move || class_copy.get())
            .with(mods);
        if let Some(id) = cid {
            node = node.debug_id(id);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Actionable item inside [`Content`] supporting [`MenuActionAttributes`] (including
/// `DESTRUCTIVE`, `DISABLED`, `HIDDEN`, and `KEEPS_MENU_PRESENTED`).
#[component]
pub fn Item(
    #[prop(default)] attributes: MenuActionAttributes,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let hidden = attributes.contains(MenuActionAttributes::HIDDEN);
    let disabled = attributes.contains(MenuActionAttributes::DISABLED);
    let keeps_open = attributes.contains(MenuActionAttributes::KEEPS_MENU_PRESENTED);

    let on_press = Callback::new(move |()| {
        if let Some(cb) = on_select {
            let _ = cb.try_call(());
        }
        if !keeps_open
            && let Some(c) = ctx.as_ref()
        {
            c.set_open(false);
        }
    });

    if hidden {
        return AnyView::new(());
    }

    AnyView::new(
        Pressable::builder()
            .disabled(disabled)
            .role(AriaRole::MenuItem)
            .on_press(on_press)
            .test_id(test_id)
            .data_slot("context-menu-item")
            .class(class)
            .nv_style(nv_style)
            .with(with)
            .children(children)
            .build(),
    )
}

/// Checkable context menu item (`role="menuitemcheckbox"`, [`MenuItemState`]).
#[component]
pub fn CheckboxItem(
    #[prop(default)] state: Prop<MenuItemState>,
    #[prop(default)] attributes: MenuActionAttributes,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ContextMenuContext>();
    let state_copy = state.into_copy();
    let disabled = attributes.contains(MenuActionAttributes::DISABLED);
    let keeps_open = attributes.contains(MenuActionAttributes::KEEPS_MENU_PRESENTED);
    let aria_checked = OptProp::Derived(Box::new(move || {
        Some(match state_copy.get() {
            MenuItemState::Off => AriaTriState::False,
            MenuItemState::On => AriaTriState::True,
            MenuItemState::Mixed => AriaTriState::Mixed,
        })
    }));
    let on_press = Callback::new(move |()| {
        if let Some(cb) = on_select {
            let _ = cb.try_call(());
        }
        if !keeps_open
            && let Some(c) = ctx.as_ref()
        {
            c.set_open(false);
        }
    });
    Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::MenuItem)
        .aria_checked(aria_checked)
        .on_press(on_press)
        .test_id(test_id)
        .data_slot("context-menu-checkbox-item")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Inline section grouping related context menu items (`UIMenu.Options.displayInline`).
#[component]
pub fn Group(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("context-menu-group")
        .aria(AriaProps::new().role(AriaRole::Group))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Section header label inside a [`Group`] or [`Content`].
#[component]
pub fn Label(
    #[prop(default)] class: Prop<StyleSpec>,
    children: AnyView,
) -> impl View {
    Node::new()
        .data_slot("context-menu-label")
        .class(class)
        .child(children)
}

/// Visual separator between context menu groups (`role="separator"`).
#[component]
pub fn Separator(#[prop(default)] class: Prop<StyleSpec>) -> impl View {
    Node::new()
        .data_slot("context-menu-separator")
        .aria(AriaProps::new().role(AriaRole::Separator))
        .class(class)
}

/// Nested submenu container (`Sub` + `SubTrigger` + `SubContent`).
#[component]
pub fn Sub(children: AnyView) -> impl View {
    provide_context(SubmenuContext {
        open: LocalSignal::new(false),
    });
    children
}

/// Trigger toggling the enclosing [`Sub`] submenu.
#[component]
pub fn SubTrigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let sub = try_use_context::<SubmenuContext>();
    let on_press = sub.map(|s| {
        Callback::new(move |()| {
            let cur = untrack(|| s.open.get());
            s.open.set(!cur);
        })
    });
    let mut b = Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::MenuItem)
        .data_slot("context-menu-sub-trigger")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Content surface for an open [`Sub`] submenu.
#[component]
pub fn SubContent(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let sub = try_use_context::<SubmenuContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_open = Prop::Derived(Box::new(move || sub.as_ref().is_some_and(|s| s.open.get())));
    Show::new(is_open, move || {
        let mut node = Node::new()
            .data_slot("context-menu-sub-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .class(move || class_copy.get());
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Deferred async menu element (`UIDeferredMenuElement` equivalent): invokes `on_request` lazily
/// when mounted inside an open menu, showing `loading` while `state == DeferredState::Loading`
/// and `children` once `state == DeferredState::Ready`.
#[component]
pub fn Deferred(
    state: Prop<DeferredState>,
    #[prop(optional, strip_option, into)] on_request: Option<Callback<()>>,
    loading: ChildrenFn,
    children: ChildrenFn,
) -> impl View {
    let state_copy = state.into_copy();
    if untrack(|| state_copy.get()) == DeferredState::Idle
        && let Some(cb) = on_request
    {
        let _ = cb.try_call(());
    }
    let is_ready = Prop::Derived(Box::new(move || state_copy.get() == DeferredState::Ready));
    let is_loading = Prop::Derived(Box::new(move || {
        matches!(state_copy.get(), DeferredState::Idle | DeferredState::Loading)
    }));
    Node::new()
        .data_slot("context-menu-deferred")
        .child(Show::new(is_loading, move || loading.call()))
        .child(Show::new(is_ready, move || children.call()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_action_attributes_bitflags_and_model_work() {
        let attrs = MenuActionAttributes::DESTRUCTIVE.union(MenuActionAttributes::KEEPS_MENU_PRESENTED);
        assert!(attrs.contains(MenuActionAttributes::DESTRUCTIVE));
        assert!(attrs.contains(MenuActionAttributes::KEEPS_MENU_PRESENTED));
        assert!(!attrs.contains(MenuActionAttributes::DISABLED));

        let model = ContextMenuModel {
            title: Some("Message".into()),
            subtitle: None,
            preview: PreviewConfig {
                custom: true,
                border_radius: Some(12.0),
                commit_style: PreviewCommitStyle::Pop,
            },
            items: vec![
                ContextMenuNode::Action {
                    id: "reply".into(),
                    title: "Reply".into(),
                    subtitle: None,
                    icon: Some("arrowshape.turn.up.left".into()),
                    attributes: MenuActionAttributes::NONE,
                    state: MenuItemState::Off,
                },
                ContextMenuNode::Deferred {
                    deferred_id: "ai-actions".into(),
                    loading_label: Some("Loading actions...".into()),
                },
            ],
        };
        assert_eq!(model.items.len(), 2);
    }
}
