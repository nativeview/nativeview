//! Standalone reusable [`MarkdownView`] and incremental [`StreamingMarkdownView`] built directly
//! over `nativeview-mdx` (`parse_markdown_body_with_highlighter` + `StreamingMarkdownParser`) and
//! [`BlocksView`].

mod callbacks;

pub use callbacks::{
    MarkdownCallbacks, MarkdownCopyCallback, MarkdownCustomBlockFn, MarkdownLinkCallback,
    MarkdownLinkContext, MarkdownLinkContextCallback, MarkdownToggleTaskCallback,
    try_use_markdown_callbacks,
};
pub(crate) use callbacks::{
    MarkdownSelectable, dispatch_anchor_link, dispatch_markdown_link,
    dispatch_markdown_link_context, dispatch_standalone_copy, dispatch_toggle_task,
};
use callbacks::{provide_markdown_selectable, user_select_for};

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_mdx::{
    Block, CodeHighlighter, Frontmatter, StreamDelta, StreamOptions, StreamingMarkdownParser,
    parse_markdown_body_with_highlighter,
};
use nativeview_reactive::{SharedSignal, create_effect, provide_context};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, AriaProps, Match, Node, OptProp, Prop, View, component};

use crate::blocks::{BlocksView, count_task_items, provide_task_index};
use crate::code_block::{
    has_mutable_ambient_code_highlighter, provide_ambient_code_highlighter,
    provide_defer_code_highlighting, provide_mutable_ambient_code_highlighter,
    try_use_ambient_code_highlighter,
};
use crate::recipes::{
    MarkdownProseRecipe, MarkdownProseRecipeProps, MarkdownProseSlots, merge_slot_and_class,
    provide_prose_slot_overrides, try_use_markdown_recipe_theme,
};

/// Standalone read-only CommonMark + GFM + MDX renderer requiring only an enclosing
/// `nativeview_ui::ThemeProvider`.
///
/// Renders headings, paragraphs, rich inline formatting, GFM tables, task lists, blockquotes,
/// syntax-highlighted code blocks, math, and directives.
#[component]
#[allow(clippy::too_many_arguments)]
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
    /// Optional utility class overrides applied to the root article container.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional per-slot [`MarkdownProseSlots`] overrides applied to the root and descendant prose
    /// slots.
    #[prop(default)]
    slots: MarkdownProseSlots,
    /// Whether prose and code text can be selected and copied natively (`UserSelect::Text`).
    /// Chrome such as code line numbers, Copy buttons, and heading anchors is never selectable.
    #[prop(default = true)]
    selectable: Prop<bool>,
) -> impl View {
    let selectable = selectable.into_copy();
    provide_markdown_selectable(selectable);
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

    let recipe_theme = try_use_markdown_recipe_theme();
    let class_copy = class.into_copy();
    let slot_root = slots.root.clone();
    provide_prose_slot_overrides(slots);

    let scope = Rc::new(scope_prefix);
    let direction = direction.into_copy();
    Node::new()
        .test_id(test_id)
        .data_slot("md-root")
        .aria(AriaProps::new().role(AriaRole::Article))
        .class(move || {
            let props = MarkdownProseRecipeProps::default();
            let base = match recipe_theme {
                Some(sig) => sig.with(|rt| (rt.prose)(&props).root),
                None => MarkdownProseRecipe.resolve_slots(&props).root,
            };
            merge_slot_and_class(base, slot_root.clone(), class_copy.get())
        })
        .style(move || {
            let mut st = TypedStyle::new().user_select(user_select_for(selectable.get()));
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
    /// Number of task items in the committed prefix when task toggling is enabled.
    task_base: Option<usize>,
) -> impl View {
    provide_defer_code_highlighting(defer_code_highlighting);
    if let Some(base) = task_base {
        provide_task_index(&blocks, base);
    }
    BlocksView::new(blocks, scope_prefix)
}

/// Incremental real-time streaming Markdown view backed by [`StreamingMarkdownHandle`].
///
/// Renders committed blocks and the active streaming tail in separate reactive regions so
/// token-by-token LLM chunks update strictly the active tail without rebuilding committed blocks.
#[component]
#[allow(clippy::too_many_arguments)]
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
    /// Optional utility class overrides applied to the root article container.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional per-slot [`MarkdownProseSlots`] overrides applied to the root and descendant prose
    /// slots.
    #[prop(default)]
    slots: MarkdownProseSlots,
    /// Whether prose and code text can be selected and copied natively (`UserSelect::Text`).
    /// Chrome such as code line numbers, Copy buttons, and heading anchors is never selectable.
    #[prop(default = true)]
    selectable: Prop<bool>,
) -> impl View {
    let selectable = selectable.into_copy();
    provide_markdown_selectable(selectable);
    let has_toggle_task = callbacks
        .as_ref()
        .or(try_use_markdown_callbacks().as_ref())
        .is_some_and(|c| c.on_toggle_task.is_some());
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

    let recipe_theme = try_use_markdown_recipe_theme();
    let class_copy = class.into_copy();
    let slot_root = slots.root.clone();
    provide_prose_slot_overrides(slots);

    let committed_sub = stream.committed_rev.subscribe();
    let tail_sub = stream.tail_rev.subscribe();
    let committed_parser = Arc::clone(&stream.parser);
    let tail_parser = stream.parser;
    let committed_scope = Rc::new(format!("{scope_prefix}-committed"));
    let tail_scope = Rc::new(format!("{scope_prefix}-tail"));
    let direction = direction.into_copy();

    Node::new()
        .test_id(test_id)
        .data_slot("md-root")
        .aria(AriaProps::new().role(AriaRole::Article))
        .class(move || {
            let props = MarkdownProseRecipeProps::default();
            let base = match recipe_theme {
                Some(sig) => sig.with(|rt| (rt.prose)(&props).root),
                None => MarkdownProseRecipe.resolve_slots(&props).root,
            };
            merge_slot_and_class(base, slot_root.clone(), class_copy.get())
        })
        .style(move || {
            let mut st = TypedStyle::new()
                .gap(use_theme().scaled_control_px(14.0))
                .user_select(user_select_for(selectable.get()));
            if let Some(dir) = direction.get() {
                st = st.direction(dir);
            }
            st
        })
        .child(Match::new(move || committed_sub.get(), {
            let sc = Rc::clone(&committed_scope);
            let ambient = committed_ambient;
            move |_rev: &u64| {
                let (current_hl, blocks) = {
                    let guard = committed_parser.lock().unwrap_or_else(|e| e.into_inner());
                    (guard.code_highlighter(), guard.committed().to_vec())
                };
                ambient.sync_highlighter(current_hl);
                if blocks.is_empty() {
                    AnyView::empty()
                } else {
                    AnyView::new(BlocksView::new(blocks, (*sc).clone()))
                }
            }
        }))
        .child(Match::new(move || tail_sub.get(), {
            let sc = Rc::clone(&tail_scope);
            let ambient = tail_ambient;
            move |_rev: &u64| {
                let (current_hl, defer, blocks, task_base) = {
                    let guard = tail_parser.lock().unwrap_or_else(|e| e.into_inner());
                    (
                        guard.code_highlighter(),
                        !guard.options().highlight_streaming_code,
                        guard.tail().to_vec(),
                        has_toggle_task.then(|| count_task_items(guard.committed())),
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
                        task_base,
                    ))
                }
            }
        }))
}
