//! Interactive `:::demo{id="..."}` / `<LiveDemo id="..." />` playground frame with `Preview | Code`
//! `nativeview_ui` WAI-ARIA tabs; the frame is a [`nativeview_island::IslandRegion`] activated by
//! its `hydrate` trigger.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_island::{IslandRegionValue, IslandTrigger};
use nativeview_mdx::Block;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_ui::{use_theme, Separator, TabList, TabPanel, TabTrigger, TabsRoot};
use nativeview_view::{component, table_value, AnyView, AriaProps, Node, Text, View};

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
    let group_for_change = tab_group;
    let id_for_preview = id.clone();
    let id_for_code = id.clone();
    let a11y_title = display_title.clone();
    let tab_list_label = format!("{display_title} view mode");

    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .padding_xy(12.0, 8.0),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                )
                .child(Text(display_title).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .font_weight(700)
                        .color(theme.text.primary)
                })),
        )
        .child(
            TabList::new()
                .accessibility_label(tab_list_label)
                .nv_style(TypedStyle::new().flex_shrink(0.0).padding(2.0).gap(4.0))
                .children((
                    TabTrigger::new("preview")
                        .test_id(format!("docs-demo-tab-preview-{id}"))
                        .nv_style(TypedStyle::new().padding_xy(9.0, 4.0))
                        .children(Text("Preview")),
                    TabTrigger::new("code")
                        .test_id(format!("docs-demo-tab-code-{id}"))
                        .nv_style(TypedStyle::new().padding_xy(9.0, 4.0))
                        .children(Text("Code")),
                )),
        );

    let preview_panel = TabPanel::new("preview")
        .test_id(format!("docs-demo-preview-{id}"))
        .nv_style(move || {
            let theme = use_theme();
            Some(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(min_height as f32)
                    .flex_col()
                    .padding(16.0)
                    .bg(theme.surface.canvas)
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
                    .padding(10.0)
                    .bg(theme.surface.base)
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
            .title(Some(format!("{id_for_code}.rs")))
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
                .overflow_mode(Overflow::Visible)
        })
        .child(
            TabsRoot::new()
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
