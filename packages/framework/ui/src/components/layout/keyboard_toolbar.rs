//! Compound keyboard accessory toolbar ([`KeyboardToolbar`], [`KeyboardToolbarPrev`],
//! [`KeyboardToolbarNext`], [`KeyboardToolbarContent`], [`KeyboardToolbarDone`]) built on
//! [`crate::Theme`] tokens and `keep_focus_on_press(true)`.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, EdgeInsets, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, Interaction};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp,
    TraitValueScope, View,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::theme::use_theme;

/// Themed horizontal keyboard accessory toolbar with a top hairline border, safe-area horizontal
/// padding, toolbar semantics, and `keep_focus_on_press(true)`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KeyboardToolbar(
    /// Safe-area edges padded and consumed by the toolbar (defaults to horizontal edges).
    #[prop(default = SafeAreaEdges::HORIZONTAL)]
    safe_area: Prop<SafeAreaEdges>,
    /// Accessible label for the toolbar (defaults to `"Keyboard toolbar"`).
    #[prop(default)]
    accessibility_label: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Compound toolbar items (`KeyboardToolbarPrev`, `KeyboardToolbarNext`,
    /// `KeyboardToolbarContent`, `KeyboardToolbarDone`, or custom controls).
    children: AnyView,
) -> impl View {
    let safe_area = safe_area.into_copy();
    let accessibility_label = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let data_mod = crate::components::html_tables::html_data_attrs_mod(|| {
        vec![("role".to_owned(), "toolbar".to_owned())]
    });

    let aria_label = OptTextProp::Derived(Box::new(move || {
        Some(
            accessibility_label
                .get()
                .unwrap_or(Cow::Borrowed("Keyboard toolbar")),
        )
    }));

    let top_hairline = Node::new()
        .data_slot("keyboard-toolbar-border")
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .height_px(1.0)
                .bg(theme.border.subtle)
                .pointer_events_none()
        });

    let scoped_children = TraitValueScope::<SafeAreaInsets, _>::new(
        move || use_safe_area_insets().consuming(safe_area.get()),
        children,
    );

    Node::new()
        .test_id(test_id)
        .data_slot("keyboard-toolbar")
        .with(data_mod)
        .with(
            InteractionProps::new()
                .keep_focus_on_press(true)
                .roving_focus_group(true),
        )
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(aria_label)
                .orientation(AriaOrientation::Horizontal),
        )
        .style(move || {
            let theme = use_theme();
            let safe = use_safe_area_insets().masked(safe_area.get());
            let mut st = TypedStyle::new()
                .position_relative()
                .flex_row()
                .width_pct(100.0)
                .min_height_px(theme.scaled_control_px(44.0))
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.xs)
                .bg(theme.surface.raised)
                .padding_insets(EdgeInsets::symmetric(theme.spacing.xs, theme.spacing.sm))
                .merge_opt(nv_style.get().as_ref());
            if safe != SafeAreaInsets::ZERO {
                st = st.add_padding_insets(safe.to_edge_insets());
            }
            st
        })
        .child(top_hairline)
        .child(scoped_children)
}

#[allow(clippy::too_many_arguments)]
fn toolbar_action_button(
    slot: &'static str,
    default_label: &'static str,
    default_a11y_label: &'static str,
    accent: bool,
    label: OptTextProp,
    accessibility_label: OptTextProp,
    disabled: Prop<bool>,
    on_press: Option<Callback<()>>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    test_id: OptTextProp,
) -> impl View {
    let label = label.into_copy();
    let accessibility_label = accessibility_label.into_copy();
    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();

    let display_label = move || {
        label
            .get()
            .unwrap_or(Cow::Borrowed(default_label))
    };
    let aria_label = OptTextProp::Derived(Box::new(move || {
        Some(
            accessibility_label
                .get()
                .or_else(|| label.get())
                .unwrap_or(Cow::Borrowed(default_a11y_label)),
        )
    }));

    Node::new()
        .test_id(test_id)
        .data_slot(slot)
        .with(
            InteractionProps::new()
                .disabled(move || disabled.get())
                .focusable(move || !disabled.get())
                .tab_index(move || if disabled.get() { None } else { Some(0i16) })
                .keep_focus_on_press(true),
        )
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(aria_label),
        )
        .on_event::<Interaction>(InteractionEvent::Press, move |_| {
            if !disabled.get()
                && let Some(cb) = on_press
            {
                let _ = cb.try_call(());
            }
        })
        .style(move || {
            let theme = use_theme();
            let is_disabled = disabled.get();
            let (base_bg, fg, pad_x) = if accent {
                (
                    theme.status.accent.subtle,
                    theme.status.accent.text,
                    theme.spacing.sm,
                )
            } else {
                (ColorRgba::TRANSPARENT, theme.text.primary, theme.spacing.xs)
            };
            let min_size = theme.scaled_control_px(32.0);
            let base = TypedStyle::new()
                .flex_row()
                .flex_shrink(0.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .min_width_px(min_size)
                .min_height_px(min_size)
                .padding_xy(pad_x, theme.spacing.xs)
                .radius(theme.radius.md)
                .bg(base_bg)
                .color(fg)
                .font_size(theme.typography.label.size)
                .font_weight(600);
            with_pressable_states(base, &theme, base_bg, is_disabled)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(Text(display_label))
}

/// Non-focus-stealing "Previous field" button for [`KeyboardToolbar`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KeyboardToolbarPrev(
    /// Disables the button and suppresses `on_press`.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Optional visible label (defaults to `"‹"`).
    #[prop(default)]
    label: OptTextProp,
    /// Optional accessible label (defaults to `"Previous field"`).
    #[prop(default)]
    accessibility_label: OptTextProp,
    /// Callback invoked on press while enabled.
    #[prop(optional, strip_option, into)]
    on_press: Option<Callback<()>>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
) -> impl View {
    toolbar_action_button(
        "keyboard-toolbar-prev",
        "‹",
        "Previous field",
        false,
        label,
        accessibility_label,
        disabled,
        on_press,
        nv_style,
        with,
        test_id,
    )
}

/// Non-focus-stealing "Next field" button for [`KeyboardToolbar`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KeyboardToolbarNext(
    /// Disables the button and suppresses `on_press`.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Optional visible label (defaults to `"›"`).
    #[prop(default)]
    label: OptTextProp,
    /// Optional accessible label (defaults to `"Next field"`).
    #[prop(default)]
    accessibility_label: OptTextProp,
    /// Callback invoked on press while enabled.
    #[prop(optional, strip_option, into)]
    on_press: Option<Callback<()>>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
) -> impl View {
    toolbar_action_button(
        "keyboard-toolbar-next",
        "›",
        "Next field",
        false,
        label,
        accessibility_label,
        disabled,
        on_press,
        nv_style,
        with,
        test_id,
    )
}

/// Flexible center slot inside [`KeyboardToolbar`] for [`crate::SuggestionBar`],
/// `ReplySuggestions`, formatting controls, or status indicators.
#[component]
pub fn KeyboardToolbarContent(
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Center toolbar content.
    children: AnyView,
) -> impl View {
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .data_slot("keyboard-toolbar-content")
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.xs)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Non-focus-stealing accent action button for [`KeyboardToolbar`] (defaults to `"Done"`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KeyboardToolbarDone(
    /// Visible label (defaults to `"Done"`).
    #[prop(default = "Done")]
    label: TextProp,
    /// Disables the button and suppresses `on_press`.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Optional accessible label (defaults to `label`).
    #[prop(default)]
    accessibility_label: OptTextProp,
    /// Callback invoked on press while enabled.
    #[prop(optional, strip_option, into)]
    on_press: Option<Callback<()>>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
) -> impl View {
    let label_copy = label.into_copy();
    let opt_label = OptTextProp::Derived(Box::new(move || Some(label_copy.get())));
    toolbar_action_button(
        "keyboard-toolbar-done",
        "Done",
        "Done",
        true,
        opt_label,
        accessibility_label,
        disabled,
        on_press,
        nv_style,
        with,
        test_id,
    )
}
