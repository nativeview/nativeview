//! Unstyled compound Sheet / Drawer primitive (`sheet::{Root, Trigger, Backdrop, Content, Title,
//! Description, Close, SheetSide}`).

use nativeview_reactive::{provide_context, try_use_context, Callback};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{component, AnyView, ChildrenFn, ModifierList, OptProp, OptTextProp, Prop, View};

use super::dialog;

/// Edge of the viewport from which a [`Root`] sheet slides in.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SheetSide {
    /// Slides in from the trailing/right edge.
    #[default]
    Right = 0,
    /// Slides in from the leading/left edge.
    Left = 1,
    /// Slides in from the top edge.
    Top = 2,
    /// Slides in from the bottom edge.
    Bottom = 3,
}

#[derive(Clone, Copy)]
struct SheetSideContext(SheetSide);

/// Reads the active [`SheetSide`] inside a [`Root`] sheet subtree.
#[inline]
pub fn use_sheet_side() -> SheetSide {
    try_use_context::<SheetSideContext>().map_or(SheetSide::Right, |c| c.0)
}

/// Root provider for a compound Sheet (built directly over [`dialog::Root`]).
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default)] side: SheetSide,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    provide_context(SheetSideContext(side));
    let mut b = dialog::Root::builder()
        .open(open)
        .default_open(default_open)
        .close_on_escape(close_on_escape)
        .close_on_backdrop(close_on_backdrop)
        .id(id)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

/// Interactive trigger opening the enclosing [`Root`] sheet.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Trigger::builder()
        .disabled(disabled)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Backdrop scrim rendered while the sheet is open.
#[component]
pub fn Backdrop(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    dialog::Backdrop::builder()
        .test_id(test_id)
        .class(class)
        .nv_style(nv_style)
        .build()
}

/// Sheet content panel mounted in the modal overlay layer while open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    dialog::Content::builder()
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .children(children)
        .build()
}

/// Accessible sheet title.
#[component]
pub fn Title(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Title::builder()
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Accessible sheet description.
#[component]
pub fn Description(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Description::builder()
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Interactive button closing the enclosing [`Root`] sheet.
#[component]
pub fn Close(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    dialog::Close::builder()
        .disabled(disabled)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}
