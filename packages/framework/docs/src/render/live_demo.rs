//! Interactive `:::demo{id="..."}` / `<LiveDemo id="..." />` playground frame with `Preview | Code`
//! `nativeview_ui` WAI-ARIA tabs and `data-nv-island` / `data-nv-hydrate` progressive hydration attributes.

use std::sync::Arc;

use dioxus_core_macro::Props;
use nativeview_abi::ColorRgba;
use nativeview_dioxus::prelude::*;
use nativeview_mdx::{Block, IslandTrigger, highlight_code};
use nativeview_ui::{Separator, TabList, TabPanel, TabTrigger, TabsRoot};

use crate::registry::PlaygroundRenderer;
use crate::render::code_block::HighlightedCodeView;
use crate::state::use_docs_state;

#[derive(Clone)]
struct PlaygroundRenderProp(PlaygroundRenderer);

impl PartialEq for PlaygroundRenderProp {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Dedicated component boundary so each registered playground closure owns an isolated Dioxus hook scope.
#[component]
fn PlaygroundHost(render: PlaygroundRenderProp) -> Element {
    (render.0)()
}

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
) -> Element {
    let mut state = use_docs_state();
    let tab_group = format!("demo-mode-{id}-{scope_key}");
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let mode = snap.active_tab(&tab_group, "preview");
    let entry = snap.playgrounds.get(&id).cloned();
    drop(snap);

    let normalized_mode = if mode == "code" { "code" } else { "preview" };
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

    let group_for_change = tab_group.clone();
    let highlighted = if normalized_mode == "code" {
        highlight_code(Some(&source_lang), &source_code, &[])
    } else {
        Vec::new()
    };

    rsx! {
        view {
            test_id: "docs-demo-{id}",
            accessibility_role: "region",
            accessibility_label: "{display_title}",
            nv_table: crate::render::html_data_attrs(vec![
                ("nativeview-island".to_owned(), id.clone()),
                ("nv-hydrate".to_owned(), hydrate_str.to_owned()),
            ]),
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .radius(10.0)
                .border(1.0, theme.border.default)
                .bg(theme.surface.base)
                .overflow_mode(Overflow::Hidden),

            TabsRoot {
                value: Some(normalized_mode.to_owned()),
                default_value: "preview".to_owned(),
                id_prefix: Some(format!("docs-demo-{id}")),
                nv_style: Some(TypedStyle::new().width_pct(100.0).gap(0.0)),
                on_change: move |next: String| {
                    state.write().set_active_tab(group_for_change.clone(), next);
                },

                // Header with title, hydration strategy badge, and Preview | Code TabList
                view {
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .padding_xy(12.0, 8.0),

                    view {
                        nv_style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                        text {
                            nv_style: TypedStyle::new().font_size(theme.typography.ui.size).font_weight(700).color(theme.text.primary),
                            "{display_title}"
                        }
                        view {
                            nv_style: TypedStyle::new()
                                .padding_xy(6.0, 1.0)
                                .radius(4.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default),
                            text {
                                nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(600).color(theme.status.info.text),
                                "{hydrate_str}"
                            }
                        }
                    }

                    TabList {
                        accessibility_label: Some(format!("{display_title} view mode")),
                        nv_style: Some(TypedStyle::new().flex_shrink(0.0).padding(2.0).gap(4.0)),
                        TabTrigger {
                            value: "preview".to_owned(),
                            test_id: Some(format!("docs-demo-tab-preview-{id}")),
                            nv_style: Some(TypedStyle::new().padding_xy(9.0, 4.0)),
                            "Preview"
                        }
                        TabTrigger {
                            value: "code".to_owned(),
                            test_id: Some(format!("docs-demo-tab-code-{id}")),
                            nv_style: Some(TypedStyle::new().padding_xy(9.0, 4.0)),
                            "Code"
                        }
                    }
                }

                Separator {}

                TabPanel {
                    value: "preview".to_owned(),
                    test_id: Some(format!("docs-demo-preview-{id}")),
                    nv_style: Some(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_height_px(min_height as f32)
                            .padding(16.0)
                            .bg(theme.surface.canvas)
                            .border(0.0, ColorRgba::TRANSPARENT)
                            .radius(0.0),
                    ),
                    if let Some(registered) = entry {
                        PlaygroundHost {
                            key: "playground-{id}",
                            render: PlaygroundRenderProp(registered.render),
                        }
                    } else {
                        text {
                            nv_style: TypedStyle::new().font_size(theme.typography.ui.size).color(theme.text.secondary),
                            "Interactive demo '{id}' is not registered in PlaygroundRegistry."
                        }
                    }
                }

                TabPanel {
                    value: "code".to_owned(),
                    test_id: Some(format!("docs-demo-code-{id}")),
                    nv_style: Some(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .padding(10.0)
                            .bg(theme.surface.base)
                            .border(0.0, ColorRgba::TRANSPARENT)
                            .radius(0.0),
                    ),
                    HighlightedCodeView {
                        code: source_code,
                        lang: Some(source_lang),
                        title: Some(format!("{id}.rs")),
                        lines: highlighted,
                        show_line_numbers: true,
                        block_key: format!("demo-code-{id}"),
                    }
                }
            }
        }
    }
}
