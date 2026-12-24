//! Host ABI data generated with Askama templates (`packages/core/codegen/templates/`): the Core
//! and runtime scene ABIs, the word-table field specs, and the golden XXH64 vectors. Every file lands
//! next to the static runtime it plugs into (`packages/core/host-{cxx,swift,java,dart,ts}`).
//!
//! Inputs are borrowed: `nativeview-abi`'s `const` [`AbiFileDescriptor`]s and the `&'static TableDesc`s of
//! whichever table crate the caller links (`nativeview-cli` passes `nativeview_tables::CORE_TABLE_DESCS`), so
//! this crate never depends on a table crate. Templates are checked by `rustc` at compile time.

pub mod flat_op;
pub mod flat_record;
pub mod host_conformance;
pub mod java_host;
pub mod jni_frame;
pub mod layout;
pub mod model;
pub mod pack_direct;
pub mod policy;
pub mod scene_facts;
pub mod shared_values;
pub mod spell;
pub mod tables;
pub mod top_layer_vectors;
pub mod wire_protocol;
mod validate;

pub use flat_op::{FlatOpModule, generate_flat_op_codec_files};
pub use flat_record::generate_flat_record_files;
pub use shared_values::{
    generate_shared_value_sets_c, generate_shared_value_sets_dart, generate_shared_value_sets_java,
    generate_shared_value_sets_swift, generate_shared_value_sets_ts,
};


use askama::Template;
use nativeview_abi::schema::{AbiFileDescriptor, core_abi_descriptor, runtime_abi_descriptor};
use nativeview_abi::table::{TableDesc, ValueSetDesc};
use nativeview_codec::FlatRecordDesc;

use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;
use model::{AbiModel, HashVector, ModuleAbiModel, RuntimeAbiModel, hash_vectors};
use tables::{TableModel, merge_shared_value_sets, tables_model, value_sets, value_sets_with_core};
use jni_frame::JniFrameModel;
use spell::{c, dart, swift, ts};

const CORE: AbiFileDescriptor = core_abi_descriptor();
const RUNTIME: AbiFileDescriptor = runtime_abi_descriptor();

const CXX: &str = "packages/core/host-cxx";
const SWIFT: &str = "packages/core/host-swift";
const JAVA: &str = "packages/core/host-java/src";
const DART: &str = "packages/core/host-dart";
const TS: &str = "packages/core/host-ts";
const C_ABI_HEADER: &str = "packages/core/host-cxx/include/nv/generated/nv_abi.generated.h"; // under `CXX`
const C_RUNTIME_ABI_HEADER: &str =
    "packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h"; // under `CXX`
const C_WIRE_C11_CXX_HEADER: &str =
    "packages/core/host-cxx/include/nv/generated/nv_wire_c11.generated.h";

/// `nv_wire_c11.generated.h`: shared pure-C11 stack-first positional wire codec.
#[derive(Template)]
#[template(path = "c/nv/generated/wire_c11.h", escape = "none")]
struct CWireC11;

/// Standalone capability-module C11 / C++20 ABI header generated from `#[derive(NvAbi)]` types.
#[derive(Template)]
#[template(path = "c/nv/generated/module_abi.h", escape = "none")]
struct CModuleAbi<'a> {
    m: &'a ModuleAbiModel<'a>,
    guard: String,
}

/// Standalone capability-module Java ABI constants and enum codes generated from `#[derive(NvAbi)]`.
#[derive(Template)]
#[template(path = "java/NvModuleAbi.java", escape = "none")]
struct JavaModuleAbi<'a> {
    package: &'a str,
    class: &'a str,
    has_u64_const: bool,
    m: &'a ModuleAbiModel<'a>,
}

macro_rules! templates {
    ($($name:ident: $path:literal => $field:ident: $ty:ty;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            $field: &'a $ty,
        }
    )*};
}

templates! {
    CAbi: "c/nv/generated/abi.h" => m: AbiModel<'a>;
    CRuntimeAbi: "c/nv/generated/runtime_abi.h" => m: RuntimeAbiModel<'a>;
    CVectors: "c/hash_vectors.h" => vectors: [HashVector];
    SwiftVectors: "swift/HashVectors.swift" => vectors: [HashVector];
    JavaAbi: "java/NvAbi.java" => m: AbiModel<'a>;
    JavaRuntimeAbi: "java/NvRuntimeAbi.java" => m: RuntimeAbiModel<'a>;
    JavaJniFrame: "java/NvJniFrame.java" => m: JniFrameModel;
    CxxJniFrame: "c/nv/generated/jni_frame.hpp" => m: JniFrameModel;
    JavaVectors: "java/HashVectors.java" => vectors: [HashVector];
    DartAbiFfi: "dart/abi_ffi.dart" => m: AbiModel<'a>;
    DartRuntimeAbi: "dart/runtime_abi.dart" => m: RuntimeAbiModel<'a>;
    DartVectors: "dart/hash_vectors.dart" => vectors: [HashVector];
    TsVectors: "ts/hash_vectors.ts" => vectors: [HashVector];
}

/// `nv_java_contract.generated.hpp`: compile-time assertions locking `NvRuntimeAbi.java` and
/// `NvJniFrame.java` to the C/C++ runtime ABI and packed JNI frame layout.
#[derive(Template)]
#[template(path = "c/nv/generated/java_contract.hpp", escape = "none")]
struct CxxJavaContract<'a> {
    rt: &'a RuntimeAbiModel<'a>,
    jni: &'a JniFrameModel,
}

/// `NvAbiConsts.generated.swift`: the Core and runtime scene constants of the pure-Swift reader.
#[derive(Template)]
#[template(path = "swift/AbiConsts.swift", escape = "none")]
struct SwiftAbiConsts<'a> {
    m: &'a AbiModel<'a>,
    rt: &'a RuntimeAbiModel<'a>,
}

/// `nv_abi_const.generated.dart`: the web-safe Core and runtime scene constants (the runtime
/// `SceneReader` runs on Dart-web too, so they never live in the `dart:ffi` runtime file).
#[derive(Template)]
#[template(path = "dart/abi_const.dart", escape = "none")]
struct DartAbiConst<'a> {
    m: &'a AbiModel<'a>,
    rt: &'a RuntimeAbiModel<'a>,
}

/// `nv_abi.generated.ts`: the Core constants and records plus the runtime scene layout
/// (`NV_SCENE_LAYOUT_WASM32`) the TypeScript `SceneReader` reads.
#[derive(Template)]
#[template(path = "ts/abi.ts", escape = "none")]
struct TsAbi<'a> {
    m: &'a AbiModel<'a>,
    rt: &'a RuntimeAbiModel<'a>,
}

/// The Core ABI model of the linked `nativeview-abi`.
pub fn abi_model() -> Result<AbiModel<'static>, CodegenError> {
    AbiModel::new(&CORE)
}

/// The runtime ABI model on top of `base` (`abi_model()`).
pub fn runtime_abi_model(base: &AbiModel<'static>) -> Result<RuntimeAbiModel<'static>, CodegenError> {
    RuntimeAbiModel::new(&RUNTIME, base)
}

/// Renders one template into a pre-sized buffer, ending in exactly one `\n` (Askama drops a
/// template's final newline). Output is LF-only by construction (asserted).
pub(crate) fn render(
    template: &dyn askama::DynTemplate,
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    render_with_cap(template, relative_path, 16 * 1024)
}

fn render_with_cap(
    template: &dyn askama::DynTemplate,
    relative_path: String,
    min_cap: usize,
) -> Result<GeneratedFile, CodegenError> {
    let mut content = String::with_capacity(template.size_hint().max(min_cap));
    template
        .dyn_render_into(&mut content)
        .map_err(|e| CodegenError::validation(format!("rendering {relative_path}: {e}")))?;
    content.push('\n');
    if content.contains('\r') {
        return Err(CodegenError::validation(format!(
            "{relative_path} contains a carriage return"
        )));
    }
    Ok(GeneratedFile {
        relative_path,
        content,
    })
}

/// `nv_abi.generated.h`: the merged C ABI header every C / C++ / Objective-C / Swift host imports.
pub fn generate_c_abi_header() -> Result<String, CodegenError> {
    let m = abi_model()?;
    Ok(render_with_cap(&CAbi { m: &m }, C_ABI_HEADER.to_owned(), 64 * 1024)?.content)
}

/// Renders a standalone capability-module C11 / C++20 ABI header from a `#[derive(NvAbi)]`
/// [`AbiFileDescriptor`], with cross-data-model `NV_STATIC_ASSERT` layout locks.
pub fn generate_module_c_abi_header(
    desc: &'static AbiFileDescriptor,
    stem: &str,
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let m = ModuleAbiModel::new(desc, &abi_model()?)?;
    let guard = format!("NV_{}_ABI_GENERATED_H", spell::screaming(stem));
    render(&CModuleAbi { m: &m, guard }, relative_path)
}

/// Renders a standalone capability-module Java ABI constants/enum class from a `#[derive(NvAbi)]`
/// [`AbiFileDescriptor`].
pub fn generate_module_java_abi_file(
    package: &str,
    class: &str,
    desc: &'static AbiFileDescriptor,
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let m = ModuleAbiModel::new(desc, &abi_model()?)?;
    let has_u64_const = m.consts().any(|k| k.ty == "u64");
    render(&JavaModuleAbi { package, class, has_u64_const, m: &m }, relative_path)
}

/// Renders the C runtime ABI header for an arbitrary validated [`RuntimeAbiModel`].
pub fn render_c_runtime_abi(m: &RuntimeAbiModel<'_>) -> Result<String, CodegenError> {
    Ok(render(&CRuntimeAbi { m }, C_RUNTIME_ABI_HEADER.to_owned())?.content)
}

/// Renders the Dart runtime ABI bindings for an arbitrary validated [`RuntimeAbiModel`].
pub fn render_dart_runtime_abi(m: &RuntimeAbiModel<'_>) -> Result<String, CodegenError> {
    Ok(render(
        &DartRuntimeAbi { m },
        format!("{DART}/lib/src/generated/nv_runtime_abi.generated.dart"),
    )?
    .content)
}

/// Every Core ABI file (C, Swift constants, Java, Dart const + `dart:ffi`, TypeScript), the C
/// runtime ABI header, and the five scene-fact readers.
pub fn generate_abi_files() -> Result<Vec<GeneratedFile>, CodegenError> {
    let m = abi_model()?;
    let runtime = runtime_abi_model(&m)?;
    let jni = JniFrameModel::new();
    let mut files = vec![
        render_with_cap(&CAbi { m: &m }, C_ABI_HEADER.to_owned(), 64 * 1024)?,
        render(&CRuntimeAbi { m: &runtime }, C_RUNTIME_ABI_HEADER.to_owned())?,
        render(&CWireC11, C_WIRE_C11_CXX_HEADER.to_owned())?,
        render(
            &SwiftAbiConsts { m: &m, rt: &runtime },
            format!("{SWIFT}/Sources/NativeViewHost/NvAbiConsts.generated.swift"),
        )?,
        render(
            &JavaAbi { m: &m },
            format!("{JAVA}/main/java/io/github/nativeview/host/generated/NvAbi.java"),
        )?,
        render(
            &JavaRuntimeAbi { m: &runtime },
            format!("{JAVA}/main/java/io/github/nativeview/host/generated/NvRuntimeAbi.java"),
        )?,
        render(
            &JavaJniFrame { m: &jni },
            format!("{JAVA}/main/java/io/github/nativeview/host/generated/NvJniFrame.java"),
        )?,
        render(
            &CxxJniFrame { m: &jni },
            format!("{CXX}/include/nv/generated/nv_jni_frame.generated.hpp"),
        )?,
        render(
            &CxxJavaContract { rt: &runtime, jni: &jni },
            format!("{CXX}/include/nv/generated/nv_java_contract.generated.hpp"),
        )?,
        wire_protocol::generate_hot_patch_cxx_header()?,
        render(
            &DartAbiConst { m: &m, rt: &runtime },
            format!("{DART}/lib/src/generated/nv_abi_const.generated.dart"),
        )?,
        render(
            &DartAbiFfi { m: &m },
            format!("{DART}/lib/src/generated/nv_abi_ffi.generated.dart"),
        )?,
        render(
            &DartRuntimeAbi { m: &runtime },
            format!("{DART}/lib/src/generated/nv_runtime_abi.generated.dart"),
        )?,
        render(
            &TsAbi { m: &m, rt: &runtime },
            format!("{TS}/src/generated/nv_abi.generated.ts"),
        )?,
    ];
    files.extend(scene_facts::generate_scene_fact_files()?);
    Ok(files)
}

/// The C11 / C++20 table header: the core one (`module: None`, adds `NV_TABLE_COUNT` /
/// `NV_TABLE_LIST`) or a capability module's (`NV_<MODULE>_TABLES_GENERATED_H`).
#[derive(Template)]
#[template(path = "c/nv/generated/tables.h", escape = "none")]
struct CTables<'a> {
    tables: &'a [TableModel<'a>],
    value_sets: &'a [&'static ValueSetDesc],
    guard: String,
    table_word: &'a str,
    core: bool,
}

impl<'a> CTables<'a> {
    fn new(
        tables: &'a [TableModel<'a>],
        value_sets: &'a [&'static ValueSetDesc],
        module: Option<&str>,
    ) -> Self {
        let guard = match module {
            Some(m) => format!("NV_{}_TABLES_GENERATED_H", spell::screaming(m)),
            None => "NV_TABLES_GENERATED_H".to_owned(),
        };
        let table_word = if module.is_some() { "<nv/host/table_word.h>" } else { "\"../host/table_word.h\"" };
        Self { tables, value_sets, guard, table_word, core: module.is_none() }
    }

    fn uses_nonfinite_float(&self) -> bool {
        self.tables.iter().flat_map(|t| &t.fields).any(|f| {
            matches!(f.default, tables::DefaultVal::F32(v) if !v.is_finite())
                || matches!(f.default, tables::DefaultVal::F64(v) if !v.is_finite())
        })
    }
}

/// Swift table mirror: field specs plus one `Nv<Set>` enum (variants) or namespace (flags) per
/// value set (or nested under `Values` for per-module mirrors).
#[derive(Template)]
#[template(path = "swift/Tables.swift", escape = "none")]
struct SwiftTables<'a> {
    namespace: &'a str,
    core: bool,
    import_host: bool,
    nest_value_sets: bool,
    tables: &'a [TableModel<'a>],
    value_sets: &'a [&'static ValueSetDesc],
}

/// Java word-table mirror (`NvTables`, `NvModuleTables`, or per-module `Nv<Mod>Tables`): field
/// specs, default rows, `Info` / `all()`, and one `Values.<Set>` class per value set.
#[derive(Template)]
#[template(path = "java/NvTables.java", escape = "none")]
pub(crate) struct JavaTables<'a> {
    pub(crate) package: &'a str,
    pub(crate) class: &'a str,
    pub(crate) doc: &'a str,
    pub(crate) tables: &'a [TableModel<'a>],
    pub(crate) value_sets: &'a [&'static ValueSetDesc],
}

/// Dart word-table mirror: field specs plus one `Nv<Set>` constant class per value set.
#[derive(Template)]
#[template(path = "dart/tables.dart", escape = "none")]
struct DartTables<'a> {
    core: bool,
    namespace: &'a str,
    list_name: &'a str,
    tables: &'a [TableModel<'a>],
    value_sets: &'a [&'static ValueSetDesc],
}

impl DartTables<'_> {
    fn uses_kind(&self, k: nativeview_abi::table::FieldKind) -> bool {
        self.tables.iter().flat_map(|t| &t.fields).any(|f| f.desc.kind == k)
    }

    fn uses_rgba(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::Color)
    }

    fn uses_length(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::Length)
    }

    fn uses_grid_line(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::GridLine)
    }
}

/// TypeScript word-table mirror (core `host-ts` or per-module leaf importing `@nativeview/host`).
#[derive(Template)]
#[template(path = "ts/tables.ts", escape = "none")]
struct TsTables<'a> {
    core: bool,
    list_name: &'a str,
    tables: &'a [TableModel<'a>],
    value_sets: &'a [&'static ValueSetDesc],
}

impl TsTables<'_> {
    fn uses_kind(&self, k: nativeview_abi::table::FieldKind) -> bool {
        self.tables.iter().flat_map(|t| &t.fields).any(|f| f.desc.kind == k)
    }

    fn uses_length(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::Length)
    }

    fn uses_grid_line(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::GridLine)
    }
}

/// Field specs, keys, schema hashes, and named field values of `tables` for every host runtime.
pub fn generate_table_files(tables: &[&TableDesc]) -> Result<Vec<GeneratedFile>, CodegenError> {
    let t = tables_model(tables)?;
    let sets = value_sets(&t)?;
    let tables = t.as_slice();
    Ok(vec![
        render(
            &CTables::new(tables, &sets, None),
            format!("{CXX}/include/nv/generated/nv_tables.generated.h"),
        )?,
        render(
            &SwiftTables {
                namespace: "NvTables",
                core: true,
                import_host: false,
                nest_value_sets: false,
                tables,
                value_sets: &sets,
            },
            format!("{SWIFT}/Sources/NativeViewHost/NvTables.generated.swift"),
        )?,
        render(
            &JavaTables {
                package: "io.github.nativeview.host.generated",
                class: "NvTables",
                doc: "Word-table keys, schema hashes, default rows, field specs, and value sets for {@code TableReader}.",
                tables,
                value_sets: &sets,
            },
            format!("{JAVA}/main/java/io/github/nativeview/host/generated/NvTables.java"),
        )?,
        render(
            &DartTables {
                core: true,
                namespace: "",
                list_name: "nvTables",
                tables,
                value_sets: &sets,
            },
            format!("{DART}/lib/src/generated/nv_tables.generated.dart"),
        )?,
        render(
            &TsTables {
                core: true,
                list_name: "NV_TABLES",
                tables,
                value_sets: &sets,
            },
            format!("{TS}/src/generated/nv_tables.generated.ts"),
        )?,
    ])
}

/// Upfront cross-check of all registered cross-module shared value sets against core table value
/// sets (rejects conflicting redefinitions or C constant collisions before any file is emitted).
pub fn validate_merged_shared_value_sets(
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
) -> Result<(), CodegenError> {
    let core_models = tables_model(core_tables)?;
    let core_sets = value_sets(&core_models)?;
    let _ = merge_shared_value_sets(&core_sets, shared_sets)?;
    Ok(())
}

pub(crate) fn module_value_sets(
    tables: &[TableModel<'_>],
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
    omit_shared: bool,
) -> Result<Vec<&'static ValueSetDesc>, CodegenError> {
    let core_models = tables_model(core_tables)?;
    let core_sets = value_sets(&core_models)?;
    let merged = merge_shared_value_sets(&core_sets, shared_sets)?;
    value_sets_with_core(tables, &merged, omit_shared)
}

/// The C11 / C++20 mirror of a capability module's tables (`module` = `canvas` ->
/// `NV_CANVAS_TABLES_GENERATED_H`, includes `<nv/host/table_word.h>` from `nv::host_cxx`).
/// The caller links the module and passes its descriptors plus `core_tables` and `shared_sets`
/// (for cross-check against core and cross-module `WordEnum` value sets), so this crate stays
/// module-free.
pub fn generate_module_table_header(
    module: &str,
    tables: &[&TableDesc],
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let t = tables_model(tables)?;
    let sets = module_value_sets(&t, core_tables, shared_sets, false)?;
    render(&CTables::new(&t, &sets, Some(module)), relative_path)
}

/// Per-module Swift table mirror (`Nv<Mod>Tables.generated.swift`) living in the module's own
/// Swift target (`import NativeViewHost`, value sets nested under `Values` to avoid collisions).
pub fn generate_swift_module_table_file(
    namespace: &str,
    tables: &[&TableDesc],
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let t = tables_model(tables)?;
    let sets = module_value_sets(&t, core_tables, shared_sets, true)?;
    render(
        &SwiftTables {
            namespace,
            core: false,
            import_host: true,
            nest_value_sets: true,
            tables: &t,
            value_sets: &sets,
        },
        relative_path,
    )
}

/// Per-module Java table mirror (`<package>.Nv<Mod>Tables`) living in the module's Android leaf.
pub fn generate_java_module_table_file(
    package: &str,
    class: &str,
    tables: &[&TableDesc],
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let t = tables_model(tables)?;
    let sets = module_value_sets(&t, core_tables, shared_sets, true)?;
    render(
        &JavaTables {
            package,
            class,
            doc: "Published capability-module word tables (same shape as {@code NvTables}).",
            tables: &t,
            value_sets: &sets,
        },
        relative_path,
    )
}

/// Per-module Dart table mirror (`nv_<stem>_tables.generated.dart`) importing `package:nativeview_host`.
pub fn generate_dart_module_table_file(
    namespace: &str,
    list_name: &str,
    tables: &[&TableDesc],
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let t = tables_model(tables)?;
    let sets = module_value_sets(&t, core_tables, shared_sets, true)?;
    render(
        &DartTables {
            core: false,
            namespace,
            list_name,
            tables: &t,
            value_sets: &sets,
        },
        relative_path,
    )
}

/// Per-module TypeScript table mirror (`nv_<stem>_tables.generated.ts`) importing `@nativeview/host`.
pub fn generate_ts_module_table_file(
    list_name: &str,
    tables: &[&TableDesc],
    core_tables: &[&TableDesc],
    shared_sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let t = tables_model(tables)?;
    let sets = module_value_sets(&t, core_tables, shared_sets, true)?;
    render(
        &TsTables {
            core: false,
            list_name,
            tables: &t,
            value_sets: &sets,
        },
        relative_path,
    )
}


/// The golden XXH64 vectors for every host runtime's test suite.
pub fn generate_hash_vector_files() -> Result<Vec<GeneratedFile>, CodegenError> {
    let v = hash_vectors();
    let vectors = v.as_slice();
    Ok(vec![
        render(
            &CVectors { vectors },
            format!("{CXX}/tests/hash_vectors.generated.h"),
        )?,
        render(
            &SwiftVectors { vectors },
            format!("{SWIFT}/Tests/NativeViewHostTests/HashVectors.generated.swift"),
        )?,
        render(
            &JavaVectors { vectors },
            format!("{JAVA}/test/java/io/github/nativeview/host/generated/HashVectors.java"),
        )?,
        render(
            &DartVectors { vectors },
            format!("{DART}/test/src/hash_vectors.generated.dart"),
        )?,
        render(
            &TsVectors { vectors },
            format!("{TS}/test/hash_vectors.generated.ts"),
        )?,
    ])
}

/// Every generated core host file: ABI, `tables`, the readers of `records`, the golden XXH64 vectors, and the core-homed `nv_policy!` families.
pub fn generate_all_abi_files(
    tables: &[&TableDesc],
    records: &[&'static FlatRecordDesc],
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut files = generate_abi_files()?;
    files.extend(generate_table_files(tables)?);
    files.extend(generate_flat_record_files(records)?);
    files.extend(generate_hash_vector_files()?);
    files.push(wire_protocol::generate_hot_patch_vector_file()?);
    files.extend(policy::generate_policy_files(nativeview_abi::runtime::CORE_POLICIES, &[])?);
    Ok(files)
}
