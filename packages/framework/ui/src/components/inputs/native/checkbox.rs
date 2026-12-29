//! Public [`NativeCheckbox`] primitive emitting a zero-child [`LeafNode`] carrying `nv.checkbox`.

use std::borrow::Cow;

use nativeview_abi::ColorRgba;
pub use nativeview_checkbox::{CheckboxState, CheckboxValue};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{ModifierList, OptProp, OptTextProp, Prop, View, component};

use crate::components::actions::{ToggleAction, is_space_key};
use crate::parts::build_native_toggle_leaf;

/// Native OS tri-state checkbox primitive emitting a child-free [`LeafNode`] carrying
/// `nv.checkbox`.
///
/// Web renders `<input type="checkbox">` (with controlled `.checked` / `.indeterminate` IDL sync),
/// Skia paints via `CheckboxSkiaSystem`, and caller-supplied `nv_style` forwards directly onto the
/// node without imposing shadow box/label children.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeCheckbox(
    #[prop(default)] checked: Prop<CheckboxState>,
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
    let checkbox_row = Prop::Derived(Box::new(move || CheckboxValue {
        state: checked.get(),
        disabled: disabled.get(),
        label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
        tint: tint.get().map(nativeview_store::Rgba::from),
    }));
    let is_checked = Prop::Derived(Box::new(move || checked.get().is_checked())).into_copy();
    build_native_toggle_leaf(
        checkbox_row,
        AriaRole::Checkbox,
        move || {
            Some(match checked.get() {
                CheckboxState::Unchecked => AriaTriState::False,
                CheckboxState::Checked => AriaTriState::True,
                CheckboxState::Indeterminate => AriaTriState::Mixed,
            })
        },
        is_checked,
        move || checked.get().toggled_bool(),
        is_space_key,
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
