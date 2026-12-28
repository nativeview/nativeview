use super::*;

#[test]
fn draft_value_encoded_len_matches_actual_encoded_bytes_for_every_variant() {
    let cases = [
        DraftValue::Null,
        DraftValue::Bool(false),
        DraftValue::Bool(true),
        DraftValue::Int(-42_000_000_000),
        DraftValue::Float(3.5),
        DraftValue::Text(String::new()),
        DraftValue::Text("h\u{00E9}llo \u{1F680} \u{65E5}\u{672C}\u{8A9E}".to_owned()),
        DraftValue::Date {
            year: 2026,
            month: 12,
            day: 27,
        },
        DraftValue::Enum("active_\u{2713}".to_owned()),
    ];
    for v in cases {
        let mut w = ByteWriter::with_capacity(v.encoded_len());
        v.encode(&mut w).expect("encode DraftValue");
        assert_eq!(
            v.encoded_len(),
            w.as_slice().len(),
            "encoded_len mismatch for {v:?}"
        );
    }
}
