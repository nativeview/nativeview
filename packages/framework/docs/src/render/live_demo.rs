//! Interactive `:::demo{id="..."}` / `<LiveDemo id="..." />` playground frame with `Preview | Code`
//! `nativeview_ui` WAI-ARIA tabs; the frame is a [`nativeview_island::IslandRegion`] activated by
//! its `hydrate` trigger.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_island::{IslandRegionValue, IslandTrigger};
use nativeview_mdx::Block;
use nativeview_reactive::{LocalSignal, provide_context, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Overflow};
use nativeview_ui::{use_theme, Separator, TabList, TabPanel, TabTrigger, TabsRoot};
use nativeview_view::{component, table_value, AnyView, AriaProps, Node, Text, View};

use crate::hooks::try_use_docs_state;
use crate::render::code_block::{highlight_with_ambient_highlighter, HighlightedCodeView};
use crate::route::DocsRoute;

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
    let hydrate_str = hydrate.as_str();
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
                }))
                .child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(6.0, 1.0)
                                .radius(4.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        })
                        .child(Text(hydrate_str).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .font_weight(600)
                                .color(theme.status.info.text)
                        })),
                ),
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
                    .min_height_px(min_height as f32)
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
                .flex_col()
                .radius(10.0)
                .border(1.0, theme.border.default)
                .bg(theme.surface.base)
                .overflow_mode(Overflow::Hidden)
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

/// Shared `nativeview-motion` [`nativeview_motion::projection::LayoutGroup`] namespace provided
/// at the [`crate::DocsApp`] router root so `<ModuleBento>` tiles and `<ModuleGuideHero>` headers
/// share a projection group across SPA route transitions.
pub const DOCS_MODULE_BENTO_LAYOUT_GROUP: &str = "docs-module-bento";

/// Prefix used in [`crate::PlaygroundRegistry`] for frameless `<ModuleBento id="..." />` showcases.
pub const MODULE_BENTO_REGISTRY_PREFIX: &str = "bento-";

/// Prefix used in [`crate::PlaygroundRegistry`] for `<ModuleGuideHero id="..." />` guide headers.
pub const MODULE_GUIDE_HERO_REGISTRY_PREFIX: &str = "bento-hero-";

/// Ambient SPA handoff recording which `<ModuleBento>` tile `layout_id` triggered navigation into
/// a `<ModuleGuideHero>` (when multiple bento tiles link to the same guide page, each tile owns a
/// distinct `layout_id` and the destination hero adopts the clicked tile's `layout_id`).
#[derive(Clone, Copy)]
pub struct ModuleBentoTransition {
    active: LocalSignal<Option<(String, String)>>,
}

impl Default for ModuleBentoTransition {
    fn default() -> Self {
        Self::new()
    }
}

impl ModuleBentoTransition {
    /// Creates an empty transition handoff signal in the current reactive scope.
    #[must_use]
    pub fn new() -> Self {
        Self {
            active: LocalSignal::new(None),
        }
    }

    /// Records that tile `tile_layout_id` is transitioning into guide hero `hero_id`.
    pub fn record_click(&self, hero_id: impl Into<String>, tile_layout_id: impl Into<String>) {
        self.active
            .set(Some((hero_id.into(), tile_layout_id.into())));
    }

    /// Returns the recorded tile `layout_id` if the most recent tile click targeted `hero_id`.
    #[must_use]
    pub fn active_layout_id_for(&self, hero_id: &str) -> Option<String> {
        self.active.with_untracked(|slot| {
            slot.as_ref()
                .filter(|(target, _)| target == hero_id)
                .map(|(_, tile_id)| tile_id.clone())
        })
    }
}

/// Reads the enclosing [`ModuleBentoTransition`] provided by [`crate::DocsApp`], if any.
#[must_use]
pub fn try_use_module_bento_transition() -> Option<ModuleBentoTransition> {
    try_use_context::<ModuleBentoTransition>()
}

/// Ambient props provided by [`ModuleGuideHeroView`] to registered `bento-hero-<id>` renderers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleGuideHeroContext {
    /// Guide hero identifier (without the `bento-hero-` registry prefix).
    pub id: String,
    /// Optional resolved back-navigation route supplied via `<ModuleGuideHero back="..." />`.
    pub back_route: Option<DocsRoute>,
}

/// Reads the enclosing [`ModuleGuideHeroContext`] inside a registered `bento-hero-<id>` renderer.
#[must_use]
pub fn try_use_module_guide_hero_context() -> Option<ModuleGuideHeroContext> {
    try_use_context::<ModuleGuideHeroContext>()
}

/// Frameless interactive module bento showcase rendered for `<ModuleBento id="..." />`.
///
/// Looks up `bento-{id}` in [`crate::PlaygroundRegistry`] and wraps it in a
/// [`nativeview_island::IslandRegion`] without the `Preview | Code` tab chrome so product bento
/// grids render edge-to-edge inside module docs pages.
#[component]
pub fn ModuleBentoView(id: String, hydrate: IslandTrigger) -> impl View {
    let state = try_use_docs_state();
    let registry_key = format!("{MODULE_BENTO_REGISTRY_PREFIX}{id}");
    let entry = state.and_then(|s| s.playground(&registry_key));
    let label = entry
        .as_ref()
        .map(|e| e.meta.title.clone())
        .unwrap_or_else(|| format!("{id} module showcase"));
    let id_for_island = registry_key.clone();
    let missing_id = id.clone();

    let content = if let Some(ref registered) = entry {
        (registered.render)()
    } else {
        let msg = format!(
            "Module bento '{missing_id}' ('{registry_key}') is not registered in PlaygroundRegistry."
        );
        AnyView::new(Text(msg).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .color(theme.text.secondary)
        }))
    };

    Node::new()
        .test_id(format!("docs-module-bento-{id}"))
        .aria(AriaProps::new().role(AriaRole::Region).label(label))
        .with(table_value::<IslandRegionValue, _>(move || {
            IslandRegionValue {
                id: id_for_island.clone(),
                trigger: hydrate,
            }
        }))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col())
        .child(content)
}

/// Compact module guide hero rendered for `<ModuleGuideHero id="..." back="..." />`.
///
/// Looks up `bento-hero-{id}` in [`crate::PlaygroundRegistry`], provides
/// [`ModuleGuideHeroContext`] with the resolved `back` route, and wraps it in a frameless
/// [`nativeview_island::IslandRegion`] so the hero card can FLIP-morph smoothly from and back
/// into its corresponding `<ModuleBento>` tile via `nativeview-motion`.
#[component]
pub fn ModuleGuideHeroView(
    /// Hero identifier registered under `bento-hero-{id}` in [`crate::PlaygroundRegistry`].
    id: String,
    /// Optional content or docs route for the hero's back link (e.g. `"/modules/camera"`).
    back: Option<String>,
    /// Hydration trigger for the hero island region.
    hydrate: IslandTrigger,
) -> impl View {
    let state = try_use_docs_state();
    let back_route = back.map(|raw| {
        state.map_or_else(
            || DocsRoute::new(&raw),
            |s| s.config().docs_route_for_content(&raw),
        )
    });
    provide_context(ModuleGuideHeroContext {
        id: id.clone(),
        back_route,
    });

    let registry_key = format!("{MODULE_GUIDE_HERO_REGISTRY_PREFIX}{id}");
    let entry = state.and_then(|s| s.playground(&registry_key));
    let label = entry
        .as_ref()
        .map(|e| e.meta.title.clone())
        .unwrap_or_else(|| format!("{id} guide hero"));
    let id_for_island = registry_key.clone();
    let missing_id = id.clone();

    let content = if let Some(ref registered) = entry {
        (registered.render)()
    } else {
        let msg = format!(
            "Module guide hero '{missing_id}' ('{registry_key}') is not registered in PlaygroundRegistry."
        );
        AnyView::new(Text(msg).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .color(theme.text.secondary)
        }))
    };

    Node::new()
        .test_id(format!("docs-module-guide-hero-{id}"))
        .aria(AriaProps::new().role(AriaRole::Region).label(label))
        .with(table_value::<IslandRegionValue, _>(move || {
            IslandRegionValue {
                id: id_for_island.clone(),
                trigger: hydrate,
            }
        }))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col())
        .child(content)
}
