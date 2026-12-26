//! Reusable, theme-aware file attachment list and picker UI primitives
//! ([`AttachmentItem`], [`AttachmentStatus`], [`AttachmentList`], [`AttachmentPicker`]).
//!
//! Intentionally decoupled from OS-specific modules: wire `on_pick` directly to
//! `nativeview_filesystem::FilesystemService::pick_files` (or any custom picker) and feed
//! extracted document metadata into `items`.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, FlexWrap, TextAlign};
use nativeview_view::{
    component, view, AriaProps, For, IntoAnyView, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, Text, TextProp, View,
};

use crate::components::actions::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Pressable};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Processing lifecycle state of an [`AttachmentItem`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AttachmentStatus {
    /// Queued and awaiting extraction or upload.
    Pending,
    /// Extraction or OCR is currently running.
    Extracting,
    /// Document text/metadata is ready for preview or submission.
    #[default]
    Ready,
    /// Processing failed with a human-readable diagnostic message.
    Error(String),
}

impl AttachmentStatus {
    /// Short status badge label.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Extracting => "Extracting...",
            Self::Ready => "Ready",
            Self::Error(_) => "Error",
        }
    }

    /// Semantic [`BadgeVariant`] corresponding to this status.
    #[must_use]
    pub const fn badge_variant(&self) -> BadgeVariant {
        match self {
            Self::Pending => BadgeVariant::Neutral,
            Self::Extracting => BadgeVariant::Accent,
            Self::Ready => BadgeVariant::Success,
            Self::Error(_) => BadgeVariant::Danger,
        }
    }

    /// Returns the diagnostic error text when this status is [`AttachmentStatus::Error`].
    #[must_use]
    pub fn error_message(&self) -> Option<&str> {
        match self {
            Self::Error(msg) if !msg.is_empty() => Some(msg.as_str()),
            _ => None,
        }
    }
}

/// Presentation item rendered by [`AttachmentList`] and [`AttachmentPicker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentItem {
    /// Stable unique identifier forwarded to `on_remove` and `on_select`.
    pub id: String,
    /// Display filename (for example `"Mietvertrag.pdf"`).
    pub name: String,
    /// Short format tag rendered as a subtle hairline badge (for example `"PDF"`, `"DOCX"`).
    pub kind_label: String,
    /// Secondary metadata caption (for example `"2 pages · OCR · 184 KB"`).
    pub meta_label: String,
    /// Current extraction/processing status.
    pub status: AttachmentStatus,
}

impl AttachmentItem {
    /// Creates an [`AttachmentItem`] in [`AttachmentStatus::Ready`] state.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind_label: String::new(),
            meta_label: String::new(),
            status: AttachmentStatus::Ready,
        }
    }

    /// Sets [`Self::kind_label`].
    #[must_use]
    pub fn with_kind_label(mut self, label: impl Into<String>) -> Self {
        self.kind_label = label.into();
        self
    }

    /// Sets [`Self::meta_label`].
    #[must_use]
    pub fn with_meta_label(mut self, label: impl Into<String>) -> Self {
        self.meta_label = label.into();
        self
    }

    /// Sets [`Self::status`].
    #[must_use]
    pub fn with_status(mut self, status: AttachmentStatus) -> Self {
        self.status = status;
        self
    }
}

/// Accessible, theme-aware list of attached documents with format tags, status badges,
/// optional selection callback, optional remove action, and empty state.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AttachmentList(
    items: Prop<Vec<AttachmentItem>>,
    #[prop(optional, strip_option, into)] on_remove: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(default)] selected_id: OptTextProp,
    #[prop(default = "No attachments yet")] empty_title: TextProp,
    #[prop(default = "Add PDF, DOCX, text, or scanned image documents.")] empty_hint: TextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let items_copy = items.into_copy();
    let selected_copy = selected_id.into_copy();
    let empty_title_copy = empty_title.into_copy();
    let empty_hint_copy = empty_hint.into_copy();
    let disabled_copy = disabled.into_copy();
    let nv_style = nv_style.into_copy();

    let is_empty = CopyProp::from_derived(move || items_copy.with(Vec::is_empty));

    let empty_view = Show::new(is_empty, move || {
        view! {
            Node(
                test_id: "attachment-list-empty",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .gap(theme.spacing.xs)
                        .padding_xy(theme.spacing.lg, theme.spacing.lg)
                        .surface(TypedSurfaceStyle {
                            background: theme.surface.subtle,
                            border_width: 1.0,
                            border_color: theme.border.default,
                            border_radius: theme.radius.md,
                            opacity: 1.0,
                            box_shadow: None,
                        })
                },
            ) {
                {Text(move || empty_title_copy.get()).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.ui.size,
                            font_weight: 600,
                            text_align: TextAlign::Center,
                            opacity: 1.0,
                        })
                })}
                {Text(move || empty_hint_copy.get()).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .line_height_ratio(theme.typography.caption.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.secondary,
                            font_size: theme.typography.caption.size,
                            font_weight: 400,
                            text_align: TextAlign::Center,
                            opacity: 1.0,
                        })
                })}
            }
        }
    });

    let rows_view = Show::new(
        move || !is_empty.get(),
        move || {
            let list = For::new(
                Prop::Derived(Box::new(move || items_copy.get())),
                |item| item.id.clone(),
                move |row: ReadSignal<AttachmentItem>| {
                    render_attachment_row(row, selected_copy, disabled_copy, on_select, on_remove)
                },
            );
            Node::new()
                .aria(AriaProps::new().role(AriaRole::List))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .gap(theme.spacing.sm)
                        .width_pct(100.0)
                })
                .child(list)
        },
    );

    Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(accessibility_label),
        )
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.sm)
                .width_pct(100.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .child((empty_view, rows_view))
}

fn render_attachment_row(
    row: ReadSignal<AttachmentItem>,
    selected_id: CopyProp<Option<Cow<'static, str>>>,
    disabled: CopyProp<bool>,
    on_select: Option<Callback<String>>,
    on_remove: Option<Callback<String>>,
) -> impl View {
    let item_id = row.peek().id;
    let row_tid = format!("attachment-item-{item_id}");
    let remove_tid = format!("attachment-remove-{item_id}");
    let select_tid = format!("attachment-select-{item_id}");

    let id_for_selected = item_id.clone();
    let is_selected = CopyProp::from_derived(move || {
        selected_id
            .get()
            .as_deref()
            .is_some_and(|sel| sel == id_for_selected.as_str())
    });

    let has_kind = CopyProp::from_derived(move || row.with(|it| !it.kind_label.is_empty()));
    let has_meta = CopyProp::from_derived(move || row.with(|it| !it.meta_label.is_empty()));
    let has_error = CopyProp::from_derived(move || row.with(|it| it.status.error_message().is_some()));

    let kind_badge = Show::new(has_kind, move || {
        Badge::builder()
            .label(TextProp::Derived(Box::new(move || {
                Cow::Owned(row.with(|it| it.kind_label.clone()))
            })))
            .variant(BadgeVariant::Hairline)
            .subtle(true)
            .build()
    });

    let status_badge = Badge::builder()
        .label(TextProp::Derived(Box::new(move || {
            Cow::Borrowed(row.with(|it| it.status.label()))
        })))
        .variant(Prop::Derived(Box::new(move || {
            row.with(|it| it.status.badge_variant())
        })))
        .subtle(true)
        .build();

    let meta_view = Show::new(has_meta, move || {
        Text(move || Cow::Owned(row.with(|it| it.meta_label.clone()))).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .line_height_ratio(theme.typography.caption.line_height)
                .text_style(TypedTextStyle {
                    color: theme.text.secondary,
                    font_size: theme.typography.caption.size,
                    font_weight: 400,
                    text_align: TextAlign::Start,
                    opacity: 1.0,
                })
        })
    });

    let error_view = Show::new(has_error, move || {
        Text(move || {
            Cow::Owned(row.with(|it| it.status.error_message().unwrap_or("").to_owned()))
        })
        .aria(
            AriaProps::new()
                .role(AriaRole::Alert)
                .live(AriaLive::Polite),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .line_height_ratio(theme.typography.caption.line_height)
                .text_style(TypedTextStyle {
                    color: theme.status.danger.text,
                    font_size: theme.typography.caption.size,
                    font_weight: 500,
                    text_align: TextAlign::Start,
                    opacity: 1.0,
                })
        })
    });

    let content_col = view! {
        Node(
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_col()
                    .flex_grow(1.0)
                    .min_width_px(0.0)
                    .gap(theme.spacing.xs)
            },
        ) {
            Node(
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.xs)
                        .min_width_px(0.0)
                },
            ) {
                {Text(move || Cow::Owned(row.with(|it| it.name.clone()))).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.body.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.body.size,
                            font_weight: 600,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        })
                })}
                {kind_badge}
                {status_badge}
            }
            {meta_view}
            {error_view}
        }
    };

    let body_view = if let Some(sel_cb) = on_select {
        let id_for_select = item_id.clone();
        Pressable::builder()
            .test_id(select_tid)
            .disabled(disabled)
            .accessibility_label(OptTextProp::Derived(Box::new(move || {
                Some(Cow::Owned(format!("Preview {}", row.with(|it| it.name.clone()))))
            })))
            .on_press(Callback::new(move |()| sel_cb.call(id_for_select.clone())))
            .nv_style(OptProp::Derived(Box::new(|| {
                Some(
                    TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .min_width_px(0.0),
                )
            })))
            .children(content_col.into_any_view())
            .build()
            .into_any_view()
    } else {
        content_col.into_any_view()
    };

    let remove_view = on_remove.map(move |rm_cb| {
        let id_for_remove = item_id.clone();
        Button::builder()
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .disabled(disabled)
            .test_id(remove_tid)
            .accessibility_label(OptTextProp::Derived(Box::new(move || {
                Some(Cow::Owned(format!("Remove {}", row.with(|it| it.name.clone()))))
            })))
            .on_press(Callback::new(move |()| rm_cb.call(id_for_remove.clone())))
            .children(Text("Remove").into_any_view())
            .build()
    });

    Node::new()
        .test_id(row_tid)
        .aria(AriaProps::new().role(AriaRole::ListItem))
        .style(move || {
            let theme = use_theme();
            let selected = is_selected.get();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(theme.spacing.sm)
                .width_pct(100.0)
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.raised,
                    border_width: 1.0,
                    border_color: if selected {
                        theme.border.focus
                    } else {
                        theme.border.default
                    },
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                })
                // The selected row's second pixel is a layout-neutral outline, so selecting a row
                // never shifts its content.
                .outline(if selected { 1.0 } else { 0.0 }, theme.border.focus)
        })
        .child((body_view, remove_view))
}

/// Reusable, theme-aware file attachment picker combining a header/add action bar with
/// [`AttachmentList`].
///
/// Wire `on_pick` directly to `FilesystemService::pick_files` (or a custom async picker) and
/// push extracted documents into the reactive `items` signal.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AttachmentPicker(
    items: Prop<Vec<AttachmentItem>>,
    #[prop(optional, strip_option, into)] on_pick: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_remove: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(default)] selected_id: OptTextProp,
    #[prop(default = "Attachments")] title: TextProp,
    #[prop(default = "Add files")] add_label: TextProp,
    #[prop(default = "No attachments yet")] empty_title: TextProp,
    #[prop(default = "Add PDF, DOCX, text, or scanned image documents.")] empty_hint: TextProp,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let items_copy = items.into_copy();
    let title_copy = title.into_copy();
    let add_label_copy = add_label.into_copy();
    let loading_copy = loading.into_copy();
    let disabled_copy = disabled.into_copy();
    let nv_style = nv_style.into_copy();

    let has_items = CopyProp::from_derived(move || items_copy.with(|v| !v.is_empty()));

    let count_badge = Show::new(has_items, move || {
        Badge::builder()
            .label(TextProp::Derived(Box::new(move || {
                Cow::Owned(items_copy.with(|v| v.len().to_string()))
            })))
            .variant(BadgeVariant::Neutral)
            .subtle(true)
            .test_id("attachment-picker-count")
            .build()
    });

    let mut add_btn = Button::builder()
        .variant(ButtonVariant::Secondary)
        .size(ButtonSize::Sm)
        .loading(loading_copy)
        .disabled(disabled_copy)
        .test_id("attachment-picker-add")
        .children(Text(move || add_label_copy.get()).into_any_view());
    if let Some(cb) = on_pick {
        add_btn = add_btn.on_press(cb);
    }
    let add_button_view = add_btn.build();

    let mut list_builder = AttachmentList::builder()
        .items(items_copy)
        .selected_id(selected_id)
        .empty_title(empty_title)
        .empty_hint(empty_hint)
        .disabled(disabled_copy)
        .test_id("attachment-picker-list");
    if let Some(rm) = on_remove {
        list_builder = list_builder.on_remove(rm);
    }
    if let Some(sel) = on_select {
        list_builder = list_builder.on_select(sel);
    }
    let list_view = list_builder.build();

    let header_view = view! {
        Node(
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(theme.spacing.sm)
                    .width_pct(100.0)
            },
        ) {
            Node(
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.xs)
                },
            ) {
                {Text(move || title_copy.get()).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.ui.size,
                            font_weight: 600,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        })
                })}
                {count_badge}
            }
            {add_button_view}
        }
    };

    Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(accessibility_label),
        )
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.md)
                .width_pct(100.0)
                .padding(theme.spacing.md)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.lg,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child((header_view, list_view))
}
