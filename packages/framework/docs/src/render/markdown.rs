//! Standalone reusable [`MarkdownView`] and incremental [`StreamingMarkdownView`] built directly
//! over `nativeview-mdx` (`parse_markdown_body` + `StreamingMarkdownParser`) and the shared
//! `nativeview-docs` block/inline/code renderer (`BlocksView`) without requiring a `DocsShell`.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_mdx::{
    parse_markdown_body, Block, Frontmatter, StreamDelta, StreamOptions, StreamingMarkdownParser,
};
use nativeview_reactive::{provide_context, try_use_context, LocalSignal, SharedSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Prop, View};

use crate::render::blocks::BlocksView;
use crate::route::DocsRoute;
use crate::state::{navigate_to_target, DocsState};

/// Callback invoked when a link or heading anchor inside [`MarkdownView`] is pressed.
pub type MarkdownLinkCallback = Rc<dyn Fn(&str)>;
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
    /// Invoked when a fenced code block's Copy button is pressed.
    pub on_copy_code: Option<MarkdownCopyCallback>,
    /// Optional custom renderer for any [`Block`]. Return `Some(view)` to override default
    /// rendering (e.g. custom MDX `<Component />` or embedded widget blocks).
    pub custom_block: Option<MarkdownCustomBlockFn>,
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
) -> impl View {
    if let Some(cb) = callbacks {
        provide_context(cb);
    }
    let scope = Rc::new(scope_prefix);
    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Article))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col())
        .child(Match::new(
            move || source.get(),
            move |text: &String| {
                let parsed = parse_markdown_body(text, 1, &Frontmatter::default(), "");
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
        }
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
) -> impl View {
    if let Some(cb) = callbacks {
        provide_context(cb);
    }

    let committed_sub = stream.committed_rev.subscribe();
    let tail_sub = stream.tail_rev.subscribe();
    let committed_parser = Arc::clone(&stream.parser);
    let tail_parser = stream.parser;
    let committed_scope = Rc::new(format!("{scope_prefix}-committed"));
    let tail_scope = Rc::new(format!("{scope_prefix}-tail"));

    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Article))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(14.0))
        .child(Match::new(
            move || committed_sub.get(),
            {
                let sc = Rc::clone(&committed_scope);
                move |_rev: &u64| {
                    let blocks = committed_parser
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .committed()
                        .to_vec();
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
                move |_rev: &u64| {
                    let blocks = tail_parser
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .tail()
                        .to_vec();
                    if blocks.is_empty() {
                        AnyView::empty()
                    } else {
                        AnyView::new(BlocksView::new(blocks, (*sc).clone()))
                    }
                }
            },
        ))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_mdx::Block;
    use nativeview_store::NodeStore;
    use nativeview_tables::tables::TextContent;
    use nativeview_tables::TestIdExt;
    use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
    use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

    use super::{
        MarkdownCallbacks, MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView,
    };

    fn collect_all_text(store: &NodeStore) -> String {
        let mut out = String::new();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if let Some(t) = store.try_row::<TextContent>(id) {
                out.push_str(t.text());
                out.push('\n');
            }
            for &child in store.children(id).iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn press_node(surface: &mut ReactiveSurface, id: NodeId) {
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
        surface.dispatch_events(batch.as_validated());
    }

    #[test]
    fn standalone_markdown_view_renders_gfm_callbacks_and_custom_blocks_without_docs_shell() {
        let clicked_links: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let copied_code: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let links_cb = Rc::clone(&clicked_links);
        let copy_cb = Rc::clone(&copied_code);

        let src = r#"# Standalone Title

Visit [NativeView](https://nativeview.org) with **bold**, ~~strike~~, and `code`.

- [x] Done task
- [ ] Open task

| Engine | Status |
| :--- | ---: |
| Skia | Ready |

```rust
fn hello() -> u32 { 42 }
```

:::callout{kind="info" title="Heads Up"}
Works outside DocsShell.
:::

<CustomChart title="Latency" />
"#;

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
            let cbs = MarkdownCallbacks::new()
                .with_on_link({
                    let l = Rc::clone(&links_cb);
                    move |href| l.borrow_mut().push(href.to_owned())
                })
                .with_on_copy_code({
                    let c = Rc::clone(&copy_cb);
                    move |code| c.borrow_mut().push(code.to_owned())
                })
                .with_custom_block(|block| match block {
                    Block::Component(comp) if comp.name == "CustomChart" => Some(AnyView::new(
                        Node::new()
                            .test_id("custom-chart-block")
                            .child(Text("Custom Chart Widget")),
                    )),
                    _ => None,
                });
            ThemeProvider::new().theme(theme).children(
                MarkdownView::new(src.to_owned())
                    .callbacks(Some(cbs))
                    .scope_prefix("standalone".to_owned())
                    .test_id(Some("md-article".to_owned())),
            )
        });

        let mut backend = HeadlessBackend::new();
        surface
            .commit_to(FrameId(1), &mut backend)
            .expect("commit standalone MarkdownView");

        assert!(surface.store().get_by_test_id("md-article").is_ok());
        assert!(surface.store().get_by_test_id("custom-chart-block").is_ok());
        let all_text = collect_all_text(surface.store());
        assert!(all_text.contains("Standalone Title"));
        assert!(all_text.contains("Done task"));
        assert!(all_text.contains("Skia"));
        assert!(all_text.contains("Works outside DocsShell."));
        assert!(all_text.contains("Custom Chart Widget"));

        // Press the code block's Copy button -> triggers standalone copy callback & ✓ Copied label.
        let copy_btn = surface
            .store()
            .get_by_test_id("docs-code-copy-standalone-4")
            .expect("code copy button");
        press_node(&mut surface, copy_btn);
        surface
            .commit_to(FrameId(2), &mut backend)
            .expect("commit after copy");
        assert_eq!(copied_code.borrow().as_slice(), &["fn hello() -> u32 { 42 }"]);
        assert!(collect_all_text(surface.store()).contains("✓ Copied"));

        // Press the heading anchor or link -> triggers standalone link callback.
        let link_node = {
            let mut found = None;
            let mut stack = vec![NodeId::ROOT];
            while let Some(id) = stack.pop() {
                if surface
                    .store()
                    .try_row::<nativeview_linking::Link>(id)
                    .is_some_and(|l| l.href() == "https://nativeview.org")
                {
                    found = Some(id);
                    break;
                }
                stack.extend_from_slice(surface.store().children(id));
            }
            found.expect("inline link node")
        };
        press_node(&mut surface, link_node);
        assert_eq!(clicked_links.borrow().as_slice(), &["https://nativeview.org"]);
    }

    #[test]
    fn streaming_markdown_view_updates_tail_without_rebuilding_committed_prefix() {
        let handle = StreamingMarkdownHandle::new();
        let handle_for_view = handle.clone();

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
            ThemeProvider::new().theme(theme).children(
                StreamingMarkdownView::new(handle_for_view.clone())
                    .test_id(Some("stream-article".to_owned())),
            )
        });

        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

        // Chunk 1: committed heading -> committed_rev bumps to 1.
        let d1 = handle.push_chunk("# AI Answer\n");
        assert_eq!(d1.committed_range, 0..1);
        assert_eq!(handle.committed_revision(), 1);
        surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
        assert!(collect_all_text(surface.store()).contains("AI Answer"));

        // Chunks 2 & 3: mid-paragraph tokens -> ONLY tail_rev bumps, committed_rev stays 1!
        let rev_before = handle.committed_revision();
        let tail_before = handle.tail_revision();
        let _ = handle.push_chunk("Streaming **fast");
        let _ = handle.push_chunk(" tokens");
        assert_eq!(handle.committed_revision(), rev_before);
        assert!(handle.tail_revision() > tail_before);
        assert_eq!(handle.committed_len(), 1);
        assert_eq!(handle.tail_len(), 1);

        surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
        let mid_text = collect_all_text(surface.store());
        assert!(mid_text.contains("Streaming "));
        assert!(mid_text.contains("fast tokens"));

        // Finish flushes active tail into committed prefix.
        let _ = handle.push_chunk("** done.");
        let _ = handle.finish();
        assert_eq!(handle.committed_len(), 2);
        assert_eq!(handle.tail_len(), 0);
        surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
        assert!(collect_all_text(surface.store()).contains("done."));

        // Reset clears cleanly.
        handle.reset();
        assert_eq!(handle.committed_len(), 0);
        assert_eq!(handle.tail_len(), 0);
    }
}
