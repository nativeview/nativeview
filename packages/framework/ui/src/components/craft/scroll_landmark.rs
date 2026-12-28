//! Themed [`ScrollLandmark`] pill button jumping to the top of a long feed and offering one-tap
//! restoration back to the previous scroll offset.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_primitives::craft::{
    ControlCursorRole, ScrollLandmarkAction, ScrollLandmarkHandle, ScrollLandmarkMode,
    use_cursor_policy,
};
use nativeview_primitives::is_activation_key;
use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    AriaProps, ModifierFn, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View, component,
};

use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Floating jump-to-top landmark control for long feeds that records the prior scroll offset and
/// offers one-tap restoration back to where the user was.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ScrollLandmark(
    /// Reactive [`ScrollLandmarkHandle`] fed by the feed's scroll events.
    handle: ScrollLandmarkHandle,
    /// Callback invoked with the target vertical scroll offset (`0.0` or restored `offset_px`).
    #[prop(optional, strip_option, into)]
    on_scroll_to: Option<Callback<f32>>,
    /// Button label in jump-to-top mode (default `"Back to top"`).
    #[prop(default)]
    jump_label: OptTextProp,
    /// Button label in restore mode (default `"Return where you were"`).
    #[prop(default)]
    restore_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let jump_label = jump_label.into_copy();
    let restore_label = restore_label.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let visible = Prop::Derived(Box::new(move || {
        handle.mode() != ScrollLandmarkMode::Hidden
    }));

    Show::new(visible, move || {
        let activate = move || {
            if let ScrollLandmarkAction::ScrollTo(target) = handle.activate()
                && let Some(cb) = on_scroll_to
            {
                let _ = cb.try_call(target);
            }
        };

        let arrow = TextProp::Derived(Box::new(move || match handle.mode() {
            ScrollLandmarkMode::RestorePrevious { .. } => Cow::Borrowed("↓"),
            _ => Cow::Borrowed("↑"),
        }));

        let label = TextProp::Derived(Box::new(move || match handle.mode() {
            ScrollLandmarkMode::RestorePrevious { .. } => restore_label
                .get()
                .unwrap_or(Cow::Borrowed("Return where you were")),
            _ => jump_label.get().unwrap_or(Cow::Borrowed("Back to top")),
        }));

        let a11y_label = OptTextProp::Derived(Box::new(move || match handle.mode() {
            ScrollLandmarkMode::RestorePrevious { .. } => Some(
                restore_label
                    .get()
                    .unwrap_or(Cow::Borrowed("Return where you were")),
            ),
            _ => Some(jump_label.get().unwrap_or(Cow::Borrowed("Back to top"))),
        }));

        Node::new()
            .test_id(test_id)
            .data_slot("scroll-landmark")
            .with(InteractionProps::new().focusable(true).tab_index(Some(0)))
            .with(with.call())
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .live(AriaLive::Polite)
                    .label(a11y_label),
            )
            .class(class)
            .style(move || {
                let theme = use_theme();
                let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                let focus_ring = theme.border.focus;
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .gap(6.0)
                    .padding_xy(12.0, 6.0)
                    .radius(999.0)
                    .bg(theme.surface.overlay)
                    .border(1.0, theme.border.default)
                    .color(theme.text.primary)
                    .font_size(theme.typography.label.size)
                    .font_weight(600)
                    .cursor(cursor)
                    .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0))
                    .merge_opt(nv_style.get().as_ref())
            })
            .on_press(move |_| activate())
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_activation_key(cx.event()) {
                    cx.stop_propagation();
                    activate();
                }
            })
            .child(
                Text(arrow)
                    .data_slot("scroll-landmark-arrow")
                    .aria(AriaProps::new().hidden(true)),
            )
            .child(Text(label).data_slot("scroll-landmark-label"))
    })
}
