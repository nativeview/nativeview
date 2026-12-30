use super::super::*;
use super::image::{ImageObject, LIMITS, PdfImageRegistry};
use nativeview_codec::raster::{
    RgbaFrame, crc32_png_chunk, decode_jpeg, encode_jpeg, encode_png_rgba,
};

fn encoded(width: u32, height: u32, rgba: Vec<u8>) -> Vec<u8> {
    let frame = RgbaFrame {
        width,
        height,
        rgba,
    };
    encode_jpeg(&frame, 80).expect("jpeg")
}

fn jpeg() -> Vec<u8> {
    encoded(3, 1, vec![192; 12])
}

fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() + 2) as u16;
    [&[0xff, marker], len.to_be_bytes().as_slice(), payload].concat()
}

/// An EXIF segment of one directory entry: the orientation.
fn exif(orientation: u16, little: bool) -> Vec<u8> {
    let short = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let long = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut tiff = b"Exif\0\0".to_vec();
    tiff.extend(if little { b"II" } else { b"MM" });
    tiff.extend(short(42));
    tiff.extend(long(8));
    tiff.extend([short(1), short(0x112), short(3)].concat());
    tiff.extend(long(1));
    tiff.extend([short(orientation), [0; 2], [0; 2], [0; 2]].concat());
    segment(0xe1, &tiff)
}

fn with_segment(mut jpeg: Vec<u8>, segment: Vec<u8>) -> Vec<u8> {
    jpeg.splice(2..2, segment);
    jpeg
}

/// A JPEG that is complete but for its samples: nothing that decodes it can accept it.
fn undecodable(sof: u8, width: u16, height: u16, sampling: &[u8]) -> Vec<u8> {
    let mut frame = vec![8];
    frame.extend(height.to_be_bytes());
    frame.extend(width.to_be_bytes());
    frame.push(sampling.len() as u8);
    let mut scan = vec![sampling.len() as u8];
    for (id, &sampling) in (1..).zip(sampling) {
        frame.extend([id, sampling, 0]);
        scan.extend([id, 0]);
    }
    scan.extend([0, 63, 0]);
    [
        vec![0xff, 0xd8],
        segment(0xdb, &[1; 65]),
        segment(0xc4, &[1; 18]),
        segment(sof, &frame),
        segment(0xda, &scan),
        vec![1, 2, 3, 0xff, 0xd9],
    ]
    .concat()
}

fn export(image: &PdfImage) -> Vec<u8> {
    let block = DocumentBlock::image(image.clone(), Some(100.), None);
    export_document_pdf(&DocumentSpec::new("", PageSpec::A4).push(block))
}

fn contains(pdf: &[u8], text: &str) -> bool {
    pdf.windows(text.len()).any(|s| s == text.as_bytes())
}

/// Runs `check` on the object an export of `image` embeds.
fn embedded<T>(image: &PdfImage, check: impl FnOnce(&ImageObject) -> T) -> T {
    let mut registry = PdfImageRegistry::default();
    registry.insert(image).expect("image");
    let (_, object) = registry.images().next().expect("object");
    check(object)
}

fn reject(image: PdfImage) {
    assert_eq!(image.dimensions(), None);
    let doc = DocumentSpec::new("", PageSpec::A4).push(DocumentBlock::image(image, None, None));
    assert!(paginate_document(&doc).pages[0].primitives.is_empty());
    assert!(
        !export_document_pdf(&doc)
            .windows(8)
            .any(|s| s == b"/XObject")
    );
}

#[test]
fn jpeg_frame_without_scan_is_rejected() {
    let frame = [
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 8, 0, 2, 0, 4, 3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1,
        0xFF, 0xD9,
    ];
    assert_eq!(PdfImage::jpeg(frame).dimensions(), None);
}

#[test]
fn jpeg_rejects_all_truncations_and_bad_scans() {
    let bytes = jpeg();
    assert_eq!(PdfImage::jpeg(bytes.clone()).dimensions(), Some((3, 1)));
    for len in 0..bytes.len() {
        assert_eq!(
            PdfImage::jpeg(&bytes[..len]).dimensions(),
            None,
            "prefix of {len} bytes"
        );
    }
    let mut broken = bytes.clone();
    let sos = bytes
        .windows(2)
        .position(|s| s == [255, 218])
        .expect("scan");
    broken[sos + 5] = 0xfe; // nonexistent component
    reject(PdfImage::jpeg(broken));
    let mut broken = bytes;
    broken.truncate(sos);
    broken.extend_from_slice(&[0xff, 0xd9]);
    reject(PdfImage::jpeg(broken));
}

#[test]
fn jpeg_rejects_wrong_sof_length_and_empty_entropy() {
    let mut bytes = jpeg();
    let sof = bytes
        .windows(2)
        .position(|s| s == [255, 192])
        .expect("frame");
    bytes[sof + 3] = 8;
    reject(PdfImage::jpeg(bytes));
    let mut bytes = jpeg();
    let sos = bytes
        .windows(2)
        .position(|s| s == [255, 218])
        .expect("scan");
    bytes.truncate(sos + 2 + usize::from(bytes[sos + 3]));
    bytes.extend_from_slice(&[255, 217]);
    reject(PdfImage::jpeg(bytes));
}

#[test]
fn png_checks_crc_and_end_marker() {
    let bytes = encode_png_rgba(1, 1, &[3, 4, 5, 6]).expect("png");
    for i in [29, bytes.len() - 13, bytes.len() - 1] {
        let mut bad = bytes.clone();
        bad[i] ^= 1;
        reject(PdfImage::png(bad));
    }
    for len in 0..bytes.len() {
        assert_eq!(
            PdfImage::png(&bytes[..len]).dimensions(),
            None,
            "prefix of {len} bytes"
        );
    }
}

fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32_png_chunk(tag, data).to_be_bytes());
    out
}

#[test]
fn png_rejects_unknown_critical_chunks_and_illegal_transparency() {
    let bytes = encode_png_rgba(1, 1, &[3, 4, 5, 6]).expect("png");
    for extra in [
        chunk(b"ABCD", &[]),
        chunk(b"tRNS", &[0, 0]),
        chunk(b"PLTE", &[1, 2]),
    ] {
        let mut bad = bytes.clone();
        bad.splice(33..33, extra);
        reject(PdfImage::png(bad));
    }
}

#[test]
fn raw_images_reject_empty_misaligned_and_unbounded_pixels() {
    for image in [
        PdfImage::rgb(3, 1, vec![0; 8]),
        PdfImage::rgba(1, 1, vec![0; 5]),
        PdfImage::rgb(u32::MAX, u32::MAX, vec![]),
        PdfImage::rgba(0, 0, vec![]),
        PdfImage::png(vec![]),
        PdfImage::jpeg(vec![]),
    ] {
        reject(image);
    }
}

#[test]
fn planar_masks_grayscale_and_odd_width_rgb_round_trip() {
    use super::encode::flate_compress;
    use flate2::read::ZlibDecoder;
    use std::io::Read as _;
    fn inflate(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        ZlibDecoder::new(bytes).read_to_end(&mut out).expect("zlib");
        out
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 16, 4, 0, 0, 0]));
    png.extend(chunk(
        b"IDAT",
        &flate_compress(&[0, 0x12, 0xff, 0x7f, 0x80]).expect("zlib"),
    ));
    png.extend(chunk(b"IEND", &[]));
    let mut registry = PdfImageRegistry::default();
    let gray = PdfImage::png(png);
    let rgba = PdfImage::rgba(3, 1, vec![1, 2, 3, 255, 4, 5, 6, 0, 7, 8, 9, 64]);
    let rgb = PdfImage::rgb(3, 1, (1..=9).collect::<Vec<_>>());
    for (index, image) in (1..).zip([&gray, &rgba, &rgb]) {
        assert_eq!(registry.insert(image).map(|(at, _)| at), Some(index));
    }
    let images: Vec<_> = registry.images().map(|(_, i)| i).collect();
    assert_eq!(images[0].color_space, "/DeviceGray");
    assert_eq!(inflate(&images[0].stream), [0x12]);
    assert_eq!(
        inflate(images[0].smask_stream.as_deref().expect("gray alpha")),
        [0x7f]
    );
    assert_eq!(inflate(&images[1].stream), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(
        inflate(images[1].smask_stream.as_deref().expect("alpha")),
        [255, 0, 64]
    );
    assert_eq!(images[1].stream, images[2].stream);
    assert!(images[2].smask_stream.is_none());
}

#[test]
fn every_exif_orientation_keeps_the_jpeg_and_draws_it_upright() {
    let (width, height) = (24u32, 16u32);
    let pixels = (0..width * height).flat_map(|i| {
        let (x, y) = (i % width, i / width);
        [
            (x * 10) as u8,
            (y * 15) as u8,
            ((x / 8 + y / 8) * 80) as u8,
            255,
        ]
    });
    let bytes = encoded(width, height, pixels.collect());
    let stored = decode_jpeg(&bytes, LIMITS).expect("stored");
    for (tag, little) in (1..=8).flat_map(|tag| [(tag, true), (tag, false)]) {
        let photo = with_segment(bytes.clone(), exif(tag, little));
        // The shared decoder turns the pixels. Drawing the stored ones must give the same picture.
        let upright = decode_jpeg(&photo, LIMITS).expect("upright");
        let image = PdfImage::jpeg(photo.clone());
        assert_eq!(image.dimensions(), Some((upright.width, upright.height)));
        embedded(&image, |object| {
            assert_eq!(
                (object.width, object.height),
                (width, height),
                "the size of the samples"
            );
            assert_eq!((object.filter, &object.stream), ("/DCTDecode", &photo));
            let (w, h) = (upright.width as f32, upright.height as f32);
            let [a, b, c, d, e, f] = object.orientation.matrix(0., 0., w, h);
            for (at, pixel) in stored.rgba.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (at as u32 % width, at as u32 / width);
                let (u, v) = (
                    (x as f32 + 0.5) / width as f32,
                    1. - (y as f32 + 0.5) / height as f32,
                );
                let (px, py) = (a * u + c * v + e, h - (b * u + d * v + f));
                let to = (py as u32 * upright.width + px as u32) as usize;
                assert_eq!(&upright.rgba[to * 4..to * 4 + 4], pixel, "{tag}: {x},{y}");
            }
        });
    }
}

#[test]
fn a_twelve_megapixel_photo_of_every_orientation_stays_as_small_as_it_is() {
    // Upright, the photo is 100 points wide and as high as its ratio says.
    let (landscape, portrait) = ("75.00", "133.33");
    let top = |height: f32| format!("{:.2}", 841.89 - 74. - height);
    let (low, high) = (top(75.), top(400. / 3.));
    for (tag, operands) in [
        (1, format!("100.00 0 0 {landscape} 54.00 {low}")),
        (2, format!("-100.00 0 0 {landscape} 154.00 {low}")),
        (3, format!("-100.00 0 0 -{landscape} 154.00 767.89")),
        (4, format!("100.00 0 0 -{landscape} 54.00 767.89")),
        (5, format!("0 -{portrait} -100.00 0 154.00 767.89")),
        (6, format!("0 -{portrait} 100.00 0 54.00 767.89")),
        (7, format!("0 {portrait} 100.00 0 54.00 {high}")),
        (8, format!("0 {portrait} -100.00 0 154.00 {high}")),
    ] {
        // Baseline, extended and progressive, with every chroma subsampling a camera writes.
        for (sof, sampling) in [(0xc0, 0x22), (0xc0, 0x41), (0xc1, 0x21), (0xc2, 0x11)] {
            let bytes = undecodable(sof, 4032, 3024, &[sampling, 0x11, 0x11]);
            let photo = PdfImage::jpeg(with_segment(bytes, exif(tag, true)));
            let size = if tag < 5 { (4032, 3024) } else { (3024, 4032) };
            assert_eq!(photo.dimensions(), Some(size), "{tag}");
            let pdf = export(&photo);
            assert!(pdf.len() < 4096, "{} bytes", pdf.len());
            assert!(contains(&pdf, "/Width 4032 /Height 3024 "));
            let draw = format!("\nq {operands} cm /Im1 Do Q\n");
            assert!(
                contains(&pdf, &draw),
                "{tag}: {}",
                String::from_utf8_lossy(&pdf)
            );
        }
    }
}

#[test]
fn unusable_exif_leaves_the_photo_as_it_is_stored() {
    let bytes = undecodable(0xc0, 40, 30, &[0x11]);
    let good = exif(6, true);
    let mut segments: Vec<Vec<u8>> = vec![exif(0, true), exif(9, true), exif(u16::MAX, false)];
    // Cut off anywhere, or with a directory that points out of the segment.
    segments.extend((4..good.len() - 7).map(|len| segment(0xe1, &good[4..len])));
    for at in [4, 10, 12, 14, 17, 20, 21, 22, 26, 28] {
        let mut broken = good.clone();
        broken[at] = 0xff;
        segments.push(broken);
    }
    for exif in segments {
        let image = PdfImage::jpeg(with_segment(bytes.clone(), exif.clone()));
        assert_eq!(image.dimensions(), Some((40, 30)), "{exif:?}");
    }
    // An XMP segment before it does not hide the orientation.
    let xmp = segment(0xe1, b"http://ns.adobe.com/xap/1.0/\0<x/>");
    let both = with_segment(with_segment(bytes, good), xmp);
    assert_eq!(PdfImage::jpeg(both).dimensions(), Some((30, 40)));
}

#[test]
fn the_pixel_limit_is_for_images_held_as_pixels() {
    let photo = PdfImage::jpeg(undecodable(0xc0, 5712, 4284, &[0x22, 0x11, 0x11]));
    assert_eq!(photo.dimensions(), Some((5712, 4284)));
    assert!(contains(&export(&photo), "/Width 5712 /Height 4284 "));
    let side = LIMITS.max_dimension as u16;
    assert!(
        PdfImage::jpeg(undecodable(0xc0, side, side, &[0x11]))
            .dimensions()
            .is_some()
    );
    for (width, height) in [(side + 1, 1), (1, side + 1), (0, 1), (1, 0)] {
        reject(PdfImage::jpeg(undecodable(0xc0, width, height, &[0x11])));
    }
    reject(PdfImage::rgb(4097, 4096, vec![0; 4097 * 4096 * 3]));
    let png = encode_png_rgba(1, 1, &[0; 4]).expect("png");
    let mut header = [5712u32.to_be_bytes(), 4284u32.to_be_bytes()].concat();
    header.extend(&png[24..29]);
    let mut large = png[..8].to_vec();
    large.extend(chunk(b"IHDR", &header));
    large.extend(&png[33..]);
    reject(PdfImage::png(large));
}

#[test]
fn cmyk_is_inverted_only_when_adobe_wrote_it() {
    const DECODE: &str =
        "/ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode /Decode [1 0 1 0 1 0 1 0] ";
    let adobe = |transform| {
        segment(
            0xee,
            &[b"Adobe\0d\0\0\0\0".as_slice(), &[transform]].concat(),
        )
    };
    for sof in [0xc0, 0xc2] {
        let cmyk = undecodable(sof, 8, 8, &[0x11; 4]);
        assert!(contains(
            &export(&PdfImage::jpeg(cmyk.clone())),
            "/DeviceCMYK "
        ));
        assert!(!contains(
            &export(&PdfImage::jpeg(cmyk.clone())),
            "/Decode ["
        ));
        // Plain CMYK, and YCCK.
        for transform in [0, 2] {
            let image = PdfImage::jpeg(with_segment(cmyk.clone(), adobe(transform)));
            assert!(contains(&export(&image), DECODE));
        }
        let short = PdfImage::jpeg(with_segment(cmyk, segment(0xee, b"Adobe")));
        assert!(!contains(&export(&short), "/Decode ["));
    }
    let rgb = with_segment(jpeg(), adobe(1));
    assert!(!contains(&export(&PdfImage::jpeg(rgb)), "/Decode ["));
}

#[test]
fn an_image_is_read_once_and_shared_by_clones_pages_and_exports() {
    let png = encode_png_rgba(1, 1, &[3, 4, 5, 6]).expect("png");
    for (format, image) in [
        (PdfImageFormat::Jpeg, PdfImage::jpeg(jpeg())),
        (PdfImageFormat::Png, PdfImage::png(png)),
        (PdfImageFormat::Rgb, PdfImage::rgb(1, 1, [1, 2, 3])),
        (PdfImageFormat::Rgba, PdfImage::rgba(1, 1, [1, 2, 3, 4])),
    ] {
        assert_eq!(image.format(), format);
        let address = |image: &PdfImage| embedded(image, std::ptr::from_ref);
        let spec = DocumentSpec::new("", PageSpec::A4).push(DocumentBlock::image(
            image.clone(),
            None,
            None,
        ));
        let doc = paginate_document(&spec);
        let PagePrimitive::Image { image: placed, .. } = &doc.pages[0].primitives[0] else {
            unreachable!()
        };
        assert_eq!(address(&image), address(placed));
    }
}

#[test]
fn equal_images_are_embedded_once() {
    let mut registry = PdfImageRegistry::default();
    let mut add = |image: PdfImage| registry.insert(&image).map(|(at, _)| at);
    assert_eq!(add(PdfImage::jpeg(jpeg())), Some(1));
    assert_eq!(add(PdfImage::jpeg(jpeg())), Some(1));
    assert_eq!(
        add(PdfImage::jpeg(with_segment(jpeg(), exif(3, true)))),
        Some(2)
    );
    assert_eq!(add(PdfImage::rgb(1, 1, [1, 2, 3])), Some(3));
    assert_eq!(
        add(PdfImage::rgba(1, 1, [1, 2, 3, 255])),
        Some(3),
        "the same pixels"
    );
    assert_eq!(add(PdfImage::rgba(1, 1, [1, 2, 3, 254])), Some(4));
}

#[test]
fn bytes_after_the_end_of_an_image_are_not_part_of_it() {
    let trailers: [&[u8]; 4] = [b"\0", b"\n", b"junk", &[0xff; 9]];
    let png = encode_png_rgba(1, 1, &[3, 4, 5, 6]).expect("png");
    for trailer in trailers {
        let image = PdfImage::png([png.as_slice(), trailer].concat());
        assert_eq!(image, PdfImage::png(png.clone()));
        assert_eq!(image.dimensions(), Some((1, 1)));
        // Cameras append gain maps and videos.
        let photo = PdfImage::jpeg([jpeg().as_slice(), trailer].concat());
        embedded(&photo, |object| assert_eq!(object.stream, jpeg()));
    }
}
