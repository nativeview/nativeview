//! Where the bytes of a WebAssembly module come from: its code by crate, and its data.

use std::collections::HashMap;

use wasmparser::{KnownCustom, Name, Parser, Payload, TypeRef};

/// Code and data of a module, from [`WasmSizes::of`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WasmSizes {
    /// Bytes of all function bodies.
    pub code: u64,
    /// Bytes of all data segments. They carry no names, so they belong to no crate here.
    pub data: u64,
    /// Code by crate, largest first.
    pub crates: Vec<CrateSize>,
}

/// The functions a crate defines. A generic function counts for the crate that defines it, also
/// where another crate chose its types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateSize {
    /// Name of the crate, or `None` for functions without a Rust name.
    pub name: Option<String>,
    /// Bytes of its function bodies.
    pub bytes: u64,
    /// Number of its functions.
    pub functions: usize,
}

impl WasmSizes {
    /// Reads `wasm`, which needs its `name` section: pass the linker's output, as `wasm-opt`
    /// strips the names.
    pub fn of(wasm: &[u8]) -> Result<Self, String> {
        let mut sizes = Self::default();
        let mut imported = 0;
        let mut bodies = Vec::new();
        let mut names = HashMap::new();
        for payload in Parser::new(0).parse_all(wasm) {
            match payload.map_err(describe)? {
                Payload::ImportSection(section) => {
                    for import in section {
                        let import = import.map_err(describe)?;
                        imported += u32::from(matches!(import.ty, TypeRef::Func(_)));
                    }
                }
                Payload::CodeSectionEntry(body) => bodies.push(body.range().len() as u64),
                Payload::DataSection(section) => {
                    for segment in section {
                        sizes.data += segment.map_err(describe)?.data.len() as u64;
                    }
                }
                Payload::CustomSection(section) => {
                    let KnownCustom::Name(section) = section.as_known() else {
                        continue;
                    };
                    for subsection in section {
                        let Name::Function(functions) = subsection.map_err(describe)? else {
                            continue;
                        };
                        for naming in functions {
                            let naming = naming.map_err(describe)?;
                            names.insert(naming.index, naming.name);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut crates: HashMap<Option<&str>, CrateSize> = HashMap::new();
        for (index, bytes) in (imported..).zip(bodies) {
            let name = names.get(&index).copied().and_then(crate_of);
            let size = crates.entry(name).or_insert_with(|| CrateSize {
                name: name.map(str::to_owned),
                bytes: 0,
                functions: 0,
            });
            size.bytes += bytes;
            size.functions += 1;
            sizes.code += bytes;
        }
        sizes.crates = crates.into_values().collect();
        sizes.crates.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        Ok(sizes)
    }
}

/// The crate that defines the function behind a mangled `symbol` (Rust's v0 mangling): the first
/// crate root in it, which is `C`, an optional disambiguator `s…_`, and the name after its length.
fn crate_of(symbol: &str) -> Option<&str> {
    let path = symbol.strip_prefix("_R")?;
    path.match_indices('C').find_map(|(at, _)| crate_root(&path[at + 1..]))
}

fn crate_root(text: &str) -> Option<&str> {
    let text = match text.strip_prefix('s') {
        Some(rest) => {
            let (disambiguator, rest) = rest.split_once('_')?;
            if !disambiguator.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                return None;
            }
            rest
        }
        None => text,
    };
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let length: usize = text[..digits].parse().ok()?;
    let rest = &text[digits..];
    // A separator stands before a name that starts with a digit or an underscore.
    let name = rest.strip_prefix('_').unwrap_or(rest).get(..length)?;
    let starts_well = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    (starts_well && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
        .then_some(name)
}

fn describe(error: wasmparser::BinaryReaderError) -> String {
    format!("could not read the module: {error}")
}

#[cfg(test)]
mod tests {
    use wasm_encoder::{
        CodeSection, ConstExpr, DataSection, EntityType, Function, FunctionSection, ImportSection,
        Instruction, MemorySection, MemoryType, Module, NameMap, NameSection, TypeSection,
    };

    use super::*;

    /// A module with one imported function, and one function of `nops` instructions per name.
    fn module(functions: &[(Option<&str>, usize)], data: &[u8]) -> Vec<u8> {
        let mut types = TypeSection::new();
        types.ty().function([], []);
        let mut imports = ImportSection::new();
        imports.import("host", "call", EntityType::Function(0));
        let mut declared = FunctionSection::new();
        let mut code = CodeSection::new();
        let mut names = NameMap::new();
        names.append(0, "_RNvCs1_8imported4call");
        for (index, &(name, nops)) in (1..).zip(functions) {
            declared.function(0);
            let mut body = Function::new([]);
            for _ in 0..nops {
                body.instruction(&Instruction::Nop);
            }
            body.instruction(&Instruction::End);
            code.function(&body);
            if let Some(name) = name {
                names.append(index, name);
            }
        }
        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1, maximum: None, memory64: false, shared: false, page_size_log2: None,
        });
        let mut segments = DataSection::new();
        segments.active(0, &ConstExpr::i32_const(0), data.iter().copied());
        let mut section = NameSection::new();
        section.functions(&names);
        let mut module = Module::new();
        module.section(&types).section(&imports).section(&declared).section(&memories);
        module.section(&code).section(&segments).section(&section);
        module.finish()
    }

    #[test]
    fn code_is_counted_by_crate_largest_first() {
        let sizes = WasmSizes::of(&module(
            &[
                (Some("_RNvNtCs9M4t6G3elCh_13nativeview_ui4card4view"), 10),
                (Some("_RINvNtCs1_4core3ptr9drop_glueNtCs9M4t6G3elCh_13nativeview_ui4CardE"), 30),
                (Some("_RNvMNtCs9M4t6G3elCh_13nativeview_ui4cardNtB2_4Card3new"), 40),
                (None, 5),
                (Some("memcpy"), 5),
            ],
            b"twelve bytes",
        ))
        .expect("a valid module");
        let found: Vec<_> =
            sizes.crates.iter().map(|size| (size.name.as_deref(), size.functions)).collect();
        assert_eq!(found, [(Some("nativeview_ui"), 2), (Some("core"), 1), (None, 2)]);
        assert_eq!(sizes.code, sizes.crates.iter().map(|size| size.bytes).sum::<u64>());
        assert!(sizes.crates[0].bytes >= 50);
        assert_eq!(sizes.data, 12);
    }

    #[test]
    fn a_crate_is_found_in_every_kind_of_symbol() {
        for (symbol, name) in [
            ("_RNvC7mycrate3foo", Some("mycrate")),
            ("_RNvCs1234_7mycrate3foo", Some("mycrate")),
            ("_RNvMs_Cs4fqI2P2rA04_7mycrateNtB4_3Foo3new", Some("mycrate")),
            ("_RNCNvCs1_7mycrate3foo0B3_", Some("mycrate")),
            ("_RNvXCs1_7mycrateNtB2_3FooNtNtCs2_4core5clone5Clone5clone", Some("mycrate")),
            ("_RINvCs1_7mycrate3fooCs2_5other", Some("mycrate")),
            ("_RNvCs1_8___hidden3foo", Some("__hidden")),
            ("_RNvCs1_8_1private3foo", None),
            ("_RNvCs1_99mycrate3foo", None),
            ("_RNvCs1", None),
            ("_RNvC", None),
            ("_R", None),
            ("_ZN7mycrate3foo17h0123456789abcdefE", None),
            ("__rust_alloc", None),
            ("", None),
        ] {
            assert_eq!(crate_of(symbol), name, "{symbol}");
        }
    }

    #[test]
    fn a_module_without_names_still_has_sizes() {
        let sizes = WasmSizes::of(&module(&[(None, 3)], b"")).expect("a valid module");
        assert_eq!(sizes.crates.len(), 1);
        assert_eq!(sizes.crates[0].name, None);
        assert_eq!(WasmSizes::of(b"\0asm\x01\0\0\0"), Ok(WasmSizes::default()));
    }

    #[test]
    fn a_damaged_module_is_an_error() {
        let module = module(&[(None, 3)], b"data");
        assert!(WasmSizes::of(&module[..module.len() - 1]).is_err());
        assert!(WasmSizes::of(b"not wasm").is_err());
    }
}
