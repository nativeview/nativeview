//! Builders for the PNG and TrueType inputs, and readers for the exported PDF.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use nativeview_codec::raster::crc32_png_chunk;

pub(super) fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out.extend_from_slice(&crc32_png_chunk(kind, payload).to_be_bytes());
}

/// A PNG of raw scanlines, each led by its filter byte.
#[derive(Default)]
pub(super) struct Png<'a> {
    pub size: (u32, u32),
    pub depth: u8,
    pub color_type: u8,
    pub interlaced: bool,
    pub palette: Option<&'a [u8]>,
    pub transparency: Option<&'a [u8]>,
    pub scanlines: &'a [u8],
}

impl Png<'_> {
    pub(super) fn build(&self) -> Vec<u8> {
        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = [self.size.0.to_be_bytes(), self.size.1.to_be_bytes()].concat();
        ihdr.extend([self.depth, self.color_type, 0, 0, u8::from(self.interlaced)]);
        push_png_chunk(&mut png, b"IHDR", &ihdr);
        if let Some(palette) = self.palette {
            push_png_chunk(&mut png, b"PLTE", palette);
        }
        if let Some(transparency) = self.transparency {
            push_png_chunk(&mut png, b"tRNS", transparency);
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(self.scanlines).expect("write to memory");
        push_png_chunk(&mut png, b"IDAT", &enc.finish().expect("write to memory"));
        push_png_chunk(&mut png, b"IEND", &[]);
        png
    }
}

pub(super) fn assemble_sfnt(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    for v in [tables.len() as u16, 128, 3, 0] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut off = 12 + tables.len() * 16;
    for (tag, data) in tables {
        out.extend_from_slice(tag);
        for v in [0u32, off as u32, data.len() as u32] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        off += (data.len() + 3) & !3;
    }
    for data in tables.values() {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

/// Every stream object: its dictionary and its inflated bytes.
pub(super) fn extract_streams(pdf: &[u8]) -> Vec<(String, Vec<u8>)> {
    let (mut out, mut pos) = (Vec::new(), 0usize);
    while let Some(rel) = pdf[pos..].windows(8).position(|w| w == b"\nstream\n") {
        let dict_start = pdf[..pos + rel]
            .windows(2)
            .rposition(|w| w == b"<<")
            .unwrap_or(pos);
        let dict = String::from_utf8_lossy(&pdf[dict_start..pos + rel]).into_owned();
        let data_start = pos + rel + 8;
        let end_rel = pdf[data_start..]
            .windows(10)
            .position(|w| w == b"\nendstream")
            .expect("endstream");
        let raw = &pdf[data_start..data_start + end_rel];
        let payload = if dict.contains("/FlateDecode") {
            let mut buf = Vec::new();
            ZlibDecoder::new(raw)
                .read_to_end(&mut buf)
                .expect("valid zlib stream");
            buf
        } else {
            raw.to_vec()
        };
        out.push((dict, payload));
        pos = data_start + end_rel + 10;
    }
    out
}

pub(super) fn assert_valid_pdf_xref(bytes: &[u8]) -> usize {
    assert!(bytes.starts_with(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n") && bytes.ends_with(b"%%EOF\n"));
    let marker = b"startxref\n";
    let startxref_pos = bytes
        .windows(marker.len())
        .rposition(|w| w == marker)
        .expect("startxref");
    let after = std::str::from_utf8(&bytes[startxref_pos + marker.len()..]).expect("ascii trailer");
    let xref_off: usize = after
        .lines()
        .next()
        .expect("offset line")
        .trim()
        .parse()
        .expect("xref offset");
    assert_eq!(&bytes[xref_off..xref_off + 5], b"xref\n");
    let mut lines = std::str::from_utf8(&bytes[xref_off..startxref_pos])
        .expect("ascii xref")
        .lines();
    assert_eq!(lines.next(), Some("xref"));
    let total_objs: usize = lines
        .next()
        .expect("hdr")
        .split_whitespace()
        .nth(1)
        .expect("count")
        .parse()
        .expect("count");
    assert_eq!(lines.next(), Some("0000000000 65535 f "));
    for obj_id in 1..total_objs {
        let off: usize = lines.next().expect("entry")[..10].parse().expect("offset");
        let expected = format!("{obj_id} 0 obj\n");
        assert_eq!(
            &bytes[off..off + expected.len()],
            expected.as_bytes(),
            "xref mismatch obj {obj_id}"
        );
    }
    total_objs
}
