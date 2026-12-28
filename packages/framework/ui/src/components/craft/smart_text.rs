//! Contextual [`ComposerEnterHint`] view showing the live role of the `Enter` key (send vs
//! newline inside fenced code blocks, platform modifier label, and IME-safe composition note).

use std::borrow::Cow;

use nativeview_interop::traits::PlatformOs;
use nativeview_primitives::craft::{ComposerEnterMode, is_inside_fenced_code_block};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View, component,
};

use crate::theme::use_theme;

/// Compact live hint reflecting the contextual role of `Enter` inside a chat/comment composer
/// (switches automatically when the caret enters a fenced ` ``` ` code block).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ComposerEnterHint(
    /// Current composer text buffer.
    text: TextProp,
    /// Current caret byte offset in `text`.
    #[prop(default = 0)]
    caret_byte: Prop<usize>,
    /// Configured composer Enter mode (`EnterToSend` or `ModEnterToSend`).
    #[prop(default)]
    mode: Prop<ComposerEnterMode>,
    /// Optional explicit Apple-platform override (defaults to runtime `PlatformOs::is_apple()`).
    #[prop(default)]
    is_apple: OptProp<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let text = text.into_copy();
    let caret_byte = caret_byte.into_copy();
    let mode = mode.into_copy();
    let is_apple = is_apple.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let hint = TextProp::Derived(Box::new(move || {
        let apple = is_apple
            .get()
            .unwrap_or_else(|| PlatformOs::runtime().is_apple());
        let mod_key = if apple { "⌘Enter" } else { "Ctrl+Enter" };
        let in_code = is_inside_fenced_code_block(&text.get(), caret_byte.get());
        match (mode.get(), in_code) {
            (ComposerEnterMode::EnterToSend, false) => {
                Cow::Borrowed("Enter to send · Shift+Enter for newline")
            }
            (ComposerEnterMode::EnterToSend, true) => Cow::Owned(format!(
                "Enter for newline (code block) · {mod_key} to send"
            )),
            (ComposerEnterMode::ModEnterToSend, _) => {
                Cow::Owned(format!("{mod_key} to send · Enter for newline"))
            }
        }
    }));

    Node::new()
        .test_id(test_id)
        .data_slot("composer-enter-hint")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Text))
        .class(class)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .line_height_ratio(theme.typography.caption.line_height)
                .color(theme.text.tertiary)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(Text(hint))
}
