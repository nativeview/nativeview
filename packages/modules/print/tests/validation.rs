use nativeview_abi::NvModStatus;
use nativeview_print::*;

#[test]
fn rejects_broken_pdf_version_headers_but_leaves_binary_streams_untouched() {
    for invalid in [
        b"%PDF-abc\n".as_slice(),
        b"%PDF-1.",
        b"%PDF-1.7junk\n",
        b"%PDF-1.7",
    ] {
        assert_eq!(validate_pdf_bytes(invalid), Err(NvModStatus::InvalidArg));
    }
    for valid in [
        b"%PDF-1.4\r\n%\xff\xfe\x00\n".as_slice(),
        b"%PDF-2.0\n%%EOF\n",
        b"%PDF-1.7\r%%EOF\r",
    ] {
        assert_eq!(validate_pdf_bytes(valid), Ok(()));
    }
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
