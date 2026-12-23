//! Standalone reusable [`MarkdownView`] and incremental [`StreamingMarkdownView`] built directly
//! over `nativeview-mdx` (`parse_markdown_body_with_highlighter` + `StreamingMarkdownParser`) and
//! [`BlocksView`].

mod callbacks;

#[cfg(feature = "compile")]
mod live;

pub use callbacks::{
    MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn, MarkdownLinkCallback,
    MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownToggleTaskCallback,
    try_use_markdown_callbacks,
};
pub(crate) use callbacks::{
    MarkdownSelectable, dispatch_anchor_link, dispatch_markdown_link,
    dispatch_markdown_link_context, dispatch_standalone_copy, dispatch_toggle_task,
};
#[cfg(feature = "compile")]
pub use live::{MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView};
