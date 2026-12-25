//! Criterion benchmarks for `nativeview-mdx`: `compile_document`, `SearchIndex::encode`,
//! `SearchIndex::decode`, `SearchIndex::query`, and warm `SearchIndex::query_refs_into`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_mdx::{
        CompileOptions, Frontmatter, HighlightedCode, IncrementalHighlighter, SearchHitRef,
        SearchIndex, SearchQueryScratch, SiteSource, StreamOptions, StreamingMarkdownParser,
        compile_document, compile_site, each_highlight_token, highlight_code, highlight_code_into,
        parse_markdown_body, warm_highlighter,
    };

    const SAMPLE_MDX: &str = r#"---
title: CommandBuffer Architecture
description: Batched binary IR and zero-copy scene submission
order: 2
badge: v2
---

# CommandBuffer Architecture

Welcome to **{frontmatter.title}**. See [Routing](/guides/routing) and `NvSceneView`.

## Binary Scene Layout

| Backend | Latency | Notes |
| :--- | :---: | ---: |
| Skia | `0.4ms` | Direct canvas |
| Web | `0.5ms` | Batched DOM |

```rust title="src/frame.rs" highlight="1,3" showLineNumbers
pub fn submit_frame(buf: &[u8]) -> u32 {
    let len = buf.len() as u32;
    len
}
```

:::callout{kind="warning" title="ABI Invariant"}
Cross FFI boundaries via flat binary scenes only.
:::

<MetricCard label="Frame Budget" value={16} featured />
"#;

    fn build_bench_index() -> (std::sync::Arc<SearchIndex>, Vec<u8>) {
        let mut src = SiteSource::new();
        for i in 0..80 {
            src.insert(
                format!("guides/page-{i:03}.mdx"),
                format!(
                    "---\ntitle: Rendering Pipeline Module {i}\n---\n# Rendering Pipeline Module {i}\n\n## CommandBuffer Layout {i}\n\nUses `SurfaceOrchestrator`, `QuantumLayout`, and `NvSceneView` for batching frame {i}.\n"
                ),
            );
        }
        let site = compile_site(&src, &CompileOptions::default());
        let encoded = site.search_index.encode().expect("encode bench search index");
        (site.search_index, encoded)
    }

    fn bench_mdx(c: &mut Criterion) {
        let mut g = c.benchmark_group("mdx");

        g.bench_function("compile_document_rich_mdx", |b| {
            b.iter(|| {
                let page = compile_document(
                    black_box("/guides/ir"),
                    black_box("guides/ir.mdx"),
                    black_box(SAMPLE_MDX),
                );
                black_box(page.blocks.len())
            });
        });

        let gfm_doc = r#"CommonMark &amp; GFM Document
============================

See [Reference][ref-a], [Collapsed][], www.nativeview.org/docs, and team@nativeview.org.
Supports ~strike~, ~~double~~, ***bold italic***, and entities (&mdash; &#x1F600;).

    // Indented code block
    let value = 42;

- [x] Nested list item
  - Sub-item with `inline | pipe`
    1. Ordered leaf
- [ ] Pending task

> Outer quote
> > Nested quote with [Reference][ref-a]

| Expr | Escaped | Align |
| :--- | :---: | ---: |
| `` a | `b` `` | foo \| bar | 1 |
| `x | y` | ok | 2 |

[ref-a]: https://nativeview.org/docs "NativeView Docs"
[collapsed]: https://nativeview.org/guide
"#;

        g.bench_function("compile_document_full_gfm_commonmark", |b| {
            b.iter(|| {
                let page = compile_document(
                    black_box("/gfm"),
                    black_box("gfm.md"),
                    black_box(gfm_doc),
                );
                black_box(page.blocks.len())
            });
        });

        let (index, encoded) = build_bench_index();

        g.bench_function("search_index_encode_80_pages", |b| {
            b.iter(|| {
                let bytes = black_box(&index).encode().expect("encode search index");
                black_box(bytes.len())
            });
        });

        g.bench_function("search_index_decode_80_pages", |b| {
            b.iter(|| {
                let decoded = SearchIndex::decode(black_box(&encoded)).expect("decode search index");
                black_box(decoded.docs.len())
            });
        });

        g.bench_function("search_index_query_alloc", |b| {
            b.iter(|| {
                let hits = black_box(&index).query(black_box("SurfaceOrchestrator layout"), 10);
                black_box(hits.len())
            });
        });

        let mut scratch = SearchQueryScratch::for_index(&index);
        let mut hits: Vec<SearchHitRef<'_>> = Vec::with_capacity(16);
        // Warm once before measuring steady-state zero-alloc path.
        index.query_refs_into("SurfaceOrchestrator layout", 10, &mut scratch, &mut hits);

        g.bench_function("search_index_query_refs_into_warm", |b| {
            b.iter(|| {
                black_box(&index).query_refs_into(
                    black_box("SurfaceOrchestrator layout"),
                    10,
                    &mut scratch,
                    &mut hits,
                );
                black_box(hits.len())
            });
        });

        warm_highlighter();
        let rust_sample = r#"#[inline]
pub fn submit_frame(buf: &[u8], flags: u32) -> Result<usize, &'static str> {
    // Batched zero-copy scene submission
    if buf.is_empty() {
        return Err("empty scene buffer");
    }
    let mut checksum: u64 = 0;
    for &byte in buf {
        checksum = checksum.wrapping_mul(31).wrapping_add(u64::from(byte));
    }
    println!("submitted {} bytes (flags={:#x}, ck={:#x})", buf.len(), flags, checksum);
    Ok(buf.len())
}
"#
        .repeat(16);

        g.bench_function("highlight_limn_streaming_rust_8kb", |b| {
            b.iter(|| {
                let mut count = 0usize;
                each_highlight_token(Some("rust"), black_box(&rust_sample), |tok| {
                    count += tok.text.len();
                    black_box(tok.kind);
                });
                black_box(count)
            });
        });

        g.bench_function("highlight_limn_lines_rust_8kb", |b| {
            b.iter(|| {
                let lines = highlight_code(Some("rust"), black_box(&rust_sample), &[1, 5, 10]);
                black_box(lines.len())
            });
        });

        let mut reusable_hl = HighlightedCode::new();
        highlight_code_into(Some("rust"), &rust_sample, &[1, 5, 10], &mut reusable_hl);
        g.bench_function("highlight_limn_flat_into_rust_8kb_warm", |b| {
            b.iter(|| {
                highlight_code_into(
                    Some("rust"),
                    black_box(&rust_sample),
                    &[1, 5, 10],
                    &mut reusable_hl,
                );
                black_box(reusable_hl.spans.len())
            });
        });

        let mut inc_hl = IncrementalHighlighter::new();
        let rust_chunks: Vec<usize> = (32..=rust_sample.len())
            .step_by(32)
            .chain(std::iter::once(rust_sample.len()))
            .collect();
        g.bench_function("highlight_limn_incremental_32b_chunks_rust_8kb", |b| {
            b.iter(|| {
                inc_hl.reset();
                for &end in &rust_chunks {
                    let out = inc_hl.highlight_streaming(
                        Some("rust"),
                        black_box(&rust_sample[..end]),
                        &[1, 5, 10],
                    );
                    black_box(out.lines.len());
                }
            });
        });

        let stream_doc = format!(
            "{}\n\n{}\n\n{}\n\n{}\n",
            "# Stream Section\n\nParagraph with **bold**, *italic*, and `code` tokens streaming live.\n\n```rust\npub fn add(a: u32, b: u32) -> u32 { a + b }\n```",
            "## Second Section\n\n- Task one with `inline` code\n- Task two with ~~strike~~\n",
            "## Third Section\n\n| Col A | Col B |\n| :--- | ---: |\n| 1 | 2 |\n| 3 | 4 |\n",
            "## Fourth Section\n\n> Quoted summary of incremental streaming performance.\n"
        )
        .repeat(6);
        let stream_chunks: Vec<&str> = stream_doc
            .as_bytes()
            .chunks(32)
            .map(|c| std::str::from_utf8(c).expect("ASCII benchmark doc"))
            .collect();

        g.bench_function("stream_llm_32b_chunks_incremental", |b| {
            let mut parser = StreamingMarkdownParser::with_options(StreamOptions {
                close_unclosed_inlines: true,
                highlight_streaming_code: false,
            });
            b.iter(|| {
                parser.reset();
                for &chunk in &stream_chunks {
                    let _ = parser.push_chunk(black_box(chunk));
                }
                let _ = parser.finish();
                black_box(parser.committed().len())
            });
        });

        g.bench_function("stream_llm_32b_chunks_full_reparse_baseline", |b| {
            let fm = Frontmatter::default();
            let mut acc = String::with_capacity(stream_doc.len());
            b.iter(|| {
                acc.clear();
                let mut total = 0usize;
                for &chunk in &stream_chunks {
                    acc.push_str(black_box(chunk));
                    let parsed = parse_markdown_body(&acc, 1, &fm, "");
                    total = parsed.blocks.len();
                }
                black_box(total)
            });
        });

        g.finish();
    }

    criterion_group!(benches, bench_mdx);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
