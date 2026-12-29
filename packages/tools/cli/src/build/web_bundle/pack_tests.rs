use super::*;

/// The glue pair `bindgen_web` writes for `stem` into `dir`.
fn glue(dir: &Path, stem: &str) -> Bindings {
    Bindings { entry_js: dir.join(format!("{stem}.js")), wasm: dir.join(format!("{stem}_bg.wasm")) }
}

const MINIMAL_WASM: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

fn write_fake_bindgen(dir: &Path, lib_name: &str) {
    let sn = dir.join("snippets/nv-mod-1234");
    fs::create_dir_all(&sn).expect("mkdir snippets");
    fs::write(sn.join("inline0.js"), "export function helper() { return 42; }\n")
        .expect("write snippet");
    fs::write(
        dir.join(format!("{lib_name}.js")),
        format!(
            r#"import {{ helper }} from "./snippets/nv-mod-1234/inline0.js";
export default async function init(url) {{
  if (!url) url = new URL("{lib_name}_bg.wasm", import.meta.url);
  return {{ url, v: helper() }};
}}
"#
        ),
    )
    .expect("write entry js");
    fs::write(dir.join(format!("{lib_name}_bg.wasm")), MINIMAL_WASM).expect("write wasm");
}

#[test]
fn release_web_pack_emits_hashed_single_js_wasm_sidecars_manifest_and_preloaded_html() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let raw_dir = tmp.path().join("raw-bindgen");
    let pwa_dir = tmp.path().join("pwa");
    let ext_dir = tmp.path().join("ext");
    fs::create_dir_all(&pwa_dir).expect("pwa");
    fs::create_dir_all(&ext_dir).expect("ext");
    write_fake_bindgen(&raw_dir, "demo_app");

    fs::write(
        pwa_dir.join("index.html"),
        r#"<!doctype html>
<html>
<head>
  <title>Demo</title>
</head>
<body>
  <script type="module">
    import init from "./pkg/demo_app.js";
    init();
  </script>
</body>
</html>
"#,
    )
    .expect("write index.html");

    let web_cfg = WebSection {
        dictionaries: true,
        ..WebSection::default()
    };
    let manifest =
        pack_release_web_pwa(&glue(&raw_dir, "demo_app"), &pwa_dir, "demo_app", &web_cfg, &[], None, None, true)
            .expect("pack release pwa");

    assert!(!pwa_dir.join("pkg").exists());
    assert!(!pwa_dir.join("assets/snippets").exists());
    assert!(pwa_dir.join("assets.manifest.json").is_file());

    let js_file = pwa_dir.join(&manifest.entry.path);
    let wasm_rec = manifest.wasm.as_ref().expect("wasm record");
    let wasm_file = pwa_dir.join(&wasm_rec.path);
    assert!(js_file.is_file());
    assert!(pwa_dir.join(format!("{}.br", manifest.entry.path)).is_file());
    assert!(pwa_dir.join(format!("{}.gz", manifest.entry.path)).is_file());
    assert!(wasm_file.is_file());
    assert!(pwa_dir.join(format!("{}.br", wasm_rec.path)).is_file());
    assert!(pwa_dir.join(format!("{}.gz", wasm_rec.path)).is_file());

    let js_code = fs::read_to_string(&js_file).expect("read packed js");
    assert!(!js_code.contains("./snippets/"));
    let hashed_wasm_name = Path::new(&wasm_rec.path)
        .file_name()
        .and_then(|n| n.to_str())
        .expect("wasm filename");
    assert!(js_code.contains(hashed_wasm_name), "missing rewritten wasm url in: {js_code}");

    let index_html = fs::read_to_string(pwa_dir.join("index.html")).expect("read index.html");
    let entry_url = manifest.entry_url("./");
    assert!(index_html.contains(&format!("import init from \"{entry_url}\";")));
    assert!(index_html.contains(&format!("<link rel=\"modulepreload\" href=\"{entry_url}\"")));
    assert!(index_html.contains(&format!(
        "<link rel=\"preload\" href=\"{}\" as=\"fetch\"",
        manifest.wasm_url("./").expect("wasm url")
    )));
    assert!(index_html.contains("<script type=\"speculationrules\">"));

    fs::write(
        ext_dir.join("popup.html"),
        "<!doctype html><html><head></head><body><script type=\"module\" src=\"./popup.js\"></script></body></html>",
    )
    .expect("write popup.html");
    fs::write(
        ext_dir.join("popup.js"),
        "import init from \"./pkg/demo_app.js\";\ninit();\n",
    )
    .expect("write popup.js");
    fs::write(ext_dir.join("background.js"), "console.log('sw');\n").expect("write sw");

    let ext_cfg = WebExtensionSection {
        name: Some("Demo".into()),
        popup: "popup.html".into(),
        service_worker: "background.js".into(),
        assets: vec!["popup.js".into()],
    };
    stage_release_extension_assets(&pwa_dir, &ext_dir, &manifest, "demo_app", &ext_cfg)
        .expect("stage release ext");

    assert!(ext_dir.join(&manifest.entry.path).is_file());
    assert!(ext_dir.join(&wasm_rec.path).is_file());
    assert!(!ext_dir.join(format!("{}.br", manifest.entry.path)).exists());
    let popup_js = fs::read_to_string(ext_dir.join("popup.js")).expect("read popup.js");
    assert!(popup_js.contains(&entry_url), "popup.js not rewritten: {popup_js}");
    let popup_html = fs::read_to_string(ext_dir.join("popup.html")).expect("read popup.html");
    assert!(popup_html.contains("rel=\"modulepreload\""));
    assert!(
        !popup_html.contains("speculationrules"),
        "MV3 extension popup must not receive inline speculationrules script: {popup_html}"
    );
}

#[test]
fn dev_web_pkg_flattens_snippets_fast_without_compression_or_hashing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg_dir = tmp.path().join("pkg");
    write_fake_bindgen(&pkg_dir, "dev_app");

    flatten_dev_web_pkg(&glue(&pkg_dir, "dev_app")).expect("flatten dev pkg");
    assert!(!pkg_dir.join("snippets").exists());
    let js = fs::read_to_string(pkg_dir.join("dev_app.js")).expect("read dev js");
    assert!(!js.contains("./snippets/"));
    assert!(js.contains("dev_app_bg.wasm"));
    assert!(!pkg_dir.join("dev_app.js.br").exists());
    assert!(!pkg_dir.join("dev_app.js.gz").exists());
}

#[test]
fn dictionary_history_is_namespaced_per_app_lib_name() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let state_root = tmp.path().join("state");
    let raw_a = tmp.path().join("raw-a");
    let raw_b = tmp.path().join("raw-b");
    let pwa_a = tmp.path().join("pwa-a");
    let pwa_b = tmp.path().join("pwa-b");
    fs::create_dir_all(&pwa_a).expect("pwa_a");
    fs::create_dir_all(&pwa_b).expect("pwa_b");
    write_fake_bindgen(&raw_a, "app_alpha");
    write_fake_bindgen(&raw_b, "app_beta");
    fs::write(
        raw_b.join("app_beta_bg.wasm"),
        [
            0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
            0x05, 0x03, 0x01, 0x00, 0x01,
            0x07, 0x05, 0x01, 0x01, b'm', 0x02, 0x00,
        ],
    )
    .expect("write beta wasm");

    let web_cfg = WebSection {
        dictionaries: true,
        ..WebSection::default()
    };
    let m_a = pack_release_web_pwa(
        &glue(&raw_a, "app_alpha"),
        &pwa_a,
        "app_alpha",
        &web_cfg,
        &[],
        Some(&state_root),
        None,
        true,
    )
    .expect("pack alpha");
    let m_b = pack_release_web_pwa(
        &glue(&raw_b, "app_beta"),
        &pwa_b,
        "app_beta",
        &web_cfg,
        &[],
        Some(&state_root),
        None,
        true,
    )
    .expect("pack beta");

    assert!(m_a.dictionaries.is_empty());
    assert!(
        m_b.dictionaries.is_empty(),
        "app_beta must not generate deltas against app_alpha's history"
    );
    assert!(state_root.join("nv-web-dict-history/app_alpha").is_dir());
    assert!(state_root.join("nv-web-dict-history/app_beta").is_dir());
}

#[test]
fn release_web_pack_wires_declared_web_fonts_into_manifest_html_and_headers() {
    use nativeview_cli::manifest::WebFontSpec;
    use nativeview_web_delivery::font::DEFAULT_INLINE_FONT_MAX_BYTES;

    let tmp = tempfile::tempdir().expect("tempdir");
    let raw_dir = tmp.path().join("raw-bindgen");
    let web_src = tmp.path().join("web");
    let pwa_dir = tmp.path().join("pwa");
    fs::create_dir_all(web_src.join("fonts")).expect("fonts dir");
    fs::create_dir_all(&pwa_dir).expect("pwa dir");
    write_fake_bindgen(&raw_dir, "font_app");

    fs::write(web_src.join("fonts/geist.woff2"), b"wOF2-small").expect("small font");
    let mut large_font = b"wOF2".to_vec();
    large_font.resize(DEFAULT_INLINE_FONT_MAX_BYTES + 64, 0x55);
    fs::write(web_src.join("fonts/display.woff2"), &large_font).expect("large font");

    fs::write(
        pwa_dir.join("index.html"),
        "<!doctype html><html><head><title>Fonts</title></head><body><script type=\"module\" src=\"./pkg/font_app.js\"></script></body></html>",
    )
    .expect("index.html");

    let web_cfg = WebSection {
        adapter: HostingAdapter::Cloudflare,
        fonts: vec![
            WebFontSpec {
                family: "Geist".to_owned(),
                path: "fonts/geist.woff2".to_owned(),
                weight: "100 900".to_owned(),
                style: "normal".to_owned(),
                critical: true,
                display: None,
                unicode_range: None,
            },
            WebFontSpec {
                family: "Display".to_owned(),
                path: "fonts/display.woff2".to_owned(),
                weight: "700".to_owned(),
                style: "normal".to_owned(),
                critical: true,
                display: None,
                unicode_range: None,
            },
        ],
        ..WebSection::default()
    };

    let manifest = pack_release_web_pwa(
        &glue(&raw_dir, "font_app"),
        &pwa_dir,
        "font_app",
        &web_cfg,
        &[web_src.as_path()],
        None,
        None,
        true,
    )
    .expect("pack release pwa with fonts");

    assert_eq!(manifest.fonts.len(), 2);
    assert!(manifest.fonts[0].is_inlined());
    let ext_display = manifest.fonts[1].external_asset().expect("external display");
    assert!(pwa_dir.join(&ext_display.path).is_file());

    let html = fs::read_to_string(pwa_dir.join("index.html")).expect("read index.html");
    assert!(!html.contains("<base "), "packed HTML should keep portable relative base: {html}");
    assert!(html.contains("<style data-nv-fonts>"), "{html}");
    assert!(html.contains("data:font/woff2;base64,"), "{html}");
    assert!(
        html.contains(&format!(
            "<link rel=\"preload\" href=\"./{}\" as=\"font\" type=\"font/woff2\" crossorigin fetchpriority=\"high\">",
            ext_display.path
        )),
        "{html}"
    );

    let headers = fs::read_to_string(pwa_dir.join("_headers")).expect("read _headers");
    assert!(headers.contains("rel=preload; as=font; type=font/woff2; crossorigin; fetchpriority=high"));
}

#[test]
fn release_web_pack_resizes_declared_web_images_and_registers_manifest_variants() {
    use nativeview_cli::manifest::WebImagesSection;
    use nativeview_web_pack::image_pipeline::codec::{RgbaFrame, encode_png};

    let tmp = tempfile::tempdir().expect("tempdir");
    let raw_dir = tmp.path().join("raw-bindgen");
    let web_src = tmp.path().join("web");
    let pwa_dir = tmp.path().join("pwa");
    let state_root = tmp.path().join("state");
    fs::create_dir_all(web_src.join("images")).expect("images dir");
    fs::create_dir_all(&pwa_dir).expect("pwa dir");
    write_fake_bindgen(&raw_dir, "img_app");

    let mut rgba = Vec::with_capacity(120 * 60 * 4);
    for y in 0..60u32 {
        for x in 0..120u32 {
            let r = ((x * 255) / 120) as u8;
            let g = ((y * 255) / 60) as u8;
            let b = (((x ^ y) * 19) & 0xFF) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    let frame = RgbaFrame { width: 120, height: 60, rgba };
    fs::write(web_src.join("images/hero.png"), encode_png(&frame).expect("png"))
        .expect("write hero.png");
    fs::write(
        pwa_dir.join("index.html"),
        "<!doctype html><html><head><title>Imgs</title></head><body><script type=\"module\" src=\"./pkg/img_app.js\"></script></body></html>",
    )
    .expect("index.html");

    let web_cfg = WebSection {
        images: Some(WebImagesSection {
            widths: vec![40, 80, 640],
            emit_webp: true,
            emit_avif: false,
            quality: 80,
            sources: vec!["images/hero.png".to_owned()],
        }),
        ..WebSection::default()
    };

    let manifest = pack_release_web_pwa(
        &glue(&raw_dir, "img_app"),
        &pwa_dir,
        "img_app",
        &web_cfg,
        &[web_src.as_path()],
        Some(&state_root),
        None,
        true,
    )
    .expect("pack release pwa with images");

    let hero = manifest.images.get("images/hero.png").expect("hero in AssetManifest::images");
    assert_eq!((hero.intrinsic_width, hero.intrinsic_height), (120, 60));
    assert_eq!(hero.available_widths(), vec![40, 80, 120]);
    assert!(hero.variants.iter().any(|v| v.mime == "image/png" && v.width == 40));
    assert!(hero.variants.iter().any(|v| v.mime == "image/png" && v.width == 80));
    for v in hero.variants.iter().filter(|v| v.mime == "image/webp") {
        let png_v = hero
            .variants
            .iter()
            .find(|p| p.mime == "image/png" && p.width == v.width)
            .expect("matching png width");
        assert!(
            v.raw_bytes < png_v.raw_bytes,
            "WebP variant must never bloat past PNG ({} >= {})",
            v.raw_bytes,
            png_v.raw_bytes
        );
    }
    for v in &hero.variants {
        assert!(pwa_dir.join(&v.path).is_file(), "missing emitted variant {}", v.path);
    }
}
