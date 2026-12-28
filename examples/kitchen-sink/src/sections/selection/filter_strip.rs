//! Composed horizontal filter-strip showcase built from four orthogonal primitives:
//!
//! 1. Horizontal scroll viewport (`tw!("overflow-x-auto scrollbar-none overscroll-x-contain")` +
//!    `ScrollProps::fading_edge_length` + `ScrollAffordance::horizontal()`).
//! 2. Universal selection & roving focus (`choice_group::Root` single-select and
//!    `choice_group::MultiRoot` multi-select).
//! 3. Theme-token pill chrome driven by `use_choice_item_selected` (`TypedStyle`, light & dark).
//! 4. Decoupled reactive filtering (`Memo` -> `For`).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, LocalSignal, Memo, ReadSignal};
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::{CursorKind, OverscrollBehavior, ScrollAxes, WhiteSpace};
use nativeview_ui::primitives::Orientation;
use nativeview_ui::{
    choice_group, use_choice_item_selected, use_theme, ChoiceActivation, ChoiceRole, ScaledRow,
    ScrollAffordance, Switch,
};
use nativeview_view::{
    component, view, AnyView, For, ModifierList, Node, Prop, ScrollProps, Show, Text, View,
};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

#[derive(Clone, Copy, PartialEq, Eq)]
struct FilterCategory {
    id: &'static str,
    label: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct WorkItem {
    id: &'static str,
    title: &'static str,
    category_id: &'static str,
    category_label: &'static str,
}

const CATEGORIES: [FilterCategory; 8] = [
    FilterCategory { id: "all", label: "All" },
    FilterCategory { id: "design", label: "Design" },
    FilterCategory { id: "engineering", label: "Engineering" },
    FilterCategory { id: "product", label: "Product" },
    FilterCategory { id: "research", label: "Research" },
    FilterCategory { id: "marketing", label: "Marketing" },
    FilterCategory { id: "security", label: "Security" },
    FilterCategory { id: "infra", label: "Infra" },
];

const WORK_ITEMS: [WorkItem; 8] = [
    WorkItem {
        id: "pricing-page",
        title: "Pricing page",
        category_id: "design",
        category_label: "Design",
    },
    WorkItem {
        id: "billing-api",
        title: "Billing API",
        category_id: "engineering",
        category_label: "Engineering",
    },
    WorkItem {
        id: "onboarding-survey",
        title: "Onboarding survey",
        category_id: "research",
        category_label: "Research",
    },
    WorkItem {
        id: "launch-roadmap",
        title: "Launch roadmap",
        category_id: "product",
        category_label: "Product",
    },
    WorkItem {
        id: "brand-campaign",
        title: "Brand campaign",
        category_id: "marketing",
        category_label: "Marketing",
    },
    WorkItem {
        id: "soc2-audit",
        title: "SOC 2 audit",
        category_id: "security",
        category_label: "Security",
    },
    WorkItem {
        id: "edge-cache",
        title: "Edge cache",
        category_id: "infra",
        category_label: "Infra",
    },
    WorkItem {
        id: "design-tokens",
        title: "Design tokens",
        category_id: "design",
        category_label: "Design",
    },
];

#[component]
fn FilterPill(id: &'static str, label: &'static str) -> impl View {
    let pill_test_id = format!("ks-filter-pill-{id}");
    choice_group::Item::builder()
        .value(id)
        .test_id(pill_test_id)
        .class(tw!(
            "shrink-0 rounded-full hover:opacity-90 active:scale-95 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
        ))
        .nv_style(move || {
            let theme = use_theme();
            let active = use_choice_item_selected(id);
            let bg = if active {
                theme.text.primary
            } else {
                theme.surface.subtle
            };
            TypedStyle::new()
                .flex_shrink(0.0)
                .radius(9999.0)
                .padding_xy(16.0, 8.0)
                .bg(bg)
                .cursor(CursorKind::Pointer)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
        })
        .children(AnyView::new(Text(label).style(move || {
            let theme = use_theme();
            let active = use_choice_item_selected(id);
            let fg = if active {
                theme.surface.base
            } else {
                theme.text.primary
            };
            TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .line_height_ratio(theme.typography.ui.line_height)
                .font_weight(if active { 600 } else { 500 })
                .white_space(WhiteSpace::NoWrap)
                .color(fg)
        })))
        .build()
}

fn filter_pills_children() -> AnyView {
    let mut children = Vec::with_capacity(CATEGORIES.len());
    for cat in CATEGORIES {
        children.push(AnyView::new(FilterPill::builder().id(cat.id).label(cat.label).build()));
    }
    AnyView::new(children)
}

#[component]
pub(super) fn FilterStripCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let hide_scrollbar = LocalSignal::new(true);
    let multi_mode = LocalSignal::new(false);
    let selected_single = LocalSignal::new("all".to_owned());
    let selected_multi = LocalSignal::new(vec!["all".to_owned()]);

    let visible_items = Memo::new(move || {
        if multi_mode.get() {
            let active = selected_multi.get();
            if active.is_empty() || active.iter().any(|v| v == "all") {
                WORK_ITEMS.to_vec()
            } else {
                WORK_ITEMS
                    .iter()
                    .copied()
                    .filter(|item| active.iter().any(|v| v == item.category_id))
                    .collect()
            }
        } else {
            let active = selected_single.get();
            if active.is_empty() || active == "all" {
                WORK_ITEMS.to_vec()
            } else {
                WORK_ITEMS
                    .iter()
                    .copied()
                    .filter(|item| item.category_id == active)
                    .collect()
            }
        }
    });

    let on_multi_change = Callback::new(move |next: Vec<String>| {
        let prev = selected_multi.get();
        let added_all = next.iter().any(|v| v == "all") && !prev.iter().any(|v| v == "all");
        let cleaned: Vec<String> = if added_all || next.is_empty() {
            vec!["all".to_owned()]
        } else {
            let without_all: Vec<String> = next.into_iter().filter(|v| v != "all").collect();
            if without_all.is_empty() {
                vec!["all".to_owned()]
            } else {
                without_all
            }
        };
        selected_multi.set(cleaned);
    });

    let make_strip_mods = move || {
        let mut mods = ModifierList::new();
        mods.push(
            ScrollProps::new()
                .axes(ScrollAxes::Horizontal)
                .overscroll_behavior_x(OverscrollBehavior::Contain)
                .fading_edge_length(24.0)
                .scroll_padding(24.0),
        );
        mods.push(ScrollAffordance::horizontal());
        mods
    };

    let strip_class = move || {
        if hide_scrollbar.get() {
            tw!("w-full flex-row items-center gap-2 overflow-x-auto scrollbar-none overscroll-x-contain px-1 py-1.5")
        } else {
            tw!("w-full flex-row items-center gap-2 overflow-x-auto scrollbar-auto overscroll-x-contain px-1 py-1.5")
        }
    };

    view! {
        DemoStage(
            test_id: "ks-filter-strip-card",
            title: move || Some(copy("Horizontal Filter Strip", pseudo.get())),
            description: move || Some(copy(
                "Horizontally scrollable category pills with hidden scrollbar chrome, dynamic edge fades, click-drag and wheel redirection, and roving keyboard navigation.",
                pseudo.get(),
            )),
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .max_width_px(420.0)
                    .flex_col()
                    .gap(12.0),
            ) {
                ScaledRow(justify: "space-between", align: "center") {
                    Switch(
                        test_id: "ks-filter-hide-scrollbar",
                        checked: hide_scrollbar,
                        label: "Hide scrollbar",
                        on_change: move |next: bool| hide_scrollbar.set(next),
                    )
                    Switch(
                        test_id: "ks-filter-multi-mode",
                        checked: multi_mode,
                        label: "Allow multiple filters",
                        on_change: move |next: bool| multi_mode.set(next),
                    )
                }

                // Constrained card surface so the pill strip naturally overflows horizontally on desktop and mobile.
                Node(
                    test_id: "ks-filter-strip-stage",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(14.0)
                            .padding(16.0)
                            .radius(14.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.subtle)
                    },
                ) {
                {Show::new(
                    move || !multi_mode.get(),
                    move || {
                        choice_group::Root::builder()
                            .test_id("ks-filter-strip-single")
                            .accessibility_label("Filter items by category")
                            .role(ChoiceRole::RadioGroup)
                            .orientation(Orientation::Horizontal)
                            .activation(ChoiceActivation::Automatic)
                            .value(selected_single)
                            .on_value_change(Callback::new(move |next: String| {
                                selected_single.set(next);
                            }))
                            .class(strip_class)
                            .with(make_strip_mods())
                            .children(filter_pills_children())
                            .build()
                    },
                )}
                {Show::new(
                    move || multi_mode.get(),
                    move || {
                        choice_group::MultiRoot::builder()
                            .test_id("ks-filter-strip-multi")
                            .accessibility_label("Filter items by categories")
                            .role(ChoiceRole::ToggleGroup)
                            .orientation(Orientation::Horizontal)
                            .activation(ChoiceActivation::Manual)
                            .values(selected_multi)
                            .on_values_change(on_multi_change)
                            .class(strip_class)
                            .with(make_strip_mods())
                            .children(filter_pills_children())
                            .build()
                    },
                )}

                Node(
                    test_id: "ks-filter-strip-list",
                    style: TypedStyle::new().width_pct(100.0).flex_col(),
                ) {
                    {For::new(
                        Prop::Derived(Box::new(move || visible_items.get())),
                        |item: &WorkItem| item.id,
                        move |row: ReadSignal<WorkItem>| {
                            let item = row.peek();
                            let row_tid = format!("ks-filter-row-{}", item.id);
                            Node::new()
                                .test_id(row_tid)
                                .style(move || {
                                    let theme = use_theme();
                                    let is_last = visible_items
                                        .with(|items| items.last().is_some_and(|l| l.id == item.id));
                                    let base = TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .padding_xy(4.0, 12.0);
                                    if is_last {
                                        base
                                    } else {
                                        base.border_bottom_width(1.0)
                                            .border_bottom_color(theme.border.subtle)
                                    }
                                })
                                .child(Text(item.title).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .font_weight(500)
                                        .color(theme.text.primary)
                                }))
                                .child(Text(item.category_label).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .color(theme.text.secondary)
                                }))
                        },
                    )}
                }
                }
            }
        }
    }
}
