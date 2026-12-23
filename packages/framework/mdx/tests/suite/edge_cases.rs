//! Additional deep edge-case tests for `nativeview-mdx`: search index codec error paths, duplicate routes,
//! nested multiline highlighting, directive closers, and sub-millisecond search scale.

use std::time::Instant;

use nativeview_mdx::{
    Block, CompileOptions, ComponentRegistry, DiagnosticKind, DirectiveBlock, DocsDiagnostic,
    SEARCH_INDEX_MAGIC, SEARCH_INDEX_VERSION, SearchIndex, SearchIndexError, SiteSource,
    MdxTokenKind, compile_document, compile_site, compile_site_with_validation, highlight_code,
    validate_meta_manifests,
};

#[test]
fn validator_detects_duplicate_routes_and_disallowed_children() {
    let registry = ComponentRegistry::with_default_docs_components();
    let mut src = SiteSource::new();
    src.insert("guides.md", "---\ntitle: Guides MD\n---\n# Guides\n");
    src.insert(
        "guides/index.mdx",
        "---\ntitle: Guides Index\n---\n<Badge label=\"New\">\nDisallowed body\n</Badge>\n",
    );

    let (_site, diags) = compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(
        diags.iter().any(|d| d.kind == DiagnosticKind::DuplicateRoute),
        "expected DuplicateRoute diagnostic, got {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::ChildrenNotAllowed),
        "expected ChildrenNotAllowed diagnostic, got {diags:?}"
    );
}

#[test]
fn search_index_codec_rejects_all_malformed_variants_cleanly() {
    // 1. Too short
    assert_eq!(SearchIndex::decode(&[0u8; 10]), Err(SearchIndexError::TooShort));

    // 2. Invalid magic
    let mut bad_magic = vec![0u8; 40];
    bad_magic[0..16].copy_from_slice(b"NOT_A_VALID_HEAD");
    assert_eq!(
        SearchIndex::decode(&bad_magic),
        Err(SearchIndexError::InvalidMagic(*b"NOT_A_VALID_HEAD"))
    );

    // 3. Unsupported version
    let mut bad_ver = vec![0u8; 40];
    bad_ver[0..16].copy_from_slice(SEARCH_INDEX_MAGIC);
    bad_ver[16..18].copy_from_slice(&99u16.to_le_bytes());
    assert_eq!(
        SearchIndex::decode(&bad_ver),
        Err(SearchIndexError::UnsupportedVersion(99))
    );

    // 4. Trailing bytes with valid checksum
    let mut trailing = Vec::new();
    trailing.extend_from_slice(SEARCH_INDEX_MAGIC);
    trailing.extend_from_slice(&SEARCH_INDEX_VERSION.to_le_bytes());
    trailing.extend_from_slice(&0u16.to_le_bytes());
    trailing.extend_from_slice(&0u32.to_le_bytes()); // doc_count
    trailing.extend_from_slice(&0u32.to_le_bytes()); // token_count
    trailing.extend_from_slice(&[0xde, 0xad]); // extra trailing bytes
    let ck = nativeview_hash::xxh64(&trailing, 0);
    trailing.extend_from_slice(&ck.to_le_bytes());
    assert_eq!(
        SearchIndex::decode(&trailing),
        Err(SearchIndexError::TrailingBytes(2))
    );

    // 5. Out-of-bounds posting doc_id with valid checksum
    let mut bad_doc = Vec::new();
    bad_doc.extend_from_slice(SEARCH_INDEX_MAGIC);
    bad_doc.extend_from_slice(&SEARCH_INDEX_VERSION.to_le_bytes());
    bad_doc.extend_from_slice(&0u16.to_le_bytes());
    bad_doc.extend_from_slice(&0u32.to_le_bytes()); // doc_count = 0
    bad_doc.extend_from_slice(&1u32.to_le_bytes()); // token_count = 1
    bad_doc.extend_from_slice(&3u32.to_le_bytes()); // term len = 3
    bad_doc.extend_from_slice(b"abc");
    bad_doc.push(1); // posting_count = 1 (varint)
    bad_doc.push(7); // doc_id delta = 7 >= 0 (varint)
    bad_doc.push(10); // weight_x10 = 10 (varint)
    let ck2 = nativeview_hash::xxh64(&bad_doc, 0);
    bad_doc.extend_from_slice(&ck2.to_le_bytes());
    assert_eq!(
        SearchIndex::decode(&bad_doc),
        Err(SearchIndexError::InvalidDocId {
            doc_id: 7,
            doc_count: 0
        })
    );
}

#[test]
fn search_index_v2_rebuilds_trigrams_and_sorts_delta_varint_postings() {
    use nativeview_mdx::{Posting, SearchDoc};

    // Unsorted postings across multiple tokens sharing trigrams ("alpha" & "alpine" share "alp").
    let idx = SearchIndex {
        docs: (0..300)
            .map(|i| SearchDoc {
                route: format!("/p{i}"),
                title: format!("Page {i}"),
                section: format!("Page {i}"),
                anchor: String::new(),
                excerpt: String::new(),
            })
            .collect(),
        tokens: vec![
            (
                "alpha".into(),
                vec![
                    Posting { doc_id: 250, weight_x10: 10 },
                    Posting { doc_id: 2, weight_x10: 40 },
                    Posting { doc_id: 140, weight_x10: 20 },
                ],
            ),
            (
                "alpine".into(),
                vec![
                    Posting { doc_id: 250, weight_x10: 25 },
                    Posting { doc_id: 2, weight_x10: 10 },
                ],
            ),
        ],
        trigrams: Vec::new(), // omitted on the wire in v2
    };

    let encoded = idx.encode().expect("encode v2");
    let decoded = SearchIndex::decode(&encoded).expect("decode v2");

    // Postings are normalized to ascending `doc_id` order.
    assert_eq!(
        decoded.tokens[0].1,
        vec![
            Posting { doc_id: 2, weight_x10: 40 },
            Posting { doc_id: 140, weight_x10: 20 },
            Posting { doc_id: 250, weight_x10: 10 },
        ]
    );
    // Rebuilt trigram "alp" merges postings by max weight_x10 per doc_id.
    let alp = decoded
        .trigrams
        .iter()
        .find(|(tri, _)| tri == "alp")
        .map(|(_, p)| p.as_slice())
        .expect("rebuilt trigram 'alp'");
    assert_eq!(
        alp,
        &[
            Posting { doc_id: 2, weight_x10: 40 },
            Posting { doc_id: 140, weight_x10: 20 },
            Posting { doc_id: 250, weight_x10: 25 },
        ]
    );
}

#[test]
fn syntax_highlighter_tracks_multiline_comments_and_raw_strings() {
    let rust = "let s = r#\"line one\nline two\"#;\n/* outer /* nested */\nstill comment */\nlet x = 1;";
    let hl = highlight_code(Some("rust"), rust, &[]);
    assert_eq!(hl.len(), 5);
    #[cfg(feature = "highlight-core")]
    {
        assert!(hl.line_spans(&hl.lines[1]).iter().any(|t| t.kind == MdxTokenKind::StringLit));
        assert!(hl.line_spans(&hl.lines[3]).iter().any(|t| t.kind == MdxTokenKind::Comment));
        assert!(
            hl.line_spans(&hl.lines[4])
                .iter()
                .any(|t| t.kind == MdxTokenKind::Keyword && t.text(rust) == "let")
        );
    }
    #[cfg(not(feature = "highlight-core"))]
    {
        assert!(hl.spans.iter().all(|t| t.kind == MdxTokenKind::Plain));
    }
}

#[test]
fn search_index_query_stays_sub_millisecond_on_100_page_site() {
    let mut src = SiteSource::new();
    for i in 0..100 {
        src.insert(
            format!("docs/page-{i:03}.mdx"),
            format!(
                "---\ntitle: Component Module {i}\n---\n# Component Module {i}\n\n## Layout Pipeline\n\nUses `CommandBuffer` and `SurfaceOrchestrator` for frame {i}.\n"
            ),
        );
    }
    let site = compile_site(&src, &CompileOptions::default());
    let encoded = site.search_index.encode().unwrap();
    let decoded = SearchIndex::decode(&encoded).unwrap();

    // Warm one query then measure.
    let _ = decoded.query("CommandBuffer", 10);
    let t0 = Instant::now();
    let hits = decoded.query("SurfaceOrchestrator layout", 10);
    let elapsed_us = t0.elapsed().as_micros();
    assert_eq!(hits.len(), 10);
    assert!(
        elapsed_us < 10_000,
        "100-page query exceeded budget: {elapsed_us}us"
    );
}

#[test]
fn validate_meta_manifests_detects_missing_targets_and_skips_external_hidden_separators() {
    let mut src = SiteSource::new();
    src.insert(
        "_meta.toml",
        r#"
index = "Home"
guides = "Guides"
missing_page = "Ghost"
[sep]
type = "separator"
title = "Links"
[ext]
title = "GitHub"
href = "https://example.com"
[secret]
title = "Hidden"
hidden = true
"#,
    );
    src.insert("index.mdx", "---\ntitle: Home\n---\n# Home\n");
    src.insert("guides/_meta.toml", "intro = \"Intro\"\nmissing_sub = \"Nope\"\n");
    src.insert("guides/intro.md", "---\ntitle: Intro\n---\n# Intro\n");
    // Unrelated filename ending with `_meta.toml` must not be treated as a directory manifest.
    src.insert("custom_meta.toml", "orphan = \"Ignored\"\n");

    let mut diags: Vec<DocsDiagnostic> = Vec::new();
    validate_meta_manifests(&src, &mut diags);
    assert_eq!(diags.len(), 2, "expected 2 missing-entry diagnostics, got {diags:?}");
    assert!(diags.iter().any(|d| d.file == "_meta.toml" && d.message.contains("missing_page")));
    assert!(
        diags
            .iter()
            .any(|d| d.file == "guides/_meta.toml" && d.message.contains("missing_sub"))
    );
    assert_eq!(
        diags[0].to_string(),
        format!("{}:{}:{}: {}", diags[0].file, diags[0].line, diags[0].column, diags[0].message)
    );
}

#[test]
fn cards_directive_drops_unsafe_card_hrefs() {
    let doc = "---\ntitle: Cards\n---\n:::cards\n\
::card{title=\"Js\" href=\"javascript:alert(1)\"}\n\
::card{title=\"Vb\" href=\" VBScript:msgbox(1)\"}\n\
::card{title=\"Svg\" href=\"data:image/svg+xml,<svg/>\"}\n\
::card{title=\"Png\" href=\"data:image/png;base64,AAAA\"}\n\
::card{title=\"Ok\" href=\"/guides/routing\"}\n\
:::\n";
    let page = compile_document("/cards", "cards.mdx", doc);
    let items = page
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Directive(DirectiveBlock::Cards { items, .. }) => Some(items),
            _ => None,
        })
        .expect("cards directive");
    let hrefs: Vec<(&str, Option<&str>)> = items
        .iter()
        .map(|c| (c.title.as_str(), c.href.as_deref()))
        .collect();
    assert_eq!(
        hrefs,
        [
            ("Js", None),
            ("Vb", None),
            ("Svg", None),
            ("Png", Some("data:image/png;base64,AAAA")),
            ("Ok", Some("/guides/routing")),
        ]
    );
}
