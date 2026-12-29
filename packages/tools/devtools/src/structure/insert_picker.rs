//! Floating searchable component & primitive Insert picker for the Elements tree pane.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent, key_names};
use nativeview_engine::devtools::{ComponentCatalogEntry, SourcePlacement};
use nativeview_reactive::{ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Overflow};
use nativeview_ui::Input;
use nativeview_view::{For, Node, Show, Text, View, view};

use super::matching::{default_insert_args, filter_catalog_entries};
use super::types::InsertCategory;
use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

fn format_required_props(entry: &ComponentCatalogEntry) -> String {
    entry
        .props
        .iter()
        .filter(|p| p.required)
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect::<Vec<_>>()
        .join(", ")
}

fn source_badge_label(source: &str) -> &'static str {
    match source {
        "primitive" => "Primitive",
        "project" => "Project",
        "library" => "UI",
        _ => "Component",
    }
}

impl DevToolsState {
    /// Returns the filtered component catalog for the currently open Insert picker.
    pub fn filtered_insert_catalog(&self) -> Vec<ComponentCatalogEntry> {
        let Some(picker) = self.source.structure.insert_picker.get() else {
            return Vec::new();
        };
        let catalog = self.source.structure.catalog.get();
        filter_catalog_entries(&catalog, picker.category, &picker.query)
    }

    pub(crate) fn set_insert_query(&self, query: String) {
        if let Some(mut picker) = untrack(|| self.source.structure.insert_picker.get()) {
            picker.query = query;
            picker.highlighted = 0;
            self.source.structure.insert_picker.set(Some(picker));
        }
    }

    pub(crate) fn set_insert_category(&self, category: InsertCategory) {
        if let Some(mut picker) = untrack(|| self.source.structure.insert_picker.get()) {
            picker.category = category;
            picker.highlighted = 0;
            self.source.structure.insert_picker.set(Some(picker));
        }
    }

    pub(crate) fn set_insert_placement(&self, placement: SourcePlacement) {
        if let Some(mut picker) = untrack(|| self.source.structure.insert_picker.get()) {
            picker.placement = placement;
            self.source.structure.insert_picker.set(Some(picker));
        }
    }

    pub(crate) fn move_insert_highlight(&self, delta: isize) {
        let items = untrack(|| self.filtered_insert_catalog());
        if items.is_empty() {
            return;
        }
        if let Some(mut picker) = untrack(|| self.source.structure.insert_picker.get()) {
            let max_idx = items.len() - 1;
            picker.highlighted = picker
                .highlighted
                .min(max_idx)
                .saturating_add_signed(delta)
                .min(max_idx);
            self.source.structure.insert_picker.set(Some(picker));
        }
    }

    /// Commits the highlighted (or explicitly clicked) component from the open Insert picker.
    pub fn commit_insert_entry(&self, entry: &ComponentCatalogEntry) {
        let Some(picker) = untrack(|| self.source.structure.insert_picker.get()) else {
            return;
        };
        self.source.structure.insert_picker.set(None);
        let (props, text) = default_insert_args(entry);
        self.insert_element(
            picker.target_place,
            picker.placement,
            entry.name.clone(),
            props,
            text,
        );
    }

    /// Commits the currently keyboard-highlighted entry in the Insert picker.
    pub fn commit_highlighted_insert(&self) {
        let items = untrack(|| self.filtered_insert_catalog());
        let Some(picker) = untrack(|| self.source.structure.insert_picker.get()) else {
            return;
        };
        if let Some(entry) = items.get(picker.highlighted).or_else(|| items.first()) {
            self.commit_insert_entry(entry);
        }
    }
}

/// Shared selectable chip/pill toggle button used across DevTools control strips.
pub(crate) fn toggle_chip<P: Fn() -> DevToolsPalette + Copy + 'static>(
    pal: P,
    test_id: impl Into<Cow<'static, str>>,
    label: impl Into<Cow<'static, str>>,
    muted_inactive: bool,
    active: impl Fn() -> bool + 'static,
    on_press: impl Fn() + Clone + 'static,
) -> impl View {
    let (test_id, label): (Cow<'static, str>, Cow<'static, str>) = (test_id.into(), label.into());
    let node = Node::new().test_id(test_id).style(move || {
        let p = pal();
        let on = active();
        TypedStyle::new()
            .cursor(CursorKind::Pointer)
            .padding_xy(6.0, 2.0)
            .border_radius(4.0)
            .border_width(1.0)
            .border_color(if on { p.accent } else { p.border })
            .bg(if on { p.accent } else { p.bg_subtle })
            .font_size(10.0)
            .font_weight(if on { 600 } else if muted_inactive { 500 } else { 400 })
            .text_color(if on {
                p.accent_fg
            } else if muted_inactive {
                p.text_muted
            } else {
                p.text
            })
    });
    pressable(node, AriaRole::Button, label.clone(), on_press).child(Text(label))
}

fn placement_pill<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    test_id: &'static str,
    label: &'static str,
    placement: SourcePlacement,
) -> impl View + use<P> {
    let s_on = state.clone();
    let s_go = state.clone();
    toggle_chip(
        pal,
        test_id,
        label,
        true,
        move || {
            s_on.source
                .structure
                .insert_picker
                .with(|p| p.as_ref().is_some_and(|s| s.placement == placement))
        },
        move || s_go.set_insert_placement(placement),
    )
}

fn category_pill<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    test_id: &'static str,
    label: &'static str,
    category: InsertCategory,
) -> impl View + use<P> {
    let s_on = state.clone();
    let s_go = state.clone();
    toggle_chip(
        pal,
        test_id,
        label,
        true,
        move || {
            s_on.source
                .structure
                .insert_picker
                .with(|p| p.as_ref().is_some_and(|s| s.category == category))
        },
        move || s_go.set_insert_category(category),
    )
}

/// Renders the floating searchable Insert picker capped to the tree pane viewport.
pub(crate) fn insert_picker_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let s_open = state.clone();
    Show::new(
        move || s_open.source.structure.insert_picker.with(Option::is_some),
        move || {
            let (s_val, s_gen, s_focus, s_chg, s_sub, s_key, s_close) = (
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
            );
            let (s_loading, s_err_show, s_err_txt, s_retry, s_empty, s_items, s_row, s_pane_h) = (
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
            );
            let close_btn = Node::new().test_id("nv-dt-insert-close").style(move || {
                let p = pal();
                TypedStyle::new()
                    .cursor(CursorKind::Pointer)
                    .padding_xy(6.0, 2.0)
                    .border_radius(4.0)
                    .border_width(1.0)
                    .border_color(p.border)
                    .bg(p.bg_subtle)
                    .font_size(10.0)
                    .text_color(p.text_muted)
            });

            Node::new()
                .test_id("nv-dt-insert-picker")
                .style(move || {
                    let p = pal();
                    let (_, pane_h) = s_pane_h.source.structure.pane_size.get();
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(8.0)
                        .inset_left_px(8.0)
                        .inset_right_px(8.0)
                        .max_height_px((pane_h - 16.0).clamp(120.0, 300.0))
                        .z_index(80)
                        .flex_col()
                        .gap(6.0)
                        .padding(8.0)
                        .border_radius(6.0)
                        .bg(p.bg_elevated)
                        .border_width(1.0)
                        .border_color(p.border)
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .font_weight(600)
                                        .text_color(pal().text)
                                })
                                .child(Text("Insert element")),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(3.0),
                                )
                                .child(placement_pill(
                                    &state,
                                    pal,
                                    "nv-dt-insert-place-inside",
                                    "Inside",
                                    SourcePlacement::InsideLast,
                                ))
                                .child(placement_pill(
                                    &state,
                                    pal,
                                    "nv-dt-insert-place-before",
                                    "Before",
                                    SourcePlacement::Before,
                                ))
                                .child(placement_pill(
                                    &state,
                                    pal,
                                    "nv-dt-insert-place-after",
                                    "After",
                                    SourcePlacement::After,
                                ))
                                .child(
                                    pressable(
                                        close_btn,
                                        AriaRole::Button,
                                        "Close insert picker",
                                        move || s_close.close_structural_overlays(),
                                    )
                                    .child(Text("\u{00d7}")),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            if cx.event().is_composing() {
                                return;
                            }
                            match cx.event().key() {
                                key_names::ARROW_DOWN => {
                                    cx.prevent_default();
                                    cx.stop_propagation();
                                    s_key.move_insert_highlight(1);
                                }
                                key_names::ARROW_UP => {
                                    cx.prevent_default();
                                    cx.stop_propagation();
                                    s_key.move_insert_highlight(-1);
                                }
                                key_names::ENTER => {
                                    cx.prevent_default();
                                    cx.stop_propagation();
                                    s_key.commit_highlighted_insert();
                                }
                                key_names::ESCAPE => {
                                    cx.prevent_default();
                                    cx.stop_propagation();
                                    s_key.close_structural_overlays();
                                }
                                _ => {}
                            }
                        })
                        .child(view! {
                            Input(
                                test_id: "nv-dt-insert-search",
                                placeholder: "Search primitives, project, UI components...",
                                accessibility_label: "Search insertable components",
                                autofocus: true,
                                focus_request_gen: move || {
                                    s_focus.source.structure.insert_picker.with(|p| {
                                        p.as_ref().map_or(0, |s| s.generation)
                                    })
                                },
                                value: move || {
                                    s_val.source.structure.insert_picker.with(|p| {
                                        p.as_ref().map_or_else(String::new, |s| s.query.clone())
                                    })
                                },
                                value_gen: move || {
                                    s_gen.source.structure.insert_picker.with(|p| {
                                        p.as_ref().map_or(0, |s| s.generation)
                                    })
                                },
                                on_change: move |q: String| s_chg.set_insert_query(q),
                                on_submit: move |_| s_sub.commit_highlighted_insert(),
                            )
                        }),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(4.0),
                        )
                        .child(category_pill(
                            &state,
                            pal,
                            "nv-dt-insert-cat-all",
                            "All",
                            InsertCategory::All,
                        ))
                        .child(category_pill(
                            &state,
                            pal,
                            "nv-dt-insert-cat-primitives",
                            "Primitives",
                            InsertCategory::Primitives,
                        ))
                        .child(category_pill(
                            &state,
                            pal,
                            "nv-dt-insert-cat-project",
                            "Project",
                            InsertCategory::Project,
                        ))
                        .child(category_pill(
                            &state,
                            pal,
                            "nv-dt-insert-cat-library",
                            "UI Library",
                            InsertCategory::Library,
                        )),
                )
                .child(Show::new(
                    move || s_loading.catalog_loading(),
                    move || {
                        Node::new()
                            .test_id("nv-dt-insert-loading")
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(10.5)
                                    .text_color(pal().text_muted)
                            })
                            .child(Text("Loading components\u{2026}"))
                    },
                ))
                .child(Show::new(
                    move || s_err_show.catalog_error().is_some(),
                    move || {
                        let st_txt = s_err_txt.clone();
                        let st_retry = s_retry.clone();
                        let retry_btn =
                            Node::new().test_id("nv-dt-insert-retry").style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .cursor(CursorKind::Pointer)
                                    .flex_shrink(0.0)
                                    .padding_xy(6.0, 2.0)
                                    .border_radius(4.0)
                                    .border_width(1.0)
                                    .border_color(p.error)
                                    .bg(p.bg)
                                    .font_size(10.0)
                                    .font_weight(600)
                                    .text_color(p.error)
                            });
                        Node::new()
                            .test_id("nv-dt-insert-error")
                            .style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(6.0)
                                    .padding_xy(6.0, 4.0)
                                    .border_radius(4.0)
                                    .bg(p.error_bg)
                            })
                            .child(
                                Node::new()
                                    .style(move || {
                                        TypedStyle::new()
                                            .flex_grow(1.0)
                                            .min_width_px(0.0)
                                            .font_size(10.0)
                                            .text_color(pal().error)
                                    })
                                    .child(Text(move || {
                                        st_txt.catalog_error().unwrap_or_default()
                                    })),
                            )
                            .child(
                                pressable(
                                    retry_btn,
                                    AriaRole::Button,
                                    "Retry loading components",
                                    move || st_retry.refresh_component_catalog(),
                                )
                                .child(Text("Retry")),
                            )
                    },
                ))
                .child(
                    Node::new()
                        .test_id("nv-dt-insert-list")
                        .style(
                            TypedStyle::new()
                                .flex_col()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_height_px(40.0)
                                .overflow_x(Overflow::Hidden)
                                .overflow_y(Overflow::Auto)
                                .gap(2.0),
                        )
                        .child(For::new(
                            move || {
                                s_items
                                    .filtered_insert_catalog()
                                    .into_iter()
                                    .enumerate()
                                    .collect::<Vec<_>>()
                            },
                            |(_, e): &(usize, ComponentCatalogEntry)| {
                                (e.source.clone(), e.name.clone())
                            },
                            move |item: ReadSignal<(usize, ComponentCatalogEntry)>| {
                                catalog_row_view(s_row.clone(), pal, item)
                            },
                        )),
                )
                .child(Show::new(
                    move || {
                        !s_empty.catalog_loading()
                            && s_empty.catalog_error().is_none()
                            && s_empty.filtered_insert_catalog().is_empty()
                    },
                    move || {
                        Node::new()
                            .test_id("nv-dt-insert-empty")
                            .style(move || {
                                TypedStyle::new()
                                    .font_size(10.5)
                                    .text_color(pal().text_muted)
                            })
                            .child(Text("No matching components"))
                    },
                ))
        },
    )
}

fn catalog_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    item: ReadSignal<(usize, ComponentCatalogEntry)>,
) -> impl View + use<P> {
    let (_, entry) = untrack(|| item.get());
    let name = entry.name.clone();
    let badge = source_badge_label(&entry.source);
    let props_preview = format_required_props(&entry);
    let accepts_children = entry.accepts_children;
    let test_id = format!("nv-dt-insert-item-{name}");
    let label = format!("Insert {name} ({badge})");

    let s_hi = state.clone();
    let s_click = state;
    let click_entry = entry;

    let row = Node::new().test_id(test_id).style(move || {
        let p = pal();
        let idx = item.get().0;
        let highlighted = s_hi
            .source
            .structure
            .insert_picker
            .with(|pk| pk.as_ref().is_some_and(|s| s.highlighted == idx));
        TypedStyle::new()
            .cursor(CursorKind::Pointer)
            .flex_row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::SpaceBetween)
            .gap(6.0)
            .padding_xy(6.0, 4.0)
            .border_radius(4.0)
            .bg(if highlighted {
                p.bg_selected
            } else {
                ColorRgba::TRANSPARENT
            })
    });
    pressable(row, AriaRole::Button, label, move || {
        s_click.commit_insert_entry(&click_entry);
    })
    .child(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(6.0)
                    .flex_grow(1.0)
                    .min_width_px(0.0),
            )
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_family(MONO_FONT)
                            .font_size(11.0)
                            .font_weight(600)
                            .text_color(pal().tag)
                    })
                    .child(Text(name)),
            )
            .child(Show::new(!props_preview.is_empty(), move || {
                let text = props_preview.clone();
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .min_width_px(0.0)
                            .max_lines(1)
                            .font_family(MONO_FONT)
                            .font_size(9.5)
                            .text_color(pal().text_muted)
                    })
                    .child(Text(text))
            })),
    )
    .child(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .gap(4.0),
            )
            .child(Show::new(accepts_children, move || {
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_family(MONO_FONT)
                            .font_size(9.5)
                            .text_color(pal().text_muted)
                    })
                    .child(Text("{\u{2026}}"))
            }))
            .child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .padding_xy(4.0, 1.0)
                            .border_radius(3.0)
                            .bg(p.component_bg)
                            .font_size(9.5)
                            .font_weight(600)
                            .text_color(p.component)
                    })
                    .child(Text(badge)),
            ),
    )
}
