//! Standalone CommonMark, GFM, MDX, incremental streaming Markdown, and native Markdown editor
//! components for Native View Engine.
//!
//! `nativeview-markdown` renders `nativeview-mdx` ASTs onto `nativeview-view` + `nativeview-ui`
//! with compile-time `recipe!` slot styling ([`MarkdownRecipeTheme`], [`MarkdownThemeProvider`])
//! and an optional ambient [`MarkdownHostContext`] extension seam for host shells such as
//! `nativeview-docs`. Re-exported from the `nativeview` umbrella crate as `nativeview::markdown`
//! behind the `markdown` feature.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod blocks;
pub mod cards;
pub mod code_block;
pub mod components;
pub mod directives;
#[cfg(feature = "compile")]
pub mod editor;
pub mod host;
pub mod html;
pub mod inlines;
pub mod math;
pub mod recipes;
pub mod theme;
pub mod view;

pub use nativeview_mdx::{CodeHighlighter, LimnHighlighter};

pub use blocks::BlocksView;
pub use code_block::{
    has_ambient_code_highlighter, has_matching_ambient_code_highlighter,
    has_mutable_ambient_code_highlighter, highlight_with_ambient_highlighter,
    provide_ambient_code_highlighter, provide_defer_code_highlighting,
    provide_mutable_ambient_code_highlighter, try_use_ambient_code_highlighter,
    AmbientCodeHighlighter, CodeBlockView, HighlightedCodeView,
};
pub use components::{ComponentBlockView, InlineComponentView};
pub use cards::CardsGridView;
pub use directives::{CalloutView, DirectiveBlockView, StepsView, TabsDirectiveView};
#[cfg(feature = "compile")]
pub use editor::{
    active_markdown_formats, active_mention_query, apply_indent, apply_markdown_format,
    apply_mention_completion, apply_smart_enter, highlight_markdown_spans, locate_insertion,
    markdown_shortcut_modifier, toggle_task_checkbox, ActiveMarkdownFormats, MarkdownEdit,
    MarkdownEditKind, MarkdownEditorHistory, MarkdownFormatAction, MarkdownInput,
    MarkdownInputMode, MarkdownMentionProvider, TextSelection, DEFAULT_MAX_HISTORY,
};
pub use host::{
    provide_markdown_host_context, try_use_markdown_host_context, CodeReference, MarkdownHost,
    MarkdownHostContext, ResolvedMarkdownImage, ResolvedMarkdownLink, DEFAULT_TEST_ID_PREFIX,
};
pub use html::{
    data_slot_mod, focusable_mod, html_data_attrs, html_data_attrs_reactive,
    html_data_attrs_static, html_data_attrs_with, html_hard_nav_mod, html_semantic, scroll_y,
};
pub use inlines::{inlines_plain_text, InlinesView};
pub use math::{InlineMathView, MathBlockView};
pub use recipes::{
    try_use_markdown_recipe_theme, use_markdown_recipe_theme, CalloutRecipe, CalloutRecipeProps,
    CalloutRecipeResolved, CalloutRecipeSlots, CalloutSlots, CodeBlockRecipe, CodeBlockRecipeProps,
    CodeBlockRecipeResolved, CodeBlockRecipeSlots, CodeBlockSlots, MarkdownProseRecipe,
    MarkdownProseRecipeProps, MarkdownProseRecipeResolved, MarkdownProseRecipeSlots,
    MarkdownProseSlots, MarkdownRecipeResolver, MarkdownRecipeTheme, MarkdownThemeProvider,
};
#[cfg(feature = "compile")]
pub use recipes::{
    MarkdownInputRecipe, MarkdownInputRecipeProps, MarkdownInputRecipeResolved,
    MarkdownInputRecipeSlots, MarkdownInputSlots,
};
pub use theme::{callout_tone, syntax_color, CalloutTone};
pub use view::{
    try_use_markdown_callbacks, MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn,
    MarkdownLinkCallback, MarkdownLinkContext, MarkdownLinkContextCallback,
    MarkdownToggleTaskCallback,
};
#[cfg(feature = "compile")]
pub use view::{MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView};
