//! Zero-copy `wasmparser` module reader and `__nv_split_<chunk_id>` discovery.

use std::collections::BTreeSet;
use std::ops::Range;

use wasmparser::{
    CompositeInnerType, Data, Element, Encoding, Export, ExternalKind, FuncType, FunctionBody,
    Global, GlobalType, Import, MemoryType, Parser, Payload, RecGroup, Table, TableType, TagType,
    TypeRef,
};

use super::{SPLIT_SYMBOL_PREFIX, SplitError, is_valid_chunk_id};

/// One discovered `__nv_split_<chunk_id>` exported function root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SplitRoot {
    pub chunk_id: String,
    pub export_name: String,
    pub orig_func_idx: u32,
}

/// Structured representation of a parsed WebAssembly module ready for graph partitioning and
/// reencoding.
pub(crate) struct ParsedModule<'a> {
    /// Non-custom section payloads excluding functions, code and data, which are partitioned by the plan.
    pub layout: Vec<(u8, &'a [u8])>,
    pub type_hash: u64,
    pub wasm_bytes: &'a [u8],
    pub rec_groups: Vec<RecGroup>,
    pub func_types: Vec<Option<FuncType>>,
    pub imports: Vec<Import<'a>>,
    pub imported_func_types: Vec<u32>,
    pub imported_table_types: Vec<TableType>,
    pub imported_memory_types: Vec<MemoryType>,
    pub imported_global_types: Vec<GlobalType>,
    pub defined_func_types: Vec<u32>,
    pub tables: Vec<Table<'a>>,
    pub memories: Vec<MemoryType>,
    pub tags: Vec<TagType>,
    pub globals: Vec<Global<'a>>,
    pub exports: Vec<Export<'a>>,
    pub start: Option<u32>,
    pub elements: Vec<Element<'a>>,
    pub data_count: Option<u32>,
    pub code_section_range: Option<Range<usize>>,
    pub code_bodies: Vec<FunctionBody<'a>>,
    pub data_section_range: Option<Range<usize>>,
    pub datas: Vec<Data<'a>>,
    pub linking_section: Option<&'a [u8]>,
    pub reloc_code_section: Option<&'a [u8]>,
    pub reloc_data_section: Option<&'a [u8]>,
    /// Marks saved by [`super::attach_code_refs`].
    pub code_refs_section: Option<&'a [u8]>,
    pub split_roots: Vec<SplitRoot>,
}

impl<'a> ParsedModule<'a> {
    pub(crate) fn parse(wasm: &'a [u8]) -> Result<Self, SplitError> {
        let mut layout = Vec::new();
        let mut type_hash = 0;
        let mut rec_groups = Vec::new();
        let mut func_types = Vec::new();
        let mut imports = Vec::new();
        let mut imported_func_types = Vec::new();
        let mut imported_table_types = Vec::new();
        let mut imported_memory_types = Vec::new();
        let mut imported_global_types = Vec::new();
        let mut defined_func_types = Vec::new();
        let mut tables = Vec::new();
        let mut memories = Vec::new();
        let mut tags = Vec::new();
        let mut globals = Vec::new();
        let mut exports = Vec::new();
        let mut start = None;
        let mut elements = Vec::new();
        let mut data_count = None;
        let mut code_section_range = None;
        let mut code_bodies = Vec::new();
        let mut data_section_range = None;
        let mut datas = Vec::new();
        let mut linking_section = None;
        let mut code_refs_section = None;
        let mut reloc_code_section = None;
        let mut reloc_data_section = None;

        for payload in Parser::new(0).parse_all(wasm) {
            let payload = payload.map_err(|e| SplitError::Parse(e.to_string()))?;
            if !matches!(
                payload,
                Payload::CustomSection(_)
                    | Payload::FunctionSection(_)
                    | Payload::CodeSectionStart { .. }
                    | Payload::DataSection(_)
            ) && let Some((id, range)) = payload.as_section()
            {
                layout.push((id, &wasm[range]));
            }
            match payload {
                Payload::Version { encoding, .. } => {
                    if encoding != Encoding::Module {
                        return Err(SplitError::Unsupported(
                            "WebAssembly component binaries are not supported".to_owned(),
                        ));
                    }
                }
                Payload::TypeSection(reader) => {
                    type_hash = nativeview_hash::xxh64(&wasm[reader.range()], 0);
                    for group in reader {
                        let group = group.map_err(|e| SplitError::Parse(e.to_string()))?;
                        for sub in group.types() {
                            match &sub.composite_type.inner {
                                CompositeInnerType::Func(ft) => func_types.push(Some(ft.clone())),
                                _ => func_types.push(None),
                            }
                        }
                        rec_groups.push(group);
                    }
                }
                Payload::ImportSection(reader) => {
                    for imp in reader {
                        let imp = imp.map_err(|e| SplitError::Parse(e.to_string()))?;
                        match imp.ty {
                            TypeRef::Func(ty_idx) => imported_func_types.push(ty_idx),
                            TypeRef::Table(t) => imported_table_types.push(t),
                            TypeRef::Memory(m) => imported_memory_types.push(m),
                            TypeRef::Global(g) => imported_global_types.push(g),
                            TypeRef::Tag(_) => {}
                        }
                        imports.push(imp);
                    }
                }
                Payload::FunctionSection(reader) => {
                    for ty_idx in reader {
                        defined_func_types
                            .push(ty_idx.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::TableSection(reader) => {
                    for table in reader {
                        tables.push(table.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::MemorySection(reader) => {
                    for mem in reader {
                        memories.push(mem.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::TagSection(reader) => {
                    for tag in reader {
                        tags.push(tag.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::GlobalSection(reader) => {
                    for global in reader {
                        globals.push(global.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::ExportSection(reader) => {
                    for exp in reader {
                        exports.push(exp.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::StartSection { func, .. } => {
                    start = Some(func);
                }
                Payload::ElementSection(reader) => {
                    for elem in reader {
                        elements.push(elem.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::DataCountSection { count, .. } => {
                    data_count = Some(count);
                }
                Payload::CodeSectionStart { range, .. } => {
                    code_section_range = Some(range);
                }
                Payload::CodeSectionEntry(body) => {
                    code_bodies.push(body);
                }
                Payload::DataSection(reader) => {
                    data_section_range = Some(reader.range());
                    for data in reader {
                        datas.push(data.map_err(|e| SplitError::Parse(e.to_string()))?);
                    }
                }
                Payload::CustomSection(reader) => match reader.name() {
                    super::code_refs::CODE_REFS_SECTION => code_refs_section = Some(reader.data()),
                    "linking" => linking_section = Some(reader.data()),
                    "reloc.CODE" => reloc_code_section = Some(reader.data()),
                    "reloc.DATA" => reloc_data_section = Some(reader.data()),
                    _ => {}
                },
                Payload::End(_) => {}
                other => {
                    return Err(SplitError::Unsupported(format!(
                        "unexpected WASM section: {other:?}"
                    )));
                }
            }
        }

        if defined_func_types.len() != code_bodies.len() {
            return Err(SplitError::Parse(format!(
                "function section count ({}) != code section count ({})",
                defined_func_types.len(),
                code_bodies.len()
            )));
        }

        let num_imported_funcs = imported_func_types.len() as u32;
        let mut split_roots = Vec::new();
        let mut seen_root_funcs = BTreeSet::new();
        let mut seen_chunk_ids = BTreeSet::new();

        for exp in &exports {
            if exp.kind != ExternalKind::Func {
                continue;
            }
            let Some(chunk_id) = exp.name.strip_prefix(SPLIT_SYMBOL_PREFIX) else {
                continue;
            };
            if !is_valid_chunk_id(chunk_id)
                || chunk_id == super::SPLIT_SHARED_CHUNK_ID
                || chunk_id.starts_with(super::SPLIT_SHARED_CHUNK_PREFIX)
            {
                return Err(SplitError::InvalidChunkId {
                    export_name: exp.name.to_owned(),
                    chunk_id: chunk_id.to_owned(),
                });
            }
            if exp.index < num_imported_funcs {
                return Err(SplitError::Unsupported(format!(
                    "split export '{}' points to imported function {}",
                    exp.name, exp.index
                )));
            }
            if !seen_chunk_ids.insert(chunk_id.to_owned()) {
                return Err(SplitError::Unsupported(format!(
                    "duplicate split chunk_id '{chunk_id}'"
                )));
            }
            if !seen_root_funcs.insert(exp.index) {
                return Err(SplitError::Unsupported(format!(
                    "multiple split exports alias function index {}",
                    exp.index
                )));
            }
            split_roots.push(SplitRoot {
                chunk_id: chunk_id.to_owned(),
                export_name: exp.name.to_owned(),
                orig_func_idx: exp.index,
            });
        }

        split_roots.sort_by(|a, b| a.chunk_id.cmp(&b.chunk_id));

        Ok(Self {
            layout,
            type_hash,
            wasm_bytes: wasm,
            rec_groups,
            func_types,
            imports,
            imported_func_types,
            imported_table_types,
            imported_memory_types,
            imported_global_types,
            defined_func_types,
            tables,
            memories,
            tags,
            globals,
            exports,
            start,
            elements,
            data_count,
            code_section_range,
            code_bodies,
            data_section_range,
            datas,
            linking_section,
            reloc_code_section,
            reloc_data_section,
            code_refs_section,
            split_roots,
        })
    }

    #[inline]
    pub(crate) fn num_imported_funcs(&self) -> u32 {
        self.imported_func_types.len() as u32
    }

    #[inline]
    pub(crate) fn num_imported_tables(&self) -> u32 {
        self.imported_table_types.len() as u32
    }

    #[inline]
    pub(crate) fn num_imported_globals(&self) -> u32 {
        self.imported_global_types.len() as u32
    }

    pub(crate) fn func_type_idx(&self, orig_func_idx: u32) -> Result<u32, SplitError> {
        let num_imp = self.num_imported_funcs();
        if orig_func_idx < num_imp {
            Ok(self.imported_func_types[orig_func_idx as usize])
        } else {
            let def_idx = (orig_func_idx - num_imp) as usize;
            self.defined_func_types
                .get(def_idx)
                .copied()
                .ok_or_else(|| {
                    SplitError::Parse(format!("function index {orig_func_idx} out of bounds"))
                })
        }
    }

    pub(crate) fn func_type(&self, type_idx: u32) -> Result<&FuncType, SplitError> {
        self.func_types
            .get(type_idx as usize)
            .and_then(|opt| opt.as_ref())
            .ok_or_else(|| {
                SplitError::Parse(format!("type index {type_idx} is not a function type"))
            })
    }

    pub(crate) fn global_type(&self, orig_global_idx: u32) -> Result<GlobalType, SplitError> {
        let num_imp = self.num_imported_globals();
        if orig_global_idx < num_imp {
            Ok(self.imported_global_types[orig_global_idx as usize])
        } else {
            let def_idx = (orig_global_idx - num_imp) as usize;
            self.globals.get(def_idx).map(|g| g.ty).ok_or_else(|| {
                SplitError::Parse(format!("global index {orig_global_idx} out of bounds"))
            })
        }
    }

    pub(crate) fn memory0_type(&self) -> Option<MemoryType> {
        if let Some(m) = self.imported_memory_types.first() {
            Some(*m)
        } else {
            self.memories.first().copied()
        }
    }
}
