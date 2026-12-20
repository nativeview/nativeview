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
pub use cards::CardsGridView;
pub use code_block::{
    AmbientCodeHighlighter, CodeBlockView, HighlightedCodeView, has_ambient_code_highlighter,
    has_matching_ambient_code_highlighter, has_mutable_ambient_code_highlighter,
    highlight_with_ambient_highlighter, provide_ambient_code_highlighter,
    provide_defer_code_highlighting, provide_mutable_ambient_code_highlighter,
    try_use_ambient_code_highlighter,
};
pub use components::{ComponentBlockView, InlineComponentView};
pub use directives::{CalloutView, DirectiveBlockView, StepsView, TabsDirectiveView};
pub use editor::{
    ActiveMarkdownFormats, DEFAULT_MAX_HISTORY, MarkdownEdit, MarkdownEditKind,
    MarkdownEditorHistory, MarkdownFormatAction, MarkdownInput, MarkdownInputMode,
    MarkdownMentionProvider, TextSelection, active_markdown_formats, active_mention_query,
    apply_indent, apply_markdown_format, apply_mention_completion, apply_smart_enter,
    highlight_markdown_spans, locate_insertion, markdown_shortcut_modifier, toggle_task_checkbox,
};
pub use host::{
    CodeReference, DEFAULT_TEST_ID_PREFIX, MarkdownHost, MarkdownHostContext,
    ResolvedMarkdownImage, ResolvedMarkdownLink, provide_markdown_host_context,
    try_use_markdown_host_context,
};
pub use html::{
    data_slot_mod, focusable_mod, html_data_attrs, html_data_attrs_reactive,
    html_data_attrs_static, html_data_attrs_with, html_hard_nav_mod, html_semantic, scroll_y,
};
pub use inlines::{InlinesView, inlines_plain_text};
pub use math::{InlineMathView, MathBlockView};
pub use recipes::{
    CalloutRecipe, CalloutRecipeProps, CalloutRecipeResolved, CalloutRecipeSlots, CalloutSlots,
    CodeBlockRecipe, CodeBlockRecipeProps, CodeBlockRecipeResolved, CodeBlockRecipeSlots,
    CodeBlockSlots, MarkdownInputRecipe, MarkdownInputRecipeProps, MarkdownInputRecipeResolved,
    MarkdownInputRecipeSlots, MarkdownInputSlots, MarkdownProseRecipe, MarkdownProseRecipeProps,
    MarkdownProseRecipeResolved, MarkdownProseRecipeSlots, MarkdownProseSlots,
    MarkdownRecipeResolver, MarkdownRecipeTheme, MarkdownThemeProvider,
    try_use_markdown_recipe_theme, use_markdown_recipe_theme,
};
pub use theme::{CalloutTone, callout_tone, syntax_color};
pub use view::{
    MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn, MarkdownLinkCallback,
    MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownToggleTaskCallback, MarkdownView,
    StreamingMarkdownHandle, StreamingMarkdownView, try_use_markdown_callbacks,
};
