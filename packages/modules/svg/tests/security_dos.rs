//! Security regression tests for DoS / OOM / cross-origin cache side-channel vulnerabilities in
//! `nativeview-svg`:
//! 1. Exponential `<use>` -> `<g>` expansion inside `<clipPath>` (and `<defs>` traversals).
//! 2. Per-thread markup cache byte accounting (actual parsed `SvgPicture` size + per-entry cap).
//! 3. Direct-FFI SVG service path bypassing the per-thread markup cache completely.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use nativeview_svg::spec::SvgHybrid;
use nativeview_svg::{DirectSvgEngine, SvgMarkupError, SvgPicture};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[test]
fn nested_clip_path_use_bomb_aborts_in_milliseconds() {
    // 8 levels * 32 <use> references = 32^8 ≈ 1.1e12 visits to an empty <g> if visits budget
    // is bypassed in collect_clip_children.
    let mut svg = String::with_capacity(16 * 1024);
    svg.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>"#);
    svg.push_str(r#"<g id="g8"/>"#);
    for lvl in (1..=7).rev() {
        let next = lvl + 1;
        let _ = write!(svg, r#"<g id="g{lvl}">"#);
        for _ in 0..32 {
            let _ = write!(svg, r##"<use href="#g{next}"/>"##);
        }
        svg.push_str("</g>");
    }
    svg.push_str(r#"<clipPath id="bomb">"#);
    for _ in 0..32 {
        svg.push_str(r##"<use href="#g1"/>"##);
    }
    svg.push_str(r#"</clipPath></defs><rect width="50" height="50" clip-path="url(#bomb)"/></svg>"#);

    let start = Instant::now();
    let err = SvgPicture::from_markup(&svg).expect_err("exponential clipPath <use> must fail");
    let elapsed = start.elapsed();
    assert_eq!(err, SvgMarkupError::TooLarge);
    assert!(
        elapsed < Duration::from_secs(2),
        "clipPath <use> bomb must abort within visits budget, took {elapsed:?}"
    );
}

#[test]
fn markup_cache_accounts_for_parsed_picture_bytes_and_skips_huge_expansions() {
    // 1. Warm a small icon in the per-thread cache.
    let small_icon = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M1 2L20 22"/></svg>"#;
    let _ = SvgPicture::from_markup(small_icon).expect("parse small icon");
    let (_, warm_small) = measure_allocs(|| SvgPicture::from_markup(small_icon).expect("cached"));
    assert_eq!(warm_small.allocs, 0, "small icon must be cached");

    // 2. Construct a tiny-markup SVG (~4 KB) that expands via <use> into > 256 KiB of parsed
    // VectorPathCmds (1000 cmds * 16 uses = 16,000 cmds * 28 bytes ≈ 448 KiB > MARKUP_CACHE_MAX_ENTRY_BYTES).
    let mut big_path = String::from("M0 0");
    for i in 1..=1000 {
        let _ = write!(big_path, "L{} {}", i % 50, (i / 50) % 50);
    }
    let mut huge_expanded = String::new();
    let _ = write!(
        huge_expanded,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><path id="p" d="{big_path}"/></defs>"#
    );
    for _ in 0..16 {
        huge_expanded.push_str(r##"<use href="#p"/>"##);
    }
    huge_expanded.push_str("</svg>");
    assert!(
        huge_expanded.len() < 16 * 1024,
        "input markup stays small while parsed expansion is > 400 KiB"
    );

    let (p1, allocs_1) =
        measure_allocs(|| SvgPicture::from_markup(&huge_expanded).expect("parse huge expanded"));
    assert!(allocs_1.allocs > 0);
    let (p2, allocs_2) =
        measure_allocs(|| SvgPicture::from_markup(&huge_expanded).expect("reparse huge expanded"));
    assert_eq!(p1.content_hash, p2.content_hash);
    assert!(
        allocs_2.allocs > 0,
        "huge parsed expansion (> per-entry cap) must bypass cache even though input markup is small"
    );

    // Small icon must NOT have been evicted by the skipped huge expansion!
    let (_, still_warm) = measure_allocs(|| SvgPicture::from_markup(small_icon).expect("still cached"));
    assert_eq!(
        still_warm.allocs, 0,
        "oversized expansion must not evict existing cached small icons"
    );

    // 3. Eviction by parsed byte budget (far fewer than 256 entries!):
    // Each medium SVG is ~2 KB markup but expands to ~180 KiB parsed (8 uses * 800 cmds * 28 B ≈ 179 KiB).
    // 10 distinct entries (~1.8 MiB parsed > 1 MiB MARKUP_CACHE_BYTES) must evict `small_icon`!
    let mut med_path = String::from("M0 0");
    for i in 1..=800 {
        let _ = write!(med_path, "L{} {}", i % 40, (i / 40) % 40);
    }
    for idx in 0..10 {
        let mut med_svg = String::new();
        let _ = write!(
            med_svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><path id="m" d="{med_path}"/></defs>"#
        );
        for j in 0..8 {
            let _ = write!(med_svg, r##"<use href="#m" x="{}" y="{}"/>"##, idx, j);
        }
        med_svg.push_str("</svg>");
        let _ = SvgPicture::from_markup(&med_svg).expect("parse medium expanded");
    }
    let (_, after_pressure) =
        measure_allocs(|| SvgPicture::from_markup(small_icon).expect("reparsed after byte eviction"));
    assert!(
        after_pressure.allocs > 0,
        "parsed byte budget must evict older entries well before 256 entries"
    );
}

#[test]
fn direct_ffi_svg_service_bypasses_thread_local_cache() {
    let unique_a = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 3L19 21"/></svg>"#;
    let unique_b = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 5L17 20"/></svg>"#;

    // 1. Parsing via DirectSvgEngine must NOT populate the thread-local cache used by from_markup.
    let bytes_a = DirectSvgEngine::parse_markup(unique_a).expect("direct parse_markup");
    assert!(DirectSvgEngine::validate_picture(&bytes_a));
    let bytes_b =
        DirectSvgEngine::parse_markup_bytes(unique_b.as_bytes()).expect("direct parse_markup_bytes");
    assert!(DirectSvgEngine::validate_picture(&bytes_b));

    let (_, cold_a) = measure_allocs(|| SvgPicture::from_markup(unique_a).expect("from_markup A"));
    assert!(
        cold_a.allocs > 0,
        "DirectSvgEngine::parse_markup must not warm SvgPicture::from_markup cache"
    );
    let (_, cold_b) = measure_allocs(|| SvgPicture::from_markup(unique_b).expect("from_markup B"));
    assert!(
        cold_b.allocs > 0,
        "DirectSvgEngine::parse_markup_bytes must not warm SvgPicture::from_markup cache"
    );

    // 2. Now `unique_a` IS warm in TLS cache. DirectSvgEngine must still bypass the cache
    // (no cross-origin cache hit / timing leak, and does not disturb cached entries).
    let (_, warm_a) = measure_allocs(|| SvgPicture::from_markup(unique_a).expect("warm A"));
    assert_eq!(warm_a.allocs, 0);

    let (_, direct_cold) =
        measure_allocs(|| DirectSvgEngine::parse_markup(unique_a).expect("direct uncached A"));
    // Cold parse builds roxmltree Document + VectorShape + Vec<u32> words, allocating much more
    // than merely serializing a cached picture.
    let (_, direct_uncached_ref) = measure_allocs(|| {
        let pic = SvgPicture::from_markup_uncached(unique_a).expect("uncached ref");
        std::hint::black_box(pic);
    });
    assert!(
        direct_cold.allocs >= direct_uncached_ref.allocs,
        "DirectSvgEngine must perform an uncached parse rather than reading from TLS cache (got {}, uncached ref {})",
        direct_cold.allocs,
        direct_uncached_ref.allocs
    );
}

#[test]
fn deeply_nested_elements_and_excessive_attributes_abort_before_roxmltree() {
    // 1. 65,000 nested <g> tags would stack-overflow roxmltree without pre-scanning.
    let mut deep = String::with_capacity(65_000 * 7 + 128);
    deep.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">"#);
    for _ in 0..65_000 {
        deep.push_str("<g>");
    }
    for _ in 0..65_000 {
        deep.push_str("</g>");
    }
    deep.push_str("</svg>");
    let start = Instant::now();
    assert_eq!(SvgPicture::from_markup(&deep), Err(SvgMarkupError::TooLarge));
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "65,000 nested <g> must fail in pre-scanner without stack overflow"
    );

    // 2. Single element with 2,500 short unique attributes would hit O(A^2) in roxmltree.
    let mut many_attrs = String::with_capacity(64 * 1024);
    many_attrs.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><g"#);
    for i in 0..2_500 {
        let _ = write!(many_attrs, r#" data-a{i}="1""#);
    }
    many_attrs.push_str("/></svg>");
    let start_a = Instant::now();
    assert_eq!(SvgPicture::from_markup(&many_attrs), Err(SvgMarkupError::TooLarge));
    assert!(
        start_a.elapsed() < Duration::from_secs(2),
        "2,500 attributes on one element must fail in pre-scanner"
    );
}

#[test]
fn use_attribute_reparse_and_comment_child_bombs_abort_within_work_budget() {
    // 1. <use> fanout targeting fill="none" <polyline> with ~200 KB of points + transform.
    let mut pts = String::with_capacity(200 * 1024);
    for i in 0..25_000 {
        if i > 0 {
            pts.push(' ');
        }
        let _ = write!(pts, "{},{}", i % 99, (i / 99) % 99);
    }
    let mut poly_bomb = String::with_capacity(pts.len() + 4096);
    let _ = write!(
        poly_bomb,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><polyline id="p" fill="none" points="{pts}"/></defs>"#
    );
    for _ in 0..100 {
        poly_bomb.push_str(r##"<use href="#p"/>"##);
    }
    poly_bomb.push_str("</svg>");

    let start = Instant::now();
    assert_eq!(SvgPicture::from_markup(&poly_bomb), Err(SvgMarkupError::TooLarge));
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "<use> fanout re-parsing huge polyline points must abort under work_bytes budget"
    );

    // 2. Thousands of comment/text children inside <use>, <clipPath>, and <linearGradient>.
    let comments = "<!---->".repeat(1_000);
    for (label, svg) in [
        (
            "use-comments",
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><defs><g id="c">{comments}</g></defs>{}</svg>"#,
                r##"<use href="#c"/>"##.repeat(100)
            ),
        ),
        (
            "clip-comments",
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><defs><clipPath id="cp">{comments}<rect width="5" height="5"/></clipPath></defs>{}</svg>"#,
                r##"<rect width="5" height="5" clip-path="url(#cp)"/>"##.repeat(100)
            ),
        ),
        (
            "grad-comments",
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><defs><linearGradient id="lg">{comments}<stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient></defs>{}</svg>"##,
                r##"<rect width="5" height="5" fill="url(#lg)"/>"##.repeat(100)
            ),
        ),
    ] {
        let t0 = Instant::now();
        assert_eq!(
            SvgPicture::from_markup(&svg),
            Err(SvgMarkupError::TooLarge),
            "{label} must charge non-element children against visits budget"
        );
        assert!(t0.elapsed() < Duration::from_secs(2), "{label} took too long");
    }
}
