use nativeview_abi::NvModStatus;
use nativeview_print::*;

/// Expands the `\u{HEX}` escapes of the shared vectors.
fn unescape(text: &str) -> String {
    let mut parts = text.split(r"\u{");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (hex, rest) = part.split_once('}').expect("closing brace");
        let code = u32::from_str_radix(hex, 16).expect("hexadecimal");
        out.push(char::from_u32(code).expect("character"));
        out.push_str(rest);
    }
    out
}

fn options(fields: &str) -> PrintOptions {
    let n: Vec<f64> = fields
        .split(' ')
        .map(|n| n.parse().expect("number"))
        .collect();
    let mut options = PrintOptions::new("")
        .copies(n[0] as u32)
        .paper_size(match n[1] as u8 {
            0 => PaperSize::A4,
            1 => PaperSize::Letter,
            2 => PaperSize::Legal,
            3 => PaperSize::A5,
            _ => PaperSize::Custom,
        })
        .margins(PageMargins {
            top_pt: n[5],
            right_pt: n[6],
            bottom_pt: n[7],
            left_pt: n[8],
        });
    options.custom_width_pt = n[2];
    options.custom_height_pt = n[3];
    if n[4] == 1. {
        options.orientation = Orientation::Landscape;
    }
    options
}

/// Every host replays these vectors against its own copy of the rules.
#[test]
fn shared_vectors_hold() {
    let vectors = include_str!("fixtures/validation.tsv");
    let mut checked = 0;
    for line in vectors.lines().filter(|line| !line.starts_with('#')) {
        let [kind, input, expected] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("three columns: {line}");
        };
        let input = unescape(input);
        let result = match kind {
            "pdf" => validate_pdf_bytes(input.as_bytes()),
            "html" => validate_html(&input),
            "ranges" => parse_page_ranges(&input).map(drop),
            "options" => validate_options(&options(&input)).map(drop),
            _ => panic!("unknown kind: {line}"),
        };
        let expected = if expected == "ok" {
            Ok(())
        } else {
            Err(NvModStatus::InvalidArg)
        };
        assert_eq!(result, expected, "{line}");
        checked += 1;
    }
    assert!(checked > 90);
}

#[test]
fn payloads_are_bounded_and_binary_streams_left_alone() {
    assert_eq!(validate_pdf_bytes(b"%PDF-1.4\r\n%\xff\xfe\x00\n"), Ok(()));
    let mut pdf = b"%PDF-1.4\n".to_vec();
    pdf.resize(MAX_PDF_BYTES, 0);
    assert_eq!(validate_pdf_bytes(&pdf), Ok(()));
    pdf.push(0);
    assert_eq!(validate_pdf_bytes(&pdf), Err(NvModStatus::InvalidArg));
    let html = "a".repeat(MAX_HTML_BYTES);
    assert_eq!(validate_html(&html), Ok(()));
    assert_eq!(validate_html(&(html + "a")), Err(NvModStatus::InvalidArg));
}

#[test]
fn ranges_are_unsigned_decimal_and_bounded() {
    for raw in ["+1", "1-+2", "2-4294967296", "0", "2-1", "1,,3", "1-2-3"] {
        assert_eq!(
            parse_page_ranges(raw),
            Err(NvModStatus::InvalidArg),
            "{raw}"
        );
    }
    assert_eq!(
        parse_page_ranges(" 01 - 42 , 4294967295 "),
        Ok(vec![
            PageRange { start: 1, end: 42 },
            PageRange {
                start: u32::MAX,
                end: u32::MAX
            }
        ])
    );
}

#[test]
fn oriented_pages_require_positive_printable_area_even_after_css_rounding() {
    let opts = PrintOptions::new("")
        .custom_size_pt(72.0, 100.0)
        .orientation(Orientation::Landscape)
        .margins(PageMargins::uniform(35.999));
    let css = format_css_page_rule(&opts).expect("positive printable area");
    assert!(css.contains("35.999pt"), "{css}");
    for margin in [36., 36.1, f64::INFINITY, f64::NAN, -1.] {
        let options = opts.clone().margins(PageMargins::uniform(margin));
        assert_eq!(validate_options(&options), Err(NvModStatus::InvalidArg));
    }
    for bad in [
        0.,
        -1.,
        71.999,
        14_400.1,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ] {
        assert_eq!(
            validate_options(&opts.clone().custom_size_pt(bad, 100.)),
            Err(NvModStatus::InvalidArg)
        );
    }
}
