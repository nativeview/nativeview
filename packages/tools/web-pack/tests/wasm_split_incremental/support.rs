//! Shared synthetic WASM graph builder and filesystem helpers for incremental split tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use nativeview_web_pack::wasm_split::{
    SplitDelta, SplitOptions, SplitResult, split_wasm_module_incremental,
    split_wasm_module_with_options,
};
use nativeview_web_pack::{BundleInput, PackOptions, PackResult, pack_web_bundle};
use wasm_encoder::{
    CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection, ImportSection,
    Instruction, MemorySection, MemoryType, Module, RefType, TableSection, TableType, TypeSection,
    ValType,
};

// Route mask bits call the left and right branches of a diamond respectively. The helpers
// stay in the module when they change ownership, so function numbering stays stable.
#[derive(Clone)]
pub struct Graph {
    pub routes: Vec<(String, u8, i32)>,
    pub base: i32,
    pub left: i32,
    pub core: i32,
    pub padding: usize,
    pub table: u64,
    pub pages: u64,
    pub imported: bool,
    pub extra_type: bool,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            routes: [("a", 1, 1), ("b", 3, 2), ("c", 2, 3), ("d", 0, 4)]
                .map(|(id, mask, add)| (id.to_owned(), mask, add))
                .into(),
            base: 10,
            left: 100,
            core: 5,
            padding: 0,
            table: 1,
            pages: 1,
            imported: false,
            extra_type: false,
        }
    }
}

impl Graph {
    pub fn wasm(&self) -> Vec<u8> {
        let mut m = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]);
        if self.extra_type {
            types.ty().function([ValType::I64], []);
        }
        m.section(&types);
        let offset = u32::from(self.imported);
        if self.imported {
            let mut imports = ImportSection::new();
            imports.import("host", "value", EntityType::Function(0));
            m.section(&imports);
        }
        let mut functions = FunctionSection::new();
        for _ in 0..4 + self.routes.len() {
            functions.function(0);
        }
        m.section(&functions);
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            minimum: self.table,
            maximum: None,
            table64: false,
            shared: false,
        });
        m.section(&tables);
        let mut memory = MemorySection::new();
        memory.memory(MemoryType {
            minimum: self.pages,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        m.section(&memory);
        let mut exports = ExportSection::new();
        exports.export("main", ExportKind::Func, offset);
        for (i, (name, ..)) in self.routes.iter().enumerate() {
            exports.export(
                &format!("__nv_split_{name}"),
                ExportKind::Func,
                offset + 4 + i as u32,
            );
        }
        m.section(&exports);
        let mut code = CodeSection::new();
        let mut body = |value, calls: &[u32], padding, mem| {
            let mut f = Function::new([]);
            f.instruction(&Instruction::I32Const(value));
            for &idx in calls {
                f.instruction(&Instruction::Call(idx));
                f.instruction(&Instruction::I32Add);
            }
            if mem {
                f.instruction(&Instruction::MemorySize(0));
                f.instruction(&Instruction::I32Add);
            }
            for _ in 0..padding {
                f.instruction(&Instruction::I32Const(8));
                f.instruction(&Instruction::I32Add);
            }
            f.instruction(&Instruction::End);
            code.function(&f);
        };
        body(self.core, &[], 0, false);
        body(self.base, &[], 0, false);
        body(self.left, &[offset + 1], 0, false);
        body(200, &[offset + 1], 0, false);
        for (_, mask, add) in &self.routes {
            let mut calls = vec![offset];
            for i in 0..2 {
                if mask & (1 << i) != 0 {
                    calls.push(offset + 2 + i);
                }
            }
            body(*add, &calls, self.padding, *mask == 0);
        }
        m.section(&code);
        m.finish()
    }
}

pub fn files(root: &Path) -> Vec<PathBuf> {
    let mut list = Vec::new();
    for entry in fs::read_dir(root).expect("list") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            list.extend(files(&path));
        } else {
            list.push(path);
        }
    }
    list
}

pub fn backdate(root: &Path) -> BTreeMap<PathBuf, SystemTime> {
    for path in files(root) {
        fs::File::options()
            .write(true)
            .open(path)
            .expect("open")
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000))
            .expect("backdate");
    }
    mtimes(root)
}

pub fn mtimes(root: &Path) -> BTreeMap<PathBuf, SystemTime> {
    files(root)
        .into_iter()
        .map(|p| {
            let mtime = p.metadata().expect("metadata").modified().expect("mtime");
            (p, mtime)
        })
        .collect()
}

/// Relative path and content of every file below a directory.
pub type Tree = BTreeMap<PathBuf, Vec<u8>>;

pub fn tree(root: &Path) -> Tree {
    files(root)
        .into_iter()
        .map(|p| {
            (
                p.strip_prefix(root).expect("beneath root").to_owned(),
                fs::read(p).expect("asset"),
            )
        })
        .collect()
}

/// Names what differs instead of printing two trees of bytes.
#[track_caller]
pub fn assert_same(actual: &Tree, expected: &Tree) {
    let only = |a: &Tree, b: &Tree| -> Vec<PathBuf> {
        a.keys().filter(|path| !b.contains_key(*path)).cloned().collect()
    };
    let (extra, missing) = (only(actual, expected), only(expected, actual));
    assert!(extra.is_empty() && missing.is_empty(), "extra: {extra:?}, missing: {missing:?}");
    for (path, bytes) in expected {
        assert!(&actual[path] == bytes, "{} has other bytes", path.display());
    }
}

pub fn write_wasm_loader_js(js: &Path, wasm_filename: &str) {
    fs::write(
        js,
        format!(
            r#"
async function init() {{
  const url = new URL("{wasm_filename}", import.meta.url);
  const bytes = await (await fetch(url)).arrayBuffer();
  const {{ instance }} = await WebAssembly.instantiate(bytes, {{}});
  return instance.exports;
}}
export {{ init as default }};
"#
        ),
    )
    .expect("JS");
}

pub fn bundle(root: &Path, wasm: &[u8], opts: &PackOptions) -> PackResult {
    let js = root.join("app.js");
    let source = root.join("app_bg.wasm");
    write_wasm_loader_js(&js, "app_bg.wasm");
    fs::write(&source, wasm).expect("input");
    pack_web_bundle(&BundleInput::single_wasm_bindgen(js, source), opts).expect("pack")
}

pub fn parity(root: &Path, graph: &Graph, options: &SplitOptions) -> SplitDelta {
    let wasm = graph.wasm();
    let (fresh, delta) = split_wasm_module_incremental(&wasm, options, root).expect("incremental");
    let cold = split_wasm_module_with_options(&wasm, options).expect("cold");
    assert_eq!(fresh, cold);
    if let SplitResult::Split(out) = fresh {
        assert_eq!(
            fs::read(root.join("primary.wasm")).expect("primary"),
            out.primary
        );
        for (id, chunk) in out.chunks {
            let path = root.join(format!("chunk_{id}.wasm"));
            assert_eq!(fs::read(path).expect("route"), chunk.wasm);
        }
        assert_eq!(
            delta.emitted.len() + delta.reused.len(),
            out.shared_chunks.len() + graph.routes.len() + 1
        );
    }
    delta
}

pub fn dir_entries(dir: &Path) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    fs::read_dir(dir)
        .expect("read_dir")
        .map(|entry| entry.expect("dir entry").path())
        .collect()
}
