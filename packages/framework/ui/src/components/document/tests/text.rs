//! What the built-in fonts print, how wide it is, and where it breaks.
use super::super::winansi::{printed_width, win_ansi};
use super::*;

const MIT: &str = "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR \
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR \
PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY \
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING \
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.";

fn printed(text: &str) -> Vec<u8> {
    win_ansi(text).collect()
}

/// The text operands of an export of one `text`.
fn operand(text: &str) -> String {
    let spec = DocumentSpec::new("", PageSpec::A4).push(DocumentBlock::paragraph(text));
    let pdf = String::from_utf8_lossy(&export_document_pdf(&spec)).into_owned();
    let (_, tail) = pdf.split_once(" Tm (").expect("text");
    tail.split_once(") Tj ET").expect("operand").0.to_owned()
}

#[test]
fn widths_are_those_of_adobes_font_metrics() {
    for (text, sans, bold) in [
        (" ", 278, 278),
        ("i", 222, 278),
        ("W", 944, 944),
        ("@", 1015, 975),
        ("'", 191, 238),
        ("|", 260, 280),
        ("~", 584, 584),
        ("€", 556, 556),
        ("…", 1000, 1000),
        ("—", 1000, 1000),
        ("\u{A0}", 278, 278),
        ("É", 667, 667),
        ("ß", 611, 611),
        ("Æ", 1000, 1000),
        ("ñ", 556, 611),
        ("ÿ", 500, 556),
        (
            "Résumé",
            722 + 556 + 500 + 556 + 833 + 556,
            722 + 556 + 556 + 611 + 889 + 556,
        ),
    ] {
        for (font, units) in [
            (PdfFont::Sans, sans),
            (PdfFont::SansBold, bold),
            (PdfFont::Mono, 600 * text.chars().count()),
        ] {
            let width = estimate_text_width(text, font, 10.);
            let expected = units as f32 / 100.;
            assert!(
                (width - expected).abs() < 1e-3,
                "{text} {font:?}: {width} != {expected}"
            );
        }
    }
}

#[test]
fn capitals_wrap_inside_the_margins_of_a4() {
    let (left, _, width, _) = PageSpec::A4.content_rect();
    for (font, text) in [
        (PdfFont::Sans, MIT),
        (PdfFont::SansBold, MIT),
        (
            PdfFont::Sans,
            "ÄÖÜ ÀÉÎ ŠŽŸ ŒÆ ©®™ — «WORLDWIDE» MAMMOGRAMM ",
        ),
        (PdfFont::SansBold, "MWMWMWMWMW "),
        (PdfFont::Mono, MIT),
    ] {
        let block = DocumentBlock::Paragraph {
            text: text.repeat(8),
            font,
            font_size: 10.5,
            line_height: 1.4,
            color: ColorRgba::BLACK,
            space_after: 0.,
        };
        let doc = paginate_document(&DocumentSpec::new("", PageSpec::A4).push(block));
        let mut widest = 0f32;
        for primitive in &doc.pages[0].primitives {
            let PagePrimitive::Text { x, text, .. } = primitive else {
                unreachable!()
            };
            let end = x + printed_width(text, font, 10.5);
            assert!(
                end <= left + width + 0.01,
                "{end} > {}: {text}",
                left + width
            );
            widest = widest.max(end - left);
        }
        assert!(
            widest > width * 0.9,
            "lines are filled: {widest} of {width}"
        );
    }
}

#[test]
fn decomposed_letters_print_as_the_composed_ones() {
    let composed = "ÀÈÌÒÙàèìòùÁÉÍÓÚÝáéíóúýÂÊÎÔÛâêîôûÃÑÕãñõÄËÏÖÜŸäëïöüÿÅåŠŽšžÇç";
    let decomposed = "A\u{300}E\u{300}I\u{300}O\u{300}U\u{300}a\u{300}e\u{300}i\u{300}o\u{300}u\u{300}\
        A\u{301}E\u{301}I\u{301}O\u{301}U\u{301}Y\u{301}a\u{301}e\u{301}i\u{301}o\u{301}u\u{301}y\u{301}\
        A\u{302}E\u{302}I\u{302}O\u{302}U\u{302}a\u{302}e\u{302}i\u{302}o\u{302}u\u{302}\
        A\u{303}N\u{303}O\u{303}a\u{303}n\u{303}o\u{303}\
        A\u{308}E\u{308}I\u{308}O\u{308}U\u{308}Y\u{308}a\u{308}e\u{308}i\u{308}o\u{308}u\u{308}y\u{308}\
        A\u{30A}a\u{30A}S\u{30C}Z\u{30C}s\u{30C}z\u{30C}C\u{327}c\u{327}";
    assert_eq!(printed(decomposed), printed(composed));
    assert!(!printed(composed).contains(&b'?'));
    assert_eq!(operand("Re\u{301}sume\u{301}"), r"R\351sum\351");
    assert_eq!(operand("Re\u{301}sume\u{301}"), operand("Résumé"));
    for font in [PdfFont::Sans, PdfFont::SansBold, PdfFont::Mono] {
        let widths = [decomposed, composed].map(|text| estimate_text_width(text, font, 10.));
        assert_eq!(widths[0], widths[1]);
    }
    // The letterlike symbols are canonically equal to letters.
    assert_eq!(printed("\u{212B}\u{212A}"), printed("ÅK"));
    // A mark the encoding cannot add leaves its letter readable.
    assert_eq!(printed("x\u{302}e\u{323}\u{302}"), printed("xê"));
}

#[test]
fn a_cluster_the_encoding_lacks_prints_one_question_mark() {
    for cluster in [
        "Ж",
        "日",
        "🚀",
        "👩‍🚀",
        "👨‍👩‍👧‍👦",
        "🇨🇦",
        "👍🏽",
        "ש\u{5B8}",
        "한",
        "🏴\u{E0067}\u{E0062}\u{E007F}",
    ] {
        assert_eq!(printed(cluster), b"?", "{cluster}");
    }
    assert_eq!(printed("1\u{FE0F}\u{20E3} ©\u{FE0F}"), b"1 \xA9");
    let family = "👨‍👩‍👧‍👦".repeat(100);
    assert_eq!(
        operand(&family.chars().take(7 * 3).collect::<String>()),
        "???"
    );
    for font in [PdfFont::Sans, PdfFont::SansBold, PdfFont::Mono] {
        let printed = printed_width(&family, font, 10.5);
        assert!(printed <= estimate_text_width(&family, font, 10.5));
    }
}

#[test]
fn invisible_characters_print_nothing_and_take_no_room() {
    for text in [
        "\u{AD}", "\u{200B}", "\u{200D}", "\u{200E}", "\u{202E}", "\u{2060}", "\u{2069}",
        "\u{FE0F}", "\u{FEFF}",
    ] {
        assert!(printed(text).is_empty(), "{text:?}");
        assert_eq!(printed(&format!("a{text}b")), b"ab", "{text:?}");
        assert_eq!(
            estimate_text_width(text, PdfFont::Sans, 10.),
            0.,
            "{text:?}"
        );
    }
}

#[test]
fn spaces_and_hyphens_the_encoding_lacks_print_as_the_ones_it_has() {
    assert_eq!(
        printed("10\u{202F}000\u{2009}€\u{2007}\u{3000}"),
        b"10 000 \x80  "
    );
    assert_eq!(printed("co\u{2011}op \u{2212}5"), b"co-op -5");
}

#[test]
fn no_break_spaces_keep_a_line_together() {
    for space in ['\u{A0}', '\u{202F}', '\u{2007}'] {
        let price = format!("10{space}000{space}EUR");
        let text = format!("Total amount due: {price}");
        for font in [PdfFont::Sans, PdfFont::SansBold] {
            let head = estimate_text_width("Total amount due: 10", font, 10.);
            for limit in [head, head + 5., head + 22.] {
                let lines = wrap_text_lines(&text, font, 10., limit);
                assert_eq!(lines, ["Total amount due:", &price], "{space:?} {limit}");
            }
            // Longer than a line, it still has to break somewhere.
            let lines = wrap_text_lines(&price, font, 10., 20.);
            assert!(lines.len() > 1);
            assert_eq!(lines.concat(), price);
        }
    }
    // Every other space is one to break at, and runs of them collapse.
    let lines = wrap_text_lines("a \u{2003}\u{3000}b\tc", PdfFont::Sans, 10., 100.);
    assert_eq!(lines, ["a b c"]);
}

#[test]
fn aligned_text_ends_where_its_box_ends() {
    for text in ["INVOICE", "Zoe\u{308} 🚀"] {
        let doc = single(
            300.,
            200.,
            vec![PagePrimitive::Text {
                x: 20.,
                y: 0.,
                width: 200.,
                font: PdfFont::Sans,
                font_size: 10.,
                color: ColorRgba::BLACK,
                align: PageTextAlign::Right,
                text: text.into(),
            }],
        );
        let x = 220. - printed_width(text, PdfFont::Sans, 10.);
        let pdf = export_pdf(&doc);
        let pdf = String::from_utf8_lossy(&pdf);
        assert!(pdf.contains(&format!(" 1 0 0 1 {x:.2} ")), "{x}: {pdf}");
    }
}
