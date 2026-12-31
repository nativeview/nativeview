//! Lightweight text-only PDF content-stream interpreter built directly on `hayro-syntax` and
//! `hayro-font` (skipping paths, shadings, ICC color management, and raster image decoders).

use hayro_cmap::BfString;
use hayro_font::{CMapResolverFn, Font, FontCache, FontGlyph, FontResolverFn};
use hayro_syntax::content::TypedIter;
use hayro_syntax::content::ops::TypedInstruction;
use hayro_syntax::object::dict::keys::{ACTUAL_TEXT, FORM, MATRIX, RESOURCES, SUBTYPE};
use hayro_syntax::object::{Array, Dict, Name, Number, Object, Stream};
use hayro_syntax::page::{Page, Resources};
use kurbo::{Affine, Point};

const MAX_XOBJECT_DEPTH: u32 = 32;
const MAX_STATE_STACK: usize = 128;
const MAX_OPS_PER_PAGE: usize = 500_000;
const UNITS_PER_EM: f64 = 1000.0;

/// A positioned piece of decoded Unicode text in top-down page coordinates (points).
#[derive(Debug, Clone)]
pub(crate) struct PlacedGlyph {
    pub(crate) x0: f64,
    pub(crate) x1: f64,
    pub(crate) y: f64,
    pub(crate) font_size: f64,
    pub(crate) text: String,
    pub(crate) run_id: u32,
    pub(crate) order: usize,
}

/// Per-page / cumulative glyph decoding diagnostics used to detect unmapped fonts.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PageStats {
    pub(crate) total_glyphs: usize,
    pub(crate) mapped_non_ws_glyphs: usize,
    pub(crate) unmapped_glyphs: usize,
}

impl PageStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.total_glyphs = self.total_glyphs.saturating_add(other.total_glyphs);
        self.mapped_non_ws_glyphs = self
            .mapped_non_ws_glyphs
            .saturating_add(other.mapped_non_ws_glyphs);
        self.unmapped_glyphs = self.unmapped_glyphs.saturating_add(other.unmapped_glyphs);
    }
}

#[derive(Clone)]
struct GraphicsState<'a> {
    ctm: Affine,
    char_space: f64,
    word_space: f64,
    h_scale: f64,
    leading: f64,
    font: Option<Font<'a>>,
    font_size: f64,
    rise: f64,
}

impl Default for GraphicsState<'_> {
    fn default() -> Self {
        Self {
            ctm: Affine::IDENTITY,
            char_space: 0.0,
            word_space: 0.0,
            h_scale: 1.0,
            leading: 0.0,
            font: None,
            font_size: 0.0,
            rise: 0.0,
        }
    }
}

struct ActualTextSpan {
    text: String,
    glyph_idx: Option<usize>,
}

struct PageInterpreter<'a, 'b> {
    font_cache: &'b FontCache<'a>,
    font_resolver: &'b FontResolverFn,
    cmap_resolver: &'b CMapResolverFn,
    state: GraphicsState<'a>,
    state_stack: Vec<GraphicsState<'a>>,
    text_matrix: Affine,
    text_line_matrix: Affine,
    in_text: bool,
    mc_stack: Vec<Option<ActualTextSpan>>,
    glyphs: Vec<PlacedGlyph>,
    stats: PageStats,
    glyph_budget: usize,
    ops_remaining: usize,
    run_id: u32,
    order: usize,
}

/// Extracts all positioned Unicode text glyphs from a single PDF page (including Form XObjects).
pub(crate) fn extract_page_glyphs<'a>(
    page: &Page<'a>,
    font_cache: &FontCache<'a>,
    font_resolver: &FontResolverFn,
    cmap_resolver: &CMapResolverFn,
    glyph_budget: usize,
) -> (Vec<PlacedGlyph>, PageStats) {
    let initial = Affine::new(page.initial_transform(true).as_coeffs());
    let mut interp = PageInterpreter {
        font_cache,
        font_resolver,
        cmap_resolver,
        state: GraphicsState {
            ctm: initial,
            ..GraphicsState::default()
        },
        state_stack: Vec::with_capacity(16),
        text_matrix: Affine::IDENTITY,
        text_line_matrix: Affine::IDENTITY,
        in_text: false,
        mc_stack: Vec::new(),
        glyphs: Vec::new(),
        stats: PageStats::default(),
        glyph_budget,
        ops_remaining: MAX_OPS_PER_PAGE,
        run_id: 0,
        order: 0,
    };

    let resources = [page.resources().clone()];
    interp.run_ops(page.typed_operations(), &resources, 0);
    (interp.glyphs, interp.stats)
}

impl<'a> PageInterpreter<'a, '_> {
    fn run_ops(&mut self, mut ops: TypedIter<'_>, resources: &[Resources<'a>], depth: u32) {
        while let Some(op) = ops.next() {
            if self.ops_remaining == 0 || self.stats.total_glyphs >= self.glyph_budget {
                break;
            }
            self.ops_remaining -= 1;

            match op {
                TypedInstruction::SaveState(_) => {
                    if self.state_stack.len() < MAX_STATE_STACK {
                        self.state_stack.push(self.state.clone());
                    }
                }
                TypedInstruction::RestoreState(_) => {
                    if let Some(prev) = self.state_stack.pop() {
                        self.state = prev;
                    }
                }
                TypedInstruction::Transform(t) => {
                    let m = Affine::new([
                        t.0.as_f64(),
                        t.1.as_f64(),
                        t.2.as_f64(),
                        t.3.as_f64(),
                        t.4.as_f64(),
                        t.5.as_f64(),
                    ]);
                    self.state.ctm *= m;
                }
                TypedInstruction::BeginText(_) => {
                    self.in_text = true;
                    self.run_id = self.run_id.wrapping_add(1);
                    self.text_matrix = Affine::IDENTITY;
                    self.text_line_matrix = Affine::IDENTITY;
                }
                TypedInstruction::EndText(_) => {
                    self.in_text = false;
                }
                TypedInstruction::CharacterSpacing(tc) => {
                    self.state.char_space = tc.0.as_f64();
                }
                TypedInstruction::WordSpacing(tw) => {
                    self.state.word_space = tw.0.as_f64();
                }
                TypedInstruction::HorizontalScaling(tz) => {
                    self.state.h_scale = tz.0.as_f64() / 100.0;
                }
                TypedInstruction::TextLeading(tl) => {
                    self.state.leading = tl.0.as_f64();
                }
                TypedInstruction::TextRise(ts) => {
                    self.state.rise = ts.0.as_f64();
                }
                TypedInstruction::TextFont(tf) => {
                    self.state.font_size = tf.1.as_f64();
                    self.state.font = lookup_font(resources, tf.0).and_then(|dict| {
                        self.font_cache
                            .font(&dict, self.font_resolver, self.cmap_resolver)
                    });
                }
                TypedInstruction::SetTextMatrix(tm) => {
                    let m = Affine::new([
                        tm.0.as_f64(),
                        tm.1.as_f64(),
                        tm.2.as_f64(),
                        tm.3.as_f64(),
                        tm.4.as_f64(),
                        tm.5.as_f64(),
                    ]);
                    self.run_id = self.run_id.wrapping_add(1);
                    self.text_matrix = m;
                    self.text_line_matrix = m;
                }
                TypedInstruction::NextLine(td) => {
                    self.next_line(td.0.as_f64(), td.1.as_f64());
                }
                TypedInstruction::NextLineAndSetLeading(td) => {
                    let ty = td.1.as_f64();
                    self.state.leading = -ty;
                    self.next_line(td.0.as_f64(), ty);
                }
                TypedInstruction::NextLineUsingLeading(_) => {
                    self.next_line(0.0, -self.state.leading);
                }
                TypedInstruction::ShowText(st) => {
                    self.show_text_bytes(st.0.as_bytes());
                }
                TypedInstruction::NextLineAndShowText(st) => {
                    self.next_line(0.0, -self.state.leading);
                    self.show_text_bytes(st.0.as_bytes());
                }
                TypedInstruction::ShowTextWithParameters(st) => {
                    self.state.word_space = st.0.as_f64();
                    self.state.char_space = st.1.as_f64();
                    self.next_line(0.0, -self.state.leading);
                    self.show_text_bytes(st.2.as_bytes());
                }
                TypedInstruction::ShowTexts(arr) => {
                    self.show_text_array(arr.0);
                }
                TypedInstruction::XObject(xo) => {
                    if depth < MAX_XOBJECT_DEPTH
                        && let Some(stream) = lookup_xobject(resources, xo.0)
                    {
                        self.run_form_xobject(&stream, resources, depth + 1);
                    }
                }
                TypedInstruction::BeginMarkedContent(_) => {
                    self.mc_stack.push(None);
                }
                TypedInstruction::BeginMarkedContentWithProperties(mc) => {
                    let actual = extract_actual_text(mc.1).map(|text| ActualTextSpan {
                        text,
                        glyph_idx: None,
                    });
                    self.mc_stack.push(actual);
                }
                TypedInstruction::EndMarkedContent(_) => {
                    self.mc_stack.pop();
                }
                _ => {}
            }
        }
    }

    fn next_line(&mut self, tx: f64, ty: f64) {
        self.run_id = self.run_id.wrapping_add(1);
        self.text_line_matrix *= Affine::translate((tx, ty));
        self.text_matrix = self.text_line_matrix;
    }

    fn run_form_xobject(&mut self, stream: &Stream<'a>, parent_resources: &[Resources<'a>], depth: u32) {
        let dict = stream.dict();
        let is_form = dict
            .get::<Name<'_>>(SUBTYPE)
            .is_some_and(|sub| sub.as_ref() == FORM);
        if !is_form {
            return;
        }

        let Ok(decoded) = stream.decoded() else {
            return;
        };

        let saved_state = self.state.clone();
        let saved_tm = self.text_matrix;
        let saved_tlm = self.text_line_matrix;
        let saved_in_text = self.in_text;

        if let Some(matrix_arr) = dict.get::<Array<'_>>(MATRIX) {
            let nums: Vec<f64> = matrix_arr.iter::<Number>().map(|n| n.as_f64()).collect();
            if nums.len() == 6 {
                self.state.ctm *= Affine::new([
                    nums[0], nums[1], nums[2], nums[3], nums[4], nums[5],
                ]);
            }
        }

        let mut next_resources = parent_resources.to_vec();
        if let Some(res_dict) = dict.get::<Dict<'a>>(RESOURCES) {
            next_resources.push(Resources::new(res_dict));
        }

        self.run_ops(TypedIter::new(&decoded), &next_resources, depth);

        self.state = saved_state;
        self.text_matrix = saved_tm;
        self.text_line_matrix = saved_tlm;
        self.in_text = saved_in_text;
    }

    fn show_text_array(&mut self, arr: &Array<'_>) {
        let is_horizontal = self
            .state
            .font
            .as_ref()
            .is_none_or(Font::is_horizontal);

        for obj in arr.iter::<Object<'_>>() {
            if self.stats.total_glyphs >= self.glyph_budget {
                break;
            }
            match obj {
                Object::String(s) => self.show_text_bytes(s.as_bytes()),
                Object::Number(n) => {
                    let adj = n.as_f64();
                    if is_horizontal {
                        let tx = (-adj / UNITS_PER_EM) * self.state.font_size * self.state.h_scale;
                        self.text_matrix *= Affine::translate((tx, 0.0));
                    } else {
                        let ty = (-adj / UNITS_PER_EM) * self.state.font_size;
                        self.text_matrix *= Affine::translate((0.0, ty));
                    }
                }
                _ => {}
            }
        }
    }

    fn show_text_bytes(&mut self, bytes: &[u8]) {
        let Some(font) = self.state.font.clone() else {
            return;
        };
        let is_horizontal = font.is_horizontal();
        let font_size = self.state.font_size;
        let h_scale = self.state.h_scale;
        let char_space = self.state.char_space;
        let word_space = self.state.word_space;
        let rise = self.state.rise;

        let mut idx = 0usize;
        while idx < bytes.len() && self.stats.total_glyphs < self.glyph_budget {
            let code = font.read_code(bytes, idx);
            if code.len == 0 {
                break;
            }
            idx = idx.saturating_add(code.len as usize);

            let gid = font.map_code(code);
            let adv = font.code_advance(code);
            let is_space_code = code.len == 1 && code.value == 0x20;

            let ctm_tm = self.state.ctm * self.text_matrix;
            let glyph_origin = ctm_tm * Point::new(0.0, rise);

            let (tx, ty, visual_dx) = if is_horizontal {
                let w_pt = (adv.x / UNITS_PER_EM) * font_size;
                let extra = char_space + if is_space_code { word_space } else { 0.0 };
                let step = (w_pt + extra) * h_scale;
                (step, 0.0, w_pt * h_scale)
            } else {
                let h_pt = (adv.y / UNITS_PER_EM) * font_size;
                let extra = char_space + if is_space_code { word_space } else { 0.0 };
                (0.0, h_pt + extra, 0.0)
            };

            let glyph_end = ctm_tm * Point::new(visual_dx, rise);
            let coeffs = ctm_tm.as_coeffs();
            let scale_x = coeffs[0].hypot(coeffs[1]);
            let scale_y = coeffs[2].hypot(coeffs[3]);
            let eff_font_size = (font_size.abs() * scale_y.max(scale_x)).max(1.0);

            let x0 = glyph_origin.x.min(glyph_end.x);
            let x1 = glyph_origin.x.max(glyph_end.x);
            let y = glyph_origin.y;

            // Advance text matrix per PDF 1.7 §9.4.4.
            self.text_matrix *= Affine::translate((tx, ty));

            // If inside an `/ActualText` marked-content span, emit its Unicode replacement once
            // and expand its horizontal bounds across the underlying glyph run.
            if let Some(span) = self.mc_stack.iter_mut().rev().find_map(Option::as_mut) {
                self.stats.total_glyphs += 1;
                if let Some(gi) = span.glyph_idx {
                    let g = &mut self.glyphs[gi];
                    g.x0 = g.x0.min(x0);
                    g.x1 = g.x1.max(x1);
                } else if !span.text.is_empty() {
                    let cleaned = sanitize_unicode(&span.text);
                    if !cleaned.is_empty() {
                        if cleaned.chars().any(|c| !c.is_whitespace()) {
                            self.stats.mapped_non_ws_glyphs += 1;
                        }
                        self.order += 1;
                        let gi = self.glyphs.len();
                        self.glyphs.push(PlacedGlyph {
                            x0,
                            x1,
                            y,
                            font_size: eff_font_size,
                            text: cleaned,
                            run_id: self.run_id,
                            order: self.order,
                        });
                        span.glyph_idx = Some(gi);
                    }
                }
                continue;
            }

            self.stats.total_glyphs += 1;
            let unicode = match font.glyph(gid, code) {
                FontGlyph::Outline(g) => g.as_unicode(),
                FontGlyph::Type3(g) => g.as_unicode(),
            };

            let raw_text = match unicode {
                Some(BfString::Char(ch)) => ch.to_string(),
                Some(BfString::String(s)) => s,
                None => {
                    // Do not count pure space code 0x20 as unmapped if font omits it.
                    if !is_space_code {
                        self.stats.unmapped_glyphs += 1;
                    }
                    continue;
                }
            };

            if is_unreliable_unicode(&raw_text) {
                self.stats.unmapped_glyphs += 1;
                continue;
            }

            let cleaned = sanitize_unicode(&raw_text);
            if cleaned.is_empty() {
                continue;
            }
            if cleaned.chars().any(|c| !c.is_whitespace()) {
                self.stats.mapped_non_ws_glyphs += 1;
            }

            self.order += 1;
            self.glyphs.push(PlacedGlyph {
                x0,
                x1,
                y,
                font_size: eff_font_size,
                text: cleaned,
                run_id: self.run_id,
                order: self.order,
            });
        }
    }
}

fn lookup_font<'a>(resources: &[Resources<'a>], name: &Name<'_>) -> Option<Dict<'a>> {
    for res in resources.iter().rev() {
        if let Some(font) = res.get_font(name) {
            return Some(font);
        }
    }
    None
}

fn lookup_xobject<'a>(resources: &[Resources<'a>], name: &Name<'_>) -> Option<Stream<'a>> {
    for res in resources.iter().rev() {
        if let Some(xo) = res.get_x_object(name) {
            return Some(xo);
        }
    }
    None
}

fn extract_actual_text(props: &Object<'_>) -> Option<String> {
    let Object::Dict(dict) = props else {
        return None;
    };
    let raw = dict.get::<hayro_syntax::object::String<'_>>(ACTUAL_TEXT)?;
    Some(decode_pdf_text_string(raw.as_bytes()))
}

/// Decodes a PDF text string (UTF-16BE with BOM, UTF-8 with BOM, or PDFDocEncoding).
fn decode_pdf_text_string(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_be_bytes(pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    bytes.iter().map(|&b| decode_pdf_doc_encoding(b)).collect()
}

fn decode_pdf_doc_encoding(b: u8) -> char {
    match b {
        0x18 => '\u{02D8}',
        0x19 => '\u{02C7}',
        0x1A => '\u{02C6}',
        0x1B => '\u{02D9}',
        0x1C => '\u{02DD}',
        0x1D => '\u{02DB}',
        0x1E => '\u{02DA}',
        0x1F => '\u{02DC}',
        0x80 => '\u{2022}',
        0x81 => '\u{2020}',
        0x82 => '\u{2021}',
        0x83 => '\u{2026}',
        0x84 => '\u{2014}',
        0x85 => '\u{2013}',
        0x86 => '\u{0192}',
        0x87 => '\u{2044}',
        0x88 => '\u{2039}',
        0x89 => '\u{203A}',
        0x8A => '\u{2212}',
        0x8B => '\u{2030}',
        0x8C => '\u{201E}',
        0x8D => '\u{201C}',
        0x8E => '\u{201D}',
        0x8F => '\u{2018}',
        0x90 => '\u{2019}',
        0x91 => '\u{201A}',
        0x92 => '\u{2122}',
        0x93 => '\u{FB01}',
        0x94 => '\u{FB02}',
        0x95 => '\u{0141}',
        0x96 => '\u{0152}',
        0x97 => '\u{0160}',
        0x98 => '\u{0178}',
        0x99 => '\u{017D}',
        0x9A => '\u{0131}',
        0x9B => '\u{0142}',
        0x9C => '\u{0153}',
        0x9D => '\u{0161}',
        0x9E => '\u{017E}',
        0xA0 => '\u{20AC}',
        _ => char::from(b),
    }
}

fn is_unreliable_unicode(s: &str) -> bool {
    let mut has_non_ws = false;
    let mut all_bad = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            continue;
        }
        has_non_ws = true;
        let is_bad = ch == '\u{FFFD}'
            || ('\u{E000}'..='\u{F8FF}').contains(&ch)
            || ('\u{F0000}'..='\u{FFFFD}').contains(&ch)
            || ('\u{100000}'..='\u{10FFFD}').contains(&ch)
            || (ch < '\u{20}' && ch != '\t' && ch != '\n' && ch != '\r');
        if !is_bad {
            all_bad = false;
            break;
        }
    }
    has_non_ws && all_bad
}

fn sanitize_unicode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\0' | '\u{FEFF}' => continue,
            c if c < '\u{20}' && c != '\t' && c != '\n' && c != '\r' => continue,
            // Normalize non-breaking spaces into plain spaces so word boundaries match cleanly.
            '\u{00A0}' => out.push(' '),
            // Decompose Latin typographic ligatures (common in TeX/LaTeX/typeset PDFs) so
            // extracted words match plain-text search and reference extractors.
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            other => out.push(other),
        }
    }
    out
}
