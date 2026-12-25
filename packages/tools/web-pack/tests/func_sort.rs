//! `sort_funcs`: order, renumbering of every kind of function reference, dropped and kept custom
//! sections, and broken input.
#![cfg(test)]

use nativeview_web_pack::func_sort::sort_funcs;
use wasm_encoder::{
    CodeSection, ConstExpr, CustomSection, ElementSection, Elements, EntityType, ExportKind,
    ExportSection, Function, FunctionSection, GlobalSection, GlobalType, HeapType, ImportSection,
    Instruction as I, Module, NameMap, NameSection, RefType, StartSection, TableSection,
    TableType, TypeSection, ValType,
};
use wasmparser::{ElementItems, ExternalKind, Operator, Parser, Payload, Validator, WasmFeatures};

/// Two imported functions around an imported global, then `big` (2), `start` (3), `mid` (4),
/// `tiny` (5) and `twin` (6), each of a type only it has, so a wrong type or index does not
/// validate or shows in [`Summary`].
fn sample() -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []);
    types.ty().function([ValType::I32], []);
    types.ty().function([ValType::I64], []);
    types.ty().function([ValType::F32], []);
    types.ty().function([ValType::F64], []);
    m.section(&types);

    let global = |val_type| GlobalType { val_type, mutable: false, shared: false };
    let mut imports = ImportSection::new();
    imports.import("env", "a", EntityType::Function(0));
    imports.import("env", "g", EntityType::Global(global(ValType::I32)));
    imports.import("env", "b", EntityType::Function(0));
    m.section(&imports);

    let mut funcs = FunctionSection::new();
    for ty in [1, 0, 2, 3, 4] {
        funcs.function(ty);
    }
    m.section(&funcs);

    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: 4,
        maximum: None,
        table64: false,
        shared: false,
    });
    m.section(&tables);

    let mut globals = GlobalSection::new();
    globals.global(global(ValType::Ref(RefType::FUNCREF)), &ConstExpr::ref_func(4));
    m.section(&globals);

    let mut exports = ExportSection::new();
    for (name, index) in [("a", 0), ("big", 2), ("mid", 4), ("tiny", 5), ("twin", 6)] {
        exports.export(name, ExportKind::Func, index);
    }
    m.section(&exports);
    m.section(&StartSection { function_index: 3 });

    let mut elems = ElementSection::new();
    elems.active(None, &ConstExpr::i32_const(0), Elements::Functions([2, 1].as_slice().into()));
    elems.passive(Elements::Expressions(
        RefType::FUNCREF,
        [ConstExpr::ref_func(6), ConstExpr::ref_null(HeapType::FUNC)].as_slice().into(),
    ));
    m.section(&elems);

    let mut code = CodeSection::new();
    // big: calls an import and every defined function.
    let mut big = Function::new([]);
    for op in [
        I::Call(1),
        I::Call(3),
        I::I64Const(0),
        I::Call(4),
        I::F32Const(0.0_f32),
        I::Call(5),
        I::RefFunc(6),
        I::Drop,
        I::End,
    ] {
        big.instruction(&op);
    }
    code.function(&big);
    // start: 3 instructions.
    let mut start = Function::new([]);
    start.instruction(&I::Nop).instruction(&I::Nop).instruction(&I::End);
    code.function(&start);
    // mid: 3 instructions and a local, one more than `start`.
    let mut mid = Function::new([(1, ValType::I32)]);
    mid.instruction(&I::Nop).instruction(&I::Nop).instruction(&I::End);
    code.function(&mid);
    // tiny and twin: equal sizes, so link order decides.
    for _ in 0..2 {
        let mut body = Function::new([]);
        body.instruction(&I::End);
        code.function(&body);
    }
    m.section(&code);
    m.finish()
}

#[derive(Debug, Default, PartialEq)]
struct Summary {
    func_types: Vec<u32>,
    exports: Vec<(String, u32)>,
    start: Option<u32>,
    elements: Vec<Option<u32>>,
    global_refs: Vec<u32>,
    /// `call` and `ref.func` targets per body.
    targets: Vec<Vec<u32>>,
    custom_sections: Vec<String>,
}

fn ref_func(expr: &wasmparser::ConstExpr<'_>) -> Option<u32> {
    expr.get_operators_reader().into_iter().find_map(|op| match op.expect("operator") {
        Operator::RefFunc { function_index } => Some(function_index),
        _ => None,
    })
}

fn summary(wasm: &[u8]) -> Summary {
    Validator::new_with_features(WasmFeatures::default()).validate_all(wasm).expect("valid module");
    let mut out = Summary::default();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.expect("payload") {
            Payload::FunctionSection(s) => {
                out.func_types = s.into_iter().map(|t| t.expect("type")).collect();
            }
            Payload::ExportSection(s) => {
                for export in s {
                    let export = export.expect("export");
                    assert_eq!(export.kind, ExternalKind::Func);
                    out.exports.push((export.name.to_owned(), export.index));
                }
            }
            Payload::StartSection { func, .. } => out.start = Some(func),
            Payload::ElementSection(s) => {
                for element in s {
                    match element.expect("element").items {
                        ElementItems::Functions(f) => {
                            out.elements.extend(f.into_iter().map(|i| Some(i.expect("index"))));
                        }
                        ElementItems::Expressions(_, e) => {
                            out.elements.extend(e.into_iter().map(|x| ref_func(&x.expect("expr"))));
                        }
                    }
                }
            }
            Payload::GlobalSection(s) => {
                out.global_refs =
                    s.into_iter().filter_map(|g| ref_func(&g.expect("global").init_expr)).collect();
            }
            Payload::CodeSectionEntry(body) => out.targets.push(
                body.get_operators_reader()
                    .expect("operators")
                    .into_iter()
                    .filter_map(|op| match op.expect("operator") {
                        Operator::Call { function_index }
                        | Operator::RefFunc { function_index } => Some(function_index),
                        _ => None,
                    })
                    .collect(),
            ),
            Payload::CustomSection(s) => out.custom_sections.push(s.name().to_owned()),
            _ => {}
        }
    }
    out
}

#[test]
fn orders_by_size_and_renumbers_every_reference() {
    let (sorted, count) = sort_funcs(&sample()).expect("sorted");
    assert_eq!(count, 5);
    // New order: tiny (2), twin (3), start (4), mid (5), big (6); imports 0 and 1 stay.
    assert_eq!(
        summary(&sorted),
        Summary {
            func_types: vec![3, 4, 0, 2, 1],
            exports: [("a", 0), ("big", 6), ("mid", 5), ("tiny", 2), ("twin", 3)]
                .map(|(name, index)| (name.to_owned(), index))
                .to_vec(),
            start: Some(4),
            elements: vec![Some(6), Some(1), Some(3), None],
            global_refs: vec![5],
            targets: vec![vec![], vec![], vec![], vec![], vec![1, 4, 5, 2, 3]],
            custom_sections: vec![],
        }
    );
}

#[test]
fn sorting_twice_changes_nothing() {
    let (once, _) = sort_funcs(&sample()).expect("sorted");
    let (twice, _) = sort_funcs(&once).expect("sorted again");
    assert_eq!(once, twice);
}

#[test]
fn drops_custom_sections_that_describe_the_old_order_and_keeps_the_rest() {
    let mut wasm = sample();
    let mut append = |section: &dyn Fn(&mut Module)| {
        let mut m = Module::new();
        section(&mut m);
        wasm.extend_from_slice(&m.finish()[8..]);
    };
    append(&|m| {
        let mut functions = NameMap::new();
        functions.append(2, "big");
        let mut names = NameSection::new();
        names.functions(&functions);
        m.section(&names);
    });
    for name in [
        "linking",
        "reloc.CODE",
        "reloc.DATA",
        ".debug_info",
        ".debug_line",
        "metadata.code.branch_hint",
        "sourceMappingURL",
        "external_debug_info",
        "app.version",
        "name.app",
    ] {
        // Two zero bytes: an empty vector for every section the reader knows.
        append(&|m| {
            m.section(&CustomSection { name: name.into(), data: [0, 0].as_slice().into() });
        });
    }
    let (sorted, _) = sort_funcs(&wasm).expect("sorted");
    assert_eq!(summary(&sorted).custom_sections, ["app.version", "name.app"]);
}

#[test]
fn modules_without_functions_pass_through() {
    let empty = Module::new().finish();
    assert_eq!(sort_funcs(&empty).expect("sorted"), (empty, 0));
}

#[test]
fn broken_input_is_an_error() {
    let sample = sample();
    assert!(sort_funcs(b"").is_err());
    assert!(sort_funcs(b"not wasm").is_err());
    for len in 9..sample.len() {
        // A cut between two sections is a module again, one without bodies for its functions.
        if let Ok((_, count)) = sort_funcs(&sample[..len]) {
            assert_eq!(count, 0, "cut at {len}");
        }
    }

    let mut declared_only = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []);
    declared_only.section(&types);
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    declared_only.section(&funcs);
    let err = sort_funcs(&declared_only.finish()).expect_err("no code section");
    assert!(err.contains("invalid code section size"), "{err}");
}

#[test]
fn a_component_is_an_error() {
    let component = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
    assert!(sort_funcs(&component).is_err());
}
