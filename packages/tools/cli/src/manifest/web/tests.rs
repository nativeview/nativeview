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

    // Defaults: RFC 9842 dictionaries enabled by default, preconnect empty.
    let defaults = NvManifest::parse_toml("").expect("empty manifest");
    assert!(defaults.web.dictionaries);
    assert!(defaults.web.preconnect.is_empty());

    // Explicit opt-out of dictionaries and preconnect normalization.
    let custom = NvManifest::parse_toml(
        r#"
[web]
dictionaries = false
preconnect = ["wss://API.example.com:443/ws", "https://api.example.com/v1", "http://cdn.example.com:8080"]
"#,
    )
    .expect("custom web config");
    assert!(!custom.web.dictionaries);
    assert_eq!(
        custom.web.preconnect,
        vec![
            "https://api.example.com".to_owned(),
            "http://cdn.example.com:8080".to_owned(),
        ]
    );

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

    let bad_preconnect = NvManifest::parse_toml("[web]\npreconnect = [\"/relative\"]\n").unwrap_err();
    assert!(matches!(
        bad_preconnect,
        ManifestError::InvalidField { field: "web.preconnect", .. }
    ));
}

#[test]
fn parses_web_fonts_and_inline_font_threshold() {
    use nativeview_web_delivery::font::{DEFAULT_INLINE_FONT_MAX_BYTES, FontDisplay};

    let default_manifest = NvManifest::parse_toml("[web]\n").expect("default web");
    assert_eq!(default_manifest.web.inline_font_max_bytes, DEFAULT_INLINE_FONT_MAX_BYTES);
    assert!(default_manifest.web.fonts.is_empty());

    let manifest = NvManifest::parse_toml(
        r#"
[web]
inline_font_max_bytes = 16384

[[web.fonts]]
family = "Geist"
path = "fonts/geist.woff2"
weight = "100 900"
critical = true
unicode_range = "U+0000-00FF"

[[web.fonts]]
family = "JetBrains Mono"
path = "fonts/mono.woff2"
style = "italic"
display = "swap"
"#,
    )
    .expect("valid [web.fonts]");

    assert_eq!(manifest.web.inline_font_max_bytes, 16_384);
    assert_eq!(manifest.web.fonts.len(), 2);
    assert_eq!(manifest.web.fonts[0].family, "Geist");
    assert_eq!(manifest.web.fonts[0].path, "fonts/geist.woff2");
    assert_eq!(manifest.web.fonts[0].weight, "100 900");
    assert_eq!(manifest.web.fonts[0].style, "normal");
    assert!(manifest.web.fonts[0].critical);
    assert_eq!(manifest.web.fonts[0].display, None);
    assert_eq!(manifest.web.fonts[0].unicode_range.as_deref(), Some("U+0000-00FF"));

    assert_eq!(manifest.web.fonts[1].family, "JetBrains Mono");
    assert_eq!(manifest.web.fonts[1].style, "italic");
    assert!(!manifest.web.fonts[1].critical);
    assert_eq!(manifest.web.fonts[1].display, Some(FontDisplay::Swap));

    let bad_display = NvManifest::parse_toml(
        "[[web.fonts]]\nfamily = \"Geist\"\npath = \"fonts/geist.woff2\"\ndisplay = \"invalid\"\n",
    )
    .unwrap_err();
    assert!(matches!(
        bad_display,
        ManifestError::InvalidField { field: "web.fonts.display", .. }
    ));

    let bad_path = NvManifest::parse_toml(
        "[[web.fonts]]\nfamily = \"Geist\"\npath = \"../escape.woff2\"\n",
    )
    .unwrap_err();
    assert!(matches!(
        bad_path,
        ManifestError::InvalidField { field: "web.fonts.path", .. }
    ));
}

#[test]
fn parses_and_validates_web_engine() {
    use crate::manifest::WebEngine;

    assert_eq!(NvManifest::parse_toml("").unwrap().web.engine, WebEngine::Wasm);
    assert_eq!(
        NvManifest::parse_toml("[web]\nengine = \"dual\"\n").unwrap().web.engine,
        WebEngine::Dual
    );
    assert_eq!(
        NvManifest::parse_toml("[web]\nengine = \"js\"\n").unwrap().web.engine,
        WebEngine::Js
    );
    let bad = NvManifest::parse_toml("[web]\nengine = \"asmjs\"\n").unwrap_err();
    assert!(matches!(bad, ManifestError::InvalidField { field: "web.engine", .. }));
}

#[test]
fn parses_and_validates_web_optimize_std() {
    use crate::manifest::BuildStdMode;

    assert_eq!(NvManifest::parse_toml("").unwrap().web.optimize_std, BuildStdMode::Auto);
    assert_eq!(
        NvManifest::parse_toml("[web]\noptimize_std = \"auto\"\n").unwrap().web.optimize_std,
        BuildStdMode::Auto
    );
    assert_eq!(
        NvManifest::parse_toml("[web]\noptimize_std = true\n").unwrap().web.optimize_std,
        BuildStdMode::On
    );
    assert_eq!(
        NvManifest::parse_toml("[web]\noptimize_std = \"on\"\n").unwrap().web.optimize_std,
        BuildStdMode::On
    );
    assert_eq!(
        NvManifest::parse_toml("[web]\noptimize_std = false\n").unwrap().web.optimize_std,
        BuildStdMode::Off
    );
    assert_eq!(
        NvManifest::parse_toml("[web]\noptimize_std = \"off\"\n").unwrap().web.optimize_std,
        BuildStdMode::Off
    );
    let bad = NvManifest::parse_toml("[web]\noptimize_std = \"always\"\n").unwrap_err();
    assert!(matches!(bad, ManifestError::InvalidField { field: "web.optimize_std", .. }));
}
