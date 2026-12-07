//! Notion-class Block-Doc Editor view (`ActiveView::Docs`) built on shared `nativeview-ui` components
//! (`TabsRoot`, `TabList`, `TabTrigger`, `Card`, `Button`, `Input`, `Separator`).
//!
//! Supports document switching, typed blocks (`H1`, `H2`, `Paragraph`, `Checklist`, `Code`,
//! `Callout`), interactive checklist toggles, inline `Input` block editing, block creation,
//! kind cycling, up/down reordering, deletion, and live Markdown export.
//!
//! [`DocsView`] subscribes to the `docs` domain (plus `route` for the clipboard notice); each
//! [`block_card::DocBlockCard`] binds fine-grained reactive closures to its block `ReadSignal`.

mod block_card;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_docs::{MarkdownCallbacks, MarkdownView};
#[cfg(feature = "filesystem")]
use nativeview_reactive::on_cleanup;
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Card, CardVariant, Input, Separator, TabList, TabTrigger,
    TabsRoot,
};
use nativeview_view::{AnyView, For, Match, Prop, Show, View, component, view};

use crate::direct_host;
#[cfg(feature = "filesystem")]
use crate::direct_host::{FsOpController, FsOpOwner};
use crate::theme::badge_min_w;
use crate::ui::store::use_studio;
use crate::ui::style::{
    StudioStyle, StudioStyleExt, fixed_dims, min_w_dims, row_center, scroll_mod, text_style,
    use_studio_style,
};
use block_card::DocBlockCard;

fn short_title(title: &str, compact: bool) -> String {
    let max = if compact { 20 } else { 26 };
    if title.chars().count() > max {
        format!("{}...", title.chars().take(max - 3).collect::<String>())
    } else {
        title.to_owned()
    }
}

fn doc_pill(s: &StudioStyle, label: &str, active: bool) -> TypedStyle {
    s.compact_control(
        min_w_dims(badge_min_w(label) as f32, 24.0),
        4,
        s.m.pill_radius,
        Some(active),
    )
}

#[component]
pub(crate) fn DocsView(compact: Prop<bool>, is_mobile: Prop<bool>) -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let host_preview = host.clone();
    let rendered_preview = LocalSignal::new(false);
    let compact = compact.into_copy();
    let is_mobile = is_mobile.into_copy();

    let active_doc_id = move || {
        store.docs.with(|d| {
            d.docs
                .iter()
                .find(|doc| doc.id == d.active_doc_id)
                .or_else(|| d.docs.first())
                .map(|doc| doc.id)
        })
    };

    let meta_summary = move || {
        let notice = store.route.with(|r| r.clipboard_notice.clone());
        let base_meta = store.docs.with(|d| {
            let active = d
                .docs
                .iter()
                .find(|doc| doc.id == d.active_doc_id)
                .or_else(|| d.docs.first());
            let block_len = active.map_or(0, |doc| doc.blocks.len());
            let (done_checks, total_checks) = active.map_or((0, 0), |doc| doc.checklist_progress());
            format!(
                "{block_len} blocks | {done_checks}/{total_checks} checks | updated {}",
                active.map_or("-", |doc| doc.updated_at.as_str())
            )
        });
        match notice {
            Some(n) => format!("{base_meta} | {n}"),
            None => base_meta,
        }
    };

    (
        view! {
            Card(
                variant: CardVariant::Outlined,
                test_id: "docs-header",
                padding: 8.0,
                gap: 6.0,
                nv_style: move || {
                    let s = use_studio_style();
                    s.card_surface(8, 6, s.t.surface.base, s.m.button_radius)
                },
            ) {
                Node(
                    style: move || {
                        let s = use_studio_style();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .flex_direction(if compact.get() {
                                FlexDirection::Column
                            } else {
                                FlexDirection::Row
                            })
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .gap(6.0)
                            .framed(s.row())
                    },
                ) {
                    Node(style: TypedStyle::new().flex_1().width_pct(100.0)) {
                        TabsRoot(
                            value: move || active_doc_id().map(|id| id.to_string()),
                            id_prefix: "docs-tabs",
                            nv_style: TypedStyle::new().width_pct(100.0).gap(0.0),
                            on_change: move |next: String| {
                                if let Ok(doc_id) = next.parse::<u32>() {
                                    store.update(|st| st.select_doc(doc_id));
                                }
                            },
                        ) {
                            TabList(
                                accessibility_label: "Workspace documents",
                                nv_style: row_center(5.0)
                                    .padding(0.0)
                                    .bg(ColorRgba::TRANSPARENT)
                                    .border(0.0, ColorRgba::TRANSPARENT)
                                    .radius(0.0),
                            ) {
                                {For::new(
                                    move || {
                                        let is_compact = compact.get();
                                        store.docs.with(|d| {
                                            d.docs
                                                .iter()
                                                .map(|doc| (doc.id, short_title(&doc.title, is_compact)))
                                                .collect::<Vec<_>>()
                                        })
                                    },
                                    |(doc_id, _)| *doc_id,
                                    move |row| {
                                        let doc_id = untrack(|| row.with(|(id, _)| *id));
                                        view! {
                                            TabTrigger(
                                                value: doc_id.to_string(),
                                                test_id: format!("doc-tab-{doc_id}"),
                                                nv_style: move || {
                                                    let s = use_studio_style();
                                                    let active = active_doc_id() == Some(doc_id);
                                                    row.with(|(_, title)| doc_pill(&s, title, active))
                                                },
                                            ) {
                                                Text(move || row.with(|(_, title)| title.clone()))
                                            }
                                        }
                                    },
                                )}
                            }
                        }
                    }
                    Node(style: row_center(5.0).flex_shrink(0.0).flex_wrap(FlexWrap::Wrap)) {
                        Button(
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            test_id: "doc-new-btn",
                            nv_style: move || doc_pill(&use_studio_style(), "+ Doc", true),
                            on_press: move |()| {
                                store.update(|st| {
                                    let _ = st.create_new_doc();
                                });
                            },
                        ) {
                            "+ Doc"
                        }
                        Button(
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            test_id: "doc-export-md",
                            nv_style: move || {
                                let s = use_studio_style();
                                let open = store.docs.with(|d| d.doc_markdown_preview_open);
                                let lbl = if open { "Hide MD" } else { "Export MD" };
                                doc_pill(&s, lbl, open)
                            },
                            on_press: move |()| store.update(|st| st.toggle_doc_markdown_preview()),
                        ) {
                            Text(move || {
                                if store.docs.with(|d| d.doc_markdown_preview_open) {
                                    "Hide MD"
                                } else {
                                    "Export MD"
                                }
                            })
                        }
                        Button(
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            test_id: "doc-copy-md",
                            accessibility_label: "Copy active document Markdown to clipboard",
                            nv_style: move || doc_pill(&use_studio_style(), "Copy MD", false),
                            on_press: move |()| {
                                let services = store.services();
                                let ok = store.update(|st| {
                                    st.copy_active_doc_markdown(Some(&host), &services).is_ok()
                                });
                                if ok {
                                    direct_host::haptic_selection(Some(&host), Some(services.slots()));
                                }
                            },
                        ) {
                            "Copy MD"
                        }
                        {Show::new(
                            move || !is_mobile.get(),
                            || view! { DocsFileActions() },
                        )}
                    }
                }
                Separator()
                Text(
                    meta_summary,
                    style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                )
            }
        },
        Show::new(
            move || store.docs.with(|d| d.doc_markdown_preview_open),
            move || {
                let host_md = host_preview.clone();
                view! {
                    Card(
                        variant: CardVariant::Outlined,
                        test_id: "doc-markdown-preview",
                        padding: 8.0,
                        gap: 6.0,
                        nv_style: move || {
                            let s = use_studio_style();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_shrink(0.0)
                                .padding(8.0)
                                .gap(6.0)
                                .bg(s.t.surface.sunken)
                                .radius(s.m.button_radius as f32)
                                .framed(s.control(true))
                        },
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        ) {
                            Text(
                                move || {
                                    if rendered_preview.get() {
                                        "MARKDOWN PREVIEW"
                                    } else {
                                        "MARKDOWN EXPORT"
                                    }
                                },
                                style: move || text_style(use_studio_style().t.text.link, 9.0),
                            )
                            Node(style: row_center(4.0)) {
                                Button(
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    test_id: "doc-md-mode-raw",
                                    nv_style: move || {
                                        doc_pill(&use_studio_style(), "Raw", !rendered_preview.get())
                                    },
                                    on_press: move |()| rendered_preview.set(false),
                                ) {
                                    "Raw"
                                }
                                Button(
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    test_id: "doc-md-mode-rendered",
                                    nv_style: move || {
                                        doc_pill(
                                            &use_studio_style(),
                                            "Rendered",
                                            rendered_preview.get(),
                                        )
                                    },
                                    on_press: move |()| rendered_preview.set(true),
                                ) {
                                    "Rendered"
                                }
                            }
                        }
                        {Match::new(
                            move || rendered_preview.get(),
                            move |is_rendered: &bool| {
                                if *is_rendered {
                                    let host_copy = host_md.clone();
                                    let host_link = host_md.clone();
                                    let cbs = MarkdownCallbacks::new()
                                        .with_on_copy_code(move |code| {
                                            let services = store.services();
                                            let _ = direct_host::copy_text(
                                                Some(&host_copy),
                                                Some(services.slots()),
                                                code,
                                            );
                                            direct_host::haptic_selection(
                                                Some(&host_copy),
                                                Some(services.slots()),
                                            );
                                            let bytes = code.len();
                                            store.update(|st| {
                                                st.set_status_notice(format!(
                                                    "Code snippet copied ({bytes}B)"
                                                ));
                                            });
                                        })
                                        .with_on_link(move |href| {
                                            let services = store.services();
                                            let _ = direct_host::open_external_url(
                                                Some(&host_link),
                                                Some(services.slots()),
                                                href,
                                            );
                                            let msg = format!("Link activated: {href}");
                                            store.update(|st| st.set_status_notice(msg));
                                        })
                                        .with_on_link_context_menu(move |ctx| {
                                            let msg = format!(
                                                "Link menu: {} ({})",
                                                ctx.label, ctx.href
                                            );
                                            store.update(|st| st.set_status_notice(msg));
                                        });
                                    AnyView::new(
                                        MarkdownView::new(move || {
                                            store.docs.with(|d| {
                                                d.docs
                                                    .iter()
                                                    .find(|doc| doc.id == d.active_doc_id)
                                                    .or_else(|| d.docs.first())
                                                    .map(|doc| doc.to_markdown())
                                                    .unwrap_or_default()
                                            })
                                        })
                                        .callbacks(Some(cbs))
                                        .scope_prefix("studio-doc-md".to_owned())
                                        .test_id(Some("doc-markdown-rendered".to_owned())),
                                    )
                                } else {
                                    AnyView::new(view! {
                                        Text(
                                            move || {
                                                store.docs.with(|d| {
                                                    d.docs
                                                        .iter()
                                                        .find(|doc| doc.id == d.active_doc_id)
                                                        .or_else(|| d.docs.first())
                                                        .map(|doc| doc.to_markdown())
                                                        .unwrap_or_default()
                                                })
                                            },
                                            style: move || {
                                                text_style(use_studio_style().t.text.secondary, 10.0)
                                            },
                                        )
                                    })
                                }
                            },
                        )}
                    }
                }
            },
        ),
        view! {
            Node(
                test_id: "docs-blocks-list",
                with: scroll_mod(),
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .flex_col()
                        .gap(s.m.list_gap as f32)
                        .framed(s.row())
                },
            ) {
                {For::new(
                    move || {
                        store.docs.with(|d| {
                            let blocks = d
                                .docs
                                .iter()
                                .find(|doc| doc.id == d.active_doc_id)
                                .or_else(|| d.docs.first())
                                .map(|doc| doc.blocks.as_slice())
                                .unwrap_or(&[]);
                            let len = blocks.len();
                            blocks
                                .iter()
                                .enumerate()
                                .map(|(idx, b)| (b.clone(), idx > 0, idx + 1 < len))
                                .collect::<Vec<_>>()
                        })
                    },
                    |(block, _, _)| block.id,
                    |row| view! { DocBlockCard(row: row) },
                )}
            }
        },
        view! { DocComposer() },
    )
}

/// Desktop-only native Markdown file import/save leaf; isolates `fs_busy` & `on_cleanup`
/// cancellation from `DocsView` and compiles to empty on Web (`app-studio` omits `filesystem` feature).
#[component]
fn DocsFileActions() -> impl View {
    #[cfg(not(feature = "filesystem"))]
    {}
    #[cfg(feature = "filesystem")]
    {
        let store = use_studio();
        let host = use_direct_host();
        let fs_ctrl = FsOpController::from_root();

        let drop_ctrl = fs_ctrl.clone();
        let drop_host = host.clone();
        on_cleanup(move || {
            if let Some(ctrl) = drop_ctrl {
                ctrl.cancel_owned(FsOpOwner::DocsView, &drop_host);
            }
        });

        let busy_ctrl_1 = fs_ctrl.clone();
        let busy_ctrl_2 = fs_ctrl.clone();
        let busy_ctrl_3 = fs_ctrl.clone();
        let busy_ctrl_4 = fs_ctrl.clone();
        let import_ctrl = fs_ctrl.clone();
        let import_host = host.clone();
        let save_ctrl = fs_ctrl;

        let make_style = |label: &'static str, ctrl: Option<FsOpController>| {
            move || {
                let s = use_studio_style();
                let busy = ctrl.as_ref().is_some_and(FsOpController::is_busy);
                let mut style = s.compact_control(
                    TypedStyle::new()
                        .min_width_px(badge_min_w(label) as f32)
                        .min_height_px(24.0)
                        .flex_shrink(0.0),
                    6,
                    s.m.pill_radius,
                    Some(false),
                );
                if busy {
                    style = style.opacity(0.5);
                }
                style
            }
        };

        (
            view! {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    disabled: move || busy_ctrl_1.as_ref().is_some_and(FsOpController::is_busy),
                    test_id: "doc-import-md",
                    accessibility_label: "Import Markdown file from disk",
                    nv_style: make_style("Import .md", busy_ctrl_2),
                    on_press: move |()| {
                        if let Some(ctrl) = import_ctrl.as_ref() {
                            let services = store.services();
                            let _ = ctrl.start_import_markdown(
                                FsOpOwner::DocsView,
                                &store,
                                Some(&import_host),
                                &services,
                            );
                        }
                    },
                ) {
                    "Import .md"
                }
            },
            view! {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    disabled: move || busy_ctrl_3.as_ref().is_some_and(FsOpController::is_busy),
                    test_id: "doc-save-md",
                    accessibility_label: "Save active document as Markdown file",
                    nv_style: make_style("Save .md", busy_ctrl_4),
                    on_press: move |()| {
                        if let Some(ctrl) = save_ctrl.as_ref() {
                            let services = store.services();
                            let _ = ctrl.start_save_markdown(
                                FsOpOwner::DocsView,
                                &store,
                                Some(&host),
                                &services,
                            );
                        }
                    },
                ) {
                    "Save .md"
                }
            },
        )
    }
}

/// New-block composer: the only docs part subscribed to `doc_drafts` (besides the open editor).
#[component]
fn DocComposer() -> impl View {
    let store = use_studio();

    view! {
        Card(
            variant: CardVariant::Outlined,
            test_id: "docs-composer",
            padding: 8.0,
            gap: 5.0,
            nv_style: move || {
                let s = use_studio_style();
                s.card_surface(8, 5, s.t.surface.base, s.m.button_radius)
                    .flex_row()
                    .align_items(FlexAlign::Center)
            },
        ) {
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "doc-new-block-kind",
                nv_style: move || {
                    let s = use_studio_style();
                    s.compact_control(fixed_dims(54.0, 34.0), 2, s.m.button_radius, Some(false))
                },
                on_press: move |()| store.update(|st| st.cycle_doc_new_block_kind()),
            ) {
                Text(move || store.doc_drafts.with(|d| d.doc_new_block_kind.label()))
            }
            Node(style: TypedStyle::new().flex_1()) {
                Input(
                    test_id: "doc-new-block-input",
                    placeholder: "Add block text (Enter to append)...",
                    value: move || store.doc_drafts.with(|d| d.doc_new_block_draft.clone()),
                    accessibility_label: "New document block text",
                    on_change: move |txt: String| store.update(|st| st.set_doc_new_block_draft(txt)),
                    on_submit: move |_: String| {
                        store.update(|st| {
                            let _ = st.submit_new_doc_block_draft();
                        });
                    },
                )
            }
            Button(
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                test_id: "doc-new-block-submit",
                nv_style: move || {
                    let s = use_studio_style();
                    s.compact_control(fixed_dims(58.0, 34.0), 2, s.m.button_radius, None)
                },
                on_press: move |()| {
                    store.update(|st| {
                        let _ = st.submit_new_doc_block_draft();
                    });
                },
            ) {
                "+ Block"
            }
        }
    }
}
