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

#[test]
fn parses_and_emits_extended_web_pwa_manifest_and_validates_urls() {
    use crate::manifest::{ManifestAppInfo, WebPwaDisplay};

    let manifest = NvManifest::parse_toml(
        r##"
[app]
name = "Acme Studio"
icon = "assets/icon.png"

[web.pwa]
id = "/app/"
short_name = "Acme"
description = "Creative desktop & web studio"
start_url = "/app/?source=pwa"
scope = "/app/"
display = "minimal-ui"
theme_color = "#1a2b3c"
background_color = "#0f172a"
service_worker = true

[[web.pwa.icons]]
src = "icons/maskable-512.png"
sizes = "512x512"
purpose = "maskable"

[[web.pwa.icons]]
src = "icons/any-192.webp"
sizes = "192x192"
purpose = "any maskable"
"##,
    )
    .expect("valid [web.pwa]");

    let pwa = manifest.web.pwa.as_ref().expect("pwa section");
    assert_eq!(pwa.id.as_deref(), Some("/app/"));
    assert_eq!(pwa.short_name.as_deref(), Some("Acme"));
    assert_eq!(pwa.start_url.as_deref(), Some("/app/?source=pwa"));
    assert_eq!(pwa.scope.as_deref(), Some("/app/"));
    assert_eq!(pwa.display, Some(WebPwaDisplay::MinimalUi));
    assert_eq!(pwa.theme_color.as_deref(), Some("#1A2B3C"));
    assert_eq!(pwa.background_color.as_deref(), Some("#0F172A"));
    assert!(pwa.service_worker.is_some());
    assert_eq!(pwa.icons.len(), 2);
    assert_eq!(pwa.icons[0].mime_type.as_deref(), Some("image/png"));
    assert_eq!(pwa.icons[0].purpose.as_deref(), Some("maskable"));
    assert_eq!(pwa.icons[1].mime_type.as_deref(), Some("image/webp"));
    assert_eq!(pwa.icons[1].purpose.as_deref(), Some("any maskable"));

    let info = ManifestAppInfo::new("acme", "1.0.0", "acme");
    let emitted = manifest.emit_web_pwa_manifest_json(&info).expect("emit pwa json");
    let doc: serde_json::Value = serde_json::from_str(&emitted).expect("valid json");
    assert_eq!(doc["id"].as_str(), Some("/app/"));
    assert_eq!(doc["name"].as_str(), Some("Acme Studio"));
    assert_eq!(doc["short_name"].as_str(), Some("Acme"));
    assert_eq!(doc["description"].as_str(), Some("Creative desktop & web studio"));
    assert_eq!(doc["display"].as_str(), Some("minimal-ui"));
    assert_eq!(doc["start_url"].as_str(), Some("/app/?source=pwa"));
    assert_eq!(doc["scope"].as_str(), Some("/app/"));
    assert_eq!(doc["theme_color"].as_str(), Some("#1A2B3C"));
    assert_eq!(doc["background_color"].as_str(), Some("#0F172A"));
    let icons = doc["icons"].as_array().expect("icons array");
    // 2 auto-generated artwork icons (192, 512) + 2 configured icons = 4.
    assert_eq!(icons.len(), 4);
    assert_eq!(icons[0]["src"].as_str(), Some("nv-app-icon-192.png"));
    assert_eq!(icons[1]["src"].as_str(), Some("nv-app-icon-512.png"));
    assert_eq!(icons[2]["src"].as_str(), Some("icons/maskable-512.png"));
    assert_eq!(icons[2]["purpose"].as_str(), Some("maskable"));
    assert_eq!(icons[3]["purpose"].as_str(), Some("any maskable"));

    for bad_toml in [
        "[web.pwa]\nstart_url = \"javascript:alert(1)\"\n",
        "[web.pwa]\nstart_url = \"data:text/html,hi\"\n",
        "[web.pwa]\nstart_url = \"vbscript:msgbox(1)\"\n",
        "[web.pwa]\nscope = \"../escape\"\n",
        "[web.pwa]\nscope = \"/app/%2e%2e/escape\"\n",
        "[web.pwa]\nstart_url = \"/bad\\u0007ctrl\"\n",
        "[web.pwa]\nservice_worker = \"../evil-sw.js\"\n",
        "[[web.pwa.icons]]\nsrc = \"../secret.png\"\n",
        "[[web.pwa.icons]]\nsrc = \"icon.png\"\npurpose = \"evil\"\n",
    ] {
        assert!(
            NvManifest::parse_toml(bad_toml).is_err(),
            "must reject invalid PWA config:\n{bad_toml}"
        );
    }
}

#[test]
fn parses_web_images_section_and_rejects_invalid_values() {
    let manifest = NvManifest::parse_toml(
        r#"
[web.images]
widths = [1024, 320, 640, 320]
formats = ["webp", "avif"]
quality = 85
sources = ["images/hero.png", "images/card.jpg"]
"#,
    )
    .expect("valid [web.images]");
    let imgs = manifest.web.images.as_ref().expect("images");
    assert_eq!(imgs.widths, vec![320, 640, 1024]);
    assert!(imgs.emit_webp);
    assert!(imgs.emit_avif);
    assert_eq!(imgs.quality, 85);
    assert_eq!(imgs.sources, vec!["images/hero.png", "images/card.jpg"]);

    assert!(NvManifest::parse_toml("[web.images]\nwidths = [0]\n").is_err());
    assert!(NvManifest::parse_toml("[web.images]\nquality = 0\n").is_err());
    assert!(NvManifest::parse_toml("[web.images]\nformats = [\"bmp\"]\n").is_err());
    assert!(NvManifest::parse_toml("[web.images]\nsources = [\"../escape.png\"]\n").is_err());
}
