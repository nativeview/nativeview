//! What the built-in fonts print: text as `WinAnsiEncoding` codes, and the advance width of every
//! code. Layout measures the same codes the exporter writes, so a line is as wide as it was wrapped.

use nativeview_engine::editing::grapheme_indices;

use super::chars::{compose, is_default_ignorable};
use super::types::PdfFont;

/// The codes `text` prints, one per grapheme cluster: `?` for a cluster the encoding has no
/// character for, nothing for an invisible one.
pub(crate) fn win_ansi(text: &str) -> impl Iterator<Item = u8> + '_ {
    grapheme_indices(text)
        .flat_map(|(_, cluster)| cluster_codes(cluster))
        .flatten()
}

/// Advance width of `text` as it is printed, in points.
pub(crate) fn printed_width(text: &str, font: PdfFont, size: f32) -> f32 {
    let units: u32 = win_ansi(text)
        .map(|code| u32::from(advance(code, font)))
        .sum();
    units as f32 / 1000.0 * size
}

fn cluster_codes(cluster: &str) -> [Option<u8>; 2] {
    // The only cluster of two characters that both have a code.
    if cluster == "\r\n" {
        return [Some(b'\r'), Some(b'\n')];
    }
    let mut chars = cluster.chars().filter(|ch| !is_default_ignorable(*ch));
    let Some(base) = chars.next() else {
        return [None; 2];
    };
    let ch = chars.find_map(|mark| compose(base, mark)).unwrap_or(base);
    [Some(code(ch).unwrap_or(b'?')), None]
}

/// The Windows-1252 code of `ch`. Spaces, hyphens and the minus sign the encoding lacks print as the
/// ones it has, and the two letterlike symbols as the letters they are canonically equal to.
fn code(ch: char) -> Option<u8> {
    Some(match ch {
        '\t' | '\n' | '\r' | '\x08' | '\x0c' | ' '..='~' | '\u{A0}'..='\u{FF}' => ch as u8,
        '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => b' ',
        '\u{2010}' | '\u{2011}' | '\u{2212}' => b'-',
        '\u{212A}' => b'K',
        '\u{212B}' => 0xC5,
        '\u{20AC}' => 0x80,
        '\u{201A}' => 0x82,
        '\u{0192}' => 0x83,
        '\u{201E}' => 0x84,
        '\u{2026}' => 0x85,
        '\u{2020}' => 0x86,
        '\u{2021}' => 0x87,
        '\u{02C6}' => 0x88,
        '\u{2030}' => 0x89,
        '\u{0160}' => 0x8A,
        '\u{2039}' => 0x8B,
        '\u{0152}' => 0x8C,
        '\u{017D}' => 0x8E,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201C}' => 0x93,
        '\u{201D}' => 0x94,
        '\u{2022}' => 0x95,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{02DC}' => 0x98,
        '\u{2122}' => 0x99,
        '\u{0161}' => 0x9A,
        '\u{203A}' => 0x9B,
        '\u{0153}' => 0x9C,
        '\u{017E}' => 0x9E,
        '\u{0178}' => 0x9F,
        _ => return None,
    })
}

/// Advance width of `code` in thousandths of the font size. Control codes have no glyph.
fn advance(code: u8, font: PdfFont) -> u16 {
    let Some(at) = usize::from(code).checked_sub(0x20) else {
        return 0;
    };
    match font {
        PdfFont::Sans => HELVETICA[at],
        PdfFont::SansBold => HELVETICA_BOLD[at],
        PdfFont::Mono => 600,
    }
}

// `WX` of Adobe's Core 14 AFM files for the glyphs of `WinAnsiEncoding` from 0x20 on. The codes it
// leaves open show a bullet (ISO 32000-1 Annex D.2).
#[rustfmt::skip]
const HELVETICA: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 350,
    556, 350, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 350, 611, 350,
    350, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 350, 500, 667,
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];
#[rustfmt::skip]
const HELVETICA_BOLD: [u16; 224] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611,
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556,
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611,
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 350,
    556, 350, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 350, 611, 350,
    350, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 350, 500, 667,
    278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    400, 584, 333, 333, 333, 611, 556, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278,
    611, 611, 611, 611, 611, 611, 611, 584, 611, 611, 611, 611, 611, 556, 611, 556,
];
