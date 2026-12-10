# `nativeview-markdown`

Standalone CommonMark, GFM, MDX, incremental streaming Markdown, and native Markdown editor components for Native View Engine.

Re-exported from `nativeview` as `nativeview::markdown` (behind the `markdown` feature).

## Components

- `MarkdownView`: parses and renders static or reactive CommonMark/GFM/MDX strings.
- `StreamingMarkdownView` + `StreamingMarkdownHandle`: incremental streaming renderer that updates only the active tail without rebuilding committed blocks.
- `MarkdownInput`: native `TextInput`-based Markdown editor with formatting toolbar, keyboard shortcuts, bounded undo/redo history, `@mention` completions, live span highlighting, and Write/Split/Preview modes.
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
- `MarkdownCallbacks::with_on_toggle_task(|index, checked| ...)` turns GFM task markers into focusable checkboxes (pointer, `Enter`, and `Space`). `index` counts task items in document order, including nested lists, blockquotes, and directives; `checked` is the new state. The view does not edit the source, so update it from the callback:

```rust
use nativeview_markdown::{MarkdownCallbacks, MarkdownView};

let callbacks = MarkdownCallbacks::new().with_on_toggle_task(|index, checked| {
    println!("task {index} -> {checked}");
});
let _view = MarkdownView::new("- [ ] write tests\n- [x] ship".to_owned())
    .callbacks(Some(callbacks))
    .selectable(true);
```
