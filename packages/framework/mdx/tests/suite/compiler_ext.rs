//! Extended search index, codegen, fuzzing, and markdown rendering tests split from
//! `compiler.rs` to stay under the 650-line file ceiling.

use std::time::Instant;

use nativeview_mdx::{
    CompileOptions, SEARCH_INDEX_MAGIC, SEARCH_INDEX_VERSION, SearchIndex, SearchIndexError,
    SiteCodegenOptions, SiteSource, compile_document, compile_site, generate_rust_module,
};

#[test]
fn search_index_roundtrip_ranking_trigrams_speed_and_fuzzing() {
    let mut src = SiteSource::new();
    src.insert(
        "title-hit.mdx",
        "---\ntitle: QuantumLayout Engine\n---\nGeneral overview of layout.\n",
    );
    src.insert(
        "heading-hit.mdx",
        "---\ntitle: Architecture\n---\n## QuantumLayout Pipeline\nDetails here.\n",
    );
    src.insert(
        "code-hit.mdx",
        "---\ntitle: Low Level API\n---\nUse `QuantumLayout` directly in Rust.\n",
    );
    src.insert(
        "body-hit.mdx",
        "---\ntitle: Notes\n---\nMentions quantumlayout in plain body prose.\n",
    );

    let site = compile_site(&src, &CompileOptions::default());
    let encoded = site.search_index.encode().expect("encode search index");
    let magic_len = SEARCH_INDEX_MAGIC.len();
    assert_eq!(&encoded[..magic_len], SEARCH_INDEX_MAGIC);
    assert_eq!(
        u16::from_le_bytes([encoded[magic_len], encoded[magic_len + 1]]),
        SEARCH_INDEX_VERSION
    );

    let decoded = SearchIndex::decode(&encoded).expect("valid search index decode");
    assert_eq!(decoded, *site.search_index);

    // Ranking accuracy: title (4.0) > heading (2.5) > code (2.0) > body (1.0).
    let t0 = Instant::now();
    let hits = decoded.query("QuantumLayout", 10);
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_millis() < 50,
        "query took unexpectedly long: {elapsed:?}"
    );
    let routes: Vec<&str> = hits.iter().map(|h| h.route.as_str()).collect();
    assert_eq!(routes[0], "/title-hit");
    assert_eq!(routes[1], "/heading-hit");
    assert_eq!(routes[2], "/code-hit");
    assert_eq!(routes[3], "/body-hit");
    assert!(hits[0].score > hits[1].score);
    assert!(hits[1].score > hits[2].score);
    assert!(hits[2].score > hits[3].score);

    // Prefix & trigram substring matching (`uantum` is middle of `quantumlayout`).
    assert!(!decoded.query("quant", 5).is_empty());
    assert!(!decoded.query("uantum", 5).is_empty());

    // Non-zero reserved header bytes must be strictly rejected.
    let mut bad_reserved = encoded.clone();
    bad_reserved[magic_len + 2] = 0x55;
    let payload_len = bad_reserved.len() - 8;
    let new_ck = nativeview_hash::xxh64(&bad_reserved[..payload_len], 0);
    bad_reserved[payload_len..].copy_from_slice(&new_ck.to_le_bytes());
    assert!(matches!(
        SearchIndex::decode(&bad_reserved),
        Err(nativeview_mdx::SearchIndexError::NonZeroReserved(0x55))
    ));

    // Adversarial decoding: every truncation length must return Err without panicking.
    for cut in 0..encoded.len() {
        assert!(
            SearchIndex::decode(&encoded[..cut]).is_err(),
            "truncation at {cut} unexpectedly succeeded"
        );
    }

    // Bit-flipped payload -> ChecksumMismatch.
    let mut flipped = encoded.clone();
    flipped[magic_len + 8] ^= 0x01;
    assert!(matches!(
        SearchIndex::decode(&flipped),
        Err(SearchIndexError::ChecksumMismatch { .. })
    ));

    // Forged huge `doc_count = u32::MAX` with valid recomputed XXH64 checksum -> UnexpectedEof (no OOM!).
    let mut forged = Vec::new();
    forged.extend_from_slice(SEARCH_INDEX_MAGIC);
    forged.extend_from_slice(&SEARCH_INDEX_VERSION.to_le_bytes());
    forged.extend_from_slice(&0u16.to_le_bytes());
    forged.extend_from_slice(&u32::MAX.to_le_bytes()); // doc_count
    forged.extend_from_slice(&0u32.to_le_bytes()); // token_count
    let ck = nativeview_hash::xxh64(&forged, 0);
    forged.extend_from_slice(&ck.to_le_bytes());
    assert_eq!(
        SearchIndex::decode(&forged),
        Err(SearchIndexError::UnexpectedEof)
    );
}

#[test]
fn rust_codegen_is_deterministic_and_embeds_live_blocks_and_search() {
    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Home\n---\n# Welcome\n\n```rust live\nview! { Text(\"hi\") }\n```\n",
    );
    let site = compile_site(&src, &CompileOptions::default());
    let a = generate_rust_module(&site, &SiteCodegenOptions::default()).unwrap();
    let b = generate_rust_module(&site, &SiteCodegenOptions::default()).unwrap();
    assert_eq!(a, b);
    assert!(!a.contains("clippy::all"));
    assert!(!a.contains("allow(dead_code"));
    assert!(a.contains("pub const PAGES:"));
    assert!(a.contains("pub const LIVE_BLOCKS:"));
    assert!(a.contains("pub const SEARCH_INDEX_BYTES:"));
    assert!(a.contains("pub fn find_page("));
}

#[test]
fn adversarial_parser_fuzzing_never_panics() {
    let deep_lists: String = (0..120).map(|i| format!("{}- item {i}\n", "  ".repeat(i))).collect();
    let deep_quotes: String = (0..120).map(|i| format!("{} hi\n", "> ".repeat(i + 1))).collect();
    let deep_tags: String = (0..90).map(|_| "<Box>\n").collect::<String>() + "leaf\n";
    let deep_inline = "**__~~".repeat(80) + "text" + &"~~__**".repeat(80);
    let unclosed_everything = "---\ntitle: \"unterminated\n```rust\nfn x(\n:::tabs\n::tab{label=\"unclosed\n<Broken prop={{{{{{ a=\"\\";
    let tricky_utf8 = "# 🚀 日本語 — **éàü**\n\n`\\xFF\\u{` [bad]((((()))) ![img](a \"b\\) <Tag x=\"\\n\\t\\\"\" />\n:::callout{kind=\"\"}\n| a | b |\n| --- | --- |\n| \\| | `|` |\n";

    let inputs = [
        "",
        "---",
        "---\n---",
        &deep_lists,
        &deep_quotes,
        &deep_tags,
        &deep_inline,
        unclosed_everything,
        tricky_utf8,
    ];

    for (idx, sample) in inputs.iter().enumerate() {
        let page = compile_document(&format!("/fuzz/{idx}"), &format!("fuzz/{idx}.mdx"), sample);
        let idx_bin = SearchIndex::build(&[page]).encode().unwrap();
        let decoded = SearchIndex::decode(&idx_bin).expect("fuzz search roundtrip");
        let _ = decoded.query("item", 5);
    }
}

struct PlainLinks;

impl nativeview_mdx::to_markdown::RenderContext for PlainLinks {
    fn link(&self, url: &str) -> String {
        url.to_owned()
    }
    fn asset(&self, url: &str) -> String {
        url.to_owned()
    }
    fn demo(&self, id: &str, _title: Option<&str>, _code: Option<&str>) -> String {
        format!("demo:{id}")
    }
    fn bento(&self, _id: &str) -> String {
        String::new()
    }
}

#[test]
fn render_page_writes_title_url_description_and_body_without_the_duplicate_h1() {
    use nativeview_mdx::to_markdown::render_page;
    let src = "---\ntitle: Routing\ndescription: Typed routes.\n---\n\n# Routing\n\nUse `Routable`.\n\n```rust\nlet r = 1;\n```\n";
    let page = nativeview_mdx::compile_document("/routing", "routing.mdx", src);
    assert_eq!(
        render_page(&page, None, &PlainLinks),
        "# Routing\n\n> Typed routes.\n\nUse `Routable`.\n\n```rust\nlet r = 1;\n```\n"
    );
    assert!(render_page(&page, Some("https://x.org/routing/"), &PlainLinks)
        .starts_with("# Routing\n\nURL: https://x.org/routing/\n\n> Typed routes.\n\nUse"));

    let empty = nativeview_mdx::compile_document("/e", "e.md", "---\ntitle: Vec<T>\n---\n");
    assert_eq!(render_page(&empty, None, &PlainLinks), "# Vec\\<T>\n", "title text is escaped");
}
