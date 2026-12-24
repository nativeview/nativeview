//! Native [`MarkdownInput`] editor built on `nativeview-ui`'s native `TextInput`: real
//! selection tracking, a formatting toolbar reflecting [`ActiveMarkdownFormats`], keyboard
//! shortcuts, smart list continuation, indentation, keyboard-navigable `@mention` suggestions,
//! bounded Undo/Redo, and a live [`crate::MarkdownView`] preview.
//!
//! The pure editing operations ([`apply_markdown_format`], [`apply_smart_enter`],
//! [`apply_indent`], [`toggle_task_checkbox`], [`active_markdown_formats`], ...) work on UTF-8
//! byte offsets with [`TextSelection`] and are usable without the component.

mod actions;
mod formats;
pub mod highlight;
mod inline;
mod keys;
mod lines;
mod scan;
mod smart;
mod tasks;
mod toolbar;

use std::rc::Rc;

use nativeview_abi::EventFlags;
use nativeview_reactive::{Callback, LocalSignal, Memo};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState};
pub use nativeview_text_input::TextSelection;
use nativeview_ui::text_editing::{
    MentionListNames, MentionProvider, Mentions, TextEditorState, to_u32,
};
pub use nativeview_ui::text_editing::TextSnapshot;
use nativeview_ui::{NativeTextInput, Separator, use_theme};
use nativeview_view::{
    AnyView, Node, OptProp, OptTextProp, Prop, Show, Text, View,
    component,
};

pub use actions::{MarkdownFormatAction, apply_markdown_format};
pub use formats::{ActiveMarkdownFormats, active_markdown_formats};
pub use highlight::highlight_markdown_spans;
pub use lines::apply_indent;
pub use smart::apply_smart_enter;
pub use tasks::toggle_task_checkbox;

use nativeview_ui::recipes::merge_slot_and_class;

use crate::blocks::tasks::demo_fallback_rendered;
use crate::recipes::{
    MarkdownInputRecipe, MarkdownInputRecipeProps, MarkdownInputRecipeSlots, MarkdownInputSlots,
    try_use_markdown_recipe_theme,
};
use crate::view::{MarkdownCallbacks, MarkdownView};
use tasks::toggle_task_checkbox_with_demo_fallback;
use toolbar::{ToolbarClasses, toolbar};

/// Display layout mode for [`MarkdownInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkdownInputMode {
    /// Raw native Markdown text editor only.
    #[default]
    Write,
    /// Rendered [`MarkdownView`] preview only.
    Preview,
    /// Side-by-side editor and live [`MarkdownView`] preview.
    Split,
}

/// `(words, characters)` of `text` (Unicode scalar values, whitespace-separated words).
fn text_stats(text: &str) -> (usize, usize) {
    (text.split_whitespace().count(), text.chars().count())
}

/// Native Markdown editor built on `nativeview-ui::TextInput`.
///
/// Uncontrolled with `initial_value`, or controlled with `value` + `on_change` (an edit the
/// parent does not apply is reverted). Formatting, smart `Enter` / `Tab`, mention completion, and
/// Undo/Redo operate at the host-reported selection and restore the resulting caret/selection
/// on the host.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn MarkdownInput(
    /// Initial Markdown document content (uncontrolled mode).
    #[prop(default)]
    initial_value: String,
    /// Controlled Markdown content. While `Some`, the editor shows this value and reports edits
    /// through `on_change`.
    #[prop(default)]
    value: OptProp<String>,
    /// Optional placeholder shown when the editor is empty.
    #[prop(default = Some("Write Markdown (**bold**, `code`, - [ ] task, @mention)...".to_owned()))]
    placeholder: Option<String>,
    /// Initial display mode (`Write`, `Preview`, or `Split`).
    #[prop(default)]
    initial_mode: MarkdownInputMode,
    /// Whether to render the formatting + mode toolbar.
    #[prop(default = true)]
    show_toolbar: bool,
    /// Whether to render the word / character count footer.
    #[prop(default = false)]
    show_stats: Prop<bool>,
    /// Optional callbacks forwarded to the live [`MarkdownView`] preview. Preview task
    /// checkboxes always edit the source (an undoable command) before `on_toggle_task` runs.
    #[prop(default)]
    callbacks: Option<MarkdownCallbacks>,
    /// Optional `@mention` completion provider returning handle suggestions for a query.
    #[prop(default)]
    mention_provider: Option<MentionProvider>,
    /// Optional explicit layout direction (`LayoutDirection::Rtl` / `Ltr`).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Prefix for stable `test_id`s on toolbar buttons, editor input, and preview pane.
    #[prop(default = "md-input".to_owned())]
    id_prefix: String,
    /// Optional utility class overrides applied to the editor root container.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional per-slot recipe overrides.
    #[prop(default)]
    slots: MarkdownInputSlots,
    /// Invoked whenever the Markdown text changes (typing, formatting, mention, undo/redo).
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<String>>,
    /// Invoked with the current text on `Cmd/Ctrl+Enter`.
    #[prop(optional, strip_option, into)]
    on_submit: Option<Callback<String>>,
) -> impl View {
    let external = match value {
        OptProp::Static(None) => None,
        other => Some(other.into_copy()),
    };
    let state = TextEditorState::new(initial_value, external, on_change);
    let mode_sig = LocalSignal::new(initial_mode);
    let direction = direction.into_copy();
    let show_stats = show_stats.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_markdown_recipe_theme();
    let prefix: Rc<str> = Rc::from(id_prefix);
    let mentions = mention_provider.map(|p| Mentions::new(p, state));
    let active = Memo::new(move || {
        let sel = state.selection();
        state.with_text(|t| active_markdown_formats(t, sel))
    });
    let slots = Rc::new(slots);

    let resolve = move |option_active: bool| -> MarkdownInputRecipeSlots {
        let props = MarkdownInputRecipeProps {
            mode: mode_sig.get(),
            option_active,
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| (rt.input)(&props)),
            None => MarkdownInputRecipe.resolve_slots(&props),
        }
    };
    let slot_class = {
        let slots = Rc::clone(&slots);
        move |pick: fn(&MarkdownInputSlots) -> &StyleSpec,
              resolved: fn(MarkdownInputRecipeSlots) -> StyleSpec| {
            let slots = Rc::clone(&slots);
            move || resolved(resolve(false)).merge(pick(&slots).clone())
        }
    };

    let toolbar_view = show_toolbar.then(|| {
        toolbar(
            state,
            active,
            mode_sig,
            Rc::clone(&prefix),
            ToolbarClasses {
                toolbar: slot_class(|s| &s.toolbar, |r| r.toolbar),
                group: slot_class(|s| &s.toolbar_group, |r| r.toolbar_group),
                mode_group: slot_class(|s| &s.mode_group, |r| r.mode_group),
            },
        )
    });

    let mentions_view = mentions.clone().map(|m| {
        let slots_opt = Rc::clone(&slots);
        m.listbox(
            state,
            MentionListNames {
                id_prefix: Rc::clone(&prefix),
                list_slot: "md-input-mentions",
                option_slot: "md-input-mention-option",
            },
            slot_class(|s| &s.mentions_bar, |r| r.mentions_bar),
            move |on| {
                resolve(on)
                    .mention_option
                    .merge(slots_opt.mention_option.clone())
            },
        )
    });

    let editor_class = slot_class(|s| &s.editor_pane, |r| r.editor_pane);
    let pfx_editor = Rc::clone(&prefix);
    let mentions_editor = mentions.clone();
    let editor_pane = Show::new(
        move || {
            matches!(
                mode_sig.get(),
                MarkdownInputMode::Write | MarkdownInputMode::Split
            )
        },
        move || {
            let pfx = Rc::clone(&pfx_editor);
            let (m_open, m_ctl, m_desc, m_change, m_key) = (
                mentions_editor.clone(),
                mentions_editor.clone(),
                mentions_editor.clone(),
                mentions_editor.clone(),
                mentions_editor.clone(),
            );
            let has_mentions = mentions_editor.is_some();
            let is_open = move || m_open.as_ref().is_some_and(Mentions::is_open);
            let pfx_ctl = Rc::clone(&pfx);
            let rule = move |prev: &str, inserted: &str, s: usize, e: usize| {
                if let Some(done) = m_change
                    .as_ref()
                    .and_then(|m| m.complete_inserted(prev, s, e))
                {
                    return Some(done);
                }
                let sel = TextSelection::new(to_u32(s), to_u32(e));
                if inserted == "\t" {
                    Some(apply_indent(prev, sel, false))
                } else {
                    apply_smart_enter(prev, sel)
                }
            };
            let on_key = move |s: TextEditorState, key: &str, flags: EventFlags| {
                keys::handle_key(s, m_key.as_ref(), key, flags, on_submit)
            };
            Node::new()
                .data_slot("md-input-editor-pane")
                .class(editor_class.clone())
                .child(state.bind(
                    NativeTextInput::new()
                        .test_id(format!("{pfx}-textarea"))
                        .multiline(true)
                        .spans(move || {
                            let theme = use_theme();
                            let spans = state.with_text(|t| highlight_markdown_spans(t, &theme));
                            (!spans.is_empty()).then_some(spans)
                        })
                        .placeholder(placeholder.clone())
                        .accessibility_label("Markdown editor")
                        // ARIA 1.2 editable combobox: the role and `aria-expanded` are present
                        // whenever suggestions are possible; `aria-controls` only while the
                        // listbox exists.
                        .accessibility_role(has_mentions.then_some(AriaRole::ComboBox))
                        .aria_haspopup(has_mentions.then_some(AriaHasPopup::Listbox))
                        .aria_expanded(move || {
                            has_mentions.then(|| {
                                if is_open() {
                                    AriaTriState::True
                                } else {
                                    AriaTriState::False
                                }
                            })
                        })
                        .aria_controls(OptTextProp::Derived(Box::new(move || {
                            m_ctl
                                .as_ref()
                                .and_then(|m| m.controls(&pfx_ctl))
                                .map(Into::into)
                        })))
                        .aria_activedescendant(OptTextProp::Derived(Box::new(move || {
                            m_desc
                                .as_ref()
                                .and_then(|m| m.active_descendant(&pfx))
                                .map(Into::into)
                        })))
                        .nv_style(move || {
                            let theme = use_theme();
                            // Fills its pane, which a split row stretches to the preview's height;
                            // longer sources scroll inside the textarea.
                            let mut st = TypedStyle::new()
                                .width_pct(100.0)
                                .flex_grow(1.0)
                                .min_height_px(theme.scaled_control_px(140.0))
                                .padding(theme.scaled_control_px(10.0))
                                .font_size(theme.typography.code.size)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.text.primary)
                                .bg(theme.surface.base);
                            if let Some(dir) = direction.get() {
                                st = st.direction(dir);
                            }
                            st
                        }),
                    rule,
                    on_key,
                ))
        },
    );

    let preview_callbacks = {
        let mut cbs = callbacks.unwrap_or_default();
        let app_toggle = cbs.on_toggle_task.take();
        // The preview numbers its checkboxes under this scope's host context.
        let demo_fallback = demo_fallback_rendered();
        cbs.on_toggle_task = Some(Rc::new(move |index: usize, checked: bool| {
            let toggled = state.peek_text(|t| {
                toggle_task_checkbox_with_demo_fallback(t, index, checked, demo_fallback)
            });
            if let Some(text) = toggled {
                // Same-length edit: the selection stays valid.
                let selection = state.peek_selection().clamp(&text);
                state.commit(TextSnapshot::new(text, selection));
            }
            if let Some(cb) = &app_toggle {
                cb(index, checked);
            }
        }));
        cbs
    };
    let preview_class = slot_class(|s| &s.preview_pane, |r| r.preview_pane);
    let pfx_preview = Rc::clone(&prefix);
    let preview_pane = Show::new(
        move || {
            matches!(
                mode_sig.get(),
                MarkdownInputMode::Preview | MarkdownInputMode::Split
            )
        },
        move || {
            Node::new()
                .data_slot("md-input-preview-pane")
                .class(preview_class.clone())
                .child(
                    MarkdownView::new(move || state.with_text(str::to_owned))
                        .callbacks(Some(preview_callbacks.clone()))
                        .scope_prefix(format!("{pfx_preview}-preview"))
                        .test_id(Some(format!("{pfx_preview}-preview")))
                        .direction(move || direction.get()),
                )
        },
    );

    let status_class = slot_class(|s| &s.status_bar, |r| r.status_bar);
    let pfx_stats = Rc::clone(&prefix);
    let stats_view = Show::new(
        move || show_stats.get(),
        move || {
            let stats = Memo::new(move || state.with_text(|t| text_stats(t)));
            Node::new()
                .test_id(format!("{pfx_stats}-stats"))
                .data_slot("md-input-status-bar")
                .class(status_class.clone())
                .child(Text(move || format!("{} words", stats.get().0)))
                .child(Text(move || format!("{} characters", stats.get().1)))
        },
    );

    let slot_root = slots.root.clone();
    Node::new()
        .test_id(format!("{prefix}-root"))
        .data_slot("md-input")
        .class(move || {
            merge_slot_and_class(resolve(false).root, slot_root.clone(), class_copy.get())
        })
        .child(toolbar_view)
        .child(show_toolbar.then(Separator::new))
        .child(mentions_view.map(AnyView::new))
        .child(
            Node::new()
                .style(move || {
                    let st = TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .gap(1.0);
                    if mode_sig.get() == MarkdownInputMode::Split {
                        st.flex_row()
                    } else {
                        st.flex_col()
                    }
                })
                .child(editor_pane)
                .child(preview_pane),
        )
        .child(stats_view)
}
