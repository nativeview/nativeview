use super::super::*;
use nativeview_codec::raster::{RgbaFrame, crc32_png_chunk, encode_jpeg, encode_png_rgba};

fn jpeg() -> Vec<u8> {
    encode_jpeg(
        &RgbaFrame {
            width: 3,
            height: 1,
            rgba: vec![192; 12],
        },
        80,
    )
    .expect("jpeg")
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
    use super::image::PdfImageRegistry;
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
    assert_eq!(registry.insert(&gray), Some(1));
    assert_eq!(registry.insert(&rgba), Some(2));
    assert_eq!(registry.insert(&rgb), Some(3));
    let images: Vec<_> = registry.images().map(|(_, i)| i).collect();
    assert_eq!(images[0].color_space, "/DeviceGray");
    assert_eq!(inflate(&images[0].stream), [0x12]);
    assert_eq!(
        inflate(images[0].smask_stream.as_deref().expect("gray alpha")),
        [0x7f]
    );
    assert_eq!(inflate(&images[1].stream), rgb.data);
    assert_eq!(
        inflate(images[1].smask_stream.as_deref().expect("alpha")),
        [255, 0, 64]
    );
    assert_eq!(inflate(&images[2].stream), rgb.data);
    assert!(images[2].smask_stream.is_none());
}

#[test]
fn exif_rotated_jpeg_uses_upright_dimensions_and_pixels() {
    let mut bytes = jpeg();
    let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut marker = vec![255, 225];
    marker.extend(((exif.len() + 2) as u16).to_be_bytes());
    marker.extend(exif);
    bytes.splice(2..2, marker);
    let portrait = PdfImage::jpeg(bytes);
    assert_eq!(portrait.dimensions(), Some((1, 3)));
    let mut registry = super::image::PdfImageRegistry::default();
    assert_eq!(registry.insert(&portrait), Some(1));
    let (_, img) = registry.images().next().expect("upright");
    assert_eq!((img.width, img.height, img.filter), (1, 3, "/FlateDecode"));
}

#[test]
fn normal_jpeg_is_byte_identical_and_deduplicated() {
    let photo = PdfImage::jpeg(jpeg());
    let mut registry = super::image::PdfImageRegistry::default();
    assert_eq!(registry.insert(&photo), Some(1));
    assert_eq!(registry.insert(&photo), Some(1));
    let (_, img) = registry.images().next().expect("photo");
    assert_eq!(img.filter, "/DCTDecode");
    assert_eq!(img.stream, photo.data);
}
