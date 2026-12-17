//! Placement math: CSS `object-fit` / `object-position` / `object-view-box` semantics, edge cases,
//! the cross-language parity fixture (`tests/golden/framing.txt`, read by the C++, Swift, Java and
//! Dart mirrors), and the zero-allocation guard.

use std::path::Path;

use nativeview_media_fit::{
    compute_matrix_sampling_flags, compute_placement, compute_placement_scaled,
    compute_scaled_dimensions, resolve_sampling_mode, Framing, ImageFit, ImagePlacement,
    ImageSampling, ObjectPosition, ResolvedSampling, ViewBox,
};
use nativeview_test_support::golden::assert_text_golden;
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

const FITS: [ImageFit; 5] =
    [ImageFit::Cover, ImageFit::Contain, ImageFit::Fill, ImageFit::None, ImageFit::ScaleDown];

fn place(box_: [f32; 4], img: (f32, f32), framing: impl Into<Framing>) -> Option<ImagePlacement> {
    compute_placement(box_[0], box_[1], box_[2], box_[3], img.0, img.1, framing)
}

fn rects(p: ImagePlacement) -> ([f32; 4], [f32; 4], [f32; 4]) {
    (
        [p.src_x, p.src_y, p.src_w, p.src_h],
        [p.dst_x, p.dst_y, p.dst_w, p.dst_h],
        [p.image_x, p.image_y, p.image_w, p.image_h],
    )
}

/// Every placement maps `src` onto `dst` by the same scale and offset as the whole image onto
/// `image_*`, keeps `dst` inside the box, and `src` inside the image.
fn assert_consistent(box_: [f32; 4], img: (f32, f32), p: ImagePlacement) {
    let (sx, sy) = (p.image_w / img.0, p.image_h / img.1);
    let eps = |v: f32| 1e-3 * v.abs().max(1.0);
    assert!((p.dst_x - (p.image_x + p.src_x * sx)).abs() <= eps(p.dst_x), "{p:?}");
    assert!((p.dst_y - (p.image_y + p.src_y * sy)).abs() <= eps(p.dst_y), "{p:?}");
    assert!((p.dst_w - p.src_w * sx).abs() <= eps(p.dst_w), "{p:?}");
    assert!((p.dst_h - p.src_h * sy).abs() <= eps(p.dst_h), "{p:?}");
    assert!(p.dst_x >= box_[0] - eps(box_[0]) && p.dst_x + p.dst_w <= box_[0] + box_[2] + eps(box_[2]), "{p:?}");
    assert!(p.dst_y >= box_[1] - eps(box_[1]) && p.dst_y + p.dst_h <= box_[1] + box_[3] + eps(box_[3]), "{p:?}");
    assert!(p.src_x >= 0.0 && p.src_x + p.src_w <= img.0 + eps(img.0), "{p:?}");
    assert!(p.src_y >= 0.0 && p.src_y + p.src_h <= img.1 + eps(img.1), "{p:?}");
    assert!(p.dst_w > 0.0 && p.dst_h > 0.0 && p.src_w > 0.0 && p.src_h > 0.0, "{p:?}");
}

#[test]
fn plain_fits_match_css_object_fit() {
    let b = [10.0, 20.0, 100.0, 100.0];
    let cover = place(b, (200.0, 100.0), ImageFit::Cover).unwrap();
    assert_eq!(rects(cover), ([50.0, 0.0, 100.0, 100.0], [10.0, 20.0, 100.0, 100.0], [-40.0, 20.0, 200.0, 100.0]));
    let contain = place(b, (200.0, 100.0), ImageFit::Contain).unwrap();
    assert_eq!(rects(contain), ([0.0, 0.0, 200.0, 100.0], [10.0, 45.0, 100.0, 50.0], [10.0, 45.0, 100.0, 50.0]));
    let fill = place(b, (200.0, 100.0), ImageFit::Fill).unwrap();
    assert_eq!(rects(fill), ([0.0, 0.0, 200.0, 100.0], b, b));
    let none = place([0.0, 0.0, 100.0, 100.0], (300.0, 200.0), ImageFit::None).unwrap();
    assert_eq!(rects(none), ([100.0, 50.0, 100.0, 100.0], [0.0, 0.0, 100.0, 100.0], [-100.0, -50.0, 300.0, 200.0]));
    let small = place([0.0, 0.0, 100.0, 100.0], (40.0, 20.0), ImageFit::ScaleDown).unwrap();
    assert_eq!(rects(small).1, [30.0, 40.0, 40.0, 20.0]);
    let big = place([0.0, 0.0, 100.0, 100.0], (200.0, 100.0), ImageFit::ScaleDown).unwrap();
    assert_eq!(rects(big).1, [0.0, 25.0, 100.0, 50.0]);
    // A bare fit and a plain `Framing` are the same thing.
    for fit in FITS {
        assert_eq!(place(b, (37.0, 91.0), fit), place(b, (37.0, 91.0), Framing::new(fit)));
        assert!(Framing::new(fit).is_plain());
    }
}

#[test]
fn position_aligns_the_fitted_content() {
    let b = [0.0, 0.0, 100.0, 100.0];
    let at = |fit, x, y| rects(place(b, (200.0, 100.0), Framing::new(fit).with_position(ObjectPosition::new(x, y))).unwrap());
    // Contain: the 100x50 letterbox moves along the free axis only.
    assert_eq!(at(ImageFit::Contain, 0.0, 0.0).1, [0.0, 0.0, 100.0, 50.0]);
    assert_eq!(at(ImageFit::Contain, 0.0, 1.0).1, [0.0, 50.0, 100.0, 50.0]);
    assert_eq!(at(ImageFit::Contain, 1.0, 0.25).1, [0.0, 12.5, 100.0, 50.0]);
    // Cover: the crop window slides across the overflowing axis.
    assert_eq!(at(ImageFit::Cover, 0.0, 0.5).0, [0.0, 0.0, 100.0, 100.0]);
    assert_eq!(at(ImageFit::Cover, 1.0, 0.5).0, [100.0, 0.0, 100.0, 100.0]);
    assert_eq!(at(ImageFit::Cover, 0.25, 0.5).0, [25.0, 0.0, 100.0, 100.0]);
    // Past the edge (CSS `object-position: 150%`): part of the box stays empty.
    let past = at(ImageFit::Contain, 0.5, 1.5);
    assert_eq!(past.1, [0.0, 75.0, 100.0, 25.0]);
    assert_eq!(past.0, [0.0, 0.0, 200.0, 50.0]);
    // Fill has no free space: position is a no-op.
    assert_eq!(at(ImageFit::Fill, 0.0, 1.0), at(ImageFit::Fill, 0.5, 0.5));
    // Non-finite components center.
    assert_eq!(at(ImageFit::Contain, f32::NAN, f32::INFINITY), at(ImageFit::Contain, 0.5, 0.5));
    assert!(Framing::new(ImageFit::Cover).with_position(ObjectPosition::new(f32::NAN, 0.5)).is_plain());
    assert!(!Framing::new(ImageFit::Cover).with_position(ObjectPosition::TOP).is_plain());
}

#[test]
fn view_box_crops_before_fitting() {
    let b = [0.0, 0.0, 100.0, 100.0];
    let img = (400.0, 200.0);
    let vb = |fit, v: ViewBox| rects(place(b, img, Framing::new(fit).with_view_box(v)).unwrap());
    // Square crop at (200, 50) of size 100x100 px, fitted into a square: a 1:1 copy region.
    let face = ViewBox::from_px(200.0, 50.0, 100.0, 100.0, img.0, img.1);
    for fit in FITS {
        let (src, dst, image) = vb(fit, face);
        assert_eq!(src, [200.0, 50.0, 100.0, 100.0], "{fit:?}");
        assert_eq!(dst, b, "{fit:?}");
        assert_eq!(image, [-200.0, -50.0, 400.0, 200.0], "{fit:?}");
    }
    // Contain of a wide crop letterboxes it; image pixels outside the crop never show.
    let strip = ViewBox::new(0.0, 0.0, 0.5, 0.25); // 200x50 px
    let (src, dst, image) = vb(ImageFit::Contain, strip);
    assert_eq!(src, [0.0, 0.0, 200.0, 50.0]);
    assert_eq!(dst, [0.0, 37.5, 100.0, 25.0]);
    assert_eq!(image, [0.0, 37.5, 200.0, 100.0]);
    // Cover of the same crop zooms to the crop's height and centers horizontally inside it.
    let (src, dst, _) = vb(ImageFit::Cover, strip);
    assert_eq!(src, [75.0, 0.0, 50.0, 50.0]);
    assert_eq!(dst, b);
    // Fill stretches the crop.
    let (src, dst, image) = vb(ImageFit::Fill, strip);
    assert_eq!((src, dst), ([0.0, 0.0, 200.0, 50.0], b));
    assert_eq!(image, [0.0, 0.0, 200.0, 400.0]);
    // None draws the crop at natural size, centered; ScaleDown shrinks only crops larger than the box.
    assert_eq!(vb(ImageFit::None, ViewBox::from_px(0.0, 0.0, 40.0, 20.0, 400.0, 200.0)).1, [30.0, 40.0, 40.0, 20.0]);
    assert_eq!(vb(ImageFit::ScaleDown, ViewBox::from_px(0.0, 0.0, 40.0, 20.0, 400.0, 200.0)).1, [30.0, 40.0, 40.0, 20.0]);
    assert_eq!(vb(ImageFit::ScaleDown, strip).1, [0.0, 37.5, 100.0, 25.0]);
}

#[test]
fn view_box_past_the_image_stays_transparent() {
    let b = [0.0, 0.0, 100.0, 100.0];
    // The view box spans twice the image width, starting half an image to the left.
    let v = Framing::new(ImageFit::Fill).with_view_box(ViewBox::new(-0.5, 0.0, 2.0, 1.0));
    let (src, dst, image) = rects(place(b, (50.0, 50.0), v).unwrap());
    assert_eq!(src, [0.0, 0.0, 50.0, 50.0]);
    assert_eq!(dst, [25.0, 0.0, 50.0, 100.0]);
    assert_eq!(image, [25.0, 0.0, 50.0, 100.0]);
    // Entirely beside the image: nothing to draw.
    let off = Framing::new(ImageFit::Cover).with_view_box(ViewBox::new(1.0, 0.0, 0.5, 1.0));
    assert_eq!(place(b, (50.0, 50.0), off), None);
    let touching = Framing::new(ImageFit::Cover).with_view_box(ViewBox::new(-1.0, -1.0, 1.0, 1.0));
    assert_eq!(place(b, (50.0, 50.0), touching), None);
}

#[test]
fn degenerate_view_boxes_and_inputs() {
    let b = [0.0, 0.0, 100.0, 100.0];
    for v in [
        ViewBox::new(0.0, 0.0, 0.0, 1.0),
        ViewBox::new(0.0, 0.0, 1.0, 0.0),
        ViewBox::new(0.5, 0.5, -0.25, 0.25),
        ViewBox::new(0.0, 0.0, -0.0, 1.0),
    ] {
        for fit in FITS {
            assert_eq!(place(b, (64.0, 64.0), Framing::new(fit).with_view_box(v)), None, "{v:?} {fit:?}");
        }
    }
    // Non-finite view boxes frame the whole image.
    for v in [ViewBox::new(f32::NAN, 0.0, 0.5, 0.5), ViewBox::new(0.0, 0.0, f32::INFINITY, 1.0)] {
        assert!(v.is_full());
        for fit in FITS {
            assert_eq!(place(b, (64.0, 32.0), Framing::new(fit).with_view_box(v)), place(b, (64.0, 32.0), fit));
        }
    }
    for (box_, img) in [
        ([0.0, 0.0, 0.0, 100.0], (10.0, 10.0)),
        ([0.0, 0.0, 100.0, -1.0], (10.0, 10.0)),
        ([f32::NAN, 0.0, 100.0, 100.0], (10.0, 10.0)),
        ([0.0, f32::INFINITY, 100.0, 100.0], (10.0, 10.0)),
        ([0.0, 0.0, 100.0, 100.0], (0.0, 10.0)),
        ([0.0, 0.0, 100.0, 100.0], (10.0, -10.0)),
        ([0.0, 0.0, 100.0, 100.0], (f32::NAN, 10.0)),
        ([f32::MAX, 0.0, f32::MAX, 100.0], (100.0, 100.0)),
        ([f32::MAX, f32::MAX, 1e-30, 1e-30], (10.0, 10.0)),
    ] {
        for fit in FITS {
            assert_eq!(place(box_, img, fit), None, "{box_:?} {img:?} {fit:?}");
        }
    }
    // Extreme zoom stays finite and consistent.
    let deep = Framing::new(ImageFit::Cover).with_view_box(ViewBox::new(0.5, 0.5, 1e-6, 1e-6));
    let p = place(b, (4096.0, 4096.0), deep).unwrap();
    assert_consistent(b, (4096.0, 4096.0), p);
    let p = place([0.0, 0.0, f32::MAX / 4.0, 1e-30], (1.0, 1.0), ImageFit::Cover);
    assert!(p.is_none_or(|p| rects(p).0.iter().all(|v| v.is_finite())));
}

#[test]
fn scaled_textures_keep_natural_layout() {
    let framing = Framing::new(ImageFit::Cover).with_view_box(ViewBox::new(0.5, 0.0, 0.5, 1.0));
    let natural = compute_placement(0.0, 0.0, 100.0, 100.0, 400.0, 200.0, framing).unwrap();
    let scaled = compute_placement_scaled(0.0, 0.0, 100.0, 100.0, 400, 200, 100, 50, framing).unwrap();
    assert_eq!(rects(natural).0, [200.0, 0.0, 200.0, 200.0]);
    assert_eq!(rects(scaled).0, [50.0, 0.0, 50.0, 50.0]);
    assert_eq!((rects(natural).1, rects(natural).2), (rects(scaled).1, rects(scaled).2));
    assert_eq!(compute_placement_scaled(0.0, 0.0, 100.0, 100.0, 400, 200, 0, 50, framing), None);
    assert_eq!(compute_placement_scaled(0.0, 0.0, 100.0, 100.0, 0, 200, 10, 50, framing), None);
}

#[test]
fn view_box_constructors_and_decode_targets() {
    assert_eq!(ViewBox::inset(0.1, 0.2, 0.3, 0.4), ViewBox::new(0.4, 0.1, 1.0 - 0.4 - 0.2, 1.0 - 0.1 - 0.3));
    assert_eq!(ViewBox::from_px(1.0, 2.0, 3.0, 4.0, 0.0, 10.0), ViewBox::FULL);
    assert_eq!(ViewBox::from_px(1.0, 2.0, 3.0, 4.0, f32::NAN, 10.0), ViewBox::FULL);
    assert_eq!(ViewBox::grid_cell(0, 4, 0, 0), ViewBox::FULL);
    assert_eq!(ViewBox::grid_cell(4, 2, 3, 1), ViewBox::new(0.75, 0.5, 0.25, 0.5));
    assert_eq!(ViewBox::default(), ViewBox::FULL);
    assert_eq!(ViewBox::new(0.0, 0.0, 0.5, 0.25).decode_target(100.0, 100.0), (200.0, 400.0));
    assert_eq!(ViewBox::new(-1.0, 0.0, 3.0, 0.5).decode_target(100.0, 100.0), (100.0, 200.0));
    assert_eq!(ViewBox::new(0.0, 0.0, 0.0, 0.5).decode_target(100.0, 100.0), (100.0, 100.0));
    assert_eq!(ViewBox::new(f32::NAN, 0.0, 0.5, 0.5).decode_target(10.0, 20.0), (10.0, 20.0));
    assert_eq!(ViewBox::new(0.0, 0.0, 2.0, 2.0).resolve(10.0, 10.0), Some([0.0, 0.0, 20.0, 20.0]));
    assert_eq!(ViewBox::new(0.0, 0.0, 0.0, 2.0).resolve(10.0, 10.0), None);
}

/// Deterministic cases covering every fit x position x view box x aspect combination.
fn parity_cases() -> Vec<([f32; 4], (f32, f32), Framing)> {
    let boxes = [[0.0, 0.0, 100.0, 100.0], [12.5, -8.0, 160.0, 90.0], [0.0, 0.0, 30.0, 200.0]];
    let images = [(400.0, 200.0), (64.0, 64.0), (50.0, 300.0)];
    let positions = [ObjectPosition::CENTER, ObjectPosition::TOP_LEFT, ObjectPosition::new(1.0, 0.25), ObjectPosition::new(-0.5, 1.5)];
    let view_boxes = [
        ViewBox::FULL,
        ViewBox::new(0.25, 0.25, 0.5, 0.5),
        ViewBox::grid_cell(4, 1, 3, 0),
        ViewBox::new(-0.25, 0.1, 1.5, 0.5),
        ViewBox::new(0.9, 0.9, 0.5, 0.5),
        ViewBox::new(0.0, 0.0, 0.0, 1.0),
    ];
    let mut out = Vec::new();
    let mut i = 0usize;
    for fit in FITS {
        for v in view_boxes {
            for pos in positions {
                // Rotate box/image pairs so every combination of fit/view box/position meets
                // several aspect ratios without a full cartesian product.
                let b = boxes[i % boxes.len()];
                let img = images[(i / boxes.len()) % images.len()];
                i += 1;
                out.push((b, img, Framing::new(fit).with_view_box(v).with_position(pos)));
            }
        }
    }
    out
}

/// Shortest of `{v:.4}` without trailing zeros (`-0` as `0`).
fn fmt(v: f32) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

#[test]
fn cross_language_parity_fixture() {
    let mut text = String::from(
        "# box_x box_y box_w box_h img_w img_h fit pos_x pos_y vb_x vb_y vb_w vb_h | src(4) dst(4) image(4) | none\n",
    );
    for (b, img, f) in parity_cases() {
        let inputs = [b[0], b[1], b[2], b[3], img.0, img.1];
        let mut line: Vec<String> = inputs.iter().map(|&v| fmt(v)).collect();
        line.push((f.fit as u8).to_string());
        line.extend([f.position.x, f.position.y, f.view_box.x, f.view_box.y, f.view_box.w, f.view_box.h].map(fmt));
        line.push("|".into());
        match place(b, img, f) {
            Some(p) => {
                assert_consistent(b, img, p);
                let (s, d, i) = rects(p);
                line.extend(s.iter().chain(&d).chain(&i).map(|&v| fmt(v)));
            }
            None => line.push("none".into()),
        }
        text.push_str(&line.join(" "));
        text.push('\n');
    }
    assert_text_golden(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/framing.txt"), &text);
}

#[test]
fn placement_never_allocates() {
    let cases = parity_cases();
    let (sum, stats) = measure_allocs(|| {
        let mut acc = 0.0f32;
        for &(b, img, f) in &cases {
            if let Some(p) = place(b, img, f) {
                acc += p.dst_w + p.src_x + p.image_w;
            }
            if let Some(p) = compute_placement_scaled(b[0], b[1], b[2], b[3], 400, 200, 100, 50, f) {
                acc += p.src_w;
            }
            acc += f.view_box.decode_target(b[2], b[3]).0;
        }
        acc
    });
    assert!(sum.is_finite());
    assert_eq!(stats.allocs, 0, "placement allocated: {stats:?}");
}

#[test]
fn scaled_dimensions_and_sampling_resolution() {
    assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));
    assert_eq!(compute_scaled_dimensions(2000, 4000, 512), (256, 512));
    assert_eq!(compute_scaled_dimensions(100, 50, 512), (100, 50));
    assert_eq!(compute_scaled_dimensions(100, 50, 0), (100, 50));
    assert_eq!(compute_scaled_dimensions(10000, 1, 64), (64, 1));

    use ImageSampling as S;
    use ResolvedSampling as R;
    assert_eq!(resolve_sampling_mode(S::Nearest, false, true), R::Nearest);
    assert_eq!(resolve_sampling_mode(S::Auto, true, false), R::Nearest);
    assert_eq!(resolve_sampling_mode(S::Auto, false, true), R::Trilinear);
    assert_eq!(resolve_sampling_mode(S::Auto, false, false), R::Linear);
    assert_eq!(resolve_sampling_mode(S::Linear, true, true), R::Linear);
    assert_eq!(resolve_sampling_mode(S::High, true, false), R::Nearest);
    assert_eq!(resolve_sampling_mode(S::High, false, true), R::Trilinear);
    assert_eq!(resolve_sampling_mode(S::High, false, false), R::Cubic);

    let flags = |m00, m30, s| compute_matrix_sampling_flags(m00, 0.0, 0.0, m00, m30, 0.0, 1.0, 64.0, 64.0, s, s, true);
    assert_eq!(flags(1.0, 0.0, 64.0), (true, false));
    assert_eq!(flags(0.5, 0.0, 64.0), (false, true));
    assert_eq!(flags(2.0, 0.0, 64.0), (false, false));
    // Perspective disables exact 1:1.
    assert_eq!(flags(1.0, 0.01, 64.0), (false, false));
}
