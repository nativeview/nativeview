//! Searchable multi-story catalog indexing and live preview shell scaling
//! [`ComponentWorkbench`](crate::components::workbench::preview::ComponentWorkbench) to hundreds
//! of stories with instant ranked filtering, category facets, keyboard navigation, and route
//! handoff (`/stories/<id>` and `nv://open?route=/stories/<id>`).

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_primitives::{ScrollIntoViewOptions, use_scroll_into_view_controller};
use nativeview_reactive::{Memo, on_cleanup};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, CursorKind, FlexWrap, Overflow};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, TextProp, View, component};

pub mod index;

pub use self::index::{
    StoryRenderer, WorkbenchCatalogHandle, WorkbenchStory, WorkbenchStoryCatalog,
    WorkbenchStoryMatch, use_workbench_catalog,
};
#[cfg(feature = "text-input")]
use crate::NativeTextInput;
use crate::components::workbench::preview::ComponentWorkbench;
use crate::parts::compact_toggle_chip;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Multi-story searchable catalog view wrapping [`ComponentWorkbench`] with instant ranked
/// search, category filter chips, keyboard arrow navigation, and zero-remount preset switching.
#[component]
pub fn WorkbenchCatalog(
    handle: WorkbenchCatalogHandle,
    #[prop(default = "Storybook Workbench")] title: TextProp,
) -> impl View {
    let title = title.into_copy();
    let catalog = handle.catalog();
    let catalog_for_search = Arc::clone(&catalog);
    let scroll_ctrl = use_scroll_into_view_controller(ScrollIntoViewOptions::nearest());
    let matches_memo = Memo::new(move || {
        let q = handle.query();
        let cat = handle.category();
        catalog_for_search.search(&q, cat.as_deref())
    });

    let categories: Vec<(String, usize)> = catalog.categories().to_vec();
    let cat_chips: Vec<AnyView> = std::iter::once(AnyView::new(compact_toggle_chip(
        Some("workbench-catalog-cat-all".to_owned()),
        "All",
        move || handle.category().is_none(),
        move || handle.set_category(None),
    )))
    .chain(categories.into_iter().map(|(cat, count)| {
        let (cat_check, cat_press) = (cat.clone(), cat.clone());
        let slug: String = cat
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() {
                    b.to_ascii_lowercase() as char
                } else {
                    '-'
                }
            })
            .collect();
        AnyView::new(compact_toggle_chip(
            Some(format!("workbench-catalog-cat-{slug}")),
            format!("{cat} ({count})"),
            move || handle.category().as_deref() == Some(cat_check.as_str()),
            move || handle.set_category(Some(cat_press.clone())),
        ))
    }))
    .collect();

    let list_view = Match::new(
        move || matches_memo.get(),
        move |hits: &Vec<WorkbenchStoryMatch>| {
            if hits.is_empty() {
                return AnyView::new(
                    Text("No stories match the current filter.")
                        .test_id("workbench-catalog-empty")
                        .style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .font_size(t.typography.label.size)
                                .color(t.text.secondary)
                                .padding(t.spacing.sm)
                        }),
                );
            }
            let mounted_focus_ids: Vec<String> = hits
                .iter()
                .map(|m| format!("workbench-story-{}", m.id))
                .collect();
            if let Some(fs) = crate::use_focus_scope() {
                on_cleanup(move || {
                    fs.with_mut(|s| {
                        for id in &mounted_focus_ids {
                            s.unregister(id);
                        }
                    });
                });
            }
            let rows: Vec<AnyView> = hits
                .iter()
                .map(|m| {
                    let (id_sel, id_press, id_aria) = (m.id.clone(), m.id.clone(), m.id.clone());
                    let (row_title, row_cat, row_key) = (
                        m.title.clone(),
                        m.category.clone(),
                        format!("workbench-story-{}", m.id),
                    );
                    AnyView::new(
                        Node::new()
                            .test_id(row_key.clone())
                            .with(scroll_ctrl.item(row_key))
                            .aria(AriaProps::new().role(AriaRole::Button).current(move || {
                                (handle.active_story_id() == id_aria).then_some(AriaCurrent::Page)
                            }))
                            .style(move || {
                                let t = use_theme();
                                let selected = handle.active_story_id() == id_sel;
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_col()
                                    .gap(2.0)
                                    .padding_xy(10.0, 7.0)
                                    .radius(t.radius.sm)
                                    .cursor(CursorKind::Pointer)
                                    .bg(if selected {
                                        t.status.accent.subtle
                                    } else {
                                        ColorRgba::TRANSPARENT
                                    })
                                    .border(
                                        1.0,
                                        if selected {
                                            t.status.accent.border
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        },
                                    )
                            })
                            .on_press(move |_| {
                                let _ = handle.select_story(&id_press);
                            })
                            .child(Text(row_title).style(move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .font_size(t.typography.ui.size)
                                    .font_weight(500)
                                    .color(t.text.primary)
                            }))
                            .child(Text(row_cat).style(move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .font_size(t.typography.caption.size)
                                    .color(t.text.secondary)
                            })),
                    )
                })
                .collect();
            AnyView::new(
                Node::new()
                    .test_id("workbench-catalog-list")
                    .with(scroll_ctrl.container())
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .max_height(nativeview_abi::Dimension::Percent(75.0))
                            .overflow_y(Overflow::Auto)
                            .flex_col()
                            .gap(4.0),
                    )
                    .children(rows),
            )
        },
    );

    let catalog_for_stage = Arc::clone(&catalog);
    let stage = Match::new(
        move || handle.active_story_id(),
        move |story_id: &String| {
            let story = catalog_for_stage
                .by_id(story_id)
                .or_else(|| catalog_for_stage.stories().first());
            match story {
                Some(entry) => {
                    let story_title = format!("{} · {}", entry.category, entry.title);
                    AnyView::new(
                        ComponentWorkbench::new(handle.workbench())
                            .title(story_title)
                            .test_id("workbench-catalog-stage")
                            .children((entry.render)()),
                    )
                }
                None => AnyView::new(Text("Register stories to preview them here.")),
            }
        },
    );

    #[cfg(feature = "text-input")]
    let search_input = AnyView::new(
        NativeTextInput::new()
            .test_id("workbench-catalog-search")
            .accessibility_role(AriaRole::SearchBox)
            .accessibility_label("Filter stories")
            .placeholder("Filter stories…")
            .value(move || handle.query())
            .on_change(move |q: String| handle.set_query(q)),
    );
    #[cfg(not(feature = "text-input"))]
    let search_input = AnyView::empty();

    let sidebar = Node::new()
        .test_id("workbench-catalog-sidebar")
        .aria(
            AriaProps::new()
                .role(AriaRole::Navigation)
                .label("Story catalog"),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .width_px(268.0)
                .flex_shrink(0.0)
                .flex_col()
                .gap(t.spacing.sm)
                .padding(t.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: t.surface.raised,
                    border_width: 1.0,
                    border_color: t.border.subtle,
                    border_radius: t.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key();
            if key != "ArrowDown" && key != "ArrowUp" {
                return;
            }
            let hits = matches_memo.get();
            if hits.is_empty() {
                return;
            }
            cx.stop_propagation();
            let cur = handle.active_story_id();
            let next = match hits.iter().position(|h| h.id == cur) {
                Some(pos) if key == "ArrowDown" => (pos + 1) % hits.len(),
                Some(pos) => (pos + hits.len() - 1) % hits.len(),
                None if key == "ArrowDown" => 0,
                None => hits.len() - 1,
            };
            let chosen = hits[next].id.clone();
            let _ = handle.select_story(&chosen);
            let row_id = format!("workbench-story-{chosen}");
            scroll_ctrl.scroll_to_id(&row_id);
            if let Some(fs) = crate::use_focus_scope() {
                fs.with_mut(|s| {
                    s.register(row_id.clone());
                    let _ = s.focus(&row_id);
                });
            }
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                )
                .child(Text(title).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .font_size(t.typography.label.size)
                        .font_weight(600)
                        .color(t.text.primary)
                }))
                .child(
                    Text(move || format!("{} stories", matches_memo.with(Vec::len))).style(
                        move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .font_size(t.typography.caption.size)
                                .color(t.text.secondary)
                        },
                    ),
                ),
        )
        .child(search_input)
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(4.0),
                )
                .children(cat_chips),
        )
        .child(list_view);

    Node::new()
        .test_id("workbench-catalog")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::FlexStart)
                .gap(t.spacing.md)
        })
        .child(sidebar)
        .child(
            Node::new()
                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                .child(stage),
        )
}
