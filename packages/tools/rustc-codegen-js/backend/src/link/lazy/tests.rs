use super::*;
use crate::item::Linkage;

#[test]
fn defers_heavy_decode_and_large_table_while_keeping_small_and_eager_deps() {
    let big_arr = format!("[{}]", (0..120).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    let mut table = BTreeMap::new();
    for item in [
        LinkItem::for_test(
            "HELP$h0",
            ItemKind::Static,
            "let HELP$h0=[{buf:__rt.utf8(\"hello\"),off:0,len:5}];\n",
            &["__rt"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "PAD$h1",
            ItemKind::Static,
            "let PAD$h1=Array(4096).fill(255);\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "BIG$h2",
            ItemKind::Const,
            &format!("const BIG$h2={big_arr};\n"),
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "SMALL$h3",
            ItemKind::Static,
            "let SMALL$h3=[0];\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "EAGER_DEP$h4",
            ItemKind::Const,
            "const EAGER_DEP$h4=__rt.b64a(\"AAAA\");\n",
            &["__rt"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "EAGER_HOLDER$h5",
            ItemKind::Static,
            "let EAGER_HOLDER$h5=[EAGER_DEP$h4];\n",
            &["EAGER_DEP$h4"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "entry",
            ItemKind::Fn,
            "function entry(){return HELP$h0[0].len+PAD$h1[0]+BIG$h2[1]+SMALL$h3[0]+EAGER_HOLDER$h5[0][0]}\n",
            &["HELP$h0", "PAD$h1", "BIG$h2", "SMALL$h3", "EAGER_HOLDER$h5"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }

    let reachable: Vec<JsName> = table.keys().cloned().collect();
    let deferred = defer_heavy_bindings(&mut table, &reachable);
    // `EAGER_HOLDER$h5` is itself a pure internal wrapper around `EAGER_DEP$h4`, so both
    // are transitively promoted to lazy getters instead of eagerly decoding `EAGER_DEP$h4`.
    assert_eq!(deferred, 5);
    assert_eq!(table[&JsName::new("HELP$h0".into())].kind, ItemKind::Fn);
    assert!(table[&JsName::new("HELP$h0".into())].js.starts_with("function HELP$h0(){return HELP$h0._??="));
    assert!(table[&JsName::new("PAD$h1".into())].js.starts_with("function PAD$h1(){return PAD$h1._??="));
    assert!(table[&JsName::new("BIG$h2".into())].js.starts_with("function BIG$h2(){return BIG$h2._??="));
    assert_eq!(table[&JsName::new("SMALL$h3".into())].kind, ItemKind::Static);
    assert_eq!(table[&JsName::new("EAGER_DEP$h4".into())].kind, ItemKind::Fn);
    assert_eq!(table[&JsName::new("EAGER_HOLDER$h5".into())].kind, ItemKind::Fn);
    assert_eq!(
        table[&JsName::new("entry".into())].js,
        "function entry(){return HELP$h0()[0].len+PAD$h1()[0]+BIG$h2()[1]+SMALL$h3[0]+EAGER_HOLDER$h5()[0][0]}\n"
    );
}

#[test]
fn keeps_heavy_binding_eager_when_referenced_by_exported_static_or_vtable() {
    let mut table = BTreeMap::new();
    for item in [
        LinkItem::for_test(
            "BUF$h0",
            ItemKind::Const,
            "const BUF$h0=new Uint8Array(4096);\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "PUB_WRAP",
            ItemKind::Static,
            "let PUB_WRAP=[BUF$h0];\n",
            &["BUF$h0"],
            Linkage::exported("PUB_WRAP".into()),
        ),
        LinkItem::for_test(
            "LAZY_U8$h1",
            ItemKind::Static,
            "let LAZY_U8$h1=new Uint8Array(65536);\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "entry",
            ItemKind::Fn,
            "function entry(){return PUB_WRAP[0][0]+LAZY_U8$h1[0]}\n",
            &["PUB_WRAP", "LAZY_U8$h1"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let reachable: Vec<JsName> = table.keys().cloned().collect();
    assert_eq!(defer_heavy_bindings(&mut table, &reachable), 1);
    assert_eq!(table[&JsName::new("BUF$h0".into())].kind, ItemKind::Const);
    assert_eq!(table[&JsName::new("LAZY_U8$h1".into())].kind, ItemKind::Fn);
}

#[test]
fn skips_exported_or_directly_assigned_statics() {
    let mut table = BTreeMap::new();
    for item in [
        LinkItem::for_test(
            "PUB_BUF",
            ItemKind::Static,
            "let PUB_BUF=Array(1024).fill(0);\n",
            &[],
            Linkage::exported("PUB_BUF".into()),
        ),
        LinkItem::for_test(
            "REASSIGNED$h0",
            ItemKind::Static,
            "let REASSIGNED$h0=Array(1024).fill(0);\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "entry",
            ItemKind::Fn,
            "function entry(){REASSIGNED$h0=PUB_BUF;return REASSIGNED$h0[0]}\n",
            &["PUB_BUF", "REASSIGNED$h0"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let reachable: Vec<JsName> = table.keys().cloned().collect();
    assert_eq!(defer_heavy_bindings(&mut table, &reachable), 0);
}

#[test]
fn skips_single_quoted_or_template_literal_initializers() {
    let mut table = BTreeMap::new();
    for item in [
        LinkItem::for_test(
            "SINGLE$h0",
            ItemKind::Const,
            "const SINGLE$h0=__rt.utf8('a=1');\n",
            &["__rt"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "TEMPLATE$h1",
            ItemKind::Const,
            "const TEMPLATE$h1=__rt.utf8(`${side()}`);\n",
            &["__rt"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "entry",
            ItemKind::Fn,
            "function entry(){return SINGLE$h0.len+TEMPLATE$h1.len}\n",
            &["SINGLE$h0", "TEMPLATE$h1"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let reachable: Vec<JsName> = table.keys().cloned().collect();
    assert_eq!(defer_heavy_bindings(&mut table, &reachable), 0);
}

#[test]
fn defers_new_array_uint8_literal_and_medium_low_use_tables() {
    let med_arr = format!("[{}]", (0..64).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    let mut table = BTreeMap::new();
    for item in [
        LinkItem::for_test(
            "NEW_ARR$h0",
            ItemKind::Static,
            "let NEW_ARR$h0=new Array(256).fill(0);\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "U8_LIT$h1",
            ItemKind::Const,
            &format!("const U8_LIT$h1=new Uint8Array({med_arr});\n"),
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "TINY_U8$h3",
            ItemKind::Const,
            "const TINY_U8$h3=new Uint8Array([1,2,3,4]);\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "MED_TBL$h2",
            ItemKind::Const,
            &format!("const MED_TBL$h2={med_arr};\n"),
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "entry",
            ItemKind::Fn,
            "function entry(){return NEW_ARR$h0[0]+U8_LIT$h1[1]+TINY_U8$h3[0]+MED_TBL$h2[2]}\n",
            &["NEW_ARR$h0", "U8_LIT$h1", "TINY_U8$h3", "MED_TBL$h2"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let reachable: Vec<JsName> = table.keys().cloned().collect();
    assert_eq!(defer_heavy_bindings(&mut table, &reachable), 3);
    assert_eq!(table[&JsName::new("NEW_ARR$h0".into())].kind, ItemKind::Fn);
    assert_eq!(table[&JsName::new("U8_LIT$h1".into())].kind, ItemKind::Fn);
    assert_eq!(table[&JsName::new("TINY_U8$h3".into())].kind, ItemKind::Const);
    assert_eq!(table[&JsName::new("MED_TBL$h2".into())].kind, ItemKind::Fn);
}

#[test]
fn rejects_impure_property_calls_and_trailing_index_suffixes() {
    let med_arr = format!("[{}]", (0..64).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    let mut table = BTreeMap::new();
    for item in [
        LinkItem::for_test(
            "PROP_CALL$h0",
            ItemKind::Const,
            "const PROP_CALL$h0=[foo.bar(),new Uint8Array(512)];\n",
            &["foo"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "MAP_CALL$h1",
            ItemKind::Const,
            "const MAP_CALL$h1=Array(512).fill(0).map(fn);\n",
            &["fn"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "IND_CALL$h2",
            ItemKind::Const,
            "const IND_CALL$h2=[([fn])[0](),new Uint8Array(512)];\n",
            &["fn"],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "IDX_ARR$h3",
            ItemKind::Const,
            &format!("const IDX_ARR$h3={med_arr}[0];\n"),
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "IDX_FILL$h4",
            ItemKind::Const,
            "const IDX_FILL$h4=Array(512).fill(0)[0];\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "IDX_U8$h5",
            ItemKind::Const,
            "const IDX_U8$h5=new Uint8Array(512)[0];\n",
            &[],
            Linkage::internal(),
        ),
        LinkItem::for_test(
            "entry",
            ItemKind::Fn,
            "function entry(){return PROP_CALL$h0[0]+MAP_CALL$h1[0]+IND_CALL$h2[0]+IDX_ARR$h3+IDX_FILL$h4+IDX_U8$h5}\n",
            &["PROP_CALL$h0", "MAP_CALL$h1", "IND_CALL$h2", "IDX_ARR$h3", "IDX_FILL$h4", "IDX_U8$h5"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let reachable: Vec<JsName> = table.keys().cloned().collect();
    assert_eq!(defer_heavy_bindings(&mut table, &reachable), 0);
}
