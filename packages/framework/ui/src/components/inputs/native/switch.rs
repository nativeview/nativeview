//! Public [`NativeSwitch`] primitive emitting a zero-child [`LeafNode`] carrying `nv.toggle`.

use std::borrow::Cow;

use nativeview_abi::ColorRgba;
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
pub use nativeview_toggle::ToggleValue;
use nativeview_view::{ModifierList, OptProp, OptTextProp, Prop, View, component};

use crate::components::actions::ToggleAction;
use crate::parts::build_native_toggle_leaf;

#[inline]
fn is_toggle_key(ev: &nativeview_abi::ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && !ev.shift()
        && matches!(ev.key(), " " | "Space" | "Enter")
}

/// Native OS switch primitive emitting a child-free [`LeafNode`] carrying `nv.toggle`.
///
/// Native hosts mount their real OS switch widget (Web renders `<input type="checkbox" role="switch">`,
/// Skia renders via `ToggleSkiaSystem`). Caller-supplied `nv_style` is forwarded directly onto the
/// node without imposing shadow track/thumb children.
///
/// # Examples
///
/// ```
/// use nativeview_ui::NativeSwitch;
/// use nativeview_view::{view, IntoAnyView};
///
/// let _sw = view! {
///     NativeSwitch(checked: true, label: "Airplane Mode")
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeSwitch(
    #[prop(default = false)] checked: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option)] action: Option<ToggleAction>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let checked = checked.into_copy();
    let disabled = disabled.into_copy();
    let label_copy = label.into_copy();
    let tint = tint.into_copy();
    let toggle_row = Prop::Derived(Box::new(move || ToggleValue {
        checked: checked.get(),
        disabled: disabled.get(),
        label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
        tint: tint.get().map(nativeview_store::Rgba::from),
    }));
    // On `wasm32`, `should_prevent_default_widget_key` calls `preventDefault()` on Space for
    // `role="switch"` when a `KeyDown` listener is attached, and Enter does not synthesize clicks
    // on `<input type="checkbox">`, so `is_toggle_key` fires exactly once across Web and native.
    build_native_toggle_leaf(
        toggle_row,
        AriaRole::Switch,
        move || {
            Some(if checked.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        },
        checked,
        move || !checked.get(),
        is_toggle_key,
        disabled,
        label_copy,
        focusable.into_copy(),
        tab_index.into_copy(),
        name,
        value.into_copy(),
        on_change,
        action,
        id,
        aria_describedby.into_copy(),
        accessibility_label.into_copy(),
        test_id,
        nv_style.into_copy(),
        with,
    )
}
