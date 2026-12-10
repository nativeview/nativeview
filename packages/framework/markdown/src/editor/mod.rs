//! Native zero-WebView [`MarkdownInput`] editor built on `nativeview-ui`'s native `TextInput`,
//! formatting toolbar, keyboard shortcuts, live `@mention` suggestions, and
//! [`crate::MarkdownView`].

pub mod highlight;
pub mod ops;

use std::rc::Rc;

use nativeview_abi::EventFlags;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant, Separator, TextInput};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, OptProp, Prop, Show, Text, View};

pub use highlight::highlight_markdown_spans;
pub use ops::{
    active_mention_query, apply_markdown_format, apply_mention_completion, MarkdownEditorHistory,
    MarkdownFormatAction, MarkdownHistorySnapshot, MarkdownSelection, DEFAULT_MAX_HISTORY,
};

use crate::recipes::{
    merge_slot_and_class, try_use_markdown_recipe_theme, MarkdownInputRecipe,
    MarkdownInputRecipeProps, MarkdownInputSlots,
};
use crate::view::{MarkdownCallbacks, MarkdownView};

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

/// Suggestion provider invoked with the active `@mention` query (without leading `@`).
pub type MarkdownMentionProvider = Rc<dyn Fn(&str) -> Vec<String>>;

fn emit_change(cb: Option<Callback<String>>, text: String) {
    if let Some(cb) = cb {
        cb.call(text);
    }
}

fn push_edit(
    text_sig: LocalSignal<String>,
    sel_sig: LocalSignal<MarkdownSelection>,
    gen_sig: LocalSignal<u32>,
    history_sig: LocalSignal<MarkdownEditorHistory>,
    on_change: Option<Callback<String>>,
    next_text: String,
    next_sel: MarkdownSelection,
) {
    history_sig.with_mut(|h| h.push(next_text.clone(), next_sel));
    text_sig.set(next_text.clone());
    sel_sig.set(next_sel);
    gen_sig.set(gen_sig.with_untracked(|g| g.wrapping_add(1)));
    emit_change(on_change, next_text);
}

fn run_format_action(
    text_sig: LocalSignal<String>,
    sel_sig: LocalSignal<MarkdownSelection>,
    gen_sig: LocalSignal<u32>,
    history_sig: LocalSignal<MarkdownEditorHistory>,
    on_change: Option<Callback<String>>,
    action: MarkdownFormatAction,
) {
    let cur_text = text_sig.with_untracked(Clone::clone);
    let cur_sel = sel_sig.with_untracked(|s| *s);
    let (next_text, next_sel) = apply_markdown_format(&cur_text, cur_sel, action);
    push_edit(
        text_sig,
        sel_sig,
        gen_sig,
        history_sig,
        on_change,
        next_text,
        next_sel,
    );
}

fn run_undo_redo(
    text_sig: LocalSignal<String>,
    sel_sig: LocalSignal<MarkdownSelection>,
    gen_sig: LocalSignal<u32>,
    history_sig: LocalSignal<MarkdownEditorHistory>,
    on_change: Option<Callback<String>>,
    is_redo: bool,
) {
    let restored = history_sig.with_mut(|h| {
        if is_redo {
            h.redo().cloned()
        } else {
            h.undo().cloned()
        }
    });
    if let Some(snap) = restored {
        text_sig.set(snap.text.clone());
        sel_sig.set(snap.selection);
        gen_sig.set(gen_sig.with_untracked(|g| g.wrapping_add(1)));
        emit_change(on_change, snap.text);
    }
}

/// Native, zero-WebView Markdown editor built on `nativeview-ui::TextInput`, UTF-8-safe
/// formatting shortcuts, bounded Undo/Redo history, `@mention` completions, and live
/// [`MarkdownView`] preview.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn MarkdownInput(
    /// Initial Markdown document content.
    #[prop(default)]
    initial_value: String,
    /// Optional placeholder shown when the editor is empty.
    #[prop(default = Some("Write Markdown (**bold**, `code`, - [ ] task, @mention)...".to_owned()))]
    placeholder: Option<String>,
    /// Initial display mode (`Write`, `Preview`, or `Split`).
    #[prop(default)]
    initial_mode: MarkdownInputMode,
    /// Whether to render the formatting + mode toolbar.
    #[prop(default = true)]
    show_toolbar: bool,
    /// Optional callbacks forwarded to the live [`MarkdownView`] preview.
    #[prop(default)]
    callbacks: Option<MarkdownCallbacks>,
    /// Optional `@mention` completion provider returning handle suggestions for a query.
    #[prop(default)]
    mention_provider: Option<MarkdownMentionProvider>,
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
    /// Invoked whenever the Markdown output changes (typing, formatting, mention, or undo/redo).
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<String>>,
) -> impl View {
    let initial_caret = initial_value.len();
    let text_sig = LocalSignal::new(initial_value.clone());
    let sel_sig = LocalSignal::new(MarkdownSelection::collapsed(initial_caret));
    let gen_sig = LocalSignal::new(0u32);
    let history_sig = LocalSignal::new(MarkdownEditorHistory::new(initial_value));
    let mode_sig = LocalSignal::new(initial_mode);
    let direction = direction.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_markdown_recipe_theme();
    let prefix = Rc::new(id_prefix);
    let MarkdownInputSlots {
        root: slot_root,
        toolbar: slot_toolbar,
        toolbar_group: slot_toolbar_group,
        mode_group: slot_mode_group,
        editor_pane: slot_editor_pane,
        preview_pane: slot_preview_pane,
        mentions_bar: slot_mentions_bar,
    } = slots;

    let resolve_input = move || {
        let props = MarkdownInputRecipeProps {
            mode: mode_sig.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| (rt.input)(&props)),
            None => MarkdownInputRecipe.resolve_slots(&props),
        }
    };

    let toolbar_view = show_toolbar.then(|| {
        let pfx = Rc::clone(&prefix);
        let fmt_buttons: [(&'static str, &'static str, &'static str, MarkdownFormatAction); 9] = [
            ("B", "bold", "Bold (Cmd/Ctrl+B)", MarkdownFormatAction::Bold),
            ("I", "italic", "Italic (Cmd/Ctrl+I)", MarkdownFormatAction::Italic),
            ("S", "strike", "Strikethrough", MarkdownFormatAction::Strikethrough),
            ("`", "code", "Inline code (Cmd/Ctrl+E)", MarkdownFormatAction::InlineCode),
            ("H2", "h2", "Heading 2", MarkdownFormatAction::Heading(2)),
            (">", "quote", "Blockquote", MarkdownFormatAction::Blockquote),
            ("•", "list", "Bullet list", MarkdownFormatAction::BulletList),
            ("☐", "task", "Task list", MarkdownFormatAction::TaskList),
            ("Link", "link", "Insert link (Cmd/Ctrl+K)", MarkdownFormatAction::Link),
        ];

        let mut actions: Vec<AnyView> = fmt_buttons
            .into_iter()
            .map(|(label, slug, a11y, action)| {
                let tid = format!("{}-fmt-{slug}", pfx);
                AnyView::new(
                    Button::new()
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .test_id(tid)
                        .accessibility_label(a11y)
                        .on_press(move |()| {
                            run_format_action(
                                text_sig,
                                sel_sig,
                                gen_sig,
                                history_sig,
                                on_change,
                                action,
                            );
                        })
                        .children(Text(label)),
                )
            })
            .collect();

        let undo_tid = format!("{}-undo", pfx);
        actions.push(AnyView::new(
            Button::new()
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .test_id(undo_tid)
                .accessibility_label("Undo (Cmd/Ctrl+Z)")
                .disabled(move || !history_sig.with(MarkdownEditorHistory::can_undo))
                .on_press(move |()| {
                    run_undo_redo(text_sig, sel_sig, gen_sig, history_sig, on_change, false);
                })
                .children(Text("Undo")),
        ));

        let redo_tid = format!("{}-redo", pfx);
        actions.push(AnyView::new(
            Button::new()
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .test_id(redo_tid)
                .accessibility_label("Redo (Cmd/Ctrl+Shift+Z)")
                .disabled(move || !history_sig.with(MarkdownEditorHistory::can_redo))
                .on_press(move |()| {
                    run_undo_redo(text_sig, sel_sig, gen_sig, history_sig, on_change, true);
                })
                .children(Text("Redo")),
        ));

        let mode_buttons: [(&'static str, &'static str, MarkdownInputMode); 3] = [
            ("Write", "write", MarkdownInputMode::Write),
            ("Split", "split", MarkdownInputMode::Split),
            ("Preview", "preview", MarkdownInputMode::Preview),
        ];
        let mode_views: Vec<AnyView> = mode_buttons
            .into_iter()
            .map(|(label, slug, m)| {
                let tid = format!("{}-mode-{slug}", pfx);
                AnyView::new(
                    Button::new()
                        .variant(move || {
                            if mode_sig.get() == m {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Ghost
                            }
                        })
                        .size(ButtonSize::Sm)
                        .test_id(tid)
                        .on_press(move |()| mode_sig.set(m))
                        .children(Text(label)),
                )
            })
            .collect();

        Node::new()
            .test_id(format!("{}-toolbar", pfx))
            .data_slot("md-input-toolbar")
            .aria(AriaProps::new().role(AriaRole::Group).label("Markdown formatting"))
            .class(move || resolve_input().toolbar.merge(slot_toolbar.clone()))
            .child(
                Node::new()
                    .data_slot("md-input-toolbar-group")
                    .class(move || {
                        resolve_input()
                            .toolbar_group
                            .merge(slot_toolbar_group.clone())
                    })
                    .children(actions),
            )
            .child(
                Node::new()
                    .data_slot("md-input-mode-group")
                    .class(move || resolve_input().mode_group.merge(slot_mode_group.clone()))
                    .children(mode_views),
            )
    });

    let mentions_view = mention_provider.map(|provider| {
        let pfx = Rc::clone(&prefix);
        Match::new(
            move || {
                let text = text_sig.get();
                let cursor = sel_sig.get().end;
                active_mention_query(&text, cursor).map(|(at_idx, q)| {
                    let items = provider(q);
                    (at_idx, cursor, items)
                })
            },
            move |active: &Option<(usize, usize, Vec<String>)>| {
                let Some((at_idx, cursor, items)) = active else {
                    return AnyView::empty();
                };
                if items.is_empty() {
                    return AnyView::empty();
                }
                let at_idx = *at_idx;
                let cursor = *cursor;
                let sl_mentions = slot_mentions_bar.clone();
                let pills: Vec<AnyView> = items
                    .iter()
                    .map(|handle| {
                        let h_clean = handle.clone();
                        let tid = format!("{}-mention-{handle}", pfx);
                        let label = format!("@{handle}");
                        AnyView::new(
                            Button::new()
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .test_id(tid)
                                .on_press(move |()| {
                                    let cur = text_sig.with_untracked(Clone::clone);
                                    let (next_text, next_sel) =
                                        apply_mention_completion(&cur, at_idx, cursor, &h_clean);
                                    push_edit(
                                        text_sig,
                                        sel_sig,
                                        gen_sig,
                                        history_sig,
                                        on_change,
                                        next_text,
                                        next_sel,
                                    );
                                })
                                .children(Text(label)),
                        )
                    })
                    .collect();
                AnyView::new(
                    Node::new()
                        .test_id(format!("{}-mentions", pfx))
                        .data_slot("md-input-mentions")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::ListBox)
                                .label("Mention suggestions"),
                        )
                        .class(move || resolve_input().mentions_bar.merge(sl_mentions.clone()))
                        .children(pills),
                )
            },
        )
    });

    let pfx_editor = Rc::clone(&prefix);
    let pfx_preview = Rc::clone(&prefix);
    let cbs_preview = callbacks;

    let editor_pane = Show::new(
        move || {
            matches!(
                mode_sig.get(),
                MarkdownInputMode::Write | MarkdownInputMode::Split
            )
        },
        move || {
            let input_tid = format!("{}-textarea", pfx_editor);
            let ph = placeholder.clone();
            let sl_editor = slot_editor_pane.clone();
            Node::new()
                .data_slot("md-input-editor-pane")
                .class(move || resolve_input().editor_pane.merge(sl_editor.clone()))
                .child(
                    TextInput::new()
                        .test_id(input_tid)
                        .multiline(true)
                        .value(move || text_sig.get())
                        .value_gen(move || gen_sig.get())
                        .spans(move || {
                            let theme = use_theme();
                            let spans = text_sig.with(|t| highlight_markdown_spans(t, &theme));
                            (!spans.is_empty()).then_some(spans)
                        })
                        .placeholder(ph)
                        .accessibility_label("Markdown editor")
                        .nv_style(move || {
                            let theme = use_theme();
                            let mut st = TypedStyle::new()
                                .width_pct(100.0)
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
                        })
                        .on_change(move |next: String| {
                            let caret = next.len();
                            history_sig.with_mut(|h| {
                                h.push(next.clone(), MarkdownSelection::collapsed(caret));
                            });
                            text_sig.set(next.clone());
                            sel_sig.set(MarkdownSelection::collapsed(caret));
                            emit_change(on_change, next);
                        })
                        .on_key_down(Rc::new(move |cx| {
                            let flags = cx.event().flags();
                            let primary = flags.contains(EventFlags::MOD_META)
                                || flags.contains(EventFlags::MOD_CTRL);
                            if !primary {
                                return;
                            }
                            let shift = flags.contains(EventFlags::MOD_SHIFT);
                            match cx.event().key() {
                                "b" | "B" => run_format_action(
                                    text_sig,
                                    sel_sig,
                                    gen_sig,
                                    history_sig,
                                    on_change,
                                    MarkdownFormatAction::Bold,
                                ),
                                "i" | "I" => run_format_action(
                                    text_sig,
                                    sel_sig,
                                    gen_sig,
                                    history_sig,
                                    on_change,
                                    MarkdownFormatAction::Italic,
                                ),
                                "e" | "E" => run_format_action(
                                    text_sig,
                                    sel_sig,
                                    gen_sig,
                                    history_sig,
                                    on_change,
                                    MarkdownFormatAction::InlineCode,
                                ),
                                "k" | "K" => run_format_action(
                                    text_sig,
                                    sel_sig,
                                    gen_sig,
                                    history_sig,
                                    on_change,
                                    MarkdownFormatAction::Link,
                                ),
                                "z" | "Z" => run_undo_redo(
                                    text_sig,
                                    sel_sig,
                                    gen_sig,
                                    history_sig,
                                    on_change,
                                    shift,
                                ),
                                "y" | "Y" => run_undo_redo(
                                    text_sig,
                                    sel_sig,
                                    gen_sig,
                                    history_sig,
                                    on_change,
                                    true,
                                ),
                                _ => {}
                            }
                        })),
                )
        },
    );

    let preview_pane = Show::new(
        move || {
            matches!(
                mode_sig.get(),
                MarkdownInputMode::Preview | MarkdownInputMode::Split
            )
        },
        move || {
            let prev_tid = format!("{}-preview", pfx_preview);
            let prev_scope = format!("{}-preview", pfx_preview);
            let sl_preview = slot_preview_pane.clone();
            Node::new()
                .data_slot("md-input-preview-pane")
                .class(move || resolve_input().preview_pane.merge(sl_preview.clone()))
                .child(
                    MarkdownView::new(move || text_sig.get())
                        .callbacks(cbs_preview.clone())
                        .scope_prefix(prev_scope)
                        .test_id(Some(prev_tid))
                        .direction(move || direction.get()),
                )
        },
    );

    Node::new()
        .test_id(format!("{}-root", prefix))
        .data_slot("md-input")
        .class(move || {
            merge_slot_and_class(resolve_input().root, slot_root.clone(), class_copy.get())
        })
        .child(toolbar_view)
        .child(show_toolbar.then(Separator::new))
        .child(mentions_view)
        .child(
            Node::new()
                .style(move || {
                    let mut st = TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .gap(1.0);
                    if mode_sig.get() == MarkdownInputMode::Split {
                        st = st.flex_row();
                    } else {
                        st = st.flex_col();
                    }
                    st
                })
                .child(editor_pane)
                .child(preview_pane),
        )
}
