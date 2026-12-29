//! `CountingAlloc` zero-allocation guards for `nativeview-image` dominant-color extraction and
//! WCAG AA contrast-safe [`CoverWashPalette`] synthesis across small, 4K, straight, premultiplied,
//! BGRA, and invalid buffers.

#[cfg(not(target_arch = "wasm32"))]
use nativeview_test_support::assert_counts_only_this_thread;
use nativeview_test_support::count_allocs;
use nativeview_image::{
    cover_wash_from_color, extract_cover_wash_palette, extract_dominant_color,
    try_extract_dominant_color, PixelFormat, WCAG_AA_MIN_CONTRAST,
};
use nativeview_abi::{wcag_contrast_ratio, ColorRgba};

nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_allocator_positive_control() {
    #[cfg(not(target_arch = "wasm32"))]
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![3u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(allocs > 0, "positive control must observe heap allocation");
}

#[test]
fn dominant_color_and_cover_wash_allocate_zero_bytes_across_all_formats_and_4k() {
    // Prepare test buffers outside the zero-alloc region.
    let single = [220u8, 60, 90, 255];
    let mut cover_256 = vec![248u8; 256 * 256 * 4];
    for y in 48..208 {
        for x in 48..208 {
            let off = (y * 256 + x) * 4;
            cover_256[off..off + 4].copy_from_slice(&[28, 144, 218, 255]);
        }
    }
    // 4K UHD frame (3840x2160 RGBA8) to guard adaptive subsampling zero-alloc behavior.
    let (w4k, h4k) = (3840u32, 2160u32);
    let mut uhd_4k = vec![0u8; (w4k as usize) * (h4k as usize) * 4];
    for px in uhd_4k.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[138, 72, 224, 255]);
    }

    let (pal_4k, allocs) = count_allocs(|| {
        let _ = std::hint::black_box(try_extract_dominant_color(&[], 0, 0, 0, PixelFormat::Rgba8));
        let _ = std::hint::black_box(extract_dominant_color(
            &single,
            1,
            1,
            4,
            PixelFormat::Rgba8,
        ));
        for fmt in [
            PixelFormat::Rgba8,
            PixelFormat::Bgra8,
            PixelFormat::PremultipliedRgba8,
            PixelFormat::PremultipliedBgra8,
        ] {
            let pal = extract_cover_wash_palette(&cover_256, 256, 256, 256 * 4, fmt);
            std::hint::black_box(pal);
        }
        let _ = std::hint::black_box(cover_wash_from_color(ColorRgba::rgb(255, 230, 0), false));
        extract_cover_wash_palette(&uhd_4k, w4k, h4k, (w4k * 4) as usize, PixelFormat::Rgba8)
    });

    assert_eq!(
        allocs, 0,
        "dominant-color extraction and CoverWashPalette synthesis must allocate 0 bytes, got {allocs}"
    );
    assert!(!pal_4k.is_fallback);
    assert_eq!(pal_4k.dominant, ColorRgba::rgb(138, 72, 224));
    assert!(
        wcag_contrast_ratio(pal_4k.light.wash_start, pal_4k.light.suggested_foreground)
            >= WCAG_AA_MIN_CONTRAST
    );
    assert!(
        wcag_contrast_ratio(pal_4k.dark.wash_start, pal_4k.dark.suggested_foreground)
            >= WCAG_AA_MIN_CONTRAST
    );
}
