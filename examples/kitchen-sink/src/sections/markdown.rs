//! Section 8: Markdown & Rich Text — `nativeview-markdown` on native views: a GFM document
//! (table, fenced code, interactive task list, links, blockquote) rendered by `MarkdownView` under
//! a swappable `MarkdownThemeProvider` recipe theme, and a `MarkdownInput` editor in split mode with
//! the formatting toolbar, `@mention` completion, word / character stats, and `Cmd/Ctrl+Enter` submit.

use std::rc::Rc;

use nativeview_interop::traits::{use_trait, ContainerSize};
use nativeview_markdown::{
    toggle_task_checkbox, MarkdownCallbacks, MarkdownInput, MarkdownInputMode,
    MarkdownRecipeTheme, MarkdownThemeProvider, MarkdownView,
};
use nativeview_ui::text_editing::MentionProvider;
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_ui::{
    use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::{DemoStage, SectionHeader};
use crate::shell::AppHandle;
use crate::state::GallerySection;

const SAMPLE_DOC: &str = r#"## Editor shortcuts

`MarkdownInput` maps these chords on every host; **Cmd** on Apple platforms, **Ctrl** elsewhere.
The syntax is [CommonMark](https://commonmark.org) with [GFM](https://github.github.com/gfm/) tables and task lists.

| Shortcut | Action | Markdown |
| :------- | :----- | -------: |
| Cmd/Ctrl+B | Bold | `**text**` |
| Cmd/Ctrl+I | Italic | `*text*` |
| Cmd/Ctrl+E | Inline code | `` `code` `` |
| Cmd/Ctrl+K | Link | `[text](url)` |
| Cmd/Ctrl+Enter | Submit | - |

```rust title="editor.rs"
MarkdownInput::new()
    .initial_mode(MarkdownInputMode::Split)
    .show_stats(true)
    .on_submit(|text: String| println!("{text}"));
```

- [x] GFM tables with column alignment
- [x] Fenced code with a title and syntax highlighting
- [ ] Task lists continued by `Enter` in the editor

3. Ordered lists keep their `start` number
4. Nested lists count on their own:
   - bullets inside a numbered item
   - and back
5. Markers are numbered by the engine

> Blockquotes, code blocks, and inline code follow the active `MarkdownRecipeTheme`."#;

const SAMPLE_DRAFT: &str = "### Standup notes\n\nShipped the **table** renderer; @ada reviews the `code` fences.\n\n- [x] Toolbar formatting\n- [ ] Mention completion\n";

const TEAM: [&str; 6] = ["ada", "alan", "barbara", "edsger", "grace", "linus"];

/// Recipe theme layered over the defaults: larger radii, accent-tinted blockquotes, and a
/// rounded editor shell.
fn soft_theme() -> MarkdownRecipeTheme {
    fn merge(slot: &mut StyleSpec, extra: StyleSpec) {
        *slot = core::mem::take(slot).merge(extra);
    }
    MarkdownRecipeTheme::new()
        .extend_prose(|_, s| {
            merge(&mut s.blockquote, tw!("rounded-2xl bg-accent"));
            merge(&mut s.inline_code, tw!("rounded-md"));
        })
        .extend_code_block(|_, s| merge(&mut s.root, tw!("rounded-2xl")))
        .extend_input(|_, s| merge(&mut s.root, tw!("rounded-2xl")))
}

fn team_mentions() -> MentionProvider {
    Rc::new(|query: &str| {
        let query = query.to_lowercase();
        TEAM.iter()
            .filter(|handle| handle.starts_with(&query))
            .map(|handle| (*handle).to_owned())
            .collect()
    })
}

#[component]
pub fn MarkdownSection(handle: AppHandle) -> impl View {
    let toast = use_toast();
    let soft = LocalSignal::new(false);
    let submitted: LocalSignal<Option<usize>> = LocalSignal::new(None);
    let callback_status = LocalSignal::new(
        "Click a link, copy a code block, or toggle a task checkbox above.".to_owned(),
    );
    let pseudo = move || handle.read_state().pseudo_locale;
    let source = LocalSignal::new(SAMPLE_DOC.to_owned());

    let doc_callbacks = MarkdownCallbacks::new()
        .with_on_toggle_task(move |index, checked| {
            let next = source.with_untracked(|text| toggle_task_checkbox(text, index, checked));
            if let Some(next) = next {
                source.set(next);
            }
            callback_status.set(format!(
                "Task #{} marked {}",
                index + 1,
                if checked { "done" } else { "open" }
            ));
        })
        .with_on_link(move |url: &str| {
            let msg = format!("Link activated: {url}");
            callback_status.set(msg);
            toast.push(
                ToastOptions::new("Markdown Link")
                    .with_description(url.to_owned())
                    .with_variant(ToastVariant::Info),
            );
        })
        .with_on_copy_code(move |code: &str| {
            let lines = code.lines().count();
            let chars = code.len();
            let msg = format!("Copied code fence ({lines} lines, {chars} chars)");
            callback_status.set(msg.clone());
            toast.push(
                ToastOptions::new("Code Copied")
                    .with_description(msg)
                    .with_variant(ToastVariant::Success),
            );
        });

    let editor_callbacks = MarkdownCallbacks::new()
        .with_on_link(move |url: &str| {
            let msg = format!("Preview link activated: {url}");
            callback_status.set(msg);
            toast.push(
                ToastOptions::new("Preview Link")
                    .with_description(url.to_owned())
                    .with_variant(ToastVariant::Info),
            );
        })
        .with_on_copy_code(move |code: &str| {
            let msg = format!("Copied preview code ({} chars)", code.len());
            callback_status.set(msg.clone());
            toast.push(
                ToastOptions::new("Code Copied")
                    .with_description(msg)
                    .with_variant(ToastVariant::Success),
            );
        });

    let cs = untrack(use_trait::<ContainerSize>);
    let initial_mode = if cs.width > 0.0 && cs.width < 640.0 {
        MarkdownInputMode::Write
    } else {
        MarkdownInputMode::Split
    };
    let mode_badge = if initial_mode == MarkdownInputMode::Write {
        "Write (Mobile)"
    } else {
        "Split"
    };

    let document = MarkdownView::new(move || source.get())
        .callbacks(Some(doc_callbacks))
        .scope_prefix("ks-md".to_owned())
        .test_id(Some("ks-md-view".to_owned()));
    let editor = MarkdownInput::new()
        .initial_value(SAMPLE_DRAFT.to_owned())
        .initial_mode(initial_mode)
        .show_stats(true)
        .callbacks(Some(editor_callbacks))
        .mention_provider(Some(team_mentions()))
        .id_prefix("ks-md-input".to_owned())
        .on_submit(move |text: String| {
            submitted.set(Some(text.split_whitespace().count()));
        });

    view! {
        Node(
            test_id: "section-markdown",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Markdown & Rich Text", pseudo()),
                subtitle: move || copy(
                    "CommonMark + GFM rendered to native views by nativeview-markdown, themed with recipe! slots, and edited with MarkdownInput on the host's native text input.",
                    pseudo(),
                ),
                tag: format!("{} Markdown Demos", GallerySection::Markdown.badge_count()),
            )

            MarkdownThemeProvider(theme: move || if soft.get() { soft_theme() } else { MarkdownRecipeTheme::new() }) {
                Node(class: "w-full flex-col gap-4") {
                    DemoStage(
                        test_id: "ks-md-view-card",
                        title: move || Some(copy("MarkdownView", pseudo())),
                    ) {
                        Node(class: "flex-row flex-wrap items-center justify-between gap-2") {
                            Node(class: "flex-row flex-wrap items-center gap-1.5") {
                                for (id, label, is_soft) in [("default", "Default recipe", false), ("soft", "Soft recipe", true)] {
                                    Button(
                                        test_id: format!("ks-md-theme-{id}"),
                                        variant: move || {
                                            if soft.get() == is_soft {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Outline
                                            }
                                        },
                                        size: ButtonSize::Sm,
                                        on_press: move |()| soft.set(is_soft),
                                    ) {
                                        Text(label)
                                    }
                                }
                            }
                            Badge(label: "GFM", variant: BadgeVariant::Neutral)
                        }
                        {document}
                        Text(
                            move || callback_status.get(),
                            test_id: "ks-md-callback-status",
                            class: "text-xs text-muted-foreground",
                        )
                    }

                    DemoStage(
                        test_id: "ks-md-input-card",
                        title: move || Some(copy("MarkdownInput", pseudo())),
                    ) {
                        Node(class: "flex-row flex-wrap items-center justify-between gap-2") {
                            Text(
                                move || copy(
                                    "Type @ for team mentions; Enter continues lists and task items; Cmd/Ctrl+Enter submits.",
                                    pseudo(),
                                ),
                                class: "text-sm text-muted-foreground",
                            )
                            Badge(label: mode_badge, variant: BadgeVariant::Neutral)
                        }
                        Node(class: "w-full") {
                            {editor}
                        }
                        Text(
                            move || match submitted.get() {
                                Some(words) => format!("Submitted {words} words"),
                                None => "Not submitted yet".to_owned(),
                            },
                            test_id: "ks-md-submitted",
                            class: "text-xs text-muted-foreground",
                        )
                    }
                }
            }
        }
    }
}
