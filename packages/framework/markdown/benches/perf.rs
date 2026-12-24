//! Criterion micro-benchmarks for `nativeview-markdown`: live editor span highlighting (1 KB /
//! 10 KB), active-format detection on caret moves (short line / 10 KB document / adversarial
//! unclosed-delimiter lines), formatting
//! operations, `@mention` detection, syntax/callout tone lookups, and slot recipe resolution.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_markdown::{
        CalloutRecipe, CalloutRecipeProps, CodeBlockRecipe, CodeBlockRecipeProps,
        MarkdownFormatAction, MarkdownInputMode, MarkdownInputRecipe, MarkdownInputRecipeProps,
        MarkdownProseRecipe, MarkdownProseRecipeProps, TextSelection, active_markdown_formats,
        apply_markdown_format, callout_tone, highlight_markdown_spans,
        syntax_color,
    };
    use nativeview_mdx::{CalloutKind, MdxTokenKind};
    use nativeview_style::SlotRecipe;
    use nativeview_ui::Theme;
    use nativeview_ui::text_editing::active_mention_query;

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

    /// `SAMPLE_DOC` repeated to at least `bytes` bytes.
    fn doc(bytes: usize) -> String {
        let mut out = String::with_capacity(bytes + SAMPLE_DOC.len());
        while out.len() < bytes {
            out.push_str(SAMPLE_DOC);
        }
        out
    }

    fn bench_markdown_hot_paths(c: &mut Criterion) {
        let doc_1k = doc(1_024);
        let doc_10k = doc(10 * 1_024);
        for (name, text) in [
            ("markdown_highlight_spans_1kb", &doc_1k),
            ("markdown_highlight_spans_10kb", &doc_10k),
        ] {
            c.bench_function(name, |b| {
                b.iter(|| black_box(highlight_markdown_spans(black_box(text), &Theme::DARK)).len());
            });
        }

        let line = "Some **bold *and italic* text** with `code` and [a link](https://nv.org)";
        let short_caret = TextSelection::collapsed(line.find("italic").unwrap_or(0) as u32);
        c.bench_function("markdown_active_formats_short_line", |b| {
            b.iter(|| black_box(active_markdown_formats(black_box(line), short_caret)));
        });
        // Caret near the end of a 10 KB document: worst case for the fenced-code scan.
        let end = doc_10k.len() - SAMPLE_DOC.len() + SAMPLE_DOC.find("emphasis").unwrap_or(0);
        let doc_caret = TextSelection::collapsed(end as u32);
        c.bench_function("markdown_active_formats_10kb_doc", |b| {
            b.iter(|| black_box(active_markdown_formats(black_box(&doc_10k), doc_caret)));
        });

        // Unclosed links / code spans / emphasis: must stay linear in the line length.
        for (name, line) in [
            (
                "markdown_active_formats_unclosed_links_8kb",
                "[a](".repeat(2_000),
            ),
            (
                "markdown_active_formats_unclosed_ticks_8kb",
                format!("* {}", "` ".repeat(4_000)),
            ),
            (
                "markdown_active_formats_unclosed_emphasis_8kb",
                format!("**{}", "*a _b ~c [d `".repeat(600)),
            ),
        ] {
            let caret = TextSelection::collapsed(line.len() as u32);
            c.bench_function(name, |b| {
                b.iter(|| black_box(active_markdown_formats(black_box(&line), caret)));
            });
        }

        c.bench_function("markdown_format_and_mention_ops", |b| {
            b.iter(|| {
                let edit = apply_markdown_format(
                    black_box("Hello world from NativeView"),
                    TextSelection::new(6, 11),
                    MarkdownFormatAction::Bold,
                );
                let mention = active_mention_query(black_box("Ping @ali"), 9);
                black_box((
                    edit.text.len(),
                    edit.selection,
                    mention.map(|(i, q)| (i, q.len())),
                ))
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
                    option_active: false,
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
                black_box((
                    acc,
                    prose.root.is_empty(),
                    code.root.is_empty(),
                    input.root.is_empty(),
                ))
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
