//! Deep tests for the DOM wire-table pipeline: string consts, enum string attributes, packed
//! records (`#[nve_hybrid_record]`), their validation, and the generated ES module
//! `hosts/web-shell/js/nve_dom_abi.generated.js`.

use std::path::Path;
use std::process::Command;

use nve_codegen::{
    core_abi_schema_hash, core_abi_spec, dom_abi_spec, emit_js_dom_abi, generate_js_dom_abi,
    parse_hybrid_rust_spec, HybridFileSpec, HybridType, NVE_CORE_ABI_SCHEMA_HASH,
};

fn parse(src: &str) -> HybridFileSpec {
    parse_hybrid_rust_spec(src).unwrap_or_else(|e| panic!("spec must parse: {e}\n{src}"))
}

fn parse_err(src: &str) -> String {
    match parse_hybrid_rust_spec(src) {
        Ok(_) => panic!("spec must be rejected:\n{src}"),
        Err(e) => e.to_string(),
    }
}

fn emit(src: &str) -> String {
    emit_js_dom_abi(&[parse(src)]).expect("emit")
}

fn emit_err(src: &str) -> String {
    emit_js_dom_abi(&[parse(src)])
        .expect_err("emit must fail")
        .to_string()
}

fn has_line(js: &str, line: &str) -> bool {
    js.lines().any(|l| l == line)
}

// ---------------------------------------------------------------------------------------------
// Real specs
// ---------------------------------------------------------------------------------------------

#[test]
fn dom_spec_parses_records_str_consts_and_enum_strings() {
    let dom = dom_abi_spec();
    assert_eq!(dom.records.len(), 30);
    assert!(dom.records.iter().all(|r| r.expected_size.is_some_and(|s| s > 0)));
    let magics: Vec<(&str, &str)> = dom
        .str_consts
        .iter()
        .filter(|c| c.name.ends_with("MAGIC"))
        .map(|c| (c.name.as_str(), c.value.as_str()))
        .collect();
    assert_eq!(
        magics,
        [("NVE_DRAW_MAGIC", "NVE_DRAW1"), ("NVE_KEYDOWN_MAGIC", "NK1")]
    );
    // 3 draw/keydown consts + the 14 canonical `NVE_KEY_*` raw-prop keys.
    assert_eq!(dom.str_consts.len(), 17);
    assert!(dom.str_consts.iter().any(|c| c.name == "NVE_KEY_FLEX_WRAP" && c.value == "flex-wrap"));

    let layout = dom.find_record("NveRecSetLayout").expect("NveRecSetLayout");
    assert_eq!(layout.expected_size, Some(81));
    let width = layout.fields.iter().find(|f| f.name == "width").unwrap();
    assert_eq!(width.offset, Some(4));
    assert_eq!(width.ty, HybridType::Struct("NveRecDimension".to_owned()));
    let margin = layout.fields.last().unwrap();
    assert_eq!((margin.name.as_str(), margin.offset), ("margin", Some(65)));

    let keydown = dom.find_record("NveRecKeydown").expect("NveRecKeydown");
    let magic = &keydown.fields[0];
    assert_eq!((magic.ty.clone(), magic.len), (HybridType::Bytes, Some(3)));
    assert_eq!(keydown.fields[1].offset, Some(3));

    let flex = dom.find_enum("NveFlexDirection").unwrap();
    assert_eq!(flex.variants[2].string_attr("css"), Some("column-reverse"));
    let resize = dom.find_enum("NveImageResizeMode").unwrap();
    assert_eq!(resize.variants[2].string_attr("name"), Some("stretch"));
    assert_eq!(resize.variants[2].string_attr("css"), Some("fill"));
    // Records and string consts never leak into the C-ABI structs/consts of other emitters.
    assert!(dom.structs.is_empty());
}

#[test]
fn core_component_kind_html_tags_do_not_change_core_hash() {
    let core = core_abi_spec();
    let kind = core.find_enum("NveComponentKind").unwrap();
    let tags: Vec<&str> = kind
        .variants
        .iter()
        .map(|v| v.string_attr("html").expect("every variant has html"))
        .collect();
    assert_eq!(
        tags,
        ["div", "div", "span", "div", "img", "input", "button", "canvas", "div"]
    );
    assert_eq!(core_abi_schema_hash(), NVE_CORE_ABI_SCHEMA_HASH);
    assert_eq!(NVE_CORE_ABI_SCHEMA_HASH, nve_abi::NVE_CORE_ABI_SCHEMA_HASH);
}

#[test]
fn schema_hash_covers_str_consts_and_records_without_touching_old_items() {
    let base = "#[nve_hybrid_const]\npub const A: u32 = 1;\n";
    let with_str = format!("{base}#[nve_hybrid_const]\npub const S: &str = \"x\";\n");
    let with_str2 = format!("{base}#[nve_hybrid_const]\npub const S: &str = \"y\";\n");
    let rec = |n: u32| {
        format!(
            "{base}#[nve_hybrid_record(size = {n})]\npub struct R {{\n #[offset(0)]\n pub a: u32,\n #[offset(4)]\n pub b: &[u8],\n}}\n"
        )
    };
    let hashes = [
        parse(base).file_schema_hash(),
        parse(&with_str).file_schema_hash(),
        parse(&with_str2).file_schema_hash(),
    ];
    assert_eq!(hashes.iter().collect::<std::collections::BTreeSet<_>>().len(), 3);
    // Record bodies are hashed too (size mismatch is invalid, so compare via the len attribute).
    let r1 = rec(8).replace("pub b: &[u8]", "#[len(4)]\n pub b: &[u8]");
    let r2 = rec(7).replace("pub b: &[u8]", "#[len(3)]\n pub b: &[u8]");
    assert_ne!(parse(&r1).file_schema_hash(), parse(&r2).file_schema_hash());
}

#[test]
fn generated_file_is_well_formed_and_matches_disk() {
    let js = generate_js_dom_abi();
    assert!(js.starts_with("// @generated by nve-codegen"));
    assert!(js.ends_with("};\n") && !js.ends_with("\n\n"));
    assert!(js.lines().all(|l| l == l.trim_end()), "trailing whitespace");
    assert!(!js.contains("as const") && !js.contains(": number") && !js.contains("bigint"));

    // Representative real lines.
    assert!(has_line(&js, "export const NVE_ABI_MAGIC = 0x3145564E;"));
    assert!(has_line(&js, "export const NVE_OP_CREATE_NODE = 1;"));
    assert!(has_line(&js, "export const NVE_COMP_CUSTOM = 0xFFFF;"));
    assert!(has_line(
        &js,
        r#"export const NVE_COMP_HTML = {0: "div", 1: "div", 2: "span", 3: "div", 4: "img", 5: "input", 6: "button", 7: "canvas", 65535: "div"};"#
    ));
    assert!(has_line(
        &js,
        r#"export const NVE_FLEX_DIRECTION_CSS = ["column", "row", "column-reverse", "row-reverse"];"#
    ));
    assert!(has_line(&js, r#"export const NVE_DRAW_MAGIC = "NVE_DRAW1";"#));
    assert!(has_line(&js, "export const NVE_REC_SET_LAYOUT_SIZE = 81;"));
    assert!(has_line(&js, "export const NVE_REC_SET_LAYOUT_WIDTH = 4;"));
    assert!(has_line(
        &js,
        r#"  NveRecKeydown: [4, [["magic", 0, "bytes:3"], ["flags", 3, "u8"]]],"#
    ));
    assert!(js.contains(r#"["width", 4, "NveRecDimension"]"#));
    assert!(!js.contains("NVE_IFACE") && !js.contains("NVE_HOST_STATUS"));

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let on_disk = std::fs::read_to_string(root.join("hosts/web-shell/js/nve_dom_abi.generated.js"))
        .expect("generated file checked in");
    assert_eq!(on_disk.replace("\r\n", "\n"), js);
}

#[test]
fn generated_file_passes_node_check() {
    let Ok(version) = Command::new("node").arg("--version").output() else {
        eprintln!("skipping: `node` is not on PATH");
        return;
    };
    assert!(version.status.success());
    let dir = std::env::temp_dir().join(format!("nve-dom-abi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("nve_dom_abi.generated.mjs");
    std::fs::write(&file, generate_js_dom_abi()).unwrap();
    let out = Command::new("node").arg("--check").arg(&file).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node --check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// ---------------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------------

#[test]
fn parses_variant_strings_in_order_and_ignores_doc_attrs() {
    let spec = parse(
        r#"
#[nve_hybrid_enum(c_prefix = "E_")]
#[repr(u8)]
pub enum E {
    /// docs
    #[css = "a"]
    #[name = "b"]
    One = 0,
    #[css = "c"]
    #[name = "d"]
    Two = 1,
}
"#,
    );
    let v = &spec.enums[0].variants;
    assert_eq!(
        v[0].strings,
        [("css".into(), "a".into()), ("name".into(), "b".into())]
    );
    assert_eq!(v[1].string_attr("name"), Some("d"));
    assert_eq!(v[1].string_attr("missing"), None);
}

#[test]
fn const_value_kind_must_match_declared_type() {
    let e = parse_err("#[nve_hybrid_const]\npub const A: &str = 5;\n");
    assert!(e.contains("string literal"), "{e}");
    let e = parse_err("#[nve_hybrid_const]\npub const A: u32 = \"x\";\n");
    assert!(e.contains("integer literal"), "{e}");
}

#[test]
fn duplicate_const_names_across_int_and_str_are_rejected() {
    let e = parse_err(
        "#[nve_hybrid_const]\npub const A: u32 = 1;\n#[nve_hybrid_const]\npub const A: &str = \"x\";\n",
    );
    assert!(e.contains("duplicate const name 'A'"), "{e}");
}

// ---------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------

fn record(size: &str, body: &str) -> String {
    format!("#[nve_hybrid_record(size = {size})]\npub struct R {{\n{body}}}\n")
}

#[test]
fn valid_record_with_every_scalar_bytes_and_nested_record() {
    let src = format!(
        "{}{}",
        "#[nve_hybrid_record(size = 2)]\npub struct Inner {\n #[offset(0)]\n pub a: u8,\n #[offset(1)]\n pub b: u8,\n}\n",
        record(
            "36",
            " #[offset(0)]\n pub a: u8,\n #[offset(1)]\n pub b: u16,\n #[offset(3)]\n pub c: u32,\n #[offset(7)]\n pub d: u64,\n #[offset(15)]\n pub e: i32,\n #[offset(19)]\n pub f: i64,\n #[offset(27)]\n pub g: f32,\n #[offset(31)]\n #[len(2)]\n pub h: &[u8],\n #[offset(33)]\n pub i: Inner,\n #[offset(35)]\n pub j: u8,\n"
        )
    );
    let js = emit(&src);
    assert!(js.contains(
        r#"R: [36, [["a", 0, "u8"], ["b", 1, "u16"], ["c", 3, "u32"], ["d", 7, "u64"], ["e", 15, "i32"], ["f", 19, "i64"], ["g", 27, "f32"], ["h", 31, "bytes:2"], ["i", 33, "Inner"], ["j", 35, "u8"]]],"#
    ));
}

#[test]
fn record_validation_errors() {
    let f = |off: u32, ty: &str| format!(" #[offset({off})]\n pub x: {ty},\n");
    let cases: Vec<(String, &str)> = vec![
        (record("0", &f(0, "u8")), "size = N"),
        (
            record("4", " pub x: u32,\n"),
            "must declare #[offset(N)]",
        ),
        (record("4", &f(0, "bool")), "not allowed in a record"),
        (record("4", &f(0, "String")), "not allowed in a record"),
        (record("4", &f(0, "usize")), "not allowed in a record"),
        (record("4", &f(0, "Option<u32>")), "not allowed in a record"),
        (record("4", &f(0, "&[u8]")), "requires #[len(N)]"),
        (
            record("4", " #[offset(0)]\n #[len(0)]\n pub x: &[u8],\n"),
            "requires #[len(N)]",
        ),
        (
            record("4", " #[offset(0)]\n #[len(4)]\n pub x: u32,\n"),
            "only valid on &[u8]",
        ),
        (record("4", &f(0, "Missing")), "not a record declared before"),
        (record("4", &f(0, "R")), "not a record declared before"),
        (record("4", &f(1, "u32")), "offset 1 must be 0"),
        (
            record("8", " #[offset(0)]\n pub a: u32,\n #[offset(5)]\n pub b: u32,\n"),
            "offset 5 must be 4",
        ),
        (
            record("8", " #[offset(0)]\n pub a: u32,\n #[offset(2)]\n pub b: u32,\n"),
            "offset 2 must be 4",
        ),
        (record("8", &f(0, "u32")), "cover 4 bytes but declare size = 8"),
        (record("2", &f(0, "u32")), "cover 4 bytes but declare size = 2"),
        (record("4", &f(0, "u32")).replace("x:", "size:"), "'_SIZE'"),
        (
            record("8", " #[offset(0)]\n pub a: u32,\n #[offset(4)]\n pub a: u32,\n"),
            "duplicate field 'a'",
        ),
        (
            record("4", " #[offset(0)]\n #[offset64(0)]\n pub a: u32,\n"),
            "offset64",
        ),
        (
            format!("{0}{0}", record("4", &f(0, "u32"))),
            "duplicate type name 'R'",
        ),
        (
            "#[nve_hybrid_record]\npub struct R {\n #[offset(0)]\n pub x: u32,\n}\n".to_owned(),
            "size = N",
        ),
    ];
    for (src, needle) in cases {
        let e = parse_err(&src);
        assert!(e.contains(needle), "expected {needle:?} in {e:?} for:\n{src}");
    }
}

#[test]
fn record_must_not_forward_reference_or_recurse() {
    let a = "#[nve_hybrid_record(size = 4)]\npub struct A {\n #[offset(0)]\n pub b: B,\n}\n";
    let b = "#[nve_hybrid_record(size = 4)]\npub struct B {\n #[offset(0)]\n pub a: A,\n}\n";
    let e = parse_err(&format!("{a}{b}"));
    assert!(e.contains("not a record declared before 'A'"), "{e}");
}

#[test]
fn record_name_collides_with_enum_name() {
    let e = parse_err(&format!(
        "#[nve_hybrid_enum]\n#[repr(u8)]\npub enum R {{\n A = 0,\n}}\n{}",
        record("4", " #[offset(0)]\n pub x: u32,\n")
    ));
    assert!(e.contains("duplicate type name 'R'"), "{e}");
}

#[test]
fn enum_string_tables_must_cover_every_variant_exactly_once() {
    let missing = r#"
#[nve_hybrid_enum(c_prefix = "E_")]
#[repr(u8)]
pub enum E {
    #[css = "a"]
    A = 0,
    B = 1,
}
"#;
    let e = parse_err(missing);
    assert!(e.contains("variant 'B'") && e.contains("'css'") && e.contains("found 0"), "{e}");

    let dup = r#"
#[nve_hybrid_enum(c_prefix = "E_")]
#[repr(u8)]
pub enum E {
    #[css = "a"]
    #[css = "b"]
    A = 0,
}
"#;
    let e = parse_err(dup);
    assert!(e.contains("exactly once") && e.contains("found 2"), "{e}");

    let second_key_missing = r#"
#[nve_hybrid_enum(c_prefix = "E_")]
#[repr(u8)]
pub enum E {
    #[css = "a"]
    #[name = "a"]
    A = 0,
    #[css = "b"]
    B = 1,
}
"#;
    let e = parse_err(second_key_missing);
    assert!(e.contains("variant 'B'") && e.contains("'name'"), "{e}");
}

// ---------------------------------------------------------------------------------------------
// Emitter
// ---------------------------------------------------------------------------------------------

#[test]
fn emits_dense_array_sparse_object_and_value_forms() {
    let js = emit(
        r#"
#[nve_hybrid_const]
pub const NVE_HEXY: u32 = 0xFF;
#[nve_hybrid_const]
pub const NVE_DECY: u32 = 255;

#[nve_hybrid_enum(c_prefix = "T_")]
#[repr(u16)]
pub enum Tag {
    #[css = "a"]
    #[html = "x"]
    Alpha = 1,
    #[css = "b"]
    #[html = "y"]
    BetaGamma = 0,
    #[css = "c"]
    #[html = "z"]
    Big = 0x1000,
}

#[nve_hybrid_enum(c_prefix = "D_")]
#[repr(u8)]
pub enum Dense {
    #[css = "q"]
    Two = 1,
    #[css = "p"]
    One = 0,
}
"#,
    );
    assert!(has_line(&js, "export const NVE_HEXY = 0xFF;"));
    assert!(has_line(&js, "export const NVE_DECY = 255;"));
    assert!(has_line(&js, "export const T_ALPHA = 1;"));
    assert!(has_line(&js, "export const T_BETA_GAMMA = 0;"));
    assert!(has_line(&js, "export const T_BIG = 0x1000;"));
    // Sparse (0, 1, 4096): object keyed by value, sorted by value.
    assert!(has_line(&js, r#"export const T_CSS = {0: "b", 1: "a", 4096: "c"};"#));
    assert!(has_line(&js, r#"export const T_HTML = {0: "y", 1: "x", 4096: "z"};"#));
    // Dense 0..n-1 declared out of order: array indexed by value.
    assert!(has_line(&js, r#"export const D_CSS = ["p", "q"];"#));
}

#[test]
fn string_consts_are_json_escaped() {
    let js = emit(
        "#[nve_hybrid_const]\npub const Q: &str = \"a\\\"b\\\\c\\nd\";\n#[nve_hybrid_const]\npub const E: &str = \"\";\n",
    );
    assert!(has_line(&js, r#"export const Q = "a\"b\\c\nd";"#), "{js}");
    assert!(has_line(&js, r#"export const E = "";"#));
}

#[test]
fn record_consts_and_table_entries() {
    let js = emit(
        "#[nve_hybrid_record(size = 7)]\npub struct NveRecSetThing {\n #[offset(0)]\n pub node_id: u32,\n #[offset(4)]\n #[len(3)]\n pub tag: &[u8],\n}\n",
    );
    assert!(has_line(&js, "export const NVE_REC_SET_THING_SIZE = 7;"));
    assert!(has_line(&js, "export const NVE_REC_SET_THING_NODE_ID = 0;"));
    assert!(has_line(&js, "export const NVE_REC_SET_THING_TAG = 4;"));
    assert!(has_line(&js, "export const NVE_RECORDS = {"));
    assert!(has_line(
        &js,
        r#"  NveRecSetThing: [7, [["node_id", 0, "u32"], ["tag", 4, "bytes:3"]]],"#
    ));
    assert!(js.ends_with("};\n"));
}

#[test]
fn items_of_earlier_specs_come_first() {
    let a = parse("#[nve_hybrid_const]\npub const FIRST: u32 = 1;\n");
    let b = parse("#[nve_hybrid_const]\npub const SECOND: u32 = 2;\n");
    let js = emit_js_dom_abi(&[a, b]).unwrap();
    assert!(js.find("FIRST").unwrap() < js.find("SECOND").unwrap());
}

#[test]
fn emitter_rejects_enum_without_c_prefix() {
    let e = emit_err("#[nve_hybrid_enum]\n#[repr(u8)]\npub enum E {\n A = 0,\n}\n");
    assert!(e.contains("enum 'E'") && e.contains("c_prefix"), "{e}");
}

#[test]
fn emitter_rejects_integers_beyond_js_safe_range() {
    let e = emit_err("#[nve_hybrid_const]\npub const BIG: u64 = 9007199254740992;\n");
    assert!(e.contains("2^53"), "{e}");
}

#[test]
fn emitter_rejects_duplicate_export_names() {
    // Two enums sharing a prefix and a variant name.
    let e = emit_err(
        "#[nve_hybrid_enum(c_prefix = \"X_\")]\n#[repr(u8)]\npub enum A {\n Go = 0,\n}\n#[nve_hybrid_enum(c_prefix = \"X_\")]\n#[repr(u8)]\npub enum B {\n Go = 0,\n}\n",
    );
    assert!(e.contains("duplicate JS export 'X_GO'"), "{e}");
    // A const colliding with a generated record size constant.
    let e = emit_err(
        "#[nve_hybrid_const]\npub const AB_SIZE: u32 = 1;\n#[nve_hybrid_record(size = 4)]\npub struct Ab {\n #[offset(0)]\n pub x: u32,\n}\n",
    );
    assert!(e.contains("duplicate JS export 'AB_SIZE'"), "{e}");
    // A record field colliding with an enum variant constant.
    let e = emit_err(
        "#[nve_hybrid_enum(c_prefix = \"AB_\")]\n#[repr(u8)]\npub enum E {\n Field = 0,\n}\n#[nve_hybrid_record(size = 4)]\npub struct Ab {\n #[offset(0)]\n pub field: u32,\n}\n",
    );
    assert!(e.contains("duplicate JS export 'AB_FIELD'"), "{e}");
    // The aggregated table name is reserved.
    let e = emit_err(
        "#[nve_hybrid_const]\npub const NVE_RECORDS: u32 = 1;\n#[nve_hybrid_record(size = 4)]\npub struct Ab {\n #[offset(0)]\n pub x: u32,\n}\n",
    );
    assert!(e.contains("duplicate JS export 'NVE_RECORDS'"), "{e}");
}
