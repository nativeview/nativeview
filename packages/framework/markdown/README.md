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
