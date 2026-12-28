use std::path::Path;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_fonts::*;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn build_synthetic_sfnt(
    family: &str,
    subfamily: &str,
    ps_name: &str,
    weight: u16,
    italic: bool,
    with_wght_axis: bool,
) -> Vec<u8> {
    // Build `head` (54 bytes), `OS/2` (78 bytes), `name`, and optional `fvar`.
    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    if italic {
        head[44..46].copy_from_slice(&2u16.to_be_bytes());
    }

    let mut os2 = vec![0u8; 78];
    os2[4..6].copy_from_slice(&weight.to_be_bytes());
    let fs_sel: u16 = if italic { 0x0001 } else { 0x0040 };
    os2[62..64].copy_from_slice(&fs_sel.to_be_bytes());

    let mut name_entries: Vec<(u16, Vec<u8>)> = vec![
        (1, family.encode_utf16().flat_map(u16::to_be_bytes).collect()),
        (2, subfamily.encode_utf16().flat_map(u16::to_be_bytes).collect()),
        (6, ps_name.encode_utf16().flat_map(u16::to_be_bytes).collect()),
    ];
    if with_wght_axis {
        name_entries.push((256, "Weight".encode_utf16().flat_map(u16::to_be_bytes).collect()));
    }
    let storage_off = (6 + name_entries.len() * 12) as u16;
    let mut name = Vec::new();
    name.extend_from_slice(&0u16.to_be_bytes());
    name.extend_from_slice(&(name_entries.len() as u16).to_be_bytes());
    name.extend_from_slice(&storage_off.to_be_bytes());
    let mut string_storage = Vec::new();
    for (id, encoded) in &name_entries {
        let off = string_storage.len() as u16;
        let len = encoded.len() as u16;
        name.extend_from_slice(&3u16.to_be_bytes()); // Windows
        name.extend_from_slice(&1u16.to_be_bytes()); // Unicode BMP
        name.extend_from_slice(&0x0409u16.to_be_bytes()); // en-US
        name.extend_from_slice(&id.to_be_bytes());
        name.extend_from_slice(&len.to_be_bytes());
        name.extend_from_slice(&off.to_be_bytes());
        string_storage.extend_from_slice(encoded);
    }
    name.extend_from_slice(&string_storage);

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2),
        (*b"head", head),
        (*b"name", name),
    ];
    if with_wght_axis {
        let mut fvar = Vec::new();
        fvar.extend_from_slice(&1u16.to_be_bytes()); // major
        fvar.extend_from_slice(&0u16.to_be_bytes()); // minor
        fvar.extend_from_slice(&16u16.to_be_bytes()); // axesArrayOffset
        fvar.extend_from_slice(&2u16.to_be_bytes()); // reserved
        fvar.extend_from_slice(&1u16.to_be_bytes()); // axisCount
        fvar.extend_from_slice(&20u16.to_be_bytes()); // axisSize
        fvar.extend_from_slice(&0u16.to_be_bytes()); // instanceCount
        fvar.extend_from_slice(&0u16.to_be_bytes()); // instanceSize
        // Axis record (20 bytes): wght 100..900 default 400, nameID 256
        fvar.extend_from_slice(b"wght");
        fvar.extend_from_slice(&(100i32 << 16).to_be_bytes());
        fvar.extend_from_slice(&(400i32 << 16).to_be_bytes());
        fvar.extend_from_slice(&(900i32 << 16).to_be_bytes());
        fvar.extend_from_slice(&0u16.to_be_bytes());
        fvar.extend_from_slice(&256u16.to_be_bytes());
        tables.push((*b"fvar", fvar));
    }
    tables.sort_by_key(|(tag, _)| *tag);

    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // TrueType sfnt
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());

    let mut next_off = (12 + tables.len() * 16) as u32;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&next_off.to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        next_off += (data.len() as u32 + 3) & !3;
    }
    for (_, data) in tables {
        out.extend_from_slice(&data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

#[test]
fn inspect_synthetic_and_real_bundled_variable_fonts() {
    let synth = build_synthetic_sfnt("Studio Sans", "Bold Italic", "StudioSans-BoldItalic", 700, true, true);
    let (fmt, allocs) = count_allocs(|| validate_font_container(&synth));
    assert_eq!(fmt, Ok(FontFormat::TrueType));
    assert_eq!(allocs, 0);

    let meta = inspect_font(&synth).expect("inspect synthetic");
    assert_eq!(meta.family, "Studio Sans");
    assert_eq!(meta.subfamily, "Bold Italic");
    assert_eq!(meta.postscript_name, "StudioSans-BoldItalic");
    assert_eq!(meta.weight, 700);
    assert_eq!(meta.style, FontStyle::Italic);
    assert_eq!(meta.units_per_em, 1000);
    assert!(meta.is_variable);
    assert_eq!(meta.axes.len(), 1);
    assert_eq!(meta.axes[0].tag, "wght");
    assert_eq!(meta.axes[0].name, "Weight");
    assert_eq!(meta.axes[0].min_value, 100.0);
    assert_eq!(meta.axes[0].default_value, 400.0);
    assert_eq!(meta.axes[0].max_value, 900.0);

    // Inspect the real InterVariable.ttf bundled in the workspace.
    let inter_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/export-fonts/assets/InterVariable.ttf");
    if inter_path.is_file() {
        let inter_bytes = std::fs::read(&inter_path).expect("read InterVariable.ttf");
        let inter = inspect_font(&inter_bytes).expect("inspect InterVariable.ttf");
        assert_eq!(inter.format, FontFormat::TrueType);
        assert!(inter.family.contains("Inter"), "family={}", inter.family);
        assert!(inter.is_variable);
        assert!(inter.axes.iter().any(|a| a.tag == "wght"));
        assert!(inter.units_per_em > 0);
    }
}

#[test]
fn inspector_is_fuzz_safe_against_truncated_and_hostile_bytes() {
    let synth = build_synthetic_sfnt("Safe", "Regular", "Safe-Regular", 400, false, true);
    for len in 0..synth.len() {
        let _ = inspect_font(&synth[..len]);
    }
    let hostile: &[&[u8]] = &[
        b"",
        b"NOPE",
        b"ttcf\x00\x01\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff",
        b"\x00\x01\x00\x00\xff\xff\x00\x00\x00\x00\x00\x00",
        b"OTTO\x00\x01\x00\x00\x00\x00\x00\x00name\x00\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff",
        b"wOF2\x00\x01\x00\x00",
    ];
    for &buf in hostile {
        let _ = inspect_font(buf);
    }
    // Valid WOFF2 48-byte container header is recognized cleanly.
    let mut woff2 = vec![0u8; 48];
    woff2[0..4].copy_from_slice(b"wOF2");
    assert_eq!(inspect_font(&woff2).expect("woff2").format, FontFormat::Woff2);
}

#[test]
fn direct_client_registers_lists_and_unregisters_fonts() {
    let host = Arc::new(MemoryFonts::default());
    let ops = box_fonts_host_ops(host.clone());
    let client =
        DirectFontsClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("direct fonts client");

    // Warm up one call so any first-call thread-local scratch buffer is initialized before
    // asserting 0 steady-state allocations across 64 calls.
    let _ = client.capabilities().expect("warmup caps");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let caps = std::hint::black_box(client.capabilities()).expect("caps");
            assert!(caps.register_bytes && caps.unregister);
        }
    });
    assert_eq!(allocs, 0);

    let synth = build_synthetic_sfnt("Brand Serif", "Regular", "BrandSerif-Regular", 500, false, false);
    let result = Arc::new(Mutex::new(None));
    let out = result.clone();
    client.register_bytes(
        "",
        &synth,
        Box::new(move |r| *out.lock().expect("lock") = Some(r)),
    );
    let reg = result
        .lock()
        .expect("lock")
        .take()
        .expect("done")
        .expect("registered");
    assert_eq!(reg.family, "Brand Serif");
    assert_eq!(reg.weight, 500);
    assert_eq!(client.list_registered().expect("list").len(), 1);

    client.unregister(reg.handle).expect("unregister");
    assert!(client.list_registered().expect("empty").is_empty());
    assert_eq!(client.unregister(reg.handle), Err(NvModStatus::NotFound));

    // Reject garbage bytes cleanly.
    let bad = Arc::new(Mutex::new(None));
    let bad_out = bad.clone();
    client.register_bytes(
        "Bad",
        b"not a font",
        Box::new(move |r| *bad_out.lock().expect("lock") = Some(r)),
    );
    assert_eq!(*bad.lock().expect("lock"), Some(Err(NvModStatus::Codec)));
}

#[test]
fn google_fonts_css2_subsetting_and_web_pack_manifest_helper() {
    let mut req = GoogleFontRequest::variable("Plus Jakarta Sans", 200, 800);
    req.include_italic = true;
    req.subset_text = Some("Hello!".into());
    let url = req.css2_url();
    assert!(url.starts_with("https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:ital,wght@0,200..800;1,200..800&display=swap&text="));

    let sample_css = r#"
/* cyrillic */
@font-face {
  font-family: 'Inter';
  font-style: normal;
  font-weight: 100 900;
  font-display: swap;
  src: url(https://fonts.gstatic.com/s/inter/v18/cyrillic.woff2) format('woff2');
  unicode-range: U+0400-045F;
}
/* latin */
@font-face {
  font-family: 'Inter';
  font-style: normal;
  font-weight: 100 900;
  font-display: swap;
  src: url(https://fonts.gstatic.com/s/inter/v18/latin.woff2) format('woff2');
  unicode-range: U+0000-00FF;
}
"#;
    let rules = parse_google_fonts_css(sample_css);
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].subset.as_deref(), Some("cyrillic"));
    assert_eq!(rules[1].subset.as_deref(), Some("latin"));

    let latin_only = filter_rules_for_text(&rules, "Hello NativeView!");
    assert_eq!(latin_only.len(), 1);
    assert_eq!(latin_only[0].subset.as_deref(), Some("latin"));

    assert_eq!(unicode_range_for_text("ABC!"), "U+0021, U+0041-0043");

    let synth = build_synthetic_sfnt("Brand Sans", "Regular", "BrandSans-Var", 400, false, true);
    let mut manifest = FontManifest::default();
    let entry = manifest
        .add_bytes(
            "Fallback",
            "fonts/brand-sans.ttf",
            "/assets/brand-sans.ttf",
            &synth,
            true,
            FontDisplayPolicy::Block,
            Some(UNICODE_RANGE_ASCII.into()),
        )
        .expect("add bytes");
    assert_eq!(entry.family, "Brand Sans");
    assert_eq!(entry.weight, "100 900");

    let css = manifest.render_css();
    assert!(css.contains("font-family: 'Brand Sans';"));
    assert!(css.contains("font-weight: 100 900;"));
    assert!(css.contains("unicode-range: U+0020-007E;"));
    assert!(manifest.render_preload_links().contains("rel=\"preload\" as=\"font\""));
    assert!(manifest.to_json().contains("\"family\":\"Brand Sans\""));
}

#[test]
fn manifest_escapes_css_and_html_injection_payloads() {
    let hostile_font = build_synthetic_sfnt(
        "Evil'\"} </style><script>alert(1)</script>\nbody{display:none}",
        "Regular",
        "Evil-Regular",
        400,
        false,
        false,
    );
    let mut manifest = FontManifest::default();
    manifest
        .add_bytes(
            "Fallback",
            "fonts/evil.ttf",
            "/assets/a'\")}</style><script>x</script>\r\n.ttf",
            &hostile_font,
            true,
            FontDisplayPolicy::Swap,
            Some("U+0020-007E, } body { background: red }".into()),
        )
        .expect("add hostile font");

    let css = manifest.render_css();
    assert!(!css.contains("</style>"));
    assert!(!css.contains("<script>"));
    assert!(!css.contains("body{display:none}"));
    assert!(!css.contains("background: red"));
    assert!(css.contains("unicode-range: U+0020-007E;"));
    assert!(!css.contains('\r'));

    let links = manifest.render_preload_links();
    assert!(!links.contains("<script>"));
    assert!(links.contains("&lt;script&gt;"));
    assert!(links.contains("&quot;"));
    assert!(!links.contains('\r'));
}
