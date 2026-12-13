use nativeview_web_pack::hosting::HostingAdapter;

use crate::manifest::{ManifestError, NvManifest};

#[test]
fn parses_web_adapter_budget_and_dictionaries_config() {
    let manifest = NvManifest::parse_toml(
        r#"
[web]
root = "public"
index = "app.html"
adapter = "cloudflare"
brotli_budget_bytes = 262144
strict_budget = true
dictionaries = true
dictionary_history = 8
"#,
    )
    .expect("valid [web] config");

    assert_eq!(manifest.web.root, "public");
    assert_eq!(manifest.web.index, "app.html");
    assert_eq!(manifest.web.adapter, HostingAdapter::Cloudflare);
    assert_eq!(manifest.web.brotli_budget_bytes, Some(262_144));
    assert!(manifest.web.strict_budget);
    assert!(manifest.web.dictionaries);
    assert_eq!(manifest.web.dictionary_history, 8);

    // Budget alias (`budget = ...`) also parses cleanly.
    let alias_manifest = NvManifest::parse_toml(
        r#"
[web]
adapter = "vercel"
budget = 524288
"#,
    )
    .expect("alias budget");
    assert_eq!(alias_manifest.web.adapter, HostingAdapter::Vercel);
    assert_eq!(alias_manifest.web.brotli_budget_bytes, Some(524_288));
}

#[test]
fn rejects_invalid_web_adapter_and_zero_budget_or_history() {
    let bad_adapter = NvManifest::parse_toml("[web]\nadapter = \"ftp\"\n").unwrap_err();
    assert!(matches!(
        bad_adapter,
        ManifestError::InvalidField { field: "web.adapter", .. }
    ));

    let zero_budget = NvManifest::parse_toml("[web]\nbudget = 0\n").unwrap_err();
    assert!(matches!(
        zero_budget,
        ManifestError::InvalidField { field: "web.brotli_budget_bytes", .. }
    ));

    let zero_hist = NvManifest::parse_toml("[web]\ndictionary_history = 0\n").unwrap_err();
    assert!(matches!(
        zero_hist,
        ManifestError::InvalidField { field: "web.dictionary_history", .. }
    ));
}
