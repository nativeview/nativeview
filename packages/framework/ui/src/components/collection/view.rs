//! [`CollectionView`]: the records of a collection as a table, a list, a board, a gallery, one by one, or
//! in a way of the app.

use nativeview_collection_view::prelude::UseTable;
use nativeview_query::EntityId;
use nativeview_reactive::{Callback, Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{
    AnyView, IntoAnyView, KeyedRemount, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
};

use crate::components::collection::{
    CollectionFrame, CollectionLayout, CollectionLook, CollectionParts, Column, LIST_BELOW, Phrases, Reference, Width,
    board, gallery, list, record, table,
};
use crate::parts::{use_instance_id, use_reading_direction};

/// The records of a collection as a table, a list, a board or a gallery, in which people find, change, sort and group them.
///
/// `table` holds everything that people do, and [`ViewSpec`](nativeview_collection_view::prelude::ViewSpec) what is
/// shown. Its `layout.kind` is `"table"`, `"list"`, `"board"`, `"gallery"`, `"record"` or the name of one of the `layouts`.
/// With any other name, or none, a wide collection is a table and a narrow one a list. The stages of a board are the
/// outermost groups of the view.
///
/// `"record"` is the page of one record, with its fields below each other. It shows the record with the cursor, or the
/// first, so a view for it has a filter like `Formula::Id.equals(id)`.
///
/// `layout.roles` can name fields with pictures: the `cover` on top of a card or page, and the `avatar` beside what a
/// record is called in a list, on a card or on its page. Such a field holds the address of the picture, or a [`Column`]
/// draws it. If the `avatar` is the first field, there are the initials of the record.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CollectionView(
    /// The table from [`use_table`](nativeview_collection_view::UseCollection::use_table).
    table: UseTable,
    /// How fields are shown, where that should not follow from their type.
    #[prop(default)]
    columns: Vec<Column>,
    /// Layouts of the app, besides those of this library.
    #[prop(default)]
    layouts: Vec<CollectionLayout>,
    /// Lines, height of the records, and the footer.
    #[prop(default)]
    look: Prop<CollectionLook>,
    /// Shows a record on its own. Called for a tap in a list, and in a table for Space, or Enter where it does not edit.
    #[prop(optional, strip_option, into)]
    on_open: Option<Callback<EntityId>>,
    /// Shows a record of another collection that a field refers to. Without it, the page of a record has no button for
    /// that.
    #[prop(optional, strip_option, into)]
    on_follow: Option<Callback<Reference>>,
    /// What stands here if there are no records.
    #[prop(optional, strip_option, into)]
    empty: Option<Callback<(), AnyView>>,
    /// What the collection says in words of its own, in another language than English.
    #[prop(optional, strip_option, into)]
    phrases: Option<Phrases>,
    /// What screen readers call it. Without a name, that is [`Phrase::Collection`](super::Phrase::Collection).
    #[prop(default)]
    accessibility_label: OptTextProp,
    /// Id for tests. Cells are `{id}-cell-{line}-{column}`.
    #[prop(default)]
    test_id: OptTextProp,
    /// Style of the outermost box.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// More modifiers of the outermost box.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let look = look.into_copy();
    let nv_style = nv_style.into_copy();
    let id = untrack(|| test_id.get());
    let explicit_id = id.as_deref().filter(|s| !s.trim().is_empty());
    let frame = CollectionFrame::new(table, CollectionParts {
        columns,
        look: Memo::new(move || look.get()),
        on_open,
        on_follow,
        empty,
        phrases,
        label: accessibility_label.into_copy(),
        id: use_instance_id("nv-collection", explicit_id).into(),
        has_explicit_id: explicit_id.is_some(),
    });
    let layouts = StoredValue::new(layouts);
    let width = Width::new();
    let kind = Memo::new(move || {
        let kind = table.spec().with(|spec| spec.layout.kind.clone());
        if let Some(own) = layouts.with(|layouts| layouts.iter().position(|layout| layout.kind() == kind)) {
            return Kind::Own(own);
        }
        match kind.as_str() {
            "list" => Kind::List,
            "table" => Kind::Table,
            "board" => Kind::Board,
            "gallery" => Kind::Gallery,
            "record" => Kind::Record,
            _ if width.is_below(LIST_BELOW) => Kind::List,
            _ => Kind::Table,
        }
    });
    Node::new()
        .test_id(frame.id(format_args!("root")))
        .with(with)
        .style(move || {
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .direction(use_reading_direction(None))
                .merge_opt(nv_style.get().as_ref())
        })
        .on_resize(move |cx| width.set(cx.event().width()))
        .child(KeyedRemount::new(
            move || kind.get(),
            move |kind: &Kind| match kind {
                Kind::Table => table::layout(frame).into_any_view(),
                Kind::List => list::layout(frame).into_any_view(),
                Kind::Board => board::layout(frame).into_any_view(),
                Kind::Gallery => gallery::layout(frame).into_any_view(),
                Kind::Record => record::layout(frame).into_any_view(),
                Kind::Own(own) => layouts.with(|layouts| layouts[*own].clone()).render(frame),
            },
        ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Table,
    List,
    Board,
    Gallery,
    Record,
    /// The one of the app at this place.
    Own(usize),
}
