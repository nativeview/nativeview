//! Replays the shared `asset://` path vectors (`tests/fixtures/relative_paths.tsv`) against the
//! Rust policy and the web mapping, and checks the C header's constants against the Rust ones.

use nativeview_assets::{
    asset_status_result, asset_web_url, strip_asset_scheme, NV_ASSET_STATUS_NAMES, WEB_ASSET_BASE,
};
use nativeview_resources::{decode_relative_asset_path, AssetError, DEFAULT_MAX_ASSET_BYTES};

const FIXTURE: &str = include_str!("fixtures/relative_paths.tsv");
const URI_FIXTURE: &str = include_str!("fixtures/asset_uris.tsv");

/// Expands the fixture's `\u{HEX}` code-point escapes.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("\\u{") {
        out.push_str(&rest[..at]);
        let end = at + rest[at..].find('}').expect("closing brace");
        let cp = u32::from_str_radix(&rest[at + 3..end], 16).expect("hex code point");
        out.push(char::from_u32(cp).expect("scalar value"));
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[test]
fn scheme_and_trim_match_shared_vectors() {
    let mut checked = 0;
    for line in URI_FIXTURE.lines().filter(|l| !l.starts_with('#')) {
        let (uri, expected) = line.split_once('\t').expect("uri<TAB>payload");
        let (uri, expected) = (unescape(uri), unescape(expected));
        let actual = strip_asset_scheme(&uri).map_or_else(|| "none".to_owned(), str::to_owned);
        assert_eq!(actual, expected, "uri {uri:?}");
        assert_eq!(asset_web_url(&uri).is_some(), expected != "none", "web uri {uri:?}");
        checked += 1;
    }
    assert!(checked >= 18);
}
const C_HEADER: &str = include_str!("../cxx/include/nv/assets/nv_asset_path.h");

fn vectors() -> impl Iterator<Item = (&'static str, &'static str)> {
    FIXTURE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_once('\t').expect("rel<TAB>expected"))
}

/// The fixture's outcome name; any other error yields its debug form, which never matches.
fn kind(err: &AssetError) -> String {
    match err {
        AssetError::InvalidUri(_) => "invalid_uri".into(),
        AssetError::InvalidEncoding => "invalid_encoding".into(),
        AssetError::PathTraversal => "traversal".into(),
        other => format!("{other:?}"),
    }
}

#[test]
fn fixture_covers_every_policy_outcome() {
    let expected: Vec<&str> = vectors().map(|(_, e)| e.split(':').next().unwrap()).collect();
    for outcome in ["ok", "invalid_uri", "invalid_encoding", "traversal"] {
        assert!(expected.contains(&outcome), "fixture lacks a `{outcome}` vector");
    }
    assert!(expected.len() >= 30);
}

#[test]
fn rust_policy_matches_shared_vectors() {
    for (rel, expected) in vectors() {
        let actual = match decode_relative_asset_path(rel) {
            Ok(decoded) => format!("ok:{decoded}"),
            Err(err) => kind(&err),
        };
        assert_eq!(actual, expected, "rel {rel:?}");
    }
}

#[test]
fn web_url_applies_the_same_policy_and_reencodes() {
    for (rel, expected) in vectors() {
        for uri in [format!("asset://{rel}"), format!("  ASSET://{rel}\n")] {
            let result = asset_web_url(&uri).expect("asset:// handled");
            match expected.strip_prefix("ok:") {
                Some(decoded) => {
                    let url = result.expect("valid path maps");
                    let path = url.strip_prefix(WEB_ASSET_BASE).expect("base-relative");
                    assert!(
                        path.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~/%".contains(&b)),
                        "{url}"
                    );
                    // Round-trips: the browser decodes exactly the validated path.
                    assert_eq!(decode_relative_asset_path(path).unwrap(), decoded, "rel {rel:?}");
                }
                None => assert_eq!(kind(&result.unwrap_err()), expected, "rel {rel:?}"),
            }
        }
    }
    assert_eq!(WEB_ASSET_BASE, format!("{}/", nativeview_assets::APP_ASSET_DIR));
    assert_eq!(asset_web_url("asset://a b?.png").unwrap().unwrap(), "assets/a%20b%3F.png");
    assert_eq!(asset_web_url("asset://dir/%25.png").unwrap().unwrap(), "assets/dir/%25.png");
    assert!(asset_web_url("https://x/a.png").is_none());
    assert!(asset_web_url("assets://a.png").is_none());
    assert!(asset_web_url("asset:/a.png").is_none());
}

#[test]
fn c_header_matches_rust_constants() {
    let max = format!("#define NV_ASSET_DEFAULT_MAX_BYTES {DEFAULT_MAX_ASSET_BYTES}u ");
    assert!(C_HEADER.contains(&max), "header must define {max}");
    for (code, name) in NV_ASSET_STATUS_NAMES.iter().enumerate() {
        let decl = format!("NV_ASSET_{name} = {code},");
        assert!(C_HEADER.contains(&decl), "header must declare {decl}");
    }
    let next = format!("NV_ASSET_{}", NV_ASSET_STATUS_NAMES.len());
    assert!(!C_HEADER.contains(&format!("= {},", NV_ASSET_STATUS_NAMES.len())), "unmapped status after {next}");
    assert_eq!(asset_status_result(0, 0, 1), Ok(()));
    assert_eq!(asset_status_result(4, 0, 1), Err(AssetError::PathTraversal));
    assert_eq!(asset_status_result(7, 9, 4), Err(AssetError::TooLarge { size: 9, limit: 4 }));
    assert!(matches!(asset_status_result(8, 0, 1), Err(AssetError::Io(_))));
    assert!(matches!(asset_status_result(99, 0, 1), Err(AssetError::Io(_))));
}
