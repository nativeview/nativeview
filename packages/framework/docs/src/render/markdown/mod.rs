//! Standalone reusable [`MarkdownView`] and incremental [`StreamingMarkdownView`] built directly
//! over `nativeview-mdx` (`parse_markdown_body` + `StreamingMarkdownParser`) and the shared
//! `nativeview-docs` block/inline/code renderer (`BlocksView`) without requiring a `DocsShell`.

pub mod editor;

pub use editor::{
    active_mention_query, apply_markdown_format, apply_mention_completion, MarkdownEditorHistory,
    MarkdownFormatAction, MarkdownHistorySnapshot, MarkdownInput, MarkdownInputMode,
    MarkdownMentionProvider, MarkdownSelection, DEFAULT_MAX_HISTORY,
};

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_mdx::{
    parse_markdown_body_with_highlighter, Block, CodeHighlighter, Frontmatter, StreamDelta,
    StreamOptions, StreamingMarkdownParser,
};
use nativeview_reactive::{create_effect, provide_context, try_use_context, LocalSignal, SharedSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::use_theme;
use nativeview_view::{component, AnyView, AriaProps, Match, Node, OptProp, Prop, View};

use crate::render::blocks::BlocksView;
use crate::render::code_block::{
    has_mutable_ambient_code_highlighter, provide_ambient_code_highlighter,
    provide_defer_code_highlighting, provide_mutable_ambient_code_highlighter,
    try_use_ambient_code_highlighter,
};
use crate::route::DocsRoute;
use crate::state::{navigate_to_target, DocsState};

/// Context payload passed to [`MarkdownCallbacks::on_link_context_menu`] when a user right-clicks
/// or long-presses a link pill, autolink, or heading anchor inside [`MarkdownView`].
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

/// Callback invoked when a link or heading anchor inside [`MarkdownView`] is pressed.
pub type MarkdownLinkCallback = Rc<dyn Fn(&str)>;
/// Callback invoked when a link or heading anchor receives a context-menu / long-press action.
pub type MarkdownLinkContextCallback = Rc<dyn Fn(&MarkdownLinkContext)>;
/// Callback invoked when a code block's Copy button inside [`MarkdownView`] is pressed.
pub type MarkdownCopyCallback = Rc<dyn Fn(&str)>;
/// Custom block renderer hook for overriding default [`Block`] rendering inside [`MarkdownView`].
pub type MarkdownCustomBlockFn = Rc<dyn Fn(&Block) -> Option<AnyView>>;

/// Optional host callbacks and custom block renderer hooks for standalone [`MarkdownView`] and
/// [`StreamingMarkdownView`] surfaces outside a [`crate::DocsShell`].
#[derive(Clone, Default)]
pub struct MarkdownCallbacks {
    /// Invoked when a rendered link or heading anchor is pressed.
    pub on_link: Option<MarkdownLinkCallback>,
    /// Invoked when a rendered link, autolink, or heading anchor receives a context-menu or
    /// long-press action, allowing apps to open custom Copy Link / Share / Open menus.
    pub on_link_context_menu: Option<MarkdownLinkContextCallback>,
    /// Invoked when a fenced code block's Copy button is pressed.
    pub on_copy_code: Option<MarkdownCopyCallback>,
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
    pub fn with_on_link_context_menu(
        mut self,
        f: impl Fn(&MarkdownLinkContext) + 'static,
    ) -> Self {
        self.on_link_context_menu = Some(Rc::new(f));
        self
    }

    /// Attaches a code-block Copy handler.
    #[must_use]
    pub fn with_on_copy_code(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_copy_code = Some(Rc::new(f));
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

/// Returns the ambient [`MarkdownCallbacks`] provided by an enclosing [`MarkdownView`] or
/// [`StreamingMarkdownView`], if any.
#[must_use]
#[inline]
pub fn try_use_markdown_callbacks() -> Option<MarkdownCallbacks> {
    try_use_context::<MarkdownCallbacks>()
}

/// Shared link-press dispatcher supporting both `DocsShell` (`Some(DocsState)`) and standalone
/// [`MarkdownView`] (`None` + optional [`MarkdownCallbacks`]).
pub(crate) fn dispatch_markdown_link(
    state: Option<DocsState>,
    internal_target: Option<(Option<DocsRoute>, Option<String>)>,
    raw_href: &str,
) {
    if let (Some(s), Some((route, anchor))) = (state, internal_target) {
        navigate_to_target(s, route, anchor);
        return;
    }
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_link) {
        cb(raw_href);
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    nativeview_ui::open_external_url(raw_href);
}

/// Shared heading-anchor click dispatcher.
pub(crate) fn dispatch_anchor_link(state: Option<DocsState>, anchor_id: String) {
    if let Some(s) = state {
        navigate_to_target(s, None, Some(anchor_id));
    } else if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_link) {
        cb(&format!("#{anchor_id}"));
    }
}

/// Shared link context-menu / long-press dispatcher.
pub(crate) fn dispatch_markdown_link_context(href: &str, label: &str, x: f32, y: f32) {
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_link_context_menu) {
        cb(&MarkdownLinkContext {
            href: href.to_owned(),
            label: label.to_owned(),
            x,
            y,
        });
    }
}

/// Shared code-copy dispatcher for standalone code blocks outside a `DocsShell`.
pub(crate) fn dispatch_standalone_copy(code: &str, local_copied: LocalSignal<bool>) {
    if let Some(cb) = try_use_markdown_callbacks().and_then(|c| c.on_copy_code) {
        cb(code);
    }
    local_copied.set(true);
}

/// Standalone read-only CommonMark + GFM + MDX renderer requiring only an enclosing
/// `nativeview_ui::ThemeProvider` (zero `DocsShell` / `DocsState` setup required).
///
/// Renders headings, paragraphs, rich inline formatting, GFM tables, task lists, blockquotes,
/// syntax-highlighted code blocks (`limn-hl`), and directives using the exact same renderer as
/// [`crate::DocsShell`].
#[component]
pub fn MarkdownView(
    /// Markdown / GFM / MDX source text (static or reactive).
    source: Prop<String>,
    /// Optional link, copy-code, and custom-block hooks.
    #[prop(default)]
    callbacks: Option<MarkdownCallbacks>,
    /// Stable key prefix for rendered child scopes and code-copy buttons.
    #[prop(default = "md".to_owned())]
    scope_prefix: String,
    /// Optional `test_id` attached to the article container.
    #[prop(default)]
    test_id: Option<String>,
    /// Optional explicit layout direction (`LayoutDirection::Rtl` / `Ltr`) for bidirectional
    /// prose. When omitted, inherits ambient layout direction.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
) -> impl View {
    let active_highlighter = callbacks
        .as_ref()
        .and_then(|c| c.code_highlighter.clone())
        .or_else(try_use_ambient_code_highlighter);
    if let Some(mut cb) = callbacks {
        cb.code_highlighter = None;
        provide_context(cb);
    } else if let Some(mut outer_cb) = try_use_markdown_callbacks()
        && outer_cb.code_highlighter.is_some()
    {
        outer_cb.code_highlighter = None;
        provide_context(outer_cb);
    }
    provide_defer_code_highlighting(false);
    if let Some(ref h) = active_highlighter {
        provide_ambient_code_highlighter(Some(Arc::clone(h)), true);
    } else if has_mutable_ambient_code_highlighter() {
        provide_ambient_code_highlighter(None, true);
    }
    let scope = Rc::new(scope_prefix);
    let direction = direction.into_copy();
    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Article))
        .style(move || {
            let mut st = TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col();
            if let Some(dir) = direction.get() {
                st = st.direction(dir);
            }
            st
        })
        .child(Match::new(
            move || source.get(),
            move |text: &String| {
                let parsed = parse_markdown_body_with_highlighter(
                    text,
                    1,
                    &Frontmatter::default(),
                    "",
                    active_highlighter.as_deref(),
                );
                BlocksView::new(parsed.blocks, (*scope).clone())
            },
        ))
}

/// Thread-safe reactive controller (`Send + Sync + Clone`) driving [`StreamingMarkdownView`] over
/// an incremental [`StreamingMarkdownParser`] with separate `committed` and `tail` [`SharedSignal`]
/// revisions.
///
/// Safe to create before mounting a surface and feed directly from background async / SSE /
/// WebSocket LLM streams. Pushing tokens that only extend the active tail bumps strictly the tail
/// revision — the finalized committed block subtree is never rebuilt until a block boundary commits.
#[derive(Clone)]
pub struct StreamingMarkdownHandle {
    parser: Arc<Mutex<StreamingMarkdownParser>>,
    committed_rev: SharedSignal<u64>,
    tail_rev: SharedSignal<u64>,
    highlighter_rev: SharedSignal<u64>,
}

impl Default for StreamingMarkdownHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamingMarkdownHandle {
    /// Creates a handle with default [`StreamOptions`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_options(StreamOptions::default())
    }

    /// Creates a handle with explicit [`StreamOptions`].
    #[must_use]
    pub fn with_options(options: StreamOptions) -> Self {
        Self {
            parser: Arc::new(Mutex::new(StreamingMarkdownParser::with_options(options))),
            committed_rev: SharedSignal::new(0),
            tail_rev: SharedSignal::new(0),
            highlighter_rev: SharedSignal::new(0),
        }
    }

    /// Attaches a pluggable [`CodeHighlighter`] used during incremental parsing and commit.
    #[must_use]
    pub fn with_code_highlighter(self, highlighter: impl CodeHighlighter + 'static) -> Self {
        self.set_code_highlighter(Some(Arc::new(highlighter)));
        self
    }

    /// Attaches a shared [`CodeHighlighter`] used during incremental parsing and commit.
    #[must_use]
    pub fn with_shared_code_highlighter(self, highlighter: Arc<dyn CodeHighlighter>) -> Self {
        self.set_code_highlighter(Some(highlighter));
        self
    }

    /// Replaces the underlying parser's [`CodeHighlighter`], re-highlighting any already-parsed
    /// blocks once when changed.
    pub fn set_code_highlighter(&self, highlighter: Option<Arc<dyn CodeHighlighter>>) {
        let (changed, updated, has_tail) = {
            let mut guard = self.parser.lock().unwrap_or_else(|e| e.into_inner());
            let prev = guard.code_highlighter();
            let changed = match (&prev, &highlighter) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
            let updated = guard.set_code_highlighter(highlighter);
            (changed, updated, !guard.tail().is_empty())
        };
        if changed {
            self.highlighter_rev.with_mut(|r| *r = r.wrapping_add(1));
        }
        if updated {
            self.committed_rev.with_mut(|r| *r = r.wrapping_add(1));
            self.tail_rev.with_mut(|r| *r = r.wrapping_add(1));
        } else if changed && has_tail {
            self.tail_rev.with_mut(|r| *r = r.wrapping_add(1));
        }
    }

    /// Returns the currently attached [`CodeHighlighter`], if any.
    #[must_use]
    pub fn code_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        self.parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .code_highlighter()
    }

    /// Returns the parser's configured [`StreamOptions`].
    #[must_use]
    pub fn options(&self) -> StreamOptions {
        self.parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .options()
    }

    /// Appends one streamed UTF-8 chunk from any thread, updating committed and/or tail signals
    /// minimally.
    pub fn push_chunk(&self, chunk: &str) -> StreamDelta {
        let delta = self
            .parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_chunk(chunk);
        if !delta.committed_range.is_empty() || delta.committed_invalidated {
            self.committed_rev.with_mut(|r| *r = r.wrapping_add(1));
        }
        if delta.tail_changed || !delta.committed_range.is_empty() {
            self.tail_rev.with_mut(|r| *r = r.wrapping_add(1));
        }
        delta
    }

    /// Finalizes the stream, flushing any remaining active tail into the committed prefix.
    pub fn finish(&self) -> StreamDelta {
        let delta = self
            .parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .finish();
        if !delta.committed_range.is_empty() || delta.committed_invalidated {
            self.committed_rev.with_mut(|r| *r = r.wrapping_add(1));
        }
        if delta.tail_changed {
            self.tail_rev.with_mut(|r| *r = r.wrapping_add(1));
        }
        delta
    }

    /// Resets the parser and clears both committed and tail views while retaining allocations.
    pub fn reset(&self) {
        self.parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset();
        self.committed_rev.with_mut(|r| *r = r.wrapping_add(1));
        self.tail_rev.with_mut(|r| *r = r.wrapping_add(1));
    }

    /// Number of currently committed top-level blocks.
    #[must_use]
    pub fn committed_len(&self) -> usize {
        self.parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .committed()
            .len()
    }

    /// Number of currently active tail blocks.
    #[must_use]
    pub fn tail_len(&self) -> usize {
        self.parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tail()
            .len()
    }

    /// Current committed revision counter (increments only when committed blocks change).
    #[must_use]
    pub fn committed_revision(&self) -> u64 {
        self.committed_rev.get()
    }

    /// Current tail revision counter.
    #[must_use]
    pub fn tail_revision(&self) -> u64 {
        self.tail_rev.get()
    }
}

#[component]
fn StreamingTailBlocksView(
    blocks: Vec<Block>,
    scope_prefix: String,
    defer_code_highlighting: bool,
) -> impl View {
    provide_defer_code_highlighting(defer_code_highlighting);
    BlocksView::new(blocks, scope_prefix)
}

/// Incremental real-time streaming Markdown view backed by [`StreamingMarkdownHandle`].
///
/// Renders committed blocks and the active streaming tail in separate reactive regions so
/// token-by-token LLM chunks update strictly the active tail without rebuilding committed blocks.
#[component]
pub fn StreamingMarkdownView(
    /// Streaming parser controller receiving `push_chunk` / `finish` / `reset`.
    stream: StreamingMarkdownHandle,
    /// Optional link, copy-code, and custom-block hooks.
    #[prop(default)]
    callbacks: Option<MarkdownCallbacks>,
    /// Stable key prefix for rendered child scopes.
    #[prop(default = "stream-md".to_owned())]
    scope_prefix: String,
    /// Optional `test_id` attached to the article container.
    #[prop(default)]
    test_id: Option<String>,
    /// Optional explicit layout direction (`LayoutDirection::Rtl` / `Ltr`) for bidirectional
    /// streaming prose. When omitted, inherits ambient layout direction.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
) -> impl View {
    let initial_highlighter = callbacks
        .as_ref()
        .and_then(|c| c.code_highlighter.clone())
        .or_else(|| stream.code_highlighter())
        .or_else(try_use_ambient_code_highlighter);
    if let Some(mut cb) = callbacks {
        cb.code_highlighter = None;
        provide_context(cb);
    } else if let Some(mut outer_cb) = try_use_markdown_callbacks()
        && outer_cb.code_highlighter.is_some()
    {
        outer_cb.code_highlighter = None;
        provide_context(outer_cb);
    }
    if let Some(ref h) = initial_highlighter {
        stream.set_code_highlighter(Some(Arc::clone(h)));
    }
    provide_defer_code_highlighting(false);
    let ambient = provide_mutable_ambient_code_highlighter(stream.code_highlighter(), true);
    let hl_sub = stream.highlighter_rev.subscribe();
    let hl_parser = Arc::clone(&stream.parser);
    let hl_ambient = ambient.clone();
    create_effect(move || {
        let _ = hl_sub.get();
        let current_hl = hl_parser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .code_highlighter();
        hl_ambient.sync_highlighter(current_hl);
    });
    let committed_ambient = ambient.clone();
    let tail_ambient = ambient;

    let committed_sub = stream.committed_rev.subscribe();
    let tail_sub = stream.tail_rev.subscribe();
    let committed_parser = Arc::clone(&stream.parser);
    let tail_parser = stream.parser;
    let committed_scope = Rc::new(format!("{scope_prefix}-committed"));
    let tail_scope = Rc::new(format!("{scope_prefix}-tail"));
    let direction = direction.into_copy();

    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Article))
        .style(move || {
            let mut st = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(use_theme().scaled_control_px(14.0));
            if let Some(dir) = direction.get() {
                st = st.direction(dir);
            }
            st
        })
        .child(Match::new(
            move || committed_sub.get(),
            {
                let sc = Rc::clone(&committed_scope);
                let ambient = committed_ambient;
                move |_rev: &u64| {
                    let (current_hl, blocks) = {
                        let guard = committed_parser
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        (guard.code_highlighter(), guard.committed().to_vec())
                    };
                    ambient.sync_highlighter(current_hl);
                    if blocks.is_empty() {
                        AnyView::empty()
                    } else {
                        AnyView::new(BlocksView::new(blocks, (*sc).clone()))
                    }
                }
            },
        ))
        .child(Match::new(
            move || tail_sub.get(),
            {
                let sc = Rc::clone(&tail_scope);
                let ambient = tail_ambient;
                move |_rev: &u64| {
                    let (current_hl, defer, blocks) = {
                        let guard = tail_parser.lock().unwrap_or_else(|e| e.into_inner());
                        (
                            guard.code_highlighter(),
                            !guard.options().highlight_streaming_code,
                            guard.tail().to_vec(),
                        )
                    };
                    ambient.sync_highlighter(current_hl);
                    if blocks.is_empty() {
                        AnyView::empty()
                    } else {
                        AnyView::new(StreamingTailBlocksView::new(
                            blocks,
                            (*sc).clone(),
                            defer,
                        ))
                    }
                }
            },
        ))
}

#[cfg(test)]
mod tests;
