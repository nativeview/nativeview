# `nativeview-markdown`

Standalone CommonMark, GFM, MDX, incremental streaming Markdown, and native Markdown editor components for Native View Engine.

Re-exported from `nativeview` as `nativeview::markdown` (behind the `markdown` feature).

## Components

- `MarkdownView`: parses and renders static or reactive CommonMark/GFM/MDX strings.
- `StreamingMarkdownView` + `StreamingMarkdownHandle`: incremental streaming renderer that updates only the active tail without rebuilding committed blocks.
- `MarkdownInput`: native `TextInput`-based Markdown editor with Write/Split/Preview modes, live span highlighting, and a formatting toolbar whose buttons report the formats active at the caret (`aria-pressed`). Works uncontrolled (`initial_value`) or controlled (`value` + `on_change`). See [Editor](#editor).
- `BlocksView`, `InlinesView`, `CodeBlockView`, `HighlightedCodeView`, `MathBlockView`, `InlineMathView`, `DirectiveBlockView`, `CalloutView`, `TabsDirectiveView`, `StepsView`, `CardsGridView`, `ComponentBlockView`, `InlineComponentView`: composable AST renderers.
- `MarkdownThemeProvider` + `MarkdownRecipeTheme`: compile-time `recipe!` slot styling (`MarkdownProseRecipe`, `CodeBlockRecipe`, `CalloutRecipe`, `MarkdownInputRecipe`).
- `MarkdownHostContext` (`provide_markdown_host_context`): optional ambient extension seam for host shells (link resolution, scroll-spy layout reporting, themed image resolution, API inline-code popovers, clipboard state, tab persistence, and live demo blocks).

## Features

- `highlight-core` *(default)*: enables `nativeview-mdx/highlight-core`.
- `highlight-full`: enables `nativeview-mdx/highlight-full` for additional languages.
- `math`: enables opt-in LaTeX math rendering via `nativeview-math`.

## Quick Start

```rust
use nativeview_markdown::{MarkdownCallbacks, MarkdownView};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{View, component};

#[component]
fn Article() -> impl View {
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let callbacks = MarkdownCallbacks::new().with_on_link(|href| {
        let _ = href;
    });
    ThemeProvider::new().theme(theme).children(
        MarkdownView::new("# Hello\n\nRendered with **nativeview-markdown**.".to_owned())
            .callbacks(Some(callbacks)),
    )
}
```

## Inline Text, Selection, and Task Lists

- Text, emphasis, strong, strikethrough, inline code, links, autolinks, and hard breaks in a paragraph, heading, list item, blockquote, or table cell render as one native paragraph: links are inline runs that wrap with the surrounding text and receive press and context-menu events. Images, inline MDX components, rendered math (`math` feature), and host inline-code overrides split the paragraph into text segments placed around them.
- `selectable` (default `true`) on `MarkdownView` and `StreamingMarkdownView` controls whether prose and code can be selected and copied. Code line numbers, the code-block header (language badge, Copy button), list markers, and heading `#` anchors are never selectable.
- Long code lines do not wrap; the code body scrolls horizontally.
- Lists render as engine lists (`<ul>` / `<ol start>` on the web, list positions for screen readers): ordered lists keep their start number and number their items with engine markers (`list-decimal`, bullets `list-disc`) in the theme's accent color; nested lists count on their own. Task items show a checkbox instead of a marker; without `on_toggle_task` it is read-only (disabled) and still reports its checked state.
- `MarkdownCallbacks::with_on_toggle_task(|index, checked| ...)` makes task checkboxes interactive (pointer and `Space`, like a native checkbox). `index` counts task items in document order, including nested lists, blockquotes, and directives; `checked` is the new state. The view does not edit the source, so update it from the callback:

```rust
use nativeview_markdown::{MarkdownCallbacks, MarkdownView};

let callbacks = MarkdownCallbacks::new().with_on_toggle_task(|index, checked| {
    println!("task {index} -> {checked}");
});
let _view = MarkdownView::new("- [ ] write tests\n- [x] ship".to_owned())
    .callbacks(Some(callbacks))
    .selectable(true);
```

## Editor

```rust
use std::rc::Rc;

use nativeview_markdown::{MarkdownInput, MarkdownInputMode};
use nativeview_reactive::LocalSignal;
use nativeview_view::{View, component};

#[component]
fn Composer() -> impl View {
    let draft = LocalSignal::new(String::from("- [ ] first item"));
    MarkdownInput::new()
        .value(move || Some(draft.get()))
        .on_change(move |text: String| draft.set(text))
        .on_submit(move |text: String| {
            let _ = text; // Cmd/Ctrl+Enter
        })
        .initial_mode(MarkdownInputMode::Split)
        .show_stats(true)
        .mention_provider(Some(Rc::new(|query: &str| {
            ["alice", "bob"]
                .into_iter()
                .filter(|name| name.starts_with(query))
                .map(str::to_owned)
                .collect()
        })))
}
```

Editing behavior:

- Formatting acts on the host-reported selection and restores the resulting selection on the host (a backward selection stays backward). Bold, italic, strikethrough, inline code, and links toggle off when the caret or selection is inside an existing span; nested emphasis such as `**a *b* c**` follows the CommonMark delimiter rules, and images (`![alt](url)`) are not treated as links. Heading, quote, and list buttons also insert their prefix on an empty line.
- `Enter` on a list, task, or blockquote line continues it (ordered numbers increment, task boxes reset); `Enter` on an empty item removes the marker. Inside fenced code, `Enter` keeps the line's indentation. `Tab` indents the selected lines by two spaces; `Shift+Tab` outdents. The `Enter` rules, and `Tab` from keyboards that send no key event, run on the text change the host reports, so they also apply to soft keyboards and IMEs.
- Shortcuts (`Cmd` on Apple platforms, `Ctrl` elsewhere): `B` bold, `I` italic, `E` inline code, `K` link, `Shift+X` strikethrough, `Shift+C` code block, `Z` undo, `Shift+Z` / `Y` redo, `Enter` submit (`markdown_shortcut_modifier()`; on the Web either modifier works). Shortcuts are ignored during IME composition and for `Alt`/`AltGr` chords.
- With a `mention_provider`, typing `@query` opens a suggestion list (`role="listbox"`); `ArrowUp` / `ArrowDown` move the active option, `Enter` or `Tab` inserts it, `Escape` closes the list until the query text changes. The editor has `role="combobox"` with `aria-expanded`, and `aria-controls` / `aria-activedescendant` while the list is open.
- Typing coalesces into one undo step per word; every command is its own step. In controlled mode an edit the parent rejects leaves no undo step, and a value the parent rewrites is recorded once, as rewritten.
- In Split and Preview modes, task checkboxes in the preview edit the source (`toggle_task_checkbox`) as an undoable step, then call `callbacks.on_toggle_task` if set.

The same operations are available as functions on UTF-8 byte offsets (`TextSelection`): `apply_markdown_format`, `apply_smart_enter`, `apply_indent`, `active_markdown_formats`, `apply_mention_completion`, and `toggle_task_checkbox` (task items are found with the same parser as `MarkdownView`, so indices match the rendered checkboxes, including ordered items, tab-separated markers, and task-like lines in code blocks, which are not counted).
