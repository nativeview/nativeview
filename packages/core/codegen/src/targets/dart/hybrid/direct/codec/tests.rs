use super::*;

#[test]
fn zero_size_vec_omits_min_bytes_truncation_division() {
    let spec = HybridFileSpec::default();
    let mut out = CodeWriter::new();
    emit_dart_wire_read(
        &mut out,
        "  ",
        "_r",
        "_dst",
        &HybridType::Vec(Box::new(HybridType::FixedArray {
            elem: Box::new(HybridType::U8),
            len: 0,
        })),
        &spec,
    );
    let zst_code = out.into_string();
    assert!(zst_code.contains("maxWireVecItems"));
    assert!(
        !zst_code.contains("_r.remaining ~/"),
        "zero-size Vec must not emit remaining ~/ min_elem division:\n{zst_code}"
    );

    let mut out_u32 = CodeWriter::new();
    emit_dart_wire_read(
        &mut out_u32,
        "  ",
        "_r",
        "_dst",
        &HybridType::Vec(Box::new(HybridType::U32)),
        &spec,
    );
    assert!(out_u32.into_string().contains("_r.remaining ~/ 4"));
}
