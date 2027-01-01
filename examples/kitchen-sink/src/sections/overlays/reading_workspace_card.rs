//! Reading workspace showcase demonstrating [`SlidingPanes`] horizontal pane stacks with
//! collapsed spines, [`AnchoredMargin`] block-aligned side notes, a non-modal 3-detent
//! [`BottomSheet`] publishing live [`use_sheet_obstruction_height`], and a search [`Input`]
//! demonstrating `blur_on_submit` and programmatic blur (`blur_request_gen`).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::tables::FlexDirection;
use nativeview_tables::{FlexWrap, RowPatch, StylePatchExt};
use nativeview_ui::components::passage_links::{LinkSide, use_passage_links};
use nativeview_ui::components::reading::MarginListRule;
use nativeview_ui::{
    AnchoredMargin, AnchoredMarginEntry, Badge, BadgeVariant, BottomSheet, Button, ButtonSize,
    ButtonVariant, Input, ScrollArea, SheetDetent, SlidingPaneItem, SlidingPanes,
    use_sheet_obstruction_height, use_theme,
};
use nativeview_view::{AnyView, IntoAnyView, Node, Prop, View, component, view};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

/// A pane of text. It scrolls, because larger text is higher than the stack of panes.
fn chapter(is_active: bool, text: &'static str) -> AnyView {
    view! {
        ScrollArea(nv_style: TypedStyle::new().flex_1().min_height_px(0.0)) {
            Node(style: TypedStyle::new().flex_col().gap(8.0).padding(12.0)) {
                Badge(
                    label: if is_active { "Active Pane" } else { "Reference Pane" },
                    variant: if is_active { BadgeVariant::Accent } else { BadgeVariant::Neutral },
                )
                Text(text, class: "text-xs text-muted-foreground")
            }
        }
    }
    .into_any_view()
}

#[component]
pub(super) fn ReadingWorkspaceShowcaseCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let active_pane = LocalSignal::new(0usize);
    let non_modal_open = LocalSignal::new(false);
    let active_detent = LocalSignal::new(0usize);
    let search_query = LocalSignal::new(String::new());
    let last_submitted = LocalSignal::new(String::from("none"));
    let blur_gen = LocalSignal::new(0u32);

    let links = use_passage_links();
    let selected = LocalSignal::new(None::<&'static str>);

    let panes = move || {
        vec![
            SlidingPaneItem::new("chapter-1", "Chapter 1", move |_is_active| {
                let blocks = [
                    ("sec-1", "1. Overview", "Primary reading content paired with side margin notes."),
                    ("sec-2", "2. Architecture", "Sibling panes stay readable alongside the active pane."),
                    ("sec-3", "3. References", "Selecting a block aligns the companion margin cleanly."),
                ];
                let mut content = Node::new().style(TypedStyle::new().flex_col().gap(8.0).flex_1().min_width_px(0.0));
                for (key, heading, body) in blocks {
                    let block = Node::new()
                        .test_id(format!("ks-rw-block-{key}"))
                        .style(move || {
                            let t = use_theme();
                            let selected = selected.get() == Some(key);
                            TypedStyle::new()
                                .flex_col()
                                .gap(4.0)
                                .padding(10.0)
                                .radius(t.radius.md)
                                .bg(if selected { t.surface.subtle } else { t.surface.canvas })
                                .border(1.0, if selected { t.border.focus } else { t.border.subtle })
                        })
                        .on_press(move |_| selected.set(Some(key)))
                        .child(view! {
                            Node(style: TypedStyle::new().flex_col().gap(2.0)) {
                                Text(heading, class: "text-sm font-medium text-foreground")
                                Text(body, class: "text-xs text-muted-foreground")
                            }
                        });
                    content = content.child(links.passage(LinkSide::Start, key, block));
                }
                let entries = vec![
                    AnchoredMarginEntry::new("note-1", "sec-1", |active| {
                        view! {
                            Node(style: move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .padding(8.0)
                                    .radius(t.radius.sm)
                                    .bg(t.surface.subtle)
                                    .border(1.0, if active { t.border.focus } else { t.border.subtle })
                            }) {
                                Text("Note aligned to section 1", class: "text-xs text-foreground")
                            }
                        }
                        .into_any_view()
                    }),
                    AnchoredMarginEntry::new("note-2", "sec-3", |active| {
                        view! {
                            Node(style: move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .padding(8.0)
                                    .radius(t.radius.sm)
                                    .bg(t.surface.subtle)
                                    .border(1.0, if active { t.border.focus } else { t.border.subtle })
                            }) {
                                Text("Note aligned to section 3", class: "text-xs text-foreground")
                            }
                        }
                        .into_any_view()
                    }),
                    AnchoredMarginEntry::new("note-unanchored", "", |_active| {
                        view! {
                            Node(style: move || {
                                let t = use_theme();
                                TypedStyle::new()
                                    .padding(8.0)
                                    .radius(t.radius.sm)
                                    .bg(t.surface.subtle)
                                    .border(1.0, t.border.subtle)
                            }) {
                                Text("Document-level margin note", class: "text-xs text-muted-foreground")
                            }
                        }
                        .into_any_view()
                    }),
                ];
                // The pane can be narrow in a wide window, so the rule asks for the pane.
                let narrow = ContainerQuery::max_width(360);
                let margin = AnchoredMargin::builder()
                    .links(links)
                    .entries(entries)
                    .active(move || selected.get())
                    .width_px(150.0)
                    .list_when(MarginListRule::Container(narrow))
                    .test_id("ks-rw-margin")
                    .build();
                let row = Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .gap(10.0)
                            .padding(12.0)
                            .width_pct(100.0)
                            .at_container(narrow, RowPatch::new().flex_direction(FlexDirection::Column)),
                    )
                    .child(content)
                    .child(margin);
                AnyView::new(links.surface(
                    LinkSide::Start,
                    Node::new()
                        .style(TypedStyle::new().width_pct(100.0).height_px(210.0).container_inline_size())
                        .child(links.content(LinkSide::Start, row)),
                ))
            })
            .with_kicker("01"),
            SlidingPaneItem::new("chapter-2", "Chapter 2", |is_active| {
                chapter(is_active, "Click any collapsed spine or press Prev/Next to shift focus across stacked panes.")
            })
            .with_kicker("02"),
            SlidingPaneItem::new("chapter-3", "Chapter 3", |is_active| {
                chapter(is_active, "Overflowed ancestor panes collapse into clickable vertical spines.")
            })
            .with_kicker("03"),
        ]
    };

    view! {
        DemoStage(
            test_id: "ks-reading-workspace-card",
            title: move || Some(copy("Reading Workspace: SlidingPanes, AnchoredMargin & Non-Modal Sheet", pseudo.get())),
            description: "Horizontal multi-pane stack with collapsed spines, block-aligned side margin notes, persistent non-modal BottomSheet obstruction tracking, and search Input blur-on-submit.",
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                    Button(
                        test_id: "ks-rw-pane-prev",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| active_pane.set(active_pane.get().saturating_sub(1)),
                    ) {
                        Text("Prev Pane")
                    }
                    Button(
                        test_id: "ks-rw-pane-next",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| active_pane.set((active_pane.get() + 1).min(2)),
                    ) {
                        Text("Next Pane")
                    }
                    Button(
                        test_id: "ks-rw-nonmodal-toggle",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| non_modal_open.set(!non_modal_open.get()),
                    ) {
                        Text(move || if non_modal_open.get() { "Close Inspector Sheet" } else { "Open Non-Modal Sheet" })
                    }
                }
                Badge(
                    label: move || format!("Sheet Obstruction: {:.0} dp", use_sheet_obstruction_height()),
                    variant: BadgeVariant::Accent,
                )
            }

            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::new().width_px(240.0)) {
                    Input(
                        test_id: "ks-rw-search",
                        input_type: "search",
                        placeholder: "Search (blurs on Return)...",
                        value: search_query,
                        blur_request_gen: blur_gen,
                        on_change: move |next: String| search_query.set(next),
                        on_submit: move |submitted: String| last_submitted.set(submitted),
                    )
                }
                Button(
                    test_id: "ks-rw-blur-btn",
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    on_press: move |()| blur_gen.set(blur_gen.get().wrapping_add(1)),
                ) {
                    Text("Blur Search")
                }
                Badge(
                    label: move || format!("Submitted: {}", last_submitted.get()),
                    variant: BadgeVariant::Neutral,
                )
            }

            Node(style: TypedStyle::new().width_pct(100.0).height_px(240.0)) {
                SlidingPanes(
                    panes: panes,
                    active_index: active_pane,
                    pane_width_px: 340.0,
                    active_min_width_px: 280.0,
                    on_active_change: move |idx: usize| active_pane.set(idx),
                    test_id: "ks-rw-sliding-panes",
                )
            }
        }

        BottomSheet(
            test_id: "ks-rw-nonmodal-sheet",
            open: non_modal_open,
            modal: false,
            detents: vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
            active_detent: move || Some(active_detent.get()),
            title: "Non-Modal Inspector",
            on_open_change: move |next: bool| non_modal_open.set(next),
            on_dismiss: move |()| non_modal_open.set(false),
        ) {
            Node(style: TypedStyle::new().flex_col().gap(10.0).padding(16.0)) {
                Text(
                    "Content above remains interactive while this sheet stays docked; use_sheet_obstruction_height() reports its live covered height.",
                    class: "text-xs text-muted-foreground",
                )
                Node(style: TypedStyle::new().flex_row().gap(6.0)) {
                    Button(
                        test_id: "ks-rw-detent-peek",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| active_detent.set(0),
                    ) {
                        Text("Peek")
                    }
                    Button(
                        test_id: "ks-rw-detent-half",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| active_detent.set(1),
                    ) {
                        Text("Half")
                    }
                    Button(
                        test_id: "ks-rw-detent-full",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| active_detent.set(2),
                    ) {
                        Text("Full")
                    }
                }
            }
        }
    }
}
