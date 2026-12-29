use super::*;

#[test]
fn retired_acronym_prefilter_catches_lowercase_and_mixed_case() {
    for sample in [
        "let tag = \"nvt1\";",
        "fn read_nv_reloc() {}",
        "struct NvRelocHeader;",
        "let x = Nv_Reloc::default();",
        "const MAGIC: &str = \"nv01\";",
        "let x = NvT1::default();",
        "let y = nv_met1_parse();",
    ] {
        let mut out = Vec::new();
        scan_retired_acronyms_str("packages/core/sample/src/lib.rs", sample, &mut out);
        assert!(
            !out.is_empty(),
            "expected case-insensitive retired acronym violation for `{sample}`"
        );
    }
    let mut clean = Vec::new();
    scan_retired_acronyms_str(
        "packages/core/sample/src/lib.rs",
        "let magic = \"NV02\"; fn parse_frame() {}",
        &mut clean,
    );
    assert!(clean.is_empty(), "unexpected violation on clean input: {clean:?}");
}
