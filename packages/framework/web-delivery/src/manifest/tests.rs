use super::*;

fn sample_manifest(entry_path: &str, wasm_path: &str, wasm_hash: &str) -> AssetManifest {
    AssetManifest {
        wasm: Some(AssetRecord {
            path: wasm_path.to_owned(),
            hash: wasm_hash.to_owned(),
            raw_bytes: 200,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        }),
        ..AssetManifest::new(AssetRecord {
            path: entry_path.to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 100,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        })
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

#[test]
fn js_fallback_is_excluded_from_preloads_and_code_budget() {
    let mut m = sample_manifest(
        "assets/app.112233445566.js",
        "assets/app.aabbccddeeff.wasm",
        "aabbccddeeff",
    );
    m.entry.br_bytes = Some(40);
    m.wasm.as_mut().expect("wasm").br_bytes = Some(60);

    let json_none = serde_json::to_string(&m).expect("serialize without js_fallback");
    assert!(!json_none.contains("js_fallback"));
    let parsed_none = serde_json::from_str::<AssetManifest>(&json_none).expect("parse none");
    assert!(parsed_none.js_fallback.is_none());

    m.js_fallback = Some(JsFallbackAssets {
        shim: AssetRecord {
            path: "assets/shim.0123456789ab.js".to_owned(),
            hash: "0123456789ab".to_owned(),
            raw_bytes: 50_000,
            gz_bytes: Some(15_000),
            br_bytes: Some(12_000),
            integrity: Some("sha384-shim".to_owned()),
        },
        app: AssetRecord {
            path: "assets/app.fallback.fedcba987654.js".to_owned(),
            hash: "fedcba987654".to_owned(),
            raw_bytes: 200_000,
            gz_bytes: Some(60_000),
            br_bytes: Some(45_000),
            integrity: Some("sha384-app".to_owned()),
        },
        shared: None,
        chunks: BTreeMap::new(),
    });

    let json = serde_json::to_string(&m).expect("serialize with js_fallback");
    assert!(json.contains("\"js_fallback\""));
    assert!(!json.contains("\"shared\""));
    let parsed = serde_json::from_str::<AssetManifest>(&json).expect("round-trip");
    assert_eq!(parsed, m);

    // Split JS fallback with `shared` + `chunks` serializes, round-trips, appears in size table,
    // and remains excluded from WASM preloads and code budget.
    let fb = m.js_fallback.as_mut().expect("js_fallback");
    fb.shared = Some(AssetRecord {
        path: "assets/shared.111122223333.js".to_owned(),
        hash: "111122223333".to_owned(),
        raw_bytes: 12_000,
        gz_bytes: Some(4_000),
        br_bytes: Some(3_200),
        integrity: Some("sha384-shared".to_owned()),
    });
    fb.chunks.insert(
        "playground".to_owned(),
        AssetRecord {
            path: "assets/chunk_playground.444455556666.js".to_owned(),
            hash: "444455556666".to_owned(),
            raw_bytes: 34_000,
            gz_bytes: Some(10_000),
            br_bytes: Some(8_000),
            integrity: Some("sha384-playground".to_owned()),
        },
    );
    let split_json = serde_json::to_string(&m).expect("serialize split js_fallback");
    let split_parsed = serde_json::from_str::<AssetManifest>(&split_json).expect("round-trip split");
    assert_eq!(split_parsed, m);

    assert_eq!(m.code_records().count(), 2);
    assert_eq!(m.total_code_raw_bytes(), 300);
    assert_eq!(m.total_code_br_bytes(), Some(100));
    assert_eq!(m.check_brotli_budget(120), Ok(100));

    let tags = m.head_preload_tags("/");
    assert!(!tags.contains("shim.0123456789ab.js"), "tags={tags}");
    assert!(!tags.contains("fallback.fedcba987654.js"), "tags={tags}");
    assert!(!tags.contains("chunk_playground.444455556666.js"), "tags={tags}");
    let hints = m.early_hints_link_header("/");
    assert!(!hints.contains("shim.0123456789ab.js"), "hints={hints}");
    assert!(!hints.contains("fallback.fedcba987654.js"), "hints={hints}");
    assert!(!hints.contains("chunk_playground.444455556666.js"), "hints={hints}");

    let table = m.format_size_table(Some(120));
    assert!(table.contains("shim.0123456789ab.js"));
    assert!(table.contains("app.fallback.fedcba987654.js"));
    assert!(table.contains("shared.111122223333.js"));
    assert!(table.contains("chunk_playground.444455556666.js"));
    assert!(table.contains("[PASS]"));
}

/// Collects every file that the serialized manifest names, so a new section that
/// [`AssetManifest::file_paths`] forgets fails here.
fn serialized_paths<'a>(value: &'a serde_json::Value, out: &mut Vec<&'a str>) {
    match value {
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                match value.as_str() {
                    Some(path) if key == "path" || key.ends_with("_path") => out.push(path),
                    _ => serialized_paths(value, out),
                }
            }
        }
        serde_json::Value::Array(items) => {
            items.iter().for_each(|item| serialized_paths(item, out));
        }
        _ => {}
    }
}

#[test]
fn file_paths_covers_every_section_of_the_manifest() {
    let record = |name: &str| AssetRecord {
        path: format!("assets/{name}"),
        hash: "0123456789ab".to_owned(),
        raw_bytes: 1,
        gz_bytes: None,
        br_bytes: None,
        integrity: None,
    };
    // No `..`: a new section has to appear in this test.
    let manifest = AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: record("entry.js"),
        chunks: vec![record("chunk.js")],
        wasm: Some(record("app.wasm")),
        wasm_chunks: BTreeMap::from([
            ("a".to_owned(), record("chunk_a.wasm")),
            ("__shared".to_owned(), record("shared.wasm")),
        ]),
        js_fallback: Some(JsFallbackAssets {
            shim: record("shim.js"),
            app: record("app.fallback.js"),
            shared: Some(record("shared.js")),
            chunks: BTreeMap::from([("a".to_owned(), record("chunk_a.js"))]),
        }),
        assets: BTreeMap::from([("app.wasm.map".to_owned(), record("app.wasm.map"))]),
        dictionaries: vec![DictionaryRecord {
            dict_sha256: "f".repeat(64),
            dcb_path: "assets/app.dcb".to_owned(),
            dcb_bytes: 1,
        }],
        fonts: vec![FontAssetRecord {
            family: "Test".to_owned(),
            weight: "400".to_owned(),
            style: "normal".to_owned(),
            critical: false,
            display: crate::font::FontDisplay::Swap,
            unicode_range: None,
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::External { asset: record("font.woff2") },
        }],
        images: BTreeMap::from([(
            "hero.png".to_owned(),
            ResponsiveImageRecord {
                intrinsic_width: 1,
                intrinsic_height: 1,
                original_mime: "image/png".to_owned(),
                fallback_path: "assets/hero.png".to_owned(),
                variants: vec![ImageVariantRecord {
                    path: "assets/hero.webp".to_owned(),
                    hash: "0123456789ab".to_owned(),
                    width: 1,
                    height: 1,
                    mime: "image/webp".to_owned(),
                    raw_bytes: 1,
                }],
            },
        )]),
    };
    let json = serde_json::to_value(&manifest).expect("json");
    let mut expected = Vec::new();
    serialized_paths(&json, &mut expected);
    expected.sort_unstable();
    let mut actual: Vec<_> = manifest.file_paths().collect();
    actual.sort_unstable();
    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 14);
}
