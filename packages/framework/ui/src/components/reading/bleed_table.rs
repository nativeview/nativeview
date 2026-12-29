//! Full-bleed horizontally scrollable and fullscreen-expandable table primitive ([`BleedTable`],
//! [`BleedTableOptions`], [`bleed_table_modifier`]).

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Overflow, ScrollAxes};
use nativeview_tables::{CursorKind, StylePatchExt};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, Show, Text,
    View, component, table_effect,
};
#[cfg(feature = "web-html")]
use nativeview_view::table_fn;
#[cfg(feature = "web-html")]
use nativeview_web_html::{ButtonType, HtmlFormControl, HtmlSemantics, SemanticElement};

use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::use_theme;

use crate::components::reading::{merge_data_attrs, static_data_attrs_mod};

/// Configuration options for [`bleed_table_modifier`] and full-bleed scrollable tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BleedTableOptions {
    /// Pin the first column (`th:first-child`, `td:first-child`) horizontally while scrolling.
    pub sticky_first_column: bool,
    /// Show a fullscreen expand button opening the table in a native top-layer `<dialog>`.
    pub expandable: bool,
    /// Optional table title shown in the toolbar and expanded dialog header.
    pub caption: Option<String>,
    /// Optional custom button label for the expand trigger (defaults to `"Expand"`).
    pub expand_label: Option<String>,
    /// Optional accessible name of the button closing the expanded dialog (defaults to `"Close"`).
    pub close_label: Option<String>,
}

impl Default for BleedTableOptions {
    fn default() -> Self {
        Self {
            sticky_first_column: false,
            expandable: true,
            caption: None,
            expand_label: None,
            close_label: None,
        }
    }
}

impl BleedTableOptions {
    /// Creates default [`BleedTableOptions`] (`expandable: true`, `sticky_first_column: false`).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables or disables horizontal pinning of the first table column.
    #[must_use]
    pub const fn with_sticky_first_column(mut self, sticky: bool) -> Self {
        self.sticky_first_column = sticky;
        self
    }

    /// Enables or disables the fullscreen `<dialog>` expand trigger.
    #[must_use]
    pub const fn with_expandable(mut self, expandable: bool) -> Self {
        self.expandable = expandable;
        self
    }

    /// Sets an optional title displayed in the toolbar and expanded dialog header.
    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        let s = caption.into();
        let trimmed = s.trim();
        self.caption = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Overrides the expand trigger label (defaults to `"Expand"`).
    #[must_use]
    pub fn with_expand_label(mut self, label: impl Into<String>) -> Self {
        let s = label.into();
        let trimmed = s.trim();
        self.expand_label = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Overrides the accessible name of the dialog's close button (defaults to `"Close"`).
    #[must_use]
    pub fn with_close_label(mut self, label: impl Into<String>) -> Self {
        let s = label.into();
        let trimmed = s.trim();
        self.close_label = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }
}

/// Attaches `[data-nv-bleed-table]` (and optional `[data-nv-sticky-first-col]` /
/// `[data-nv-bleed-title]` / `[data-nv-bleed-close-label]`) attributes onto any container wrapping a semantic `<table>`.
#[must_use]
pub fn bleed_table_modifier(opts: &BleedTableOptions) -> ModifierList {
    let mut pairs = Vec::with_capacity(4);
    pairs.push(("nv-bleed-table".to_owned(), String::new()));
    if opts.sticky_first_column {
        pairs.push(("nv-sticky-first-col".to_owned(), "true".to_owned()));
    }
    if let Some(ref cap) = opts.caption {
        let trimmed = cap.trim();
        if !trimmed.is_empty() {
            pairs.push(("nv-bleed-title".to_owned(), trimmed.to_owned()));
        }
    }
    if let Some(label) = opts.close_label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        pairs.push(("nv-bleed-close-label".to_owned(), label.to_owned()));
    }
    static_data_attrs_mod(pairs)
}

#[derive(Clone, PartialEq, Eq)]
struct BleedAttrState {
    sticky_first_column: bool,
    caption: Option<String>,
    close_label: Option<String>,
}

/// Composable full-bleed scrollable and fullscreen-expandable table wrapper.
///
/// On Web SSR/WASM, pairs with `NV_READER_ENHANCE_CSS` and `reader_enhance.js` to provide mobile
/// edge-to-edge bleed, desktop breakout width, dynamic horizontal scroll-fade edges, sticky
/// header/first-column support, and a native top-layer `<dialog>` fullscreen view. On native hosts,
/// renders a themed horizontally scrollable container with an optional caption header.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn BleedTable(
    /// Pin the first column while scrolling horizontally (default `false`).
    #[prop(default = false)]
    sticky_first_column: Prop<bool>,
    /// Show the expand trigger opening a fullscreen modal `<dialog>` on Web (default `true`).
    #[prop(default = true)]
    expandable: Prop<bool>,
    /// Optional caption displayed in the toolbar and fullscreen dialog header.
    #[prop(default)]
    caption: OptTextProp,
    /// Optional custom label for the expand button (defaults to `"Expand"`).
    #[prop(default)]
    expand_label: OptTextProp,
    /// Optional accessible name of the fullscreen dialog's close button (defaults to `"Close"`).
    #[prop(default)]
    close_label: OptTextProp,
    /// Accessible region label (falls back to `caption`, then `"Data table"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides applied to the outer container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers composed onto the outer container.
    #[prop(default)]
    with: ModifierList,
    /// Table content (typically a semantic [`crate::Table`]).
    children: AnyView,
) -> impl View {
    let sticky_copy = sticky_first_column.into_copy();
    let expandable_copy = expandable.into_copy();
    let caption_copy = caption.into_copy();
    let expand_label_copy = expand_label.into_copy();
    let close_label_copy = close_label.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let attr_prop = Prop::Derived(Box::new(move || BleedAttrState {
        sticky_first_column: sticky_copy.get(),
        caption: caption_copy
            .get()
            .map(|c| c.trim().to_owned())
            .filter(|s| !s.is_empty()),
        close_label: close_label_copy
            .get()
            .map(|c| c.trim().to_owned())
            .filter(|s| !s.is_empty()),
    }));

    let attr_mod = table_effect(attr_prop, |tx, node, state: &BleedAttrState| {
        let sticky_val = state.sticky_first_column.then_some("true");
        let title_val = state.caption.as_deref();
        merge_data_attrs(
            tx,
            node,
            &[
                ("nv-bleed-table", Some("")),
                ("nv-sticky-first-col", sticky_val),
                ("nv-bleed-title", title_val),
                ("nv-bleed-close-label", state.close_label.as_deref()),
            ],
        );
    });

    let toolbar = Show::new(
        move || {
            expandable_copy.get()
                || caption_copy
                    .get()
                    .as_deref()
                    .is_some_and(|c| !c.trim().is_empty())
        },
        move || {
            let cap_view = Show::new(
                move || {
                    caption_copy
                        .get()
                        .as_deref()
                        .is_some_and(|c| !c.trim().is_empty())
                },
                move || {
                    Text(move || {
                        caption_copy
                            .get()
                            .map(Cow::into_owned)
                            .unwrap_or_default()
                    })
                    .data_slot("bleed-table-caption")
                    .style(move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .color(t.text.secondary)
                            .font_size(t.typography.label.size)
                            .font_weight(600)
                    })
                },
            );

            let expand_view = Show::new(
                move || expandable_copy.get(),
                move || {
                    #[cfg_attr(not(feature = "web-html"), allow(unused_mut))]
                    let mut btn_mods = static_data_attrs_mod(vec![(
                        "nv-bleed-expand".to_owned(),
                        String::new(),
                    )]);
                    #[cfg(feature = "web-html")]
                    btn_mods.push(table_fn(|tx, node| {
                        tx.edit::<HtmlSemantics>(node)
                            .element(Some(SemanticElement::Button));
                        tx.edit::<HtmlFormControl>(node)
                            .button_type(Some(ButtonType::Button));
                    }));
                    Node::new()
                        .data_slot("bleed-table-expand")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(OptTextProp::Derived(Box::new(move || {
                                    Some(
                                        expand_label_copy
                                            .get()
                                            .filter(|s| !s.trim().is_empty())
                                            .unwrap_or(Cow::Borrowed("Expand table")),
                                    )
                                }))),
                        )
                        .with(btn_mods)
                        .style(move || {
                            let t = use_theme();
                            let hover = hover_bg(&t, t.surface.base);
                            let active = active_bg(&t, t.surface.base);
                            let focus = t.border.focus;
                            TypedStyle::new()
                                .bg(t.surface.base)
                                .color(t.text.primary)
                                .border(1.0, t.border.default)
                                .radius(t.radius.sm)
                                .padding_xy(10.0, 4.0)
                                .font_size(t.typography.caption.size)
                                .font_weight(500)
                                .cursor(CursorKind::Pointer)
                                .on_hover_with(|p| p.bg(hover))
                                .on_active_with(|p| p.bg(active))
                                .on_focus_visible_with(|p| {
                                    p.outline(2.0, focus).outline_offset(2.0)
                                })
                        })
                        .child(Text(move || {
                            expand_label_copy
                                .get()
                                .filter(|s| !s.trim().is_empty())
                                .map(Cow::into_owned)
                                .unwrap_or_else(|| "Expand".to_owned())
                        }))
                },
            );

            Node::new()
                .data_slot("bleed-table-toolbar")
                .with(static_data_attrs_mod(vec![(
                    "nv-bleed-toolbar".to_owned(),
                    String::new(),
                )]))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(t.spacing.sm)
                        .padding_xy(12.0, 8.0)
                        .bg(t.surface.subtle)
                        .border_bottom_width(1.0)
                        .border_bottom_color(t.border.subtle)
                })
                .child(cap_view)
                .child(expand_view)
        },
    );

    let scroll_pane = Node::new()
        .data_slot("bleed-table-scroll")
        .with(static_data_attrs_mod(vec![(
            "nv-bleed-scroll".to_owned(),
            String::new(),
        )]))
        .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .overflow_x(Overflow::Auto),
        )
        .child(children);

    let mut outer_mods = ModifierList::new().with(attr_mod);
    outer_mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .data_slot("bleed-table")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(
                        aria_label_copy
                            .get()
                            .or_else(|| caption_copy.get())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(Cow::Borrowed("Data table")),
                    )
                }))),
        )
        .with(outer_mods)
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .width_pct(100.0)
                .min_width_px(0.0)
                .bg(t.surface.base)
                .border(1.0, t.border.default)
                .radius(t.radius.lg)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(toolbar)
        .child(scroll_pane)
}
