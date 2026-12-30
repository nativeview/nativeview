//! ISO 32000-1 / PDF 1.4 object table serializer writing Catalog, Pages, Type1 / Type0
//! (`CIDFontType2` + `/FontFile2` + `/ToUnicode` CMap) fonts, Image `/XObject`s (+ `/SMask`),
//! `/Info` metadata, exact 10-digit byte-offset `xref` table, and trailer.

use std::fmt::Write as _;

use super::super::types::{PageSpec, PaginatedDocument, PaginatedPage, PdfFont, page_size};
use super::encode::{encode_pdf_text_string, flate_compress};
use super::image::{EncodedPdfImage, PdfImageRegistry};
use super::stream::{PageStream, ResolvedSubsets, build_page_stream};
use super::subset::EmbeddedFontSubset;

struct PdfObjBuf {
    out: Vec<u8>,
    offsets: Vec<usize>,
}

impl PdfObjBuf {
    fn new(cap: usize) -> Self {
        let mut out = Vec::with_capacity(cap);
        out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        Self {
            out,
            offsets: vec![0],
        }
    }

    fn alloc_id(&mut self) -> usize {
        let id = self.offsets.len();
        self.offsets.push(0);
        id
    }

    fn write_obj(&mut self, id: usize, body: &[u8]) {
        if let Some(slot) = self.offsets.get_mut(id) {
            *slot = self.out.len();
        }
        let header = format!("{id} 0 obj\n");
        self.out.extend_from_slice(header.as_bytes());
        self.out.extend_from_slice(body);
        if !body.ends_with(b"\n") {
            self.out.push(b'\n');
        }
        self.out.extend_from_slice(b"endobj\n");
    }

    fn write_stream(&mut self, id: usize, dict_inner: &str, data: &[u8]) {
        let mut body = Vec::with_capacity(dict_inner.len() + data.len() + 48);
        let head = if dict_inner.is_empty() {
            format!("<< /Length {} >>\nstream\n", data.len())
        } else {
            format!("<< {dict_inner} /Length {} >>\nstream\n", data.len())
        };
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.write_obj(id, &body);
    }

    fn finish(mut self, root_id: usize, info_id: usize) -> Vec<u8> {
        let xref_offset = self.out.len();
        let xref_head = format!("xref\n0 {}\n0000000000 65535 f \n", self.offsets.len());
        self.out.extend_from_slice(xref_head.as_bytes());
        for &off in self.offsets.iter().skip(1) {
            let line = format!("{off:010} 00000 n \n");
            self.out.extend_from_slice(line.as_bytes());
        }
        let trailer = format!(
            "trailer\n<< /Size {} /Root {root_id} 0 R /Info {info_id} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            self.offsets.len()
        );
        self.out.extend_from_slice(trailer.as_bytes());
        self.out
    }
}

fn write_standard_font(w: &mut PdfObjBuf, id: usize, base: &str) {
    let dict =
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>");
    w.write_obj(id, dict.as_bytes());
}

fn write_embedded_type0_font(w: &mut PdfObjBuf, type0_id: usize, sub: &EmbeddedFontSubset) {
    let cid_id = w.alloc_id();
    let desc_id = w.alloc_id();
    let fontfile_id = w.alloc_id();
    let tounicode_id = w.alloc_id();

    let type0 = format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [ {cid_id} 0 R ] /ToUnicode {tounicode_id} 0 R >>",
        sub.base_font
    );
    w.write_obj(type0_id, type0.as_bytes());

    let mapping = if let Some(map) = &sub.cid_to_gid {
        let id = w.alloc_id();
        w.write_stream(id, "", map);
        format!("{id} 0 R")
    } else {
        "/Identity".to_owned()
    };
    let widths = sub.format_widths_array();
    let cid = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_id} 0 R /CIDToGIDMap {mapping} /DW 1000 /W {widths} >>",
        sub.base_font
    );
    w.write_obj(cid_id, cid.as_bytes());

    let [x0, y0, x1, y1] = sub.bbox;
    let desc = format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{x0} {y0} {x1} {y1}] /ItalicAngle {:.2} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {fontfile_id} 0 R >>",
        sub.base_font,
        sub.flags,
        sub.italic_angle,
        sub.ascent,
        sub.descent,
        sub.cap_height,
        sub.stem_v
    );
    w.write_obj(desc_id, desc.as_bytes());

    if let Some(compressed) = flate_compress(&sub.ttf_bytes) {
        let extra = format!("/Length1 {} /Filter /FlateDecode", sub.ttf_bytes.len());
        w.write_stream(fontfile_id, &extra, &compressed);
    } else {
        let extra = format!("/Length1 {}", sub.ttf_bytes.len());
        w.write_stream(fontfile_id, &extra, &sub.ttf_bytes);
    }

    if let Some(compressed) = flate_compress(&sub.tounicode_cmap) {
        w.write_stream(tounicode_id, "/Filter /FlateDecode", &compressed);
    } else {
        w.write_stream(tounicode_id, "", &sub.tounicode_cmap);
    }
}

fn write_image_xobject(w: &mut PdfObjBuf, img: &EncodedPdfImage) -> usize {
    let smask_id = img.smask_stream.as_ref().map(|smask| {
        let sid = w.alloc_id();
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
            img.width, img.height
        );
        w.write_stream(sid, &dict, smask);
        sid
    });
    let img_id = w.alloc_id();
    let smask_ref = match smask_id {
        Some(sid) => format!(" /SMask {sid} 0 R"),
        None => String::new(),
    };
    let dict = format!(
        "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent {} /Filter {}{smask_ref}",
        img.width, img.height, img.color_space, img.bits_per_component, img.filter
    );
    w.write_stream(img_id, &dict, &img.stream);
    img_id
}

pub(crate) fn write_pdf_document(
    doc: &PaginatedDocument,
    subsets: &ResolvedSubsets,
    compress_content_streams: bool,
) -> Vec<u8> {
    let fallback_page;
    let pages: &[PaginatedPage] = if doc.pages.is_empty() {
        fallback_page = [PaginatedPage {
            index: 0,
            width_pt: PageSpec::A4.width_pt,
            height_pt: PageSpec::A4.height_pt,
            primitives: Vec::new(),
        }];
        &fallback_page
    } else {
        &doc.pages
    };

    let mut image_registry = PdfImageRegistry::default();
    let page_streams: Vec<PageStream> = pages
        .iter()
        .map(|p| build_page_stream(p, subsets, &mut image_registry))
        .collect();

    let mut w = PdfObjBuf::new(2048 + pages.len() * 1024);
    let catalog_id = w.alloc_id(); // 1
    let pages_id = w.alloc_id(); // 2
    let f1_id = w.alloc_id(); // 3
    let f2_id = w.alloc_id(); // 4
    let f3_id = w.alloc_id(); // 5
    let info_id = w.alloc_id(); // 6

    // Allocate Page + Contents pairs upfront (7, 8, 9, 10, ... matching legacy IDs when no
    // embedded fonts or images are present).
    let mut page_obj_ids: Vec<(usize, usize)> = Vec::with_capacity(pages.len());
    for _ in pages {
        let p_id = w.alloc_id();
        let s_id = w.alloc_id();
        page_obj_ids.push((p_id, s_id));
    }

    // 1: Catalog
    w.write_obj(
        catalog_id,
        format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").as_bytes(),
    );

    // 2: Pages tree (always `/Count >= 1` per ISO 32000-1 §7.7.3.2)
    let mut kids = String::new();
    for &(p_id, _) in &page_obj_ids {
        let _ = write!(kids, "{p_id} 0 R ");
    }
    w.write_obj(
        pages_id,
        format!("<< /Type /Pages /Kids [ {kids}] /Count {} >>", pages.len()).as_bytes(),
    );

    // 3..=5: Fonts (either embedded Unicode Type0/CIDFontType2 subset or Standard 14 Type1)
    let font_slots = [
        (f1_id, PdfFont::Sans, "Helvetica"),
        (f2_id, PdfFont::SansBold, "Helvetica-Bold"),
        (f3_id, PdfFont::Mono, "Courier"),
    ];
    for (slot_id, role, fallback_name) in font_slots {
        if let Some(sub) = subsets.for_font(role) {
            write_embedded_type0_font(&mut w, slot_id, sub);
        } else {
            write_standard_font(&mut w, slot_id, fallback_name);
        }
    }

    // 6: Document Info
    let mut info = Vec::with_capacity(128);
    info.extend_from_slice(b"<< /Title ");
    encode_pdf_text_string(&doc.title, &mut info);
    if !doc.author.is_empty() {
        info.extend_from_slice(b" /Author ");
        encode_pdf_text_string(&doc.author, &mut info);
    }
    info.extend_from_slice(b" /Creator (Native View Engine) >>");
    w.write_obj(info_id, &info);

    // Write unique Image XObjects (and their `/SMask` streams if alpha is present)
    let mut image_obj_ids: Vec<(usize, usize)> = Vec::new();
    for (im_idx, encoded) in image_registry.images() {
        let obj_id = write_image_xobject(&mut w, encoded);
        image_obj_ids.push((im_idx, obj_id));
    }

    // Write Page + Contents objects
    for ((page, stream), &(page_obj, stream_obj)) in pages
        .iter()
        .zip(page_streams.iter())
        .zip(page_obj_ids.iter())
    {
        let (pw, ph) = page_size(page.width_pt, page.height_pt);

        let ext_gstate = if stream.alphas.is_empty() {
            String::new()
        } else {
            let mut gs = String::from(" /ExtGState << ");
            for &a in &stream.alphas {
                let af = f32::from(a) / 255.0;
                let _ = write!(gs, "/GS{a} << /Type /ExtGState /ca {af:.4} /CA {af:.4} >> ");
            }
            gs.push_str(">>");
            gs
        };

        let xobjects = if stream.image_ids.is_empty() {
            String::new()
        } else {
            let mut xo = String::from(" /XObject << ");
            for &im_idx in &stream.image_ids {
                if let Some(&(_, obj_id)) = image_obj_ids.iter().find(|&&(i, _)| i == im_idx) {
                    let _ = write!(xo, "/Im{im_idx} {obj_id} 0 R ");
                }
            }
            xo.push_str(">>");
            xo
        };

        let page_dict = format!(
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 {f1_id} 0 R /F2 {f2_id} 0 R /F3 {f3_id} 0 R >>{xobjects}{ext_gstate} >> /Contents {stream_obj} 0 R >>"
        );
        w.write_obj(page_obj, page_dict.as_bytes());

        if compress_content_streams && let Some(compressed) = flate_compress(&stream.bytes) {
            w.write_stream(stream_obj, "/Filter /FlateDecode", &compressed);
        } else {
            w.write_stream(stream_obj, "", &stream.bytes);
        }
    }

    w.finish(catalog_id, info_id)
}
