//! Zero-allocation steady-state wire dispatch & recursive AST tagged-union round-trip
//! verification for `nativeview-mdx`.

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_mdx::direct::DirectMdxEngine;
use nativeview_mdx::spec::wire::dispatch_mdx_wire;
use nativeview_mdx::spec::{
    Block, CompiledDocument, DirectiveBlock, HighlightLine, Inline, KeyValue, MdxTokenKind,
    NV_MOD_MDX_METHOD_COMPILE_DOCUMENT, NV_MOD_MDX_METHOD_HIGHLIGHT_CODE,
    NV_MOD_MDX_METHOD_IS_SAFE_URL, NV_MOD_MDX_METHOD_LIVE_SEARCH_COUNT,
    NV_MOD_MDX_METHOD_LIVE_STREAM_COUNT, NV_MOD_MDX_METHOD_PARSE_FRONTMATTER,
    NV_MOD_MDX_METHOD_SEARCH_BUILD, NV_MOD_MDX_METHOD_SEARCH_DECODE,
    NV_MOD_MDX_METHOD_SEARCH_DESTROY, NV_MOD_MDX_METHOD_SEARCH_ENCODE,
    NV_MOD_MDX_METHOD_SEARCH_QUERY, NV_MOD_MDX_METHOD_SLUGIFY, NV_MOD_MDX_METHOD_STREAM_CREATE,
    NV_MOD_MDX_METHOD_STREAM_DESTROY, NV_MOD_MDX_METHOD_STREAM_FINISH,
    NV_MOD_MDX_METHOD_STREAM_PUSH_CHUNK, PropValue, SearchDocInput, SearchHit, SearchIndexHandle,
    StreamOptions, StreamParserHandle, StreamUpdate,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn encode_req(f: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    let mut w = ByteWriter::new();
    f(&mut w);
    w.into_bytes()
}

#[test]
fn mdx_wire_dispatch_zero_alloc_steady_state_and_recursive_ast_roundtrip() {
    let mut engine = DirectMdxEngine::new();

    // Positive control: prove CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // 1. Zero-alloc steady-state wire dispatches x64: is_safe_url, live_stream_count, live_search_count
    let mut safe = false;
    let (_, safe_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_IS_SAFE_URL, b"https://nativeview.org", |reply| {
                let mut r = ByteReader::new(reply);
                safe = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            })
            .unwrap();
        }
    });
    assert_eq!(safe_allocs, 0, "is_safe_url steady-state wire dispatch must allocate 0 bytes");
    assert!(safe);

    let mut unsafe_url = true;
    let (_, unsafe_allocs) = count_allocs(|| {
        dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_IS_SAFE_URL, b"javascript:alert(1)", |reply| {
            let mut r = ByteReader::new(reply);
            unsafe_url = bool::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(unsafe_allocs, 0);
    assert!(!unsafe_url);

    let mut streams_live = 99u32;
    let (_, live_s_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_LIVE_STREAM_COUNT, &[], |reply| {
                let mut r = ByteReader::new(reply);
                streams_live = u32::decode(&mut r).unwrap();
                r.finish().unwrap();
            })
            .unwrap();
        }
    });
    assert_eq!(live_s_allocs, 0);
    assert_eq!(streams_live, 0);

    let mut searches_live = 99u32;
    let (_, live_idx_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_LIVE_SEARCH_COUNT, &[], |reply| {
                let mut r = ByteReader::new(reply);
                searches_live = u32::decode(&mut r).unwrap();
                r.finish().unwrap();
            })
            .unwrap();
        }
    });
    assert_eq!(live_idx_allocs, 0);
    assert_eq!(searches_live, 0);

    // 2. Compile full MDX document into recursive tagged-union AST (Heading, Paragraph+Strong+Link,
    //    Directive Callout, ComponentNode with typed PropValue, CodeBlock).
    let src = "---\ntitle: Guide\norder: 2\n---\n\n# Hello **World**\n\nSee [NativeView](https://nativeview.org) and `code`.\n\n:::callout{kind=\"tip\" title=\"Note\"}\nNested **tip**.\n:::\n\n<Badge label=\"Beta\" count={3} active={true} />\n\n```rust\nlet x = 42;\n```\n";
    let comp_req = encode_req(|w| {
        "/guide".encode(w).unwrap();
        "guide.mdx".encode(w).unwrap();
        src.encode(w).unwrap();
    });
    let mut doc: Option<CompiledDocument> = None;
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_COMPILE_DOCUMENT, &comp_req, |reply| {
        let mut r = ByteReader::new(reply);
        doc = Some(CompiledDocument::decode(&mut r).unwrap());
        r.finish().unwrap();
    })
    .unwrap();
    let doc = doc.unwrap();
    assert_eq!(doc.route, "/guide");
    assert_eq!(doc.title, "Guide");
    assert_eq!(doc.toc.len(), 1);
    assert!(matches!(doc.blocks[0], Block::Heading { level: 1, .. }));
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::Paragraph { content, .. }
            if content.iter().any(|i| matches!(i, Inline::Link { url, .. } if url == "https://nativeview.org"))
    )));
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::Directive(dir) if matches!(dir.as_ref(), DirectiveBlock::Callout { .. })
    )));
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::Component(node)
            if node.name == "Badge"
                && node.props.iter().any(|p| p.name == "count" && matches!(p.value, PropValue::Integer(3)))
                && node.props.iter().any(|p| p.name == "active" && matches!(p.value, PropValue::Flag(true)))
    )));

    // 3. parse_frontmatter, slugify, highlight_code
    let mut fm: Vec<KeyValue> = Vec::new();
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_PARSE_FRONTMATTER, src.as_bytes(), |reply| {
        let mut r = ByteReader::new(reply);
        fm = Vec::<KeyValue>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert!(fm.iter().any(|kv| kv.key == "title" && kv.value == "Guide"));

    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SLUGIFY, b"Hello, World!", |reply| {
        assert_eq!(reply, b"hello-world");
    })
    .unwrap();

    let hl_req = encode_req(|w| {
        "rust".encode(w).unwrap();
        "fn main() {}".encode(w).unwrap();
    });
    let mut lines: Vec<HighlightLine> = Vec::new();
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_HIGHLIGHT_CODE, &hl_req, |reply| {
        let mut r = ByteReader::new(reply);
        lines = Vec::<HighlightLine>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].tokens.iter().any(|t| t.kind == MdxTokenKind::Keyword && t.text == "fn"));

    // 4. Streaming parser handle lifecycle
    let sc_req = encode_req(|w| {
        StreamOptions {
            close_unclosed_inlines: true,
            highlight_streaming_code: true,
        }
        .encode(w)
        .unwrap();
    });
    let mut stream_h = StreamParserHandle(0);
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_STREAM_CREATE, &sc_req, |reply| {
        let mut r = ByteReader::new(reply);
        stream_h = StreamParserHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_ne!(stream_h.raw(), 0);

    let push_req = encode_req(|w| {
        stream_h.encode(w).unwrap();
        "# Title\n\nStreaming **bold".encode(w).unwrap();
    });
    let mut upd: Option<StreamUpdate> = None;
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_STREAM_PUSH_CHUNK, &push_req, |reply| {
        let mut r = ByteReader::new(reply);
        upd = Some(StreamUpdate::decode(&mut r).unwrap());
        r.finish().unwrap();
    })
    .unwrap();
    let upd = upd.unwrap();
    assert!(!upd.finished);
    assert!(!upd.new_committed.is_empty() || !upd.tail.is_empty());

    let sh_req = encode_req(|w| stream_h.encode(w).unwrap());
    let mut fin: Option<StreamUpdate> = None;
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_STREAM_FINISH, &sh_req, |reply| {
        let mut r = ByteReader::new(reply);
        fin = Some(StreamUpdate::decode(&mut r).unwrap());
        r.finish().unwrap();
    })
    .unwrap();
    assert!(fin.unwrap().finished);

    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_STREAM_DESTROY, &sh_req, |_| {}).unwrap();
    assert!(dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_STREAM_DESTROY, &sh_req, |_| unreachable!()).is_err());

    // 5. Search index handle build + encode + decode + query + destroy
    let sb_req = encode_req(|w| {
        vec![SearchDocInput {
            route: "/routing".to_owned(),
            source_path: "routing.mdx".to_owned(),
            source: "# Routing\n\nNested stack navigation for apps.".to_owned(),
        }]
        .encode(w)
        .unwrap();
    });
    let mut idx_h = SearchIndexHandle(0);
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_BUILD, &sb_req, |reply| {
        let mut r = ByteReader::new(reply);
        idx_h = SearchIndexHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();

    let ih_req = encode_req(|w| idx_h.encode(w).unwrap());
    let mut encoded_idx = Vec::new();
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_ENCODE, &ih_req, |reply| {
        encoded_idx = reply.to_vec();
    })
    .unwrap();
    assert!(!encoded_idx.is_empty());

    let mut decoded_h = SearchIndexHandle(0);
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_DECODE, &encoded_idx, |reply| {
        let mut r = ByteReader::new(reply);
        decoded_h = SearchIndexHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();

    let sq_req = encode_req(|w| {
        decoded_h.encode(w).unwrap();
        "navigation".encode(w).unwrap();
        5u32.encode(w).unwrap();
    });
    let mut hits: Vec<SearchHit> = Vec::new();
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_QUERY, &sq_req, |reply| {
        let mut r = ByteReader::new(reply);
        hits = Vec::<SearchHit>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].route, "/routing");

    let dh_req = encode_req(|w| decoded_h.encode(w).unwrap());
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_DESTROY, &ih_req, |_| {}).unwrap();
    dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_DESTROY, &dh_req, |_| {}).unwrap();
    assert!(dispatch_mdx_wire(&mut engine, NV_MOD_MDX_METHOD_SEARCH_QUERY, &sq_req, |_| unreachable!()).is_err());
}
