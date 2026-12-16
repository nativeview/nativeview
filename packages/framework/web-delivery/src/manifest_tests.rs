use super::*;

fn sample_manifest(entry_path: &str, wasm_path: &str, wasm_hash: &str) -> AssetManifest {
    AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: AssetRecord {
            path: entry_path.to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 100,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        },
        chunks: Vec::new(),
        wasm: Some(AssetRecord {
            path: wasm_path.to_owned(),
            hash: wasm_hash.to_owned(),
            raw_bytes: 200,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        }),
        wasm_chunks: BTreeMap::new(),
        assets: BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
    }
}

#[test]
fn early_hints_and_dictionary_headers_reject_crlf_and_escape_rfc8288_and_rfc8941() {
    let crlf = sample_manifest(
        "assets/a\r\nX-Evil: 1.js",
        "assets/b\nX-Evil: 1.wasm",
        "abc\r\ndef",
    );
    assert!(crlf.early_hints_link_header("/").is_empty());
    assert!(crlf.use_as_dictionary_header("/").is_none());

    let normal = sample_manifest(
        "assets/app.112233445566.js",
        "assets/app.aabbccddeeff.wasm",
        "aabbccddeeff",
    );
    assert!(normal.early_hints_link_header("/ok\r\nX-Bad: 1").is_empty());
    assert!(normal.early_hints_link_header("/ok\x7f").is_empty());
    assert!(normal.use_as_dictionary_header("/ok\nX-Bad: 1").is_none());

    // RFC 8288 `<target-URI>` escapes `<`, `>`, and spaces; RFC 8941 escapes `\` and `"`.
    let spaced = sample_manifest(
        "assets/my <app> 1.js",
        "assets/a\"b\\c.dead\"beef\\00.wasm",
        "dead\"beef\\00",
    );
    let link = spaced.early_hints_link_header("/");
    assert!(
        link.contains("</assets/my%20%3Capp%3E%201.js>; rel=modulepreload; crossorigin"),
        "link={link}"
    );
    let uad = spaced.use_as_dictionary_header("/").expect("escaped uad");
    assert_eq!(
        uad,
        "match=\"/assets/a\\\"b\\\\c.*.wasm\", id=\"dead\\\"beef\\\\00\""
    );

    // `wasm_dictionary_match_pattern` normalizes `.` and `docs` to root-relative paths.
    assert_eq!(
        normal.wasm_dictionary_match_pattern(".").as_deref(),
        Some("/assets/app.*.wasm")
    );
    assert_eq!(
        normal.wasm_dictionary_match_pattern("./").as_deref(),
        Some("/assets/app.*.wasm")
    );
    assert_eq!(
        normal.wasm_dictionary_match_pattern("docs").as_deref(),
        Some("/docs/assets/app.*.wasm")
    );
}

#[test]
fn wasm_chunks_are_lazy_not_preloaded_and_backwards_compatible() {
    let mut m = sample_manifest(
        "assets/app.112233445566.js",
        "assets/app.aabbccddeeff.wasm",
        "aabbccddeeff",
    );
    // Empty `wasm_chunks` is omitted from serialized JSON for backwards compatibility.
    let json_empty = serde_json::to_string(&m).expect("serialize empty");
    assert!(!json_empty.contains("wasm_chunks"));
    let parsed_legacy = serde_json::from_str::<AssetManifest>(&json_empty).expect("parse legacy");
    assert!(parsed_legacy.wasm_chunks.is_empty());

    // Populated `wasm_chunks` round-trip in JSON, appear in size table, but are NEVER preloaded.
    m.wasm_chunks.insert(
        "alpha".to_owned(),
        AssetRecord {
            path: "assets/chunk_alpha.deadbeef1234.wasm".to_owned(),
            hash: "deadbeef1234".to_owned(),
            raw_bytes: 512,
            gz_bytes: Some(256),
            br_bytes: Some(200),
            integrity: Some("sha384-alpha".to_owned()),
        },
    );
    let json = serde_json::to_string(&m).expect("serialize");
    assert!(json.contains("\"wasm_chunks\""));
    let parsed = serde_json::from_str::<AssetManifest>(&json).expect("round-trip");
    assert_eq!(parsed, m);

    let tags = m.head_preload_tags("/");
    assert!(
        !tags.contains("chunk_alpha"),
        "lazy wasm_chunks must NOT be preloaded in head_preload_tags: {tags}"
    );
    let hints = m.early_hints_link_header("/");
    assert!(
        !hints.contains("chunk_alpha"),
        "lazy wasm_chunks must NOT be preloaded in early_hints_link_header: {hints}"
    );
    let table = m.format_size_table(None);
    assert!(table.contains("chunk_alpha.deadbeef1234.wasm"));
}
