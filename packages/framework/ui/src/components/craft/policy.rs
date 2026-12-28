//! UI wrappers for [`CursorPolicy`] (`CursorPolicyProvider`), cap-height / `text-box-trim`
//! alignment (`text_box_trim_for_type_style`, [`CapTrimText`]), and repeat-submit protection.

use nativeview_primitives::craft::{
    CursorPolicy, FontCapMetrics, TextBoxTrimMode, provide_cursor_policy, text_box_trim_style,
};
use nativeview_reactive::{create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View, component,
};

use crate::theme::{FontStack, TypeStyle, use_theme};

/// Provides an app-overridable [`CursorPolicy`] to all descendant components without remounting.
///
/// Defaults to [`CursorPolicy::CRAFT`] (`Pointer` for navigation links, `Default` arrow for
/// in-place controls). Pass `policy: CursorPolicy::CLASSIC_WEB` to opt into pointer cursors on
/// in-place controls.
#[component]
pub fn CursorPolicyProvider(
    /// Cursor policy to install for this subtree.
    #[prop(default = CursorPolicy::CRAFT)]
    policy: Prop<CursorPolicy>,
    children: AnyView,
) -> impl View {
    let initial = untrack(|| policy.get());
    let sig = provide_cursor_policy(initial);
    if policy.is_reactive() {
        create_effect(move || {
            let next = policy.get();
            if sig.peek() != next {
                sig.set(next);
            }
        });
    }
    children
}

/// Maps a theme [`FontStack`] to its matching [`FontCapMetrics`] preset.
#[inline]
pub const fn cap_metrics_for_font_stack(stack: FontStack) -> FontCapMetrics {
    match stack {
        FontStack::UiSans => FontCapMetrics::SYSTEM_SANS,
        FontStack::Serif => FontCapMetrics::EDITORIAL_SERIF,
        FontStack::Mono => FontCapMetrics::MONOSPACE,
    }
}

/// Computes a cap-height / baseline trimmed [`TypedStyle`] directly from a [`TypeStyle`] token
/// (`theme.typography.ui`, `theme.typography.label`, etc.). Strictly zero-allocation.
#[inline]
pub fn text_box_trim_for_type_style(style: TypeStyle, mode: TextBoxTrimMode) -> TypedStyle {
    text_box_trim_style(
        style.size,
        style.line_height,
        cap_metrics_for_font_stack(style.family),
        mode,
    )
}

/// Optically centered text label applying cap-height and alphabetic-baseline leading trim
/// (`text-box-trim` equivalent across all Native View Engine backends).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CapTrimText(
    /// Text content to render with trimmed vertical leading.
    text: TextProp,
    /// Trim mode (`Both`, `Start`, `End`, or `None`).
    #[prop(default = TextBoxTrimMode::Both)]
    mode: Prop<TextBoxTrimMode>,
    /// Optional explicit font metrics (defaults to the active theme `ui` font stack).
    #[prop(default)]
    metrics: OptProp<FontCapMetrics>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let mode = mode.into_copy();
    let metrics = metrics.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .data_slot("cap-trim-text")
        .with(with)
        .class(class)
        .style(move || {
            let theme = use_theme();
            let role = theme.typography.ui;
            let m = metrics
                .get()
                .unwrap_or_else(|| cap_metrics_for_font_stack(role.family));
            text_box_trim_style(role.size, role.line_height, m, mode.get())
                .font_size(role.size)
                .line_height_ratio(role.line_height)
                .font_weight(role.weight)
                .color(theme.text.primary)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(Text(text))
}
