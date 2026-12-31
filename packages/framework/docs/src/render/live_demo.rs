//! Interactive `:::demo{id="..."}` / `<LiveDemo id="..." />` playground frame with `Preview | Code`
//! `nativeview_ui` WAI-ARIA tabs; the frame is a [`nativeview_island::IslandRegion`] activated by
//! its `hydrate` trigger.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_island::{IslandRegionValue, IslandTrigger};
use nativeview_mdx::Block;
use nativeview_reactive::{
    ErrorBoundaryReset, LocalSignal, ScopeId, Signal, UiErrorReport, provide_context_in_scope,
    try_use_context,
};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Overflow};
use nativeview_ui::{accent_indicator, use_theme, Separator, TabList, TabPanel, TabTrigger, TabsRoot, TabsSlots};
use nativeview_view::{component, table_value, AnyView, AriaProps, ErrorBoundary, Node, Show, Text, View};

use crate::hooks::try_use_docs_state;
use crate::tokens::card_radius;
use crate::render::code_block::{highlight_with_ambient_highlighter, HighlightedCodeView};
use crate::registry::PlaygroundMeta;

/// Interactive playground frame rendered for `:::demo{id="..."}` and `<LiveDemo id="..." />`.
#[component]
pub fn LiveDemoView(
    id: String,
    hydrate: IslandTrigger,
    height: Option<u32>,
    title: Option<String>,
    code_override: Option<String>,
    fallback_blocks: Vec<Block>,
    scope_key: String,
) -> impl View {
    let state = try_use_docs_state();
    let local_tab = LocalSignal::new("preview".to_owned());
    let tab_group = format!("demo-mode-{id}-{scope_key}");
    let entry = state.and_then(|s| s.playground(&id));

    let display_title = title
        .or_else(|| entry.as_ref().map(|e| e.meta.title.clone()))
        .unwrap_or_else(|| format!("Live Demo: {id}"));
    let source_code = code_override
        .or_else(|| entry.as_ref().map(|e| e.meta.source_code.clone()))
        .or_else(|| {
            fallback_blocks.iter().find_map(|b| match b {
                Block::CodeBlock(cb) => Some(cb.code.clone()),
                _ => None,
            })
        })
        .unwrap_or_default();
    let source_lang = entry
        .as_ref()
        .map(|e| e.meta.language.clone())
        .unwrap_or_else(|| "rust".to_string());
    let min_height = height
        .or_else(|| entry.as_ref().and_then(|e| e.meta.default_height))
        .unwrap_or(140);
    let group_for_value = tab_group.clone();
    let group_for_preview_tab = tab_group.clone();
    let group_for_code_tab = tab_group.clone();
    let group_for_change = tab_group;
    let id_for_preview = id.clone();
    let id_for_code = id.clone();
    let a11y_title = display_title.clone();
    let tab_list_label = format!("{display_title} view mode");

    let is_preview_active = move || {
        let mode = state.map_or_else(
            || local_tab.get(),
            |s| s.active_tab(&group_for_preview_tab, "preview"),
        );
        mode != "code"
    };
    let is_code_active = move || {
        let mode = state.map_or_else(
            || local_tab.get(),
            |s| s.active_tab(&group_for_code_tab, "preview"),
        );
        mode == "code"
    };
    let underline = || {
        Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(10.0)
                .inset_right_px(10.0)
                .inset_bottom_px(0.0)
                .height_px(2.0)
                .radius(1.0)
                .bg(accent_indicator(&theme))
        })
    };

    let trigger_style = move || {
        let theme = use_theme();
        let hover = theme.state.hover;
        let active = theme.state.active;
        let focus = theme.border.focus;
        Some(
            TypedStyle::new()
                .position_relative()
                .padding_xy(10.0, 9.0)
                .bg(ColorRgba::TRANSPARENT)
                .border(0.0, ColorRgba::TRANSPARENT)
                .radius(0.0)
                .on_hover_with(|s| s.bg(hover))
                .on_active_with(|s| s.bg(active))
                .on_focus_visible_with(|s| s.outline(2.0, focus).outline_offset(-2.0)),
        )
    };
    let is_preview_for_label = is_preview_active.clone();
    let is_code_for_label = is_code_active.clone();

    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .justify_content(FlexJustify::FlexStart)
                .align_items(FlexAlign::Center)
                .padding_x(8.0),
        )
        .child(
            TabList::new()
                .accessibility_label(tab_list_label)
                .nv_style(
                    TypedStyle::new()
                        .width_auto()
                        .flex_shrink(0.0)
                        .padding(0.0)
                        .gap(4.0)
                        .bg(ColorRgba::TRANSPARENT)
                        .border(0.0, ColorRgba::TRANSPARENT)
                        .radius(0.0),
                )
                .children((
                    TabTrigger::new("preview")
                        .test_id(format!("docs-demo-tab-preview-{id}"))
                        .nv_style(trigger_style)
                        .children((
                            Text("Preview").style(move || {
                                let theme = use_theme();
                                let active = is_preview_for_label();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(if active { 600 } else { 500 })
                                    .color(if active {
                                        theme.text.primary
                                    } else {
                                        theme.text.secondary
                                    })
                            }),
                            Show::new(is_preview_active, underline),
                        )),
                    TabTrigger::new("code")
                        .test_id(format!("docs-demo-tab-code-{id}"))
                        .nv_style(trigger_style)
                        .children((
                            Text("Code").style(move || {
                                let theme = use_theme();
                                let active = is_code_for_label();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(if active { 600 } else { 500 })
                                    .color(if active {
                                        theme.text.primary
                                    } else {
                                        theme.text.secondary
                                    })
                            }),
                            Show::new(is_code_active, underline),
                        )),
                )),
        );

    let preview_panel = TabPanel::new("preview")
        .test_id(format!("docs-demo-preview-{id}"))
        .nv_style(move || {
            let theme = use_theme();
            let canvas = if theme.is_dark() {
                theme.surface.canvas
            } else {
                theme.surface.subtle
            };
            Some(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(min_height as f32)
                    .flex_col()
                    .padding(20.0)
                    .bg(canvas)
                    .border(0.0, ColorRgba::TRANSPARENT)
                    .radius(0.0),
            )
        })
        .children(move || {
            if let Some(ref registered) = entry {
                (registered.render)()
            } else {
                let msg = format!(
                    "Interactive demo '{id_for_preview}' is not registered in PlaygroundRegistry."
                );
                AnyView::new(Text(msg).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .color(theme.text.secondary)
                }))
            }
        });

    let code_panel = TabPanel::new("code")
        .test_id(format!("docs-demo-code-{id}"))
        .nv_style(move || {
            let theme = use_theme();
            Some(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .padding(0.0)
                    .bg(theme.surface.sunken)
                    .border(0.0, ColorRgba::TRANSPARENT)
                    .radius(0.0),
            )
        })
        .children(move || {
            let highlighted =
                highlight_with_ambient_highlighter(Some(&source_lang), &source_code, &[]);
            HighlightedCodeView::new(
                source_code.clone(),
                highlighted,
                format!("demo-code-{id_for_code}"),
            )
            .lang(Some(source_lang.clone()))
            .class(tw!("max-w-none border-0 rounded-none"))
            .show_line_numbers(true)
        });

    Node::new()
        .test_id(format!("docs-demo-{id}"))
        .aria(AriaProps::new().role(AriaRole::Region).label(a11y_title))
        .with(table_value::<IslandRegionValue, _>({
            let id = id.clone();
            move || IslandRegionValue {
                id: id.clone(),
                trigger: hydrate,
            }
        }))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .radius(card_radius(&theme))
                .border(1.0, theme.border.default)
                .bg(theme.surface.base)
                .overflow_mode(Overflow::Hidden)
        })
        .child(
            TabsRoot::new()
                .slots(TabsSlots {
                    list: tw!("w-auto p-0 gap-1 bg-transparent border-0 rounded-none"),
                    trigger: tw!("min-h-7 px-2.5 py-1 border-0 rounded-none bg-transparent focus-visible:ring-0 focus-visible:ring-offset-0"),
                    trigger_label: tw!("font-medium text-muted-foreground"),
                    ..Default::default()
                })
                .value(move || {
                    let mode = state.map_or_else(
                        || local_tab.get(),
                        |s| s.active_tab(&group_for_value, "preview"),
                    );
                    Some(if mode == "code" { "code" } else { "preview" })
                })
                .default_value("preview")
                .id_prefix(format!("docs-demo-{id}"))
                .nv_style(TypedStyle::new().width_pct(100.0).gap(0.0))
                .on_change(move |next: String| {
                    if let Some(s) = state {
                        s.set_active_tab(group_for_change.clone(), next);
                    } else {
                        local_tab.set(next);
                    }
                })
                .children((header, Separator::new(), preview_panel, code_panel)),
        )
}

/// Prefix used in [`crate::PlaygroundRegistry`] for frameless `<ModuleBento id="..." />` showcases.
pub const MODULE_BENTO_REGISTRY_PREFIX: &str = "bento-";

/// Marks a node as the [`nativeview_island::IslandRegion`] `id`, activated by `trigger`.
pub(crate) fn island_region(id: String, trigger: IslandTrigger) -> impl nativeview_view::Modifier {
    table_value::<IslandRegionValue, _>(move || IslandRegionValue { id: id.clone(), trigger })
}

/// The playground registered under `registry_key` (its title and rendered view), or a notice
/// naming the missing registration.
pub(crate) fn registered_playground(registry_key: &str) -> (Option<PlaygroundMeta>, AnyView) {
    match try_use_docs_state().and_then(|s| s.playground(registry_key)) {
        Some(entry) => (Some(entry.meta.clone()), (entry.render)()),
        None => {
            let msg = format!("'{registry_key}' is not registered in PlaygroundRegistry.");
            let notice = Text(msg).style(move || {
                let theme = use_theme();
                TypedStyle::new().font_size(theme.typography.ui.size).color(theme.text.secondary)
            });
            (None, AnyView::new(notice))
        }
    }
}

/// Frameless interactive module showcase rendered for `<ModuleBento id="..." />`: the
/// `bento-{id}` playground edge-to-edge in an island region, without the `Preview | Code` chrome.
#[component]
pub fn ModuleBentoView(id: String, hydrate: IslandTrigger) -> impl View {
    let registry_key = format!("{MODULE_BENTO_REGISTRY_PREFIX}{id}");
    let (meta, content) = registered_playground(&registry_key);
    let label = meta.map_or_else(|| format!("{id} module showcase"), |m| m.title);
    Node::new()
        .test_id(format!("docs-module-bento-{id}"))
        .aria(AriaProps::new().role(AriaRole::Region).label(label))
        .with(island_region(registry_key, hydrate))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col())
        .child(content)
}

#[derive(Clone, Copy)]
struct SplitChunkRetryEpoch(Signal<u32>);

fn split_chunk_retry_epoch() -> Signal<u32> {
    if let Some(existing) = try_use_context::<SplitChunkRetryEpoch>() {
        return existing.0;
    }
    let sig = Signal::new_in_scope(ScopeId::ROOT, 0u32);
    provide_context_in_scope(ScopeId::ROOT, SplitChunkRetryEpoch(sig));
    sig
}

/// Wraps a lazily code-split view in a zero-wrapper [`ErrorBoundary`] that renders a compact
/// inline retry card if the split chunk fails to download or instantiate (e.g. HTTP 500/offline).
/// Clicking Retry bumps a shared per-surface recovery epoch so sibling boundaries backed by the
/// same chunk (e.g. overview + directory on `/docs/modules/`) recover together in one click.
pub fn split_chunk_error_boundary<V: View + 'static>(
    render: impl Fn() -> V + 'static,
) -> ErrorBoundary {
    split_chunk_error_boundary_inner(render, false)
}

/// Full-bleed custom-page variant of [`split_chunk_error_boundary`] that wraps the retry card in
/// a centered `1180px` padded container matching custom page bands (never flush against the navbar).
pub fn split_chunk_page_error_boundary<V: View + 'static>(
    render: impl Fn() -> V + 'static,
) -> ErrorBoundary {
    split_chunk_error_boundary_inner(render, true)
}

fn split_chunk_error_boundary_inner<V: View + 'static>(
    render: impl Fn() -> V + 'static,
    padded: bool,
) -> ErrorBoundary {
    let epoch = split_chunk_retry_epoch();
    ErrorBoundary::new(render, move |report, reset| {
        split_chunk_error_card(report, reset, epoch, padded)
    })
    .reset_key(move || epoch.get())
}

fn split_chunk_error_card(
    _report: UiErrorReport,
    reset: ErrorBoundaryReset,
    epoch: Signal<u32>,
    padded: bool,
) -> Node {
    let card = Node::new()
        .test_id("docs-split-chunk-error")
        .aria(AriaProps::new().role(AriaRole::Alert))
        .style(move || {
            let t = use_theme();
            TypedStyle::row()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(12.0)
                .padding_xy(14.0, 10.0)
                .radius(t.radius.md)
                .bg(t.surface.sunken)
                .border(1.0, t.border.default)
        })
        .child(Text("Unable to load this section. Check your connection and try again.").style(move || {
            let t = use_theme();
            TypedStyle::new().font_size(t.typography.label.size).color(t.text.secondary)
        }))
        .child(
            Node::new()
                .test_id("docs-split-chunk-retry")
                .aria(AriaProps::new().role(AriaRole::Button).label("Retry loading section"))
                .style(move || {
                    let t = use_theme();
                    let hover = t.state.hover;
                    let active = t.state.active;
                    let focus = t.border.focus;
                    TypedStyle::row()
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .padding_xy(10.0, 5.0)
                        .radius(t.radius.sm)
                        .bg(t.surface.raised)
                        .border(1.0, t.border.strong)
                        .cursor(CursorKind::Pointer)
                        .on_hover_with(|s| s.bg(hover))
                        .on_active_with(|s| s.bg(active))
                        .on_focus_visible_with(|s| s.outline(2.0, focus).outline_offset(-2.0))
                })
                .on_press(move |_| {
                    epoch.update(|n| *n = n.wrapping_add(1));
                    reset.reset();
                })
                .child(Text("Retry").style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .font_size(t.typography.label.size)
                        .font_weight(600)
                        .color(t.text.primary)
                })),
        );
    if padded {
        Node::new()
            .test_id("docs-split-chunk-error-frame")
            .style(
                TypedStyle::col()
                    .width_pct(100.0)
                    .max_width_px(1180.0)
                    .padding_xy(32.0, 48.0),
            )
            .child(card)
    } else {
        card
    }
}
