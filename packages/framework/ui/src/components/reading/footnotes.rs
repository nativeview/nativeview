//! Interactive footnote reference, anchored top-layer popover preview, and backlink list
//! primitives ([`FootnoteEntry`], [`FootnoteRef`], [`FootnoteList`], [`footnote_ref_modifier`],
//! [`footnote_item_modifier`]).

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection};
#[cfg(feature = "linking")]
use nativeview_linking::{LinkRel, LinkTarget, LinkValue};
use nativeview_reactive::ReadSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{CursorKind, StylePatchExt};
use nativeview_view::{
    AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component, table_effect,
};
#[cfg(feature = "linking")]
use nativeview_view::table_value;
#[cfg(feature = "web-html")]
use nativeview_view::table_fn;
#[cfg(feature = "web-html")]
use nativeview_web_html::{HtmlSemantics, SemanticElement};

use crate::components::interactive::InteractionProps;
use crate::theme::{use_theme, with_alpha};

use crate::components::reading::{merge_data_attrs, static_data_attrs_mod};

/// One structured footnote item rendered by [`FootnoteList`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootnoteEntry {
    /// Stable footnote identifier matched by [`FootnoteRef`] (`data-nv-fn-ref` / `data-nv-fn-item`).
    pub id: String,
    /// Display marker rendered beside the note (e.g. `"1"`, `"a"`, `"*"`).
    pub marker: String,
    /// Footnote text content.
    pub body: String,
}

impl FootnoteEntry {
    /// Creates a new [`FootnoteEntry`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        marker: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            marker: marker.into(),
            body: body.into(),
        }
    }
}

/// Attaches `data-nv-fn-ref="<id>"` onto a footnote reference trigger so `reader_enhance.js`
/// binds hover/click/keyboard anchored `[popover]` previews to it.
#[must_use]
pub fn footnote_ref_modifier(id: impl Into<String>) -> ModifierList {
    let raw = id.into();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ModifierList::new();
    }
    static_data_attrs_mod(vec![("nv-fn-ref".to_owned(), trimmed.to_owned())])
}

/// Attaches `data-nv-fn-item="<id>"` onto a footnote item container so `reader_enhance.js`
/// extracts its content into the anchored footnote preview popover.
#[must_use]
pub fn footnote_item_modifier(id: impl Into<String>) -> ModifierList {
    let raw = id.into();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ModifierList::new();
    }
    static_data_attrs_mod(vec![("nv-fn-item".to_owned(), trimmed.to_owned())])
}

#[derive(Clone, PartialEq, Eq)]
struct FnRefAttrs {
    id: String,
    jump_label: Option<String>,
}

/// Inline interactive footnote reference trigger (`<a href="#fn-{id}" id="fnref-{id}"
/// data-nv-fn-ref="{id}">` on Web SSR).
///
/// Works with zero JavaScript via native fragment navigation to `#fn-{id}` and progressively
/// upgrades with `reader_enhance.js` to an anchored top-layer `[popover="auto"]` preview card.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn FootnoteRef(
    /// Footnote identifier matching a [`FootnoteEntry::id`] in [`FootnoteList`].
    id: TextProp,
    /// Inline reference marker (e.g. `"1"`, `"2"`).
    marker: TextProp,
    /// Optional localized label for the popover's `"↓ Jump to note"` link.
    #[prop(default)]
    jump_label: OptTextProp,
    /// Accessible label (defaults to `"Footnote <marker>"`).
    #[prop(default)]
    aria_label: OptTextProp,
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
    let id_copy = id.into_copy();
    let marker_copy = marker.into_copy();
    let jump_copy = jump_label.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let data_prop = Prop::Derived(Box::new(move || FnRefAttrs {
        id: id_copy.get().trim().to_owned(),
        jump_label: jump_copy
            .get()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
    }));

    let mut mods = ModifierList::new().with(table_effect(
        data_prop,
        |tx, node, state: &FnRefAttrs| {
            let id_val = (!state.id.is_empty()).then_some(state.id.as_str());
            let jump_val = state.jump_label.as_deref();
            merge_data_attrs(
                tx,
                node,
                &[
                    ("nv-fn-ref", id_val),
                    ("nv-fn-jump-label", jump_val),
                ],
            );
        },
    ));

    #[cfg(feature = "linking")]
    {
        let href_prop = Prop::Derived(Box::new(move || LinkValue {
            href: format!("#fn-{}", id_copy.get().trim()),
            target: LinkTarget::Default,
            rel: LinkRel::EMPTY,
        }));
        mods.push(table_value::<LinkValue, _>(href_prop));
    }
    mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .debug_id(OptTextProp::Derived(Box::new(move || {
            let clean = id_copy.get();
            let trimmed = clean.trim();
            (!trimmed.is_empty()).then(|| Cow::Owned(format!("fnref-{trimmed}")))
        })))
        .data_slot("footnote-ref")
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(
                        aria_label_copy
                            .get()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                Cow::Owned(format!("Footnote {}", marker_copy.get()))
                            }),
                    )
                }))),
        )
        .with(InteractionProps::new().focusable(true))
        .with(mods)
        .style(move || {
            let t = use_theme();
            let accent = t.status.accent.text;
            let tint = with_alpha(accent, if t.is_dark() { 48 } else { 26 });
            let hover_tint = with_alpha(accent, if t.is_dark() { 76 } else { 44 });
            let focus = t.border.focus;
            TypedStyle::new()
                .bg(tint)
                .color(accent)
                .radius(t.radius.sm)
                .padding_xy(5.0, 1.0)
                .font_size(t.typography.caption.size)
                .font_weight(600)
                .cursor(CursorKind::Pointer)
                .on_hover_with(|p| p.bg(hover_tint))
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(Text(move || marker_copy.get().into_owned()))
}

/// Accessible list of footnotes with `#fn-{id}` target anchors, `data-nv-fn-item="{id}"`
/// extraction hooks for anchored popovers, and `↩` return links back to `#fnref-{id}`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn FootnoteList(
    /// Ordered list of [`FootnoteEntry`] records.
    entries: Prop<Vec<FootnoteEntry>>,
    /// Optional section heading rendered above the list (e.g. `"Notes"`).
    #[prop(default)]
    heading: OptTextProp,
    /// Optional localized label for popover jump links (inherited by `reader_enhance.js`).
    #[prop(default)]
    jump_label: OptTextProp,
    /// Accessible label for the `↩` return link (defaults to `"Back to reference"`).
    #[prop(default)]
    back_label: OptTextProp,
    /// Accessible landmark label for the footnote section (defaults to `"Footnotes"`).
    #[prop(default)]
    aria_label: OptTextProp,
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
    let entries_copy = entries.into_copy();
    let heading_copy = heading.into_copy();
    let jump_copy = jump_label.into_copy();
    let back_copy = back_label.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let list_jump_prop = Prop::Derived(Box::new(move || {
        jump_copy
            .get()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }));

    let mut section_mods = ModifierList::new().with(table_effect(
        list_jump_prop,
        |tx, node, jump: &Option<String>| {
            merge_data_attrs(
                tx,
                node,
                &[
                    ("nv-fn-list", Some("")),
                    ("nv-fn-jump-label", jump.as_deref()),
                ],
            );
        },
    ));
    #[cfg(feature = "web-html")]
    section_mods.push(table_fn(|tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Section));
    }));
    section_mods.extend_list(with);

    let heading_view = Show::new(
        move || {
            heading_copy
                .get()
                .as_deref()
                .is_some_and(|h| !h.trim().is_empty())
        },
        move || {
            Text(move || heading_copy.get().map(Cow::into_owned).unwrap_or_default())
                .data_slot("footnote-list-heading")
                .aria(AriaProps::new().role(AriaRole::Heading).level(2u8))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.secondary)
                        .font_size(t.typography.label.size)
                        .font_weight(600)
                })
        },
    );

    let items = For::new(
        move || entries_copy.get(),
        |entry: &FootnoteEntry| entry.id.clone(),
        move |entry_sig: ReadSignal<FootnoteEntry>| render_footnote_item(entry_sig, back_copy),
    );

    Node::new()
        .test_id(test_id)
        .data_slot("footnote-list")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(
                        aria_label_copy
                            .get()
                            .or_else(|| heading_copy.get())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(Cow::Borrowed("Footnotes")),
                    )
                }))),
        )
        .with(section_mods)
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.sm)
                .padding_top(t.spacing.md)
                .border_top_width(1.0)
                .border_top_color(t.border.subtle)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(heading_view)
        .child(items)
}

fn render_footnote_item(
    entry_sig: ReadSignal<FootnoteEntry>,
    back_label: nativeview_reactive::CopyProp<Option<Cow<'static, str>>>,
) -> impl View {
    let item_id_prop = Prop::Derived(Box::new(move || {
        entry_sig.with(|e| e.id.trim().to_owned())
    }));

    let item_mod = table_effect(item_id_prop, |tx, node, id: &String| {
        let id_val = (!id.is_empty()).then_some(id.as_str());
        merge_data_attrs(tx, node, &[("nv-fn-item", id_val)]);
    });

    #[cfg_attr(not(feature = "linking"), allow(unused_mut))]
    let mut back_mods = static_data_attrs_mod(vec![("nv-fn-backref".to_owned(), String::new())]);
    #[cfg(feature = "linking")]
    {
        let back_href = Prop::Derived(Box::new(move || LinkValue {
            href: entry_sig.with(|e| format!("#fnref-{}", e.id.trim())),
            target: LinkTarget::Default,
            rel: LinkRel::EMPTY,
        }));
        back_mods.push(table_value::<LinkValue, _>(back_href));
    }

    let backref = Node::new()
        .data_slot("footnote-backref")
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(
                        back_label
                            .get()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(Cow::Borrowed("Back to reference")),
                    )
                }))),
        )
        .with(InteractionProps::new().focusable(true))
        .with(back_mods)
        .style(move || {
            let t = use_theme();
            let focus = t.border.focus;
            TypedStyle::new()
                .color(t.status.accent.text)
                .font_size(t.typography.caption.size)
                .padding_xy(4.0, 1.0)
                .radius(t.radius.sm)
                .cursor(CursorKind::Pointer)
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
        })
        .child(Text("\u{21A9}"));

    Node::new()
        .debug_id(OptTextProp::Derived(Box::new(move || {
            entry_sig.with(|e| {
                let trimmed = e.id.trim();
                (!trimmed.is_empty()).then(|| Cow::Owned(format!("fn-{trimmed}")))
            })
        })))
        .data_slot("footnote-item")
        .with(item_mod)
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Baseline)
                .gap(t.spacing.xs)
                .padding_xy(8.0, 4.0)
                .radius(t.radius.sm)
        })
        .child(
            Text(move || entry_sig.with(|e| format!("{}.", e.marker)))
                .data_slot("footnote-marker")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.tertiary)
                        .font_size(t.typography.caption.size)
                        .font_weight(600)
                }),
        )
        .child(
            Text(move || entry_sig.with(|e| e.body.clone()))
                .data_slot("footnote-body")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .flex_shrink(1.0)
                }),
        )
        .child(backref)
}
