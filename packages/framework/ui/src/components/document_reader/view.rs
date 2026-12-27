//! Two-column [`DocumentReader`] view with sticky desktop / collapsible mobile outline rail,
//! comfortable reading measure (`<= 68ch`), shareable margin-number gutter, high-contrast active
//! selection bar, and inline annotation badges.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::LayoutDirection;
use nativeview_tables::StylePatchExt;
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, For, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, Text, View,
};

use crate::components::document_reader::block::{render_block_view, ReaderBlockRenderContext};
use crate::components::document_reader::outline::{
    render_desktop_outline, render_outline_entries,
};
use crate::components::document_reader::state::{
    use_document_reader, DocumentReaderAction, DocumentReaderHandle, OutlineItem, ReaderBlock,
};
use crate::components::layout::collapsible::Collapsible;
use crate::parts::{compact_toggle_chip, compact_toolbar_button};
use crate::theme::use_theme;

/// Default reading measure in logical pixels (`680px` ≈ `65ch–68ch` at 16px editorial prose).
pub const DEFAULT_READER_MEASURE_PX: f32 = 680.0;

/// Accessible sectioned document reader with sticky desktop outline rail, collapsible mobile
/// outline header, margin-number gutter with shareable anchors, high-contrast active/highlight
/// selection bar, and quiet annotation badges.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DocumentReader(
    /// Optional external [`DocumentReaderHandle`] from [`use_document_reader`].
    #[prop(optional, strip_option)]
    handle: Option<DocumentReaderHandle>,
    /// Section blocks used when `handle` is omitted (reactively synced when reactive).
    #[prop(default)]
    blocks: OptProp<Vec<ReaderBlock>>,
    /// Outline items used when `handle` is omitted (derived from block headings when omitted/empty).
    #[prop(default)]
    outline: OptProp<Vec<OutlineItem>>,
    /// Optional document title rendered above the reading column.
    #[prop(default)]
    document_title: OptTextProp,
    /// Initial visibility of the margin-number gutter (default `true`).
    #[prop(default = true)]
    show_margin_rail: Prop<bool>,
    /// Show the sticky/collapsible outline navigation rail when outline items exist (default `true`).
    #[prop(default = true)]
    show_outline: Prop<bool>,
    /// Render body copy using [`crate::Typography::serif_body`] (`true`, default) or sans
    /// [`crate::Typography::docs_body`] (`false`).
    #[prop(default = true)]
    serif_prose: Prop<bool>,
    /// Maximum reading measure in logical pixels (defaults to [`DEFAULT_READER_MEASURE_PX`]).
    #[prop(default = DEFAULT_READER_MEASURE_PX)]
    max_measure_px: Prop<f32>,
    /// Accessible label for the document reader region (defaults to `"Document reader"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Accessible label and heading for the outline rail (defaults to `"Contents"`).
    #[prop(default)]
    outline_label: OptTextProp,
    /// Optional explicit text/layout direction overriding ambient locale RTL.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Optional custom renderer for block body content replacing the default prose paragraph.
    #[prop(optional, strip_option, into)]
    render_block: Option<Callback<ReaderBlockRenderContext, AnyView>>,
    /// Invoked whenever the active block/section ID changes.
    #[prop(optional, strip_option, into)]
    on_select_block: Option<Callback<String>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let blocks_copy = blocks.into_copy();
    let outline_copy = outline.into_copy();
    let title_copy = document_title.into_copy();
    let show_margin_copy = show_margin_rail.into_copy();
    let show_outline_copy = show_outline.into_copy();
    let serif_copy = serif_prose.into_copy();
    let measure_copy = max_measure_px.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let outline_label_copy = outline_label.into_copy();
    let direction_copy = direction.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let owns_handle = handle.is_none();
    let reader = handle.unwrap_or_else(|| {
        untrack(|| {
            let blks = blocks_copy.get().unwrap_or_default();
            let out = outline_copy.get().unwrap_or_default();
            let h = use_document_reader(blks, out);
            h.set_show_margin_rail(show_margin_copy.get());
            h
        })
    });

    if owns_handle && blocks_copy.is_reactive() {
        create_effect(move || {
            if let Some(next_blocks) = blocks_copy.get() {
                reader.set_blocks(next_blocks.clone());
                if outline_copy.get().is_none() {
                    reader.set_outline(OutlineItem::from_blocks(&next_blocks));
                }
            }
        });
    }
    if owns_handle && outline_copy.is_reactive() {
        create_effect(move || {
            if let Some(next_outline) = outline_copy.get() {
                reader.set_outline(next_outline);
            }
        });
    }
    if show_margin_copy.is_reactive() {
        create_effect(move || {
            reader.set_show_margin_rail(show_margin_copy.get());
        });
    }

    let select_id = move |id: String| {
        if reader.set_active(&id)
            && let Some(cb) = on_select_block
        {
            let _ = cb.try_call(id);
        }
    };

    let dispatch = move |action: DocumentReaderAction| {
        let prev = untrack(|| reader.active_id());
        if reader.apply(action) {
            let next = untrack(|| reader.active_id());
            if next != prev
                && let Some(id) = next
                && let Some(cb) = on_select_block
            {
                let _ = cb.try_call(id);
            }
        }
    };

    let has_outline =
        move || show_outline_copy.get() && reader.with_state(|s| !s.outline().is_empty());

    let mobile_outline = Show::new(
        move || has_outline() && use_trait::<SizeClass>() == SizeClass::Compact,
        move || {
            let trigger = AnyView::new(
                Text(move || {
                    let heading = outline_label_copy
                        .get()
                        .unwrap_or(Cow::Borrowed("Contents"));
                    let count = reader.with_state(|s| s.outline().len());
                    format!("{heading} ({count})")
                })
                .test_id("document-reader-mobile-outline-label")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.label.size)
                        .font_weight(600)
                }),
            );
            Collapsible::builder()
                .test_id("document-reader-mobile-outline")
                .trigger(trigger)
                .open(move || reader.outline_expanded())
                .on_open_change(move |open| reader.set_outline_expanded(open))
                .accessibility_label(OptTextProp::Derived(Box::new(move || {
                    Some(
                        outline_label_copy
                            .get()
                            .unwrap_or(Cow::Borrowed("Contents")),
                    )
                })))
                .children(ChildrenFn::new(move || {
                    render_outline_entries(reader, select_id, true)
                }))
                .build()
        },
    );

    let desktop_outline = Show::new(
        move || has_outline() && use_trait::<SizeClass>() != SizeClass::Compact,
        move || render_desktop_outline(reader, outline_label_copy, select_id),
    );

    let reader_bar = render_reader_controls(reader, title_copy, dispatch);

    let empty_view = Show::new(
        move || reader.with_state(|s| s.blocks().is_empty()),
        move || {
            Node::new()
                .test_id("document-reader-empty")
                .data_slot("document-reader-empty")
                .aria(AriaProps::new().role(AriaRole::Status))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding(t.spacing.lg)
                        .color(t.text.tertiary)
                        .font_size(t.typography.body.size)
                })
                .child(Text("No document sections"))
        },
    );

    let block_list = For::new(
        move || reader.blocks(),
        |block: &ReaderBlock| block.id.clone(),
        move |block_sig: ReadSignal<ReaderBlock>| {
            render_block_view(reader, block_sig, serif_copy, render_block, select_id)
        },
    );

    let article = Node::new()
        .test_id("document-reader-article")
        .data_slot("document-reader-article")
        .aria(AriaProps::new().role(AriaRole::Article).label(
            OptTextProp::Derived(Box::new(move || {
                Some(
                    title_copy
                        .get()
                        .or_else(|| aria_label_copy.get())
                        .unwrap_or(Cow::Borrowed("Document content")),
                )
            })),
        ))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || !ev.alt() {
                return;
            }
            match ev.key() {
                "ArrowDown" => {
                    cx.stop_propagation();
                    dispatch(DocumentReaderAction::NextSection);
                }
                "ArrowUp" => {
                    cx.stop_propagation();
                    dispatch(DocumentReaderAction::PrevSection);
                }
                _ => {}
            }
        })
        .style(move || {
            let t = use_theme();
            let measure = measure_copy.get().max(320.0);
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .max_width_px(measure)
                .gap(t.spacing.md)
        })
        .child(reader_bar)
        .child(empty_view)
        .child(block_list);

    Node::new()
        .test_id(test_id)
        .data_slot("document-reader")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Region).label(
            OptTextProp::Derived(Box::new(move || {
                Some(
                    aria_label_copy
                        .get()
                        .unwrap_or(Cow::Borrowed("Document reader")),
                )
            })),
        ))
        .style(move || {
            let t = use_theme();
            let compact = use_trait::<SizeClass>() == SizeClass::Compact;
            let mut s = TypedStyle::new()
                .flex_direction(if compact {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                })
                .align_items(if compact {
                    FlexAlign::Stretch
                } else {
                    FlexAlign::FlexStart
                })
                .gap(if compact { t.spacing.md } else { t.spacing.xl })
                .width_pct(100.0)
                .at_with(MediaQuery::compact(), |p| {
                    p.flex_col().align_items(FlexAlign::Stretch)
                });
            if let Some(dir) = direction_copy.get() {
                s = s.direction(dir);
            }
            s.merge_opt(nv_style_copy.get().as_ref())
        })
        .child(mobile_outline)
        .child(desktop_outline)
        .child(article)
}

fn render_reader_controls(
    reader: DocumentReaderHandle,
    title: CopyProp<Option<Cow<'static, str>>>,
    dispatch: impl Fn(DocumentReaderAction) + Copy + 'static,
) -> impl View {
    let title_node = Show::new(
        move || title.get().as_deref().is_some_and(|s| !s.is_empty()),
        move || {
            Text(move || title.get().unwrap_or(Cow::Borrowed("")).into_owned())
                .test_id("document-reader-title")
                .aria(AriaProps::new().role(AriaRole::Heading).level(1u8))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_family(t.typography.heading.family.css())
                        .font_size(t.typography.heading.size)
                        .font_weight(t.typography.heading.weight)
                        .line_height_ratio(t.typography.heading.line_height)
                })
        },
    );

    let prev_btn = compact_toolbar_button(
        "document-reader-prev-section",
        "Prev section",
        "Previous section",
        move || reader.with_state(|s| s.can_jump_prev()),
        move || dispatch(DocumentReaderAction::PrevSection),
    );
    let next_btn = compact_toolbar_button(
        "document-reader-next-section",
        "Next section",
        "Next section",
        move || reader.with_state(|s| s.can_jump_next()),
        move || dispatch(DocumentReaderAction::NextSection),
    );
    let rail_btn = compact_toggle_chip(
        Some("document-reader-toggle-margin".to_owned()),
        "Margins",
        move || reader.show_margin_rail(),
        move || dispatch(DocumentReaderAction::ToggleMarginRail),
    );

    Node::new()
        .test_id("document-reader-header")
        .data_slot("document-reader-header")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.sm)
                .padding_bottom(t.spacing.sm)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
        })
        .child(title_node)
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(prev_btn)
                .child(next_btn)
                .child(rail_btn),
        )
}
