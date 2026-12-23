//! Callback bundle, link context-menu payload, and shared link/anchor/copy dispatch helpers for
//! [`super::MarkdownView`] and [`super::StreamingMarkdownView`].

use std::rc::Rc;
use std::sync::Arc;

use nativeview_mdx::{Block, CodeHighlighter, is_safe_url};
#[cfg(feature = "compile")]
use nativeview_reactive::provide_context;
use nativeview_reactive::{CopyProp, LocalSignal, try_use_context};
use nativeview_tables::tables::UserSelect;
use nativeview_view::AnyView;

use crate::host::MarkdownHostContext;

/// Context payload passed to [`MarkdownCallbacks::on_link_context_menu`] when a user right-clicks
/// or long-presses a link pill, autolink, or heading anchor inside [`super::MarkdownView`].
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownLinkContext {
    /// Target URL or fragment (`#heading-id`).
    pub href: String,
    /// Accessible link label or URL text.
    pub label: String,
    /// Surface-space X coordinate of the context-menu trigger.
    pub x: f32,
    /// Surface-space Y coordinate of the context-menu trigger.
    pub y: f32,
}

/// Callback invoked when a link or heading anchor inside [`super::MarkdownView`] is pressed.
pub type MarkdownLinkCallback = Rc<dyn Fn(&str)>;
/// Callback invoked when a link or heading anchor receives a context-menu / long-press action.
pub type MarkdownLinkContextCallback = Rc<dyn Fn(&MarkdownLinkContext)>;
/// Callback invoked when a code block's Copy button inside [`super::MarkdownView`] is pressed.
pub type MarkdownCopyCallback = Rc<dyn Fn(&str)>;
/// Callback invoked when a GFM task-list checkbox is toggled, receiving the 0-based task index in
/// document order and the new `checked` state.
pub type MarkdownToggleTaskCallback = Rc<dyn Fn(usize, bool)>;
/// Custom block renderer hook for overriding default [`Block`] rendering inside
/// [`super::MarkdownView`].
pub type MarkdownCustomBlockFn = Rc<dyn Fn(&Block) -> Option<AnyView>>;

/// Optional host callbacks and custom block renderer hooks for standalone [`super::MarkdownView`]
/// and [`super::StreamingMarkdownView`] surfaces.
#[derive(Clone, Default)]
pub struct MarkdownCallbacks {
    /// Invoked when a rendered link or heading anchor is pressed.
    pub on_link: Option<MarkdownLinkCallback>,
    /// Invoked when a rendered link, autolink, or heading anchor receives a context-menu or
    /// long-press action, allowing apps to open custom Copy Link / Share / Open menus.
    pub on_link_context_menu: Option<MarkdownLinkContextCallback>,
    /// Invoked when a fenced code block's Copy button is pressed.
    pub on_copy_code: Option<MarkdownCopyCallback>,
    /// Invoked when a GFM task-list checkbox is toggled with `(task_index, checked)`, where
    /// `task_index` counts every task item (`- [ ]` / `- [x]`) in document order across nested
    /// lists, blockquotes, and directives. When set, task checkboxes render as focusable
    /// interactive controls; when `None`, they stay static indicators. The view does not mutate
    /// the source: update it from the callback to reflect the new state.
    pub on_toggle_task: Option<MarkdownToggleTaskCallback>,
    /// Optional custom renderer for any [`Block`]. Return `Some(view)` to override default
    /// rendering (e.g. custom MDX `<Component />` or embedded widget blocks).
    pub custom_block: Option<MarkdownCustomBlockFn>,
    /// Optional pluggable syntax highlighter (e.g. a `tree-sitter` or LSP semantic highlighter)
    /// overriding `limn-hl` for fenced code blocks when [`CodeHighlighter::highlight`] returns
    /// `Some`.
    pub code_highlighter: Option<Arc<dyn CodeHighlighter>>,
}

impl MarkdownCallbacks {
    /// Creates an empty callback bundle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches a link press handler.
    #[must_use]
    pub fn with_on_link(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_link = Some(Rc::new(f));
        self
    }

    /// Attaches a link context-menu / long-press handler.
    #[must_use]
    pub fn with_on_link_context_menu(mut self, f: impl Fn(&MarkdownLinkContext) + 'static) -> Self {
        self.on_link_context_menu = Some(Rc::new(f));
        self
    }

    /// Attaches a code-block Copy handler.
    #[must_use]
    pub fn with_on_copy_code(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_copy_code = Some(Rc::new(f));
        self
    }

    /// Attaches a task-list checkbox toggle handler receiving `(task_index, checked)`.
    #[must_use]
    pub fn with_on_toggle_task(mut self, f: impl Fn(usize, bool) + 'static) -> Self {
        self.on_toggle_task = Some(Rc::new(f));
        self
    }

    /// Attaches a custom block renderer override.
    #[must_use]
    pub fn with_custom_block(mut self, f: impl Fn(&Block) -> Option<AnyView> + 'static) -> Self {
        self.custom_block = Some(Rc::new(f));
        self
    }

    /// Attaches a pluggable [`CodeHighlighter`] overriding `limn-hl` on matching fenced code
    /// blocks.
    #[must_use]
    pub fn with_code_highlighter(mut self, highlighter: impl CodeHighlighter + 'static) -> Self {
        self.code_highlighter = Some(Arc::new(highlighter));
        self
    }

    /// Attaches a shared [`CodeHighlighter`] overriding `limn-hl` on matching fenced code blocks.
    #[must_use]
    pub fn with_shared_code_highlighter(mut self, highlighter: Arc<dyn CodeHighlighter>) -> Self {
        self.code_highlighter = Some(highlighter);
        self
    }

    #[inline]
    pub(crate) fn render_custom_block(&self, block: &Block) -> Option<AnyView> {
        self.custom_block.as_ref().and_then(|f| f(block))
    }
}

/// Returns the ambient [`MarkdownCallbacks`] provided by an enclosing [`super::MarkdownView`] or
/// [`super::StreamingMarkdownView`], if any.
#[must_use]
#[inline]
pub fn try_use_markdown_callbacks() -> Option<MarkdownCallbacks> {
    try_use_context::<MarkdownCallbacks>()
}

/// Shared link-press dispatcher consulting [`MarkdownHostContext`] first, then
/// [`MarkdownCallbacks::on_link`], and finally `nativeview_ui::open_external_url`.
pub(crate) fn dispatch_markdown_link(
    host: Option<&MarkdownHostContext>,
    raw_href: &str,
    resolved_href: &str,
) {
    // Defense in depth: unsafe schemes never reach hosts, consumer callbacks, or the OS opener.
    if !is_safe_url(raw_href) || !is_safe_url(resolved_href) {
        return;
    }
    if host.is_some_and(|h| h.on_link(raw_href)) {
        return;
    }
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_link) {
        cb(resolved_href);
        return;
    }
    if !nativeview_style::PlatformKind::runtime().is_web() {
        nativeview_ui::open_external_url(resolved_href);
    }
}

/// Shared heading-anchor click dispatcher.
pub(crate) fn dispatch_anchor_link(host: Option<&MarkdownHostContext>, anchor_id: &str) {
    if host.is_some_and(|h| h.on_anchor(anchor_id)) {
        return;
    }
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_link) {
        cb(&format!("#{anchor_id}"));
    }
}

/// Shared link context-menu / long-press dispatcher.
pub(crate) fn dispatch_markdown_link_context(href: &str, label: &str, x: f32, y: f32) {
    if !is_safe_url(href) {
        return;
    }
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_link_context_menu) {
        cb(&MarkdownLinkContext {
            href: href.to_owned(),
            label: label.to_owned(),
            x,
            y,
        });
    }
}

/// Shared code-copy dispatcher for standalone code blocks without a host copy handler.
pub(crate) fn dispatch_standalone_copy(code: &str, local_copied: LocalSignal<bool>) {
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_copy_code) {
        cb(code);
    }
    local_copied.set(true);
}

#[derive(Clone, Copy)]
struct AmbientSelectable(CopyProp<bool>);

/// Provides the `selectable` flag of an enclosing [`super::MarkdownView`] /
/// [`super::StreamingMarkdownView`] to descendant prose and code renderers.
#[cfg(feature = "compile")]
pub(crate) fn provide_markdown_selectable(selectable: CopyProp<bool>) {
    provide_context(AmbientSelectable(selectable));
}

/// Ambient text-selection policy captured at component construction (defaults to selectable when
/// rendered outside a `MarkdownView`).
#[derive(Clone, Copy)]
pub(crate) struct MarkdownSelectable(Option<CopyProp<bool>>);

impl MarkdownSelectable {
    pub(crate) fn ambient() -> Self {
        Self(try_use_context::<AmbientSelectable>().map(|a| a.0))
    }

    /// `UserSelect::Text` for selectable prose / code, `UserSelect::None` otherwise.
    pub(crate) fn user_select(self) -> UserSelect {
        user_select_for(self.0.is_none_or(|p| p.get()))
    }
}

/// Maps a `selectable` flag to `UserSelect::Text` / `UserSelect::None`.
#[inline]
pub(crate) fn user_select_for(selectable: bool) -> UserSelect {
    if selectable {
        UserSelect::Text
    } else {
        UserSelect::None
    }
}

/// Shared task-checkbox toggle dispatcher.
pub(crate) fn dispatch_toggle_task(index: usize, checked: bool) {
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_toggle_task) {
        cb(index, checked);
    }
}
