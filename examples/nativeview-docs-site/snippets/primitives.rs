//! Compiled source for the code blocks on `docs/content/guides/primitives.mdx`.

use nativeview_reactive::{Callback, Signal};
use nativeview_tables::tables::Visual;
use nativeview_ui::prelude::*;
use nativeview_ui::primitives::use_hover_intent;
use nativeview_view::{AnyView, Node, Text, View, component, table_fn, view};

// region: presentation_modifiers
#[component]
pub fn LampSwitch() -> impl View {
    view! {
        Switch(
            test_id: "lamp",
            with: || table_fn(|tx, node| {
                tx.edit::<Visual>(node).z_index(Some(4));
            }),
            action: ToggleAction::from_modifier(|| {
                table_fn(|tx, node| {
                    tx.edit::<Visual>(node).opacity(1.0);
                })
            }),
        )
    }
}
// endregion: presentation_modifiers

// region: presentation_policy
pub fn app_presentation_policy() -> PresentationPolicy {
    PresentationPolicy::custom()
        .on_ios(PresentationMode::Native)
        .on_macos(PresentationMode::NativePopup)
        .on_compact(PresentationMode::NativePopup)
        .on_skia(PresentationMode::Custom)
}

#[component]
pub fn AdaptiveShell(children: AnyView) -> impl View {
    PresentationPolicyProvider::builder()
        .policy(app_presentation_policy())
        .children(children)
        .build()
}

pub fn resolved_mode_label() -> &'static str {
    match use_presentation_mode(None, PresentationCaps::ALL) {
        PresentationMode::Custom => "Custom",
        PresentationMode::NativePopup => "NativePopup",
        PresentationMode::Native => "Native",
    }
}
// endregion: presentation_policy

// region: hover_intent
#[component]
pub fn HoverPreview() -> impl View {
    let open = Signal::new(false);
    let intent = use_hover_intent(
        move || open.get(),
        || (300, 150),
        Callback::new(move |next| open.set(next)),
    );
    let trigger = intent.bind_trigger(Node::new()).child(Text("Details"));
    view! {
        {trigger}
        if open.get() {
            {intent.bind_content(Node::new()).child(Text("Preview body"))}
        }
    }
}
// endregion: hover_intent

// region: filter_strip
use nativeview_style::tw;
use nativeview_tables::tables::{OverscrollBehavior, ScrollAxes};
use nativeview_ui::primitives::Orientation;
use nativeview_view::{ModifierList, ScrollProps};

#[component]
pub fn HorizontalFilterStrip(active: Signal<String>) -> impl View {
    let mut mods = ModifierList::new();
    mods.push(
        ScrollProps::new()
            .axes(ScrollAxes::Horizontal)
            .overscroll_behavior_x(OverscrollBehavior::Contain)
            .fading_edge_length(20.0)
            .scroll_padding(20.0),
    );
    mods.push(ScrollAffordance::horizontal());

    let pills: Vec<AnyView> = ["All", "Design", "Engineering", "Product", "Research"]
        .into_iter()
        .map(|label| {
            let value = label.to_ascii_lowercase();
            AnyView::new(
                choice_group::Item::builder()
                    .value(value)
                    .class(tw!("shrink-0 rounded-full px-4 py-2 whitespace-nowrap"))
                    .children(AnyView::new(Text(label)))
                    .build(),
            )
        })
        .collect();

    choice_group::Root::builder()
        .accessibility_label("Filter items by category")
        .role(ChoiceRole::RadioGroup)
        .orientation(Orientation::Horizontal)
        .activation(ChoiceActivation::Automatic)
        .value(active)
        .on_value_change(Callback::new(move |next| active.set(next)))
        .class(tw!("flex-row gap-2 overflow-x-auto scrollbar-none overscroll-x-contain"))
        .with(mods)
        .children(AnyView::new(pills))
        .build()
}
// endregion: filter_strip

// region: dnd_board
#[component]
pub fn SortableBoard() -> impl View {
    use nativeview_reactive::ReadSignal;
    use nativeview_view::For;

    let todo = Signal::new(vec![
        ("note-1".to_owned(), "Draft release notes".to_owned()),
        ("note-2".to_owned(), "Review API docs".to_owned()),
    ]);
    let done = Signal::new(vec![("note-3".to_owned(), "Publish changelog".to_owned())]);

    let todo_items = For::new(
        move || todo.get().into_iter().enumerate().collect::<Vec<_>>(),
        |(_, (id, _))| id.clone(),
        move |entry: ReadSignal<(usize, (String, String))>| {
            let (_, (id, title)) = entry.get();
            SortableItem::builder()
                .item_id(id)
                .container_id("todo")
                .index(move || entry.get().0)
                .label(title.clone())
                .children(AnyView::new(Text(title)))
                .build()
        },
    );

    let done_items = For::new(
        move || done.get().into_iter().enumerate().collect::<Vec<_>>(),
        |(_, (id, _))| id.clone(),
        move |entry: ReadSignal<(usize, (String, String))>| {
            let (_, (id, title)) = entry.get();
            SortableItem::builder()
                .item_id(id)
                .container_id("done")
                .index(move || entry.get().0)
                .label(title.clone())
                .children(AnyView::new(Text(title)))
                .build()
        },
    );

    view! {
        DndProvider(on_event: move |ev| {
            if let DndEvent::DragEnd { from_container, from_index, to_container, to_index, .. } = ev {
                let todo_id = DndContainerId::of("todo");
                let done_id = DndContainerId::of("done");
                if from_container == todo_id && to_container == todo_id {
                    let mut list = todo.get();
                    if reorder_vec(&mut list, from_index, to_index) { todo.set(list); }
                } else if from_container == done_id && to_container == done_id {
                    let mut list = done.get();
                    if reorder_vec(&mut list, from_index, to_index) { done.set(list); }
                } else if from_container == todo_id && to_container == done_id {
                    let (mut src, mut dst) = (todo.get(), done.get());
                    if transfer_item(&mut src, from_index, &mut dst, to_index).is_some() {
                        todo.set(src);
                        done.set(dst);
                    }
                } else if from_container == done_id && to_container == todo_id {
                    let (mut src, mut dst) = (done.get(), todo.get());
                    if transfer_item(&mut src, from_index, &mut dst, to_index).is_some() {
                        done.set(src);
                        todo.set(dst);
                    }
                }
            }
        }) {
            Row(gap: 12.0) {
                SortableList(container_id: "todo", label: "To Do", is_empty: move || todo.get().is_empty(), scrollable: true) {
                    {todo_items}
                }
                SortableList(container_id: "done", label: "Done", is_empty: move || done.get().is_empty(), scrollable: true) {
                    {done_items}
                }
            }
            DragOverlay { Text("Moving task") }
        }
    }
}
// endregion: dnd_board

// region: glide_indicators
#[component]
pub fn GlidingMenu(active: Signal<Option<String>>) -> impl View {
    glide::Scope::builder()
        .active(move || active.get())
        .class(tw!("flex-col gap-0.5 p-1"))
        .children(AnyView::new((
            glide::Indicator::builder()
                .source(GlideSource::HoverExcludingActive)
                .class(tw!("rounded-lg bg-accent/60"))
                .build(),
            glide::Indicator::builder()
                .source(GlideSource::Active)
                .class(tw!("rounded-lg bg-card border border-border shadow-xs"))
                .build(),
            glide::Target::builder()
                .value("inbox")
                .children(AnyView::new(Text("Inbox")))
                .build(),
            glide::Target::builder()
                .value("projects")
                .children(AnyView::new(Text("Projects")))
                .build(),
        )))
        .build()
}
// endregion: glide_indicators

// region: scroll_into_view
#[component]
pub fn MasterDetailList() -> impl View {
    use nativeview_abi::InteractionEvent;
    use nativeview_reactive::LocalSignal;
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{Interaction, ScrollAxes};
    use nativeview_ui::primitives::{
        RevealAlign, ScrollIntoViewOptions, use_roving_scroll_into_view,
    };
    use nativeview_view::{ScrollProps, table_fn};

    let labels = ["Inbox", "Assigned", "Projects", "Reviews", "Triage", "Snoozed", "Archive"];
    let entries: Vec<FocusableEntry> = labels.iter().map(|l| FocusableEntry::new(*l)).collect();
    let roving = LocalSignal::new(RovingFocus::with_items(Orientation::Vertical, entries));
    let scroll_ctl = use_roving_scroll_into_view(
        roving,
        ScrollIntoViewOptions::nearest()
            .block(RevealAlign::Nearest)
            .padding(8.0),
    );

    let mut list = Node::new()
        .style(TypedStyle::col().width_px(240.0).height_px(140.0))
        .with(table_fn(|tx, node| {
            tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
        }))
        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
        .with(scroll_ctl.container())
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key();
            roving.with_mut(|r| {
                let _ = r.handle_key(key);
            });
        });
    for (idx, label) in labels.iter().enumerate() {
        let label = *label;
        list = list.child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    let active = roving.with(|r| r.active_index() == Some(idx));
                    let mut s = TypedStyle::row().padding_y(12.0).padding_x(10.0).radius(6.0);
                    if active { s = s.bg(theme.state.selected); }
                    s
                })
                .with(scroll_ctl.item(label))
                .child(Text(label)),
        );
    }
    list
}
// endregion: scroll_into_view

// region: hybrid_view
// Define props/events in src/spec.rs with #[nv_hybrid_view(name = "FilterSheet")],
// build the view tree with `nativeview_primitives`, and run:
//   cargo nv codegen export src/spec.rs --target swiftui,compose,flutter,web,rn --out generated/export
#[component]
pub fn FilterSheet(open: Signal<bool>) -> impl View {
    view! {
        PresentationPolicyProvider(policy: PresentationPolicy::ADAPTIVE) {
            Sheet(
                open: open,
                edge: SheetEdge::Trailing,
                title: "Filters",
                on_open_change: move |next| open.set(next),
            ) {
                Text("Active filters")
            }
        }
    }
}
// endregion: hybrid_view
