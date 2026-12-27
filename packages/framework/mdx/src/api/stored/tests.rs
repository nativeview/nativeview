use super::codec::decode_docs;
use super::*;
use crate::api::{ApiCrate, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, ApiScope};
use crate::ast::CompiledPage;
use crate::highlight::highlight_code;

fn item(crate_idx: u16, language: ApiLanguage, name: &str, members: Vec<ApiMember>) -> ApiItem {
    ApiItem {
        crate_idx,
        language,
        kind: ApiItemKind::Struct,
        name: name.into(),
        module_path: String::new(),
        signature: format!("pub struct {name}"),
        summary: String::new(),
        docs: format!("Uses `Option<{name}>`.\n\n```rust\nlet x: {name} = {name}::open();\n```"),
        source_file: String::new(),
        source_line: 0,
        members,
    }
}

fn member(kind: ApiMemberKind, name: &str, signature: &str) -> ApiMember {
    ApiMember {
        kind,
        name: name.into(),
        signature: signature.into(),
        summary: String::new(),
        docs: "See [`Camera`].".into(),
        examples: Vec::new(),
    }
}

fn krate(name: &str) -> ApiCrate {
    ApiCrate {
        name: name.into(),
        lib_name: name.replace('-', "_"),
        version: "0.1.0".into(),
        summary: String::new(),
        docs: format!("# {name}\n\n```rust\nuse {}::Camera;\n```", name.replace('-', "_")),
        published: true,
    }
}

fn index() -> ApiIndex {
    ApiIndex::new(
        vec![krate("nativeview-camera"), krate("nativeview-photo")],
        vec![
            item(
                0,
                ApiLanguage::Rust,
                "Camera",
                vec![
                    member(ApiMemberKind::Method, "open", "pub fn open() -> Option<Camera>"),
                    member(ApiMemberKind::Field, "photo", "pub photo: Photo"),
                ],
            ),
            item(0, ApiLanguage::Swift, "Camera", Vec::new()),
            item(1, ApiLanguage::Rust, "Photo", Vec::new()),
        ],
    )
}

fn project(refs: Vec<CodeRef<'_>>) -> Vec<(std::ops::Range<usize>, String)> {
    refs.into_iter()
        .map(|r| {
            let target = match r.target {
                CodeRefTarget::Api(l) => {
                    format!("{:?} {}#{:?}", l.item.language, l.route, l.anchor)
                }
                CodeRefTarget::Crate(c) => c.name.clone(),
                CodeRefTarget::Std(url) => url.to_owned(),
            };
            (r.range, target)
        })
        .collect()
}

/// Shard of `crate_idx` as a browser sees it: encoded, decoded, and merged into the manifest.
fn merged_browser_index(full: &ApiIndex, crate_idx: usize, language: ApiLanguage) -> ApiIndex {
    let mut shard = full.crate_shard_in(crate_idx, language).expect("shard");
    full.store_shard_analysis(&mut shard).expect("analysis");
    let shard = ApiIndex::decode(&shard.encode().expect("encode")).expect("decode");
    let manifest = full.slim_projection();
    assert!(manifest.stored.is_empty(), "the shared manifest must not grow");
    ApiIndex::decode(&manifest.encode().expect("encode"))
        .expect("decode")
        .merge_crate_shard(&shard)
}

#[test]
fn shard_stores_what_the_analyzer_highlighter_and_parser_produce_for_every_signature_and_doc() {
    let full = index();
    let browser = merged_browser_index(&full, 0, ApiLanguage::Rust);
    let stored = &browser.stored["nativeview-camera"][0];
    let scope = ApiScope::for_crate(Some("nativeview-camera"));
    let camera = &full.items[0];

    let mut signatures = vec![camera.signature.as_str()];
    signatures.extend(camera.members.iter().map(|m| m.declaration(ApiLanguage::Rust)));
    signatures.push(": Photo");
    let mut linked = 0;
    for signature in signatures {
        let live = project(full.resolve_code_refs(signature, &scope));
        linked += live.len();
        let refs = stored.refs.code_refs(&browser, ApiLanguage::Rust, signature);
        assert_eq!(project(refs), live, "{signature}");
        assert_eq!(
            browser.stored_highlight(ApiLanguage::Rust, signature),
            Some(highlight_code(Some("rust"), signature, &[])),
            "{signature}"
        );
    }
    assert!(linked >= 3, "fixture must link signatures, got {linked}");

    let route = camera.route("nativeview-camera");
    for docs in [&camera.docs, &camera.members[0].docs] {
        let page = full.compile_docs(&route, docs);
        let bytes = &stored.docs[&snippet_key(&route, docs)];
        assert_eq!(decode_docs(bytes), Ok((page.toc, page.blocks)));
    }
    let code = "let x: Camera = Camera::open();";
    let live = project(full.resolve_code_refs(code, &scope));
    assert!(!live.is_empty());
    let refs = stored.refs.code_refs(&browser, ApiLanguage::Rust, code);
    assert_eq!(project(refs), live, "doc comment code block");
    assert_eq!(
        project(stored.refs.code_refs(&browser, ApiLanguage::Rust, "Option<Camera>")),
        project(full.resolve_code_refs("Option<Camera>", &scope)),
        "doc comment inline expression"
    );
}

#[test]
fn merging_a_second_language_keeps_the_first_languages_analysis() {
    let full = index();
    let mut swift = full.crate_shard_in(0, ApiLanguage::Swift).expect("shard");
    full.store_shard_analysis(&mut swift).expect("analysis");
    let browser = merged_browser_index(&full, 0, ApiLanguage::Rust).merge_crate_shard(&swift);
    let browser = ApiIndex::decode(&browser.encode().expect("encode")).expect("decode");
    for language in [ApiLanguage::Rust, ApiLanguage::Swift] {
        let highlight = browser.stored_highlight(language, "pub struct Camera");
        assert!(highlight.is_some(), "{language:?}");
    }
}

fn page(source: &str) -> CompiledPage {
    crate::compile_document("/modules/camera", "", source)
}

#[test]
fn page_refs_match_live_resolution_after_the_page_roundtrip() {
    let full = index();
    let source = "Inline `Option<Camera>`, `Camera`, `nothing_here`.\n\n```rust\nlet c = Camera::open();\n```\n\n```swift\nlet c: Camera\n```";
    let mut page = page(source);
    page.code_refs = Some(full.stored_page_refs(&page));
    let page = CompiledPage::decode(&page.encode().expect("encode")).expect("decode");
    let stored = page.code_refs.as_ref().expect("stored refs");
    for (language, code) in [
        (ApiLanguage::Rust, "let c = Camera::open();"),
        (ApiLanguage::Swift, "let c: Camera"),
    ] {
        let scope = full.scope_for_page_in(&page.route, &page.blocks, language);
        let live = project(full.resolve_code_refs(code, &scope));
        assert!(!live.is_empty(), "{code}");
        assert_eq!(project(stored.code_refs(&full, language, code)), live, "{code}");
    }
    let link = stored
        .inline_code(&full, ApiLanguage::Rust, "Option<Camera>")
        .expect("expressions need the analyzer")
        .expect("link");
    assert_eq!(link.item.name, "Camera");
    for live_enough in ["Camera", "nothing_here"] {
        let inline = stored.inline_code(&full, ApiLanguage::Rust, live_enough);
        assert!(inline.is_none(), "{live_enough} resolves without stored data");
    }
}

#[test]
fn corrupt_or_foreign_spans_never_panic() {
    let full = index();
    let stored = StoredCodeRefs {
        targets: vec![StoredTarget::Crate("gone".into())],
        snippets: BTreeMap::from([(
            snippet_key("rust", "é"),
            [(0, 1, 0), (0, 2, 0), (0, 2, 9), (5, 9, 0)]
                .map(|(start, end, target)| StoredSpan { start, end, target })
                .to_vec(),
        )]),
        inline: BTreeMap::from([(snippet_key("rust", "x"), Some(7))]),
    };
    assert!(stored.code_refs(&full, ApiLanguage::Rust, "é").is_empty());
    assert_eq!(stored.inline_code(&full, ApiLanguage::Rust, "x"), Some(None));
}

#[test]
fn crlf_code_resolves_like_the_highlighted_text_the_page_shows() {
    let full = index();
    let page = page("```rust\r\nlet a: Camera;\r\nlet b: Camera;\r\n```\r\n");
    let stored = full.stored_page_refs(&page);
    let refs = stored.code_refs(&full, ApiLanguage::Rust, "let a: Camera;\nlet b: Camera;");
    assert_eq!(refs.len(), 2);
}

#[test]
fn an_index_with_several_crates_stores_each_crate_its_own_items() {
    let full = index();
    let mut all = full.clone();
    full.store_shard_analysis(&mut all).expect("analysis");
    let mut photo = full.crate_shard_in(1, ApiLanguage::Rust).expect("shard");
    full.store_shard_analysis(&mut photo).expect("analysis");
    assert_eq!(all.stored["nativeview-photo"], photo.stored["nativeview-photo"]);
}

#[test]
fn truncated_shards_and_blobs_return_errors() {
    let full = index();
    let mut shard = full.crate_shard_in(0, ApiLanguage::Rust).expect("shard");
    full.store_shard_analysis(&mut shard).expect("analysis");
    let keys = shard.stored_keys("nativeview-camera");
    let stored = &shard.stored["nativeview-camera"][0];
    let mut w = nativeview_codec::ByteWriter::new();
    stored.encode(&mut w, &keys).expect("encode");
    let bytes = w.into_bytes();
    let decode = |bytes: &[u8]| {
        StoredCrate::decode(&mut nativeview_codec::ByteReader::new(bytes), &keys)
    };
    assert_eq!(decode(&bytes).as_ref(), Ok(stored.as_ref()));
    for len in 0..bytes.len() {
        assert!(decode(&bytes[..len]).is_err(), "prefix of {len} bytes");
    }
    let docs = stored.docs.values().next().expect("docs");
    assert!(decode_docs(&docs[..docs.len() - 1]).is_err());
}

#[test]
fn stored_shard_caches_stripped_member_docs_and_example_highlights() {
    let mut full = index();
    full.items[0].members.push(ApiMember {
        kind: ApiMemberKind::Method,
        name: "capture".into(),
        signature: "pub fn capture(&self) -> Camera".into(),
        summary: "Captures a frame.".into(),
        docs: "Captures a frame.\n\n# Examples\n\n```rust\nlet c = Camera::open();\n```".into(),
        examples: vec![crate::api::ApiMemberExample {
            label: None,
            code: "let c = Camera::open();".into(),
            language: Some("rust".into()),
        }],
    });
    let mut shard = full.crate_shard_in(0, ApiLanguage::Rust).expect("shard");
    full.store_shard_analysis(&mut shard).expect("analysis");
    let encoded = shard.encode().expect("encode shard");
    let decoded = ApiIndex::decode(&encoded).expect("decode shard");

    let route = "/api/nativeview-camera/struct.Camera";
    let capture = full.items[0]
        .members
        .iter()
        .find(|m| m.name == "capture")
        .expect("capture member");
    let prose = crate::api::member_prose_for_display(&capture.docs, true);
    assert_eq!(prose, "Captures a frame.");
    assert!(
        decoded.stored_docs(route, prose.as_ref()).is_some(),
        "browser parser-free build must find stored stripped member docs"
    );
    assert!(
        decoded
            .stored_highlight(ApiLanguage::Rust, "let c = Camera::open();")
            .is_some(),
        "stored shard must cache highlight spans for member example snippets"
    );
}
