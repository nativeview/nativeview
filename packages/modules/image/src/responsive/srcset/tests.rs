use super::*;

#[test]
fn format_srcset_dedupes_forbids_mixing_and_never_leaves_trailing_comma() {
    let out = format_srcset(&[
        ImageCandidate::width("/img-400.webp", 400),
        ImageCandidate::width("/img-400-dup.webp", 400),
        ImageCandidate::density("/mixed.webp", 2.0),
        ImageCandidate::width("/img-800.webp", 800),
        ImageCandidate::width("/bad,comma.webp", 1200),
        ImageCandidate::width("/zero.webp", 0),
    ]);
    assert_eq!(out, "/img-400.webp 400w, /img-800.webp 800w");
    let tiny = format_srcset(&[
        ImageCandidate::density("/a.webp", 1.0),
        ImageCandidate::density("/tiny.webp", 0.0001),
    ]);
    assert_eq!(tiny, "/a.webp 1x");
}

#[test]
fn parse_and_sanitize_srcset_preserve_data_uris_and_reject_mixed_or_duplicate() {
    let parsed = parse_srcset("data:image/png;base64,iVBORw0KGgo= 1x, https://cdn.nv.dev/2x.webp 2x").unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].url, "data:image/png;base64,iVBORw0KGgo=");
    assert_eq!(parsed[0].descriptor, ImageDescriptor::Density(1.0));
    assert_eq!(parsed[1].url, "https://cdn.nv.dev/2x.webp");
    assert_eq!(parsed[1].descriptor, ImageDescriptor::Density(2.0));
    assert_eq!(parse_srcset("/a.webp 400w, /b.webp 2x"), Err(SrcsetError::MixedDescriptorFamilies));
    assert_eq!(parse_srcset("/a.webp 400w, /b.webp 400w"), Err(SrcsetError::DuplicateDescriptor));

    let sanitized = sanitize_srcset_with(
        "https://cdn.nv.dev/a.avif 480w, javascript:alert(1) 800w, asset://hero-960.webp 960w, /dup.webp 480w, /mixed.webp 2x",
        |u| {
            if u.starts_with("javascript:") { None }
            else if let Some(rel) = u.strip_prefix("asset://") { Some(Cow::Owned(format!("assets/{rel}"))) }
            else { Some(Cow::Borrowed(u)) }
        },
    );
    assert_eq!(sanitized, "https://cdn.nv.dev/a.avif 480w, assets/hero-960.webp 960w");
}

#[test]
fn select_responsive_candidate_covers_width_implicit_1x_explicit_1x_and_fractional_dpr() {
    let sizes = "(max-width: 600px) 100vw, (max-width: 1200px) 50vw, 400px";
    assert!((evaluate_sizes(sizes, 400.0, 16.0) - 400.0).abs() < 0.01);
    assert!((evaluate_sizes(sizes, 1000.0, 16.0) - 500.0).abs() < 0.01);
    assert!((evaluate_sizes(sizes, 1440.0, 16.0) - 400.0).abs() < 0.01);

    let w_cands = parse_srcset("/s.avif 400w, /m.avif 800w, /l.avif 1600w").unwrap();
    assert_eq!(select_responsive_candidate(&w_cands, "/fallback.png", Some(sizes), 1440.0, 2.0), "/m.avif");
    assert_eq!(select_responsive_candidate(&w_cands, "/fallback.png", Some(sizes), 1000.0, 2.0), "/l.avif");
    assert_eq!(select_responsive_candidate(&w_cands, "/fallback.png", None, 2000.0, 2.0), "/l.avif");
    assert_eq!(select_responsive_candidate(&[], "/fallback.png", Some(sizes), 1000.0, 2.0), "/fallback.png");

    // Implicit 1x from fallback_url (`src="/base.png" srcset="/retina.png 2x"`):
    let retina_only = parse_srcset("/retina.png 2x").unwrap();
    assert_eq!(select_responsive_candidate(&retina_only, "/base.png", None, 800.0, 1.0), "/base.png");
    assert_eq!(select_responsive_candidate(&retina_only, "/base.png", None, 800.0, 1.5), "/retina.png");
    assert_eq!(select_responsive_candidate(&retina_only, "/base.png", None, 800.0, 2.0), "/retina.png");

    // Explicit 1x overrides fallback_url at DPR 1.0; fractional 1.5x picks 1.5x.
    let explicit = parse_srcset("/one.png 1x, /mid.png 1.5x, /two.png 2x").unwrap();
    assert_eq!(select_responsive_candidate(&explicit, "/base.png", None, 800.0, 1.0), "/one.png");
    assert_eq!(select_responsive_candidate(&explicit, "/base.png", None, 800.0, 1.5), "/mid.png");
    assert_eq!(select_responsive_candidate(&explicit, "/base.png", None, 800.0, 3.0), "/two.png");
}

#[test]
fn resolve_validated_and_prepared_srcset_reject_unsafe_fallbacks_and_malformed_lists() {
    // Unsafe fallback with empty/malformed srcset yields None.
    assert_eq!(resolve_validated_image_source("javascript:alert(1)", "", None, 800.0, 1.0), None);
    assert_eq!(resolve_validated_image_source("//evil.example/a.png", "/a.png 400w, /b.png 2x", None, 800.0, 1.0), None);
    // Safe fallback survives malformed srcset.
    assert_eq!(
        resolve_validated_image_source("/safe.webp", "/a.png 400w, /b.png 2x", None, 800.0, 1.0),
        Some("/safe.webp")
    );
    // Mixed safe + unsafe candidates filter out unsafe schemes deterministically.
    let prepared = PreparedSrcset::parse(
        "javascript:alert(1)",
        "javascript:alert(2) 400w, /valid-800.avif 800w, file:///etc/passwd 1600w",
        Some("100vw"),
    );
    assert_eq!(prepared.select(400.0, 1.0), Some("/valid-800.avif"));
    assert_eq!(prepared.select(1200.0, 2.0), Some("/valid-800.avif"));
    assert_eq!(
        resolve_validated_image_source(
            "javascript:alert(1)",
            "javascript:alert(2) 400w, /valid-800.avif 800w",
            Some("100vw"),
            400.0,
            1.0,
        ),
        Some("/valid-800.avif")
    );
}
