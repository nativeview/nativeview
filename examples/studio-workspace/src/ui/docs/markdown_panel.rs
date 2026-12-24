//! Markdown panel of the Docs view (`doc-markdown-preview`), opened by `Export MD`:
//!
//! - **Export**: the active document's Markdown as plain read-only text.
//! - **Edit**: a `nativeview-markdown` [`MarkdownInput`] (toolbar, live split preview, word /
//!   character stats, `@doc-slug` mentions) whose edits stay in a per-document draft until
//!   `Cmd/Ctrl+Enter` or **Apply** parses them back into typed blocks
//!   ([`crate::state::WorkspaceState::apply_active_doc_markdown`], one undoable action). The
//!   editor remounts when the active document changes, so its Undo history is per document.
//! - **Rendered**: a read-only [`MarkdownView`] of the blocks.

use std::rc::Rc;

use nativeview_app::use_direct_host;
use nativeview_markdown::{
    MarkdownCallbacks, MarkdownInput, MarkdownInputMode, MarkdownView,
};
use nativeview_ui::text_editing::MentionProvider;
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant};
use nativeview_view::{AnyView, Match, ModifierList, Prop, View, component, view};

use super::{doc_pill_class, doc_pill_style};
use crate::direct_host;
use crate::ui::store::{StudioStore, use_studio};
use crate::ui::style::{scroll_mod, use_studio_style};

/// Display mode of [`DocMarkdownPanel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelMode {
    Export,
    Edit,
    Rendered,
}

impl PanelMode {
    const ALL: [Self; 3] = [Self::Export, Self::Edit, Self::Rendered];

    const fn id(self) -> &'static str {
        match self {
            Self::Export => "export",
            Self::Edit => "edit",
            Self::Rendered => "rendered",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Export => "Raw",
            Self::Edit => "Edit",
            Self::Rendered => "Rendered",
        }
    }

    const fn heading(self) -> &'static str {
        match self {
            Self::Export => "MARKDOWN EXPORT",
            Self::Edit => "MARKDOWN SOURCE",
            Self::Rendered => "MARKDOWN PREVIEW",
        }
    }
}

fn active_doc_id(store: StudioStore) -> Option<u32> {
    store.docs.with(|d| {
        d.docs
            .iter()
            .find(|doc| doc.id == d.active_doc_id)
            .or_else(|| d.docs.first())
            .map(|doc| doc.id)
    })
}

fn active_doc_markdown(store: StudioStore) -> String {
    store.docs.with(|d| {
        d.docs
            .iter()
            .find(|doc| doc.id == d.active_doc_id)
            .or_else(|| d.docs.first())
            .map(|doc| doc.to_markdown())
            .unwrap_or_default()
    })
}

/// Link, code-copy, and link-context-menu hooks routed to the Studio host services.
fn studio_markdown_callbacks(store: StudioStore) -> MarkdownCallbacks {
    let host = use_direct_host();
    let host_link = host.clone();
    MarkdownCallbacks::new()
        .with_on_copy_code(move |code| {
            let services = store.services();
            let _ = direct_host::copy_text(Some(&host), Some(services.slots()), code);
            direct_host::haptic_selection(Some(&host), Some(services.slots()));
            let bytes = code.len();
            store.update(|st| st.set_status_notice(format!("Code snippet copied ({bytes}B)")));
        })
        .with_on_link(move |href| {
            let services = store.services();
            let _ = direct_host::open_external_url(Some(&host_link), Some(services.slots()), href);
            let msg = format!("Link activated: {href}");
            store.update(|st| st.set_status_notice(msg));
        })
        .with_on_link_context_menu(move |ctx| {
            let msg = format!("Link menu: {} ({})", ctx.label, ctx.href);
            store.update(|st| st.set_status_notice(msg));
        })
}

/// `@` completions: the slugs of the workspace documents matching the typed query.
fn doc_slug_mentions(store: StudioStore) -> MentionProvider {
    Rc::new(move |query: &str| {
        let query = query.to_lowercase();
        untrack(|| {
            store.docs.with(|d| {
                d.docs
                    .iter()
                    .filter(|doc| doc.slug.contains(&query))
                    .map(|doc| doc.slug.clone())
                    .take(6)
                    .collect()
            })
        })
    })
}

#[component]
pub(super) fn DocMarkdownPanel(compact: Prop<bool>) -> impl View {
    let store = use_studio();
    let mode = LocalSignal::new(PanelMode::Export);
    let compact = compact.into_copy();
    let callbacks = studio_markdown_callbacks(store);
    let mentions = doc_slug_mentions(store);
    // Unapplied source edits, keyed by the document they were made in.
    let draft: LocalSignal<Option<(u32, String)>> = LocalSignal::new(None);

    let draft_text = move || {
        let doc_id = active_doc_id(store)?;
        draft.with(|d| match d {
            Some((id, text)) if *id == doc_id => Some(text.clone()),
            _ => None,
        })
    };
    let source = move || draft_text().unwrap_or_else(|| active_doc_markdown(store));
    let dirty = move || draft_text().is_some_and(|text| text != active_doc_markdown(store));
    let apply = move |text: String| {
        match store.update(|st| st.apply_active_doc_markdown(&text)) {
            Some(_) => draft.set(None),
            None => store.update(|st| st.set_status_notice("No block changes in the Markdown")),
        }
    };

    view! {
        Card(
            variant: CardVariant::Outlined,
            test_id: "doc-markdown-preview",
            // Bounded and scrollable: a long document's split editor never pushes Apply and the
            // block list out of the fixed-height workspace column.
            with: ModifierList::new().with(scroll_mod()),
            class: "w-full shrink min-h-[160px] max-h-[65%] p-2 gap-1.5 bg-sunken rounded-md border border-accent-foreground",
            nv_style: move || use_studio_style().xray_control(),
        ) {
            // Natural-height content scrolled by the bounded card (never squeezed by it).
            Node(class: "w-full shrink-0 flex-col gap-1.5") {
            Node(class: "w-full flex-row justify-between items-center gap-1.5") {
                Text(
                    move || mode.get().heading(),
                    class: "text-[9px] text-accent-foreground uppercase",
                )
                Node(class: "flex-row items-center gap-1") {
                    for m in PanelMode::ALL {
                        Button(
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            test_id: format!("doc-md-mode-{}", m.id()),
                            class: move || doc_pill_class(mode.get() == m),
                            nv_style: move || doc_pill_style(m.label()),
                            on_press: move |()| mode.set(m),
                        ) {
                            Text(m.label())
                        }
                    }
                }
            }
            // The editor remounts per document: its Undo history never crosses documents.
            {Match::new(
                move || {
                    let m = mode.get();
                    (m, if m == PanelMode::Edit { active_doc_id(store) } else { None })
                },
                move |(m, _): &(PanelMode, Option<u32>)| match m {
                    PanelMode::Export => AnyView::new(view! {
                        Text(
                            move || active_doc_markdown(store),
                            class: "text-[10px] text-muted-foreground",
                        )
                    }),
                    PanelMode::Rendered => AnyView::new(
                        MarkdownView::new(move || active_doc_markdown(store))
                            .callbacks(Some(callbacks.clone()))
                            .scope_prefix("studio-doc-md".to_owned())
                            .test_id(Some("doc-markdown-rendered".to_owned())),
                    ),
                    PanelMode::Edit => AnyView::new((
                        MarkdownInput::new()
                            .value(move || Some(source()))
                            .initial_mode(if untrack(|| compact.get()) {
                                MarkdownInputMode::Write
                            } else {
                                MarkdownInputMode::Split
                            })
                            .show_stats(true)
                            .callbacks(Some(callbacks.clone()))
                            .mention_provider(Some(Rc::clone(&mentions)))
                            .id_prefix("doc-md-editor".to_owned())
                            .on_change(move |text: String| {
                                if let Some(doc_id) = untrack(|| active_doc_id(store)) {
                                    draft.set(Some((doc_id, text)));
                                }
                            })
                            .on_submit(move |text: String| apply(text)),
                        view! {
                            Node(class: "w-full flex-row flex-wrap justify-between items-center gap-1.5") {
                                Text(
                                    move || {
                                        if dirty() {
                                            "Unapplied edits | Cmd/Ctrl+Enter or Apply rebuilds the blocks"
                                        } else {
                                            "In sync with the blocks"
                                        }
                                    },
                                    test_id: "doc-md-sync-status",
                                    class: "text-[10px] text-muted-foreground",
                                )
                                Node(class: "flex-row items-center gap-1") {
                                    Button(
                                        variant: ButtonVariant::Secondary,
                                        size: ButtonSize::Sm,
                                        test_id: "doc-md-revert",
                                        disabled: move || !dirty(),
                                        class: doc_pill_class(false),
                                        nv_style: move || doc_pill_style("Revert"),
                                        on_press: move |()| draft.set(None),
                                    ) {
                                        "Revert"
                                    }
                                    // Emphasis comes from the active pill (accent fill); a
                                    // `Primary` label is dark ink made for the bright primary fill.
                                    Button(
                                        variant: ButtonVariant::Secondary,
                                        size: ButtonSize::Sm,
                                        test_id: "doc-md-apply",
                                        accessibility_label: "Apply Markdown source to document blocks",
                                        disabled: move || !dirty(),
                                        class: doc_pill_class(true),
                                        nv_style: move || doc_pill_style("Apply"),
                                        on_press: move |()| apply(source()),
                                    ) {
                                        "Apply"
                                    }
                                }
                            }
                        },
                    )),
                },
            )}
            }
        }
    }
}
