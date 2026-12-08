//! Syntax-highlighted code blocks using `nativeview_mdx::highlight_code`, line numbers,
//! highlighted-line accent, theme code font stack, live-region copy feedback, and clipboard copy.

use std::cell::RefCell;
use std::hash::{BuildHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::hash::{FxBuildHasher, HashMap};
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::{highlight_code, highlight_code_with, CodeBlock, CodeHighlighter, HighlightLine};
use nativeview_reactive::{provide_context, try_use_context, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, Display, Overflow, TextAlign, WhiteSpace};
use nativeview_ui::{accent_indicator, use_theme, with_pressable_states, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::hooks::try_use_docs_state;
use crate::render::markdown::{dispatch_standalone_copy, try_use_markdown_callbacks};
use crate::render::{focusable_mod, html_data_attrs, scroll_y};
use crate::state::DocsState;
use crate::theme::syntax_color;

const MAX_HIGHLIGHT_CACHE_ENTRIES: usize = 256;

struct HighlightCacheEntry {
    lang: Option<Box<str>>,
    code: Box<str>,
    highlight_lines: Box<[usize]>,
    result: Option<Vec<HighlightLine>>,
}

struct AmbientHighlighterInner {
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
    mutable: bool,
    cache: HashMap<u64, HighlightCacheEntry>,
}

fn hash_highlight_key(lang: Option<&str>, code: &str, highlight_lines: &[usize]) -> u64 {
    let mut hasher = FxBuildHasher.build_hasher();
    lang.hash(&mut hasher);
    code.hash(&mut hasher);
    highlight_lines.hash(&mut hasher);
    hasher.finish()
}

/// Ambient syntax highlighter context shared across [`crate::DocsApp`], [`crate::DocsShell`],
/// [`crate::MarkdownView`], [`crate::StreamingMarkdownView`], [`CodeBlockView`],
/// [`crate::render::live_demo::LiveDemoView`], and [`crate::api_view::signature::ApiSignatureView`].
#[derive(Clone)]
pub(crate) struct AmbientCodeHighlighter {
    inner: Rc<RefCell<AmbientHighlighterInner>>,
}

impl AmbientCodeHighlighter {
    pub(crate) fn new(
        highlighter: Option<Arc<dyn CodeHighlighter>>,
        prehighlighted_at_parse: bool,
        mutable: bool,
    ) -> Self {
        Self {
            inner: Rc::new(RefCell::new(AmbientHighlighterInner {
                highlighter,
                prehighlighted_at_parse,
                mutable,
                cache: HashMap::default(),
            })),
        }
    }

    pub(crate) fn sync_highlighter(&self, next: Option<Arc<dyn CodeHighlighter>>) {
        let mut inner = self.inner.borrow_mut();
        let same = match (&inner.highlighter, &next) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            inner.highlighter = next;
            inner.cache.clear();
        }
    }

    fn current_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        self.inner.borrow().highlighter.clone()
    }

    fn matches_highlighter(&self, target: &Arc<dyn CodeHighlighter>) -> bool {
        self.inner.borrow().highlighter.as_ref().is_some_and(|h| Arc::ptr_eq(h, target))
    }

    fn matches_reusable(&self, target: Option<&Arc<dyn CodeHighlighter>>, pre: bool) -> bool {
        let inner = self.inner.borrow();
        !inner.mutable && inner.prehighlighted_at_parse == pre && match (inner.highlighter.as_ref(), target) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    fn prehighlighted_at_parse(&self) -> bool {
        self.inner.borrow().prehighlighted_at_parse
    }

    pub(crate) fn highlight_cached(
        &self,
        lang: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<Vec<HighlightLine>> {
        let key = hash_highlight_key(lang, code, highlight_lines);
        let highlighter = {
            let inner = self.inner.borrow();
            if let Some(entry) = inner.cache.get(&key)
                && entry.lang.as_deref() == lang
                && entry.code.as_ref() == code
                && entry.highlight_lines.as_ref() == highlight_lines
            {
                return entry.result.clone();
            }
            inner.highlighter.clone()?
        };

        let computed = highlighter.highlight(lang, code, highlight_lines);
        let mut inner = self.inner.borrow_mut();
        if inner.highlighter.as_ref().is_some_and(|h| Arc::ptr_eq(h, &highlighter)) {
            if inner.cache.len() >= MAX_HIGHLIGHT_CACHE_ENTRIES {
                inner.cache.clear();
            }
            inner.cache.insert(
                key,
                HighlightCacheEntry {
                    lang: lang.map(Box::from),
                    code: Box::from(code),
                    highlight_lines: Box::from(highlight_lines),
                    result: computed.clone(),
                },
            );
        }
        computed
    }

    #[cfg(test)]
    pub(crate) fn cache_len(&self) -> usize {
        self.inner.borrow().cache.len()
    }
}

/// Scoped marker telling [`CodeBlockView`] that an empty `block.highlighted` inside a streaming
/// tail is intentionally deferred (`StreamOptions::highlight_streaming_code == false`).
#[derive(Clone, Copy)]
struct DeferCodeHighlighting(bool);

/// Sets whether descendant [`CodeBlockView`]s should leave empty `block.highlighted` unhighlighted.
pub(crate) fn provide_defer_code_highlighting(defer: bool) {
    provide_context(DeferCodeHighlighting(defer));
}

fn is_code_highlighting_deferred() -> bool {
    try_use_context::<DeferCodeHighlighting>().is_some_and(|d| d.0)
}

pub(crate) fn has_ambient_code_highlighter() -> bool {
    try_use_context::<AmbientCodeHighlighter>().is_some()
}

pub(crate) fn has_mutable_ambient_code_highlighter() -> bool {
    try_use_context::<AmbientCodeHighlighter>().is_some_and(|a| a.inner.borrow().mutable)
}

/// Returns `true` when an enclosing immutable [`AmbientCodeHighlighter`] matches `target` and
/// `prehighlighted_at_parse`.
pub(crate) fn has_matching_ambient_code_highlighter(
    target: Option<&Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
) -> bool {
    try_use_context::<AmbientCodeHighlighter>()
        .is_some_and(|ambient| ambient.matches_reusable(target, prehighlighted_at_parse))
}

/// Provides an immutable ambient [`CodeHighlighter`] (`Some` or `None`) for descendants.
pub(crate) fn provide_ambient_code_highlighter(
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
) -> AmbientCodeHighlighter {
    let ambient = AmbientCodeHighlighter::new(highlighter, prehighlighted_at_parse, false);
    provide_context(ambient.clone());
    ambient
}

/// Provides a mutable ambient [`CodeHighlighter`] context that can be synchronized after mount.
pub(crate) fn provide_mutable_ambient_code_highlighter(
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
) -> AmbientCodeHighlighter {
    let ambient = AmbientCodeHighlighter::new(highlighter, prehighlighted_at_parse, true);
    provide_context(ambient.clone());
    ambient
}

/// Resolves the winning [`CodeHighlighter`] (`MarkdownCallbacks` > `AmbientCodeHighlighter` >
/// `DocsSiteConfig`) alongside the enclosing [`AmbientCodeHighlighter`] cache only when its
/// active highlighter matches the winner by `Arc::ptr_eq`.
fn resolve_active_highlighter() -> (
    Option<Arc<dyn CodeHighlighter>>,
    Option<AmbientCodeHighlighter>,
) {
    let ambient = try_use_context::<AmbientCodeHighlighter>();
    if let Some(cb_hl) = try_use_markdown_callbacks().and_then(|cb| cb.code_highlighter) {
        let matching = ambient.filter(|a| a.matches_highlighter(&cb_hl));
        return (Some(cb_hl), matching);
    }
    if let Some(ambient) = ambient {
        let current = ambient.current_highlighter();
        let matching = current.is_some().then_some(ambient);
        return (current, matching);
    }
    let from_docs =
        try_use_docs_state().and_then(|s| s.with_untracked(|st| st.config.code_highlighter.clone()));
    (from_docs, None)
}

/// Resolves the active ambient [`CodeHighlighter`] from enclosing [`MarkdownCallbacks`],
/// ambient [`AmbientCodeHighlighter`], or [`crate::DocsSiteConfig`].
pub(crate) fn try_use_ambient_code_highlighter() -> Option<Arc<dyn CodeHighlighter>> {
    resolve_active_highlighter().0
}

/// Highlights `code` using the active [`CodeHighlighter`] when present (cached per surface when
/// matching the ambient cache), falling back to `limn-hl` ([`highlight_code`]). Skips highlighting
/// on empty input.
pub(crate) fn highlight_with_ambient_highlighter(
    lang: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> Vec<HighlightLine> {
    if code.is_empty() {
        return Vec::new();
    }
    let (winner, matching_ambient) = resolve_active_highlighter();
    if let Some(ambient) = matching_ambient {
        if let Some(custom) = ambient.highlight_cached(lang, code, highlight_lines) {
            return custom;
        }
        return highlight_code(lang, code, highlight_lines);
    }
    if let Some(h) = winner {
        return highlight_code_with(Some(h.as_ref()), lang, code, highlight_lines);
    }
    highlight_code(lang, code, highlight_lines)
}

/// Renders a compiled [`nativeview_mdx::CodeBlock`] with syntax tokens, optional title bar, line
/// highlights, and Copy button.
#[component]
pub fn CodeBlockView(block: CodeBlock, block_key: String) -> impl View {
    let lines = if block.code.is_empty()
        || (is_code_highlighting_deferred() && block.highlighted.is_empty())
    {
        Vec::new()
    } else {
        let (winner, matching_ambient) = resolve_active_highlighter();
        let custom = if let Some(ambient) = matching_ambient {
            if ambient.prehighlighted_at_parse() && !block.highlighted.is_empty() {
                Some(block.highlighted.clone())
            } else {
                ambient.highlight_cached(block.lang.as_deref(), &block.code, &block.highlight_lines)
            }
        } else {
            winner.and_then(|h| h.highlight(block.lang.as_deref(), &block.code, &block.highlight_lines))
        };
        custom.unwrap_or_else(|| {
            if !block.highlighted.is_empty() {
                block.highlighted.clone()
            } else {
                highlight_code(block.lang.as_deref(), &block.code, &block.highlight_lines)
            }
        })
    };

    HighlightedCodeView::new(block.code, lines, block_key)
        .lang(block.lang)
        .title(block.title)
        .show_line_numbers(block.show_line_numbers)
}

fn is_code_copied(state: Option<DocsState>, local_copied: LocalSignal<bool>, key: &str) -> bool {
    state.map_or_else(|| local_copied.get(), |s| s.is_code_copied(key))
}

/// Reusable highlighted code-block component shared by fenced blocks, `<CodeGroup>`, and
/// `LiveDemo` Code tabs.
#[component]
pub fn HighlightedCodeView(
    code: String,
    #[prop(default)] lang: Option<String>,
    #[prop(default)] title: Option<String>,
    lines: Vec<HighlightLine>,
    #[prop(default = false)] show_line_numbers: bool,
    block_key: String,
) -> impl View {
    let state = try_use_docs_state();
    let local_copied = LocalSignal::new(false);

    let copy_tid = format!("docs-code-copy-{block_key}");
    let copy_live_tid = format!("docs-copy-status-{block_key}");
    let frame_tid = format!("docs-code-block-{block_key}");
    let code_for_copy = code.clone();
    let key_for_copy = block_key.clone();
    let key_for_style = block_key.clone();
    let key_for_label = block_key.clone();
    let key_for_fg = block_key.clone();
    let key_for_live = block_key.clone();

    let lang_badge = lang
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
    let a11y_label = title
        .clone()
        .or_else(|| lang_badge.clone())
        .unwrap_or_else(|| "Code block".to_string());

    let display_line_numbers = show_line_numbers || lines.iter().any(|l| l.highlighted);

    let title_view = title.map(|fname| {
        Text(fname).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.label.size)
                .font_weight(600)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.primary)
        })
    });

    let lang_view = lang_badge.map(|lang_label| {
        Node::new()
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .padding_xy(6.0, 2.0)
                    .radius(4.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.default)
            })
            .child(Text(lang_label).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .font_weight(600)
                    .color(theme.status.info.text)
            }))
    });

    let body_view: AnyView = if lines.is_empty() {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().padding_x(14.0))
                .child(Text(code).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.code.size)
                        .font_family(theme.typography.code.family.css())
                        .white_space(WhiteSpace::Pre)
                        .color(theme.syntax.plain)
                })),
        )
    } else {
        let line_views: Vec<AnyView> = lines
            .into_iter()
            .map(|line| {
                let is_highlighted = line.highlighted;
                let line_no_str = line.line_no.to_string();

                let tokens_view: AnyView = if line.tokens.is_empty() {
                    AnyView::new(Text(" ").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(theme.typography.code.size)
                            .font_family(theme.typography.code.family.css())
                            .white_space(WhiteSpace::Pre)
                            .color(theme.syntax.plain)
                    }))
                } else {
                    let spans: Vec<AnyView> = line
                        .tokens
                        .into_iter()
                        .map(|span| {
                            let kind = span.kind;
                            let tok_kind: &'static str = kind.as_str();
                            AnyView::new(
                                Text(span.text)
                                    .with(html_data_attrs(vec![(
                                        "data-token".to_owned(),
                                        tok_kind.to_owned(),
                                    )]))
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .display(Display::Inline)
                                            .font_size(theme.typography.code.size)
                                            .font_family(theme.typography.code.family.css())
                                            .white_space(WhiteSpace::Pre)
                                            .color(syntax_color(&theme.syntax, kind))
                                    }),
                            )
                        })
                        .collect();
                    AnyView::new(spans)
                };

                let line_no_view = display_line_numbers.then(|| {
                    Text(line_no_str).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .min_width_px(theme.scaled_control_px(26.0))
                            .flex_shrink(0.0)
                            .font_size(theme.typography.label.size)
                            .font_family(theme.typography.code.family.css())
                            .color(theme.text.secondary)
                            .text_align(TextAlign::Right)
                    })
                });

                let mut row = Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let line_bg = if is_highlighted {
                            theme.status.accent.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .padding_xy(10.0, 2.0)
                            .gap(8.0)
                            .bg(line_bg)
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let marker_color = if is_highlighted {
                            accent_indicator(&theme)
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        TypedStyle::new()
                            .width_px(2.0)
                            .height_px(16.0)
                            .flex_shrink(0.0)
                            .bg(marker_color)
                            .radius(1.0)
                    }))
                    .child(line_no_view)
                    .child(
                        Node::new()
                            .test_id("docs-code-tokens")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .display(Display::Block)
                                    .flex_row()
                                    .flex_grow(1.0)
                                    .white_space(WhiteSpace::Pre)
                                    .line_height_ratio(theme.typography.code.line_height)
                            })
                            .child(tokens_view),
                    );
                if is_highlighted {
                    row = row.with(html_data_attrs(vec![(
                        "data-line-highlighted".to_owned(),
                        "true".to_owned(),
                    )]));
                }
                AnyView::new(row)
            })
            .collect();
        AnyView::new(line_views)
    };

    Node::new()
        .test_id(frame_tid)
        .aria(AriaProps::new().role(AriaRole::CodeBlock).label(a11y_label))
        // Containing block for the absolutely positioned live status below: without it the
        // status resolves against the root and escapes `docs-main-scroll`.
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .min_width_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .flex_col()
                .radius(10.0)
                .border(1.0, theme.border.default)
                .bg(theme.surface.sunken)
        })
        // Top bar: optional filename title, language pill, Copy button + polite live status
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .padding_xy(12.0, 8.0)
                        .bg(theme.surface.base)
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(title_view)
                        .child(lang_view),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(4.0),
                        )
                        .child(
                            Node::new()
                                .test_id(copy_tid)
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label("Copy code to clipboard"),
                                )
                                .with(focusable_mod())
                                .with(html_data_attrs(vec![(
                                    "code-copy".to_owned(),
                                    "true".to_owned(),
                                )]))
                                .style(move || {
                                    let theme = use_theme();
                                    let copied = is_code_copied(state, local_copied, &key_for_style);
                                    let copy_bg = if copied {
                                        theme.status.accent.subtle
                                    } else {
                                        theme.surface.subtle
                                    };
                                    let copy_border = if copied {
                                        theme.status.accent.border
                                    } else {
                                        theme.border.default
                                    };
                                    with_pressable_states(
                                        TypedStyle::new()
                                            .padding_xy(9.0, 4.0)
                                            .radius(6.0)
                                            .bg(copy_bg)
                                            .border(1.0, copy_border),
                                        &theme,
                                        copy_bg,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    if let Some(s) = state {
                                        let _ = s.copy_code(&key_for_copy, &code_for_copy);
                                    } else {
                                        dispatch_standalone_copy(&code_for_copy, local_copied);
                                    }
                                })
                                .child(
                                    Text(move || {
                                        if is_code_copied(state, local_copied, &key_for_label) {
                                            "✓ Copied"
                                        } else {
                                            "Copy"
                                        }
                                    })
                                    .style(move || {
                                        let theme = use_theme();
                                        let copy_fg = if is_code_copied(state, local_copied, &key_for_fg) {
                                            theme.status.accent.text
                                        } else {
                                            theme.text.secondary
                                        };
                                        TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
                                            .font_weight(600)
                                            .color(copy_fg)
                                    }),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id(copy_live_tid)
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Status)
                                        .live(AriaLive::Polite),
                                )
                                .style(
                                    TypedStyle::new()
                                        .position_absolute()
                                        .width_px(1.0)
                                        .height_px(1.0)
                                        .overflow_mode(Overflow::Hidden),
                                )
                                .child(Show::new(
                                    move || is_code_copied(state, local_copied, &key_for_live),
                                    || {
                                        Text("Copied to clipboard").style(move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.caption.size)
                                                .color(theme.text.primary)
                                        })
                                    },
                                )),
                        ),
                ),
        )
        .child(Separator::new())
        // Highlighted code lines
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Code))
                .with(scroll_y())
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .padding_y(10.0),
                )
                .child(body_view),
        )
}
