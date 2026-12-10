//! Criterion micro-benchmarks for `nativeview-markdown`: live editor span highlighting,
//! formatting operations, `@mention` detection, syntax/callout tone lookups, and slot recipe
//! resolution.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_markdown::{
        active_mention_query, apply_markdown_format, callout_tone, highlight_markdown_spans,
        syntax_color, CalloutRecipe, CalloutRecipeProps, CodeBlockRecipe, CodeBlockRecipeProps,
        MarkdownFormatAction, MarkdownInputMode, MarkdownInputRecipe, MarkdownInputRecipeProps,
        MarkdownProseRecipe, MarkdownProseRecipeProps, MarkdownSelection,
    };
    use nativeview_mdx::{CalloutKind, MdxTokenKind};
    use nativeview_style::SlotRecipe;
    use nativeview_ui::Theme;

    const SAMPLE_DOC: &str = concat!(
        "# NativeView Markdown Benchmark\n\n",
        "> Blockquote with **bold**, *italic*, ~~strike~~, `inline_code`, [docs](https://nativeview.org), and @alice.\n\n",
        "- [x] First task item\n",
        "- [ ] Second task item with **emphasis**\n",
        "1. Ordered step one\n",
        "2. Ordered step two\n\n",
        "```rust\n",
        "pub fn greet(name: &str) -> String {\n",
        "    format!(\"hello {name}\")\n",
        "}\n",
        "```\n",
    );

    fn bench_markdown_hot_paths(c: &mut Criterion) {
        c.bench_function("markdown_highlight_spans", |b| {
            b.iter(|| {
                let spans = highlight_markdown_spans(black_box(SAMPLE_DOC), black_box(&Theme::DARK));
                black_box(spans.len())
            });
        });

        c.bench_function("markdown_format_and_mention_ops", |b| {
            b.iter(|| {
                let (formatted, sel) = apply_markdown_format(
                    black_box("Hello world from NativeView"),
                    MarkdownSelection::new(6, 11),
                    MarkdownFormatAction::Bold,
                );
                let mention = active_mention_query(black_box("Ping @ali"), 9);
                black_box((formatted.len(), sel.end, mention.map(|(i, q)| (i, q.len()))))
            });
        });

        c.bench_function("markdown_recipes_and_tones", |b| {
            let kinds = [
                CalloutKind::Tip,
                CalloutKind::Info,
                CalloutKind::Warning,
                CalloutKind::Danger,
                CalloutKind::Note,
            ];
            let tokens = [
                MdxTokenKind::Plain,
                MdxTokenKind::Keyword,
                MdxTokenKind::TypeName,
                MdxTokenKind::StringLit,
                MdxTokenKind::Function,
                MdxTokenKind::Macro,
            ];
            b.iter(|| {
                let prose = MarkdownProseRecipe.resolve_slots(&MarkdownProseRecipeProps::default());
                let code = CodeBlockRecipe.resolve_slots(&CodeBlockRecipeProps::default());
                let input = MarkdownInputRecipe.resolve_slots(&MarkdownInputRecipeProps {
                    mode: MarkdownInputMode::Split,
                });
                let mut acc = 0usize;
                for &k in &kinds {
                    let callout = CalloutRecipe.resolve_slots(&CalloutRecipeProps { kind: k });
                    let tone = callout_tone(&Theme::DARK, k);
                    acc = acc.wrapping_add(tone.label.len() + usize::from(callout.root.is_empty()));
                }
                for &tk in &tokens {
                    let col = syntax_color(&Theme::DARK.syntax, tk);
                    acc = acc.wrapping_add(usize::from(col.r));
                }
                black_box((acc, prose.root.is_empty(), code.root.is_empty(), input.root.is_empty()))
            });
        });
    }

    criterion_group!(benches, bench_markdown_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
