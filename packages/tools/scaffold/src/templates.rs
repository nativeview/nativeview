//! The embedded template set: which files each module part writes.

use crate::names::CapName;
use crate::template::{render, render_line, Context};
use crate::{Leaf, ModuleRequest, PlannedFile, ScaffoldError};

/// When a template is part of the module.
#[derive(Clone, Copy)]
enum Part {
    /// Always: the spec-only root crate.
    Root,
    /// `--spec direct`.
    DirectSpec,
    /// Once per Rust leaf (`web`, `skia`), rendered with that leaf's variables.
    RustLeaf,
    /// The C module map of the generated C ABI header and root `CMakeLists.txt`, shared by the
    /// `apple` and `cxx` OS leaves.
    OsNative,
    /// `build.rs` — emitted whenever the crate ships a Direct-FFI spec (`emit_spec_bindings()`)
    /// or compiles an OS-native core.
    BuildRs,
    /// One host-language leaf.
    Host(Leaf),
}

struct Template {
    part: Part,
    /// Repository-relative path, itself a template.
    path: &'static str,
    body: &'static str,
}

macro_rules! templates {
    ($($part:expr => $path:literal : $file:literal,)*) => {
        &[$(Template { part: $part, path: $path, body: include_str!(concat!("../templates/", $file)) },)*]
    };
}

const TEMPLATES: &[Template] = templates! {
    Part::Root => "{{module}}/Cargo.toml": "root/Cargo.toml.tmpl",
    Part::Root => "{{module}}/README.md": "root/README.md.tmpl",
    Part::Root => "{{module}}/docs/index.mdx": "root/docs_index.mdx.tmpl",
    Part::Root => "{{module}}/src/lib.rs": "root/lib.rs.tmpl",
    Part::Root => "{{module}}/tests/support/mod.rs": "root/support.rs.tmpl",
    Part::Root => "{{module}}/tests/zero_alloc.rs": "root/zero_alloc.rs.tmpl",
    Part::Root => "{{module}}/benches/row_read.rs": "root/bench.rs.tmpl",
    Part::DirectSpec => "{{module}}/src/spec.rs": "root/spec.rs.tmpl",
    Part::DirectSpec => "{{module}}/docs/getting-started.mdx": "root/docs_getting_started.mdx.tmpl",
    Part::RustLeaf => "{{module}}/{{leaf}}/Cargo.toml": "rust-leaf/Cargo.toml.tmpl",
    Part::RustLeaf => "{{module}}/{{leaf}}/README.md": "rust-leaf/README.md.tmpl",
    Part::RustLeaf => "{{module}}/{{leaf}}/src/lib.rs": "rust-leaf/lib.rs.tmpl",
    Part::RustLeaf => "{{module}}/{{leaf}}/tests/registration.rs": "rust-leaf/tests.rs.tmpl",
    Part::RustLeaf => "{{module}}/{{leaf}}/benches/system_lookup.rs": "rust-leaf/bench.rs.tmpl",
    Part::BuildRs => "{{module}}/build.rs": "root/build.rs.tmpl",
    Part::OsNative => "{{module}}/CMakeLists.txt": "root/CMakeLists.txt.tmpl",
    Part::OsNative => "{{module}}/cxx/include/module.modulemap": "cxx/module.modulemap.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/Package.swift": "apple/Package.swift.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/Sources/{{pascal}}HybridAbi/abi.c": "apple/abi.c.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/Sources/{{pascal}}HybridAbi/include/module.modulemap": "apple/module.modulemap.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/Sources/NativeView{{pascal}}AppleCore/include/nv/{{snake}}/apple/impl.h": "apple/impl.h.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/Sources/NativeView{{pascal}}AppleCore/impl.m": "apple/impl.m.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/Sources/NativeView{{pascal}}Apple/Host.swift": "apple/Host.swift.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/include/nv/{{snake}}/apple/host.h": "apple/host.h.tmpl",
    Part::Host(Leaf::Apple) => "{{module}}/apple/Host.mm": "apple/Apple.mm.tmpl",
    Part::Host(Leaf::Android) => "{{module}}/android/build.gradle.kts": "android/build.gradle.kts.tmpl",
    Part::Host(Leaf::Android) => "{{module}}/android/settings.gradle.kts": "android/settings.gradle.kts.tmpl",
    Part::Host(Leaf::Android) => "{{module}}/android/gradle.properties": "android/gradle.properties.tmpl",
    Part::Host(Leaf::Android) => "{{module}}/android/consumer-rules.pro": "android/consumer-rules.pro.tmpl",
    Part::Host(Leaf::Android) => "{{module}}/android/.gitignore": "android/gitignore.tmpl",
    Part::Host(Leaf::Android) => "{{module}}/android/src/main/kotlin/io/github/nativeview/{{flat}}/Android{{pascal}}Host.kt": "android/Host.kt.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/cxx/include/nv/{{snake}}/unsupported.hpp": "cxx/unsupported.hpp.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/windows/include/nv/{{snake}}/windows/core.h": "windows/core.h.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/windows/core.c": "windows/core.c.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/windows/include/nv/{{snake}}/windows/host.hpp": "windows/host.hpp.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/windows/Host.cpp": "windows/Win.cpp.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/linux/include/nv/{{snake}}/linux/core.h": "linux/core.h.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/linux/core.c": "linux/core.c.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/linux/include/nv/{{snake}}/linux/host.hpp": "linux/host.hpp.tmpl",
    Part::Host(Leaf::Cxx) => "{{module}}/linux/Host.cpp": "linux/Linux.cpp.tmpl",
    Part::Host(Leaf::Dart) => "{{module}}/dart/pubspec.yaml": "dart/pubspec.yaml.tmpl",
    Part::Host(Leaf::Dart) => "{{module}}/dart/analysis_options.yaml": "dart/analysis_options.yaml.tmpl",
    Part::Host(Leaf::Dart) => "{{module}}/dart/lib/api.dart": "dart/library.dart.tmpl",
    Part::Host(Leaf::Dart) => "{{module}}/dart/lib/src/host.dart": "dart/host.dart.tmpl",
    Part::Host(Leaf::Dart) => "{{module}}/dart/test/host_test.dart": "dart/host_test.dart.tmpl",
};

/// Per-Rust-leaf variables: `(leaf, Leaf, backend crate, registry, system trait)`.
const fn rust_leaf_vars(leaf: Leaf) -> [&'static str; 5] {
    match leaf {
        Leaf::Skia => ["skia", "Skia", "backend-skia", "SkiaTableRegistry", "SkiaTableSystem"],
        Leaf::Tui => ["tui", "Tui", "backend-tui", "TuiTableRegistry", "TuiTableSystem"],
        _ => ["web", "Web", "backend-web", "WebTableRegistry", "WebTableSystem"],
    }
}

/// Renders the per-leaf imports and trait impl stub for `rust-leaf/lib.rs.tmpl`.
fn rust_leaf_code(leaf: Leaf, pascal: &str) -> (&'static str, String) {
    match leaf {
        Leaf::Skia => (
            "use nativeview_backend_skia::{CompositorTableSystem, PluginCanvas, SkiaTableRegistry, SkiaTableSystem};\n\
             use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};",
            format!(
                "impl CompositorTableSystem for {pascal}SkiaSystem {{\n\
                 \x20   fn slot(&self) -> TableSlot {{\n\
                 \x20       {pascal}::slot()\n\
                 \x20   }}\n\
                 }}\n\n\
                 impl SkiaTableSystem for {pascal}SkiaSystem {{\n\
                 \x20   /// Draws nothing yet: returns `false` (\"nothing drawn\") for every node.\n\
                 \x20   fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {{\n\
                 \x20       false\n\
                 \x20   }}\n\
                 }}"
            ),
        ),
        Leaf::Tui => (
            "use nativeview_backend_tui::{TuiPainter, TuiTableRegistry, TuiTableSystem};\n\
             use nativeview_compositor::CompositorTableSystem;\n\
             use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};",
            format!(
                "impl CompositorTableSystem for {pascal}TuiSystem {{\n\
                 \x20   fn slot(&self) -> TableSlot {{\n\
                 \x20       {pascal}::slot()\n\
                 \x20   }}\n\
                 }}\n\n\
                 impl TuiTableSystem for {pascal}TuiSystem {{\n\
                 \x20   /// Draws nothing yet: returns `false` (\"nothing drawn\") for every node.\n\
                 \x20   fn paint(&self, _store: &NodeStore, _node: NodeId, _painter: &mut TuiPainter<'_>) -> bool {{\n\
                 \x20       false\n\
                 \x20   }}\n\
                 }}"
            ),
        ),
        _ => (
            "use nativeview_backend_web::{WebTableRegistry, WebTableSystem};\n\
             use nativeview_store::{NvTable, TableSlot};",
            format!(
                "impl WebTableSystem for {pascal}WebSystem {{\n\
                 \x20   fn slot(&self) -> TableSlot {{\n\
                 \x20       {pascal}::slot()\n\
                 \x20   }}\n\
                 }}"
            ),
        ),
    }
}

/// Renders every new file of the module.
pub fn render_module(
    name: &CapName,
    req: &ModuleRequest,
    version: &str,
) -> Result<Vec<PlannedFile>, ScaffoldError> {
    let module = format!("packages/modules/{}", name.kebab);
    let leaf_list = if req.leaves.is_empty() {
        "None yet: `nv codegen abi` generates the host bindings of the spec.".to_string()
    } else {
        req.leaves.iter().map(|l| format!("`{l}/`")).collect::<Vec<_>>().join(", ")
    };
    let has = |l: Leaf| req.leaves.contains(&l);
    let base_vars = [
        ("module", module.as_str()),
        ("cap", name.kebab.as_str()),
        ("snake", name.snake.as_str()),
        ("pascal", name.pascal.as_str()),
        ("upper", name.upper.as_str()),
        ("flat", name.flat.as_str()),
        ("summary", req.summary.as_str()),
        ("leaf_list", leaf_list.as_str()),
        ("version", version),
    ];
    let os_native = has(Leaf::Apple) || has(Leaf::Cxx);
    let has_build_rs = req.direct_spec || os_native;
    let base_flags = [
        ("table", req.has_table()),
        ("direct", req.direct_spec),
        ("component", req.component),
        ("has_nv_metadata", req.direct_spec || req.has_table()),
        ("has_build_rs", has_build_rs),
        ("web", has(Leaf::Web)),
        ("skia", has(Leaf::Skia)),
        ("tui", has(Leaf::Tui)),
        ("apple", has(Leaf::Apple)),
        ("cxx", has(Leaf::Cxx)),
        ("os_native", os_native),
    ];

    let mut files = Vec::new();
    for t in TEMPLATES {
        let instances: Vec<Option<Leaf>> = match t.part {
            Part::Root => vec![None],
            Part::DirectSpec => if req.direct_spec { vec![None] } else { vec![] },
            Part::RustLeaf => req.leaves.iter().copied().filter(|l| l.is_rust()).map(Some).collect(),
            Part::OsNative => if os_native { vec![None] } else { vec![] },
            Part::BuildRs => if has_build_rs { vec![None] } else { vec![] },
            Part::Host(leaf) => if has(leaf) { vec![None] } else { vec![] },
        };
        for leaf in instances {
            let resolved_leaf = leaf.unwrap_or(Leaf::Web);
            let [leaf_dir, leaf_pascal, backend, registry, system] = rust_leaf_vars(resolved_leaf);
            let (leaf_imports, leaf_impl) = rust_leaf_code(resolved_leaf, &name.pascal);
            let mut vars = base_vars.to_vec();
            vars.extend([
                ("leaf", leaf_dir),
                ("Leaf", leaf_pascal),
                ("backend", backend),
                ("registry", registry),
                ("system", system),
                ("leaf_imports", leaf_imports),
                ("leaf_impl", leaf_impl.as_str()),
            ]);
            let mut flags = base_flags.to_vec();
            flags.push(("leaf_skia", leaf == Some(Leaf::Skia)));
            flags.push(("leaf_tui", leaf == Some(Leaf::Tui)));
            flags.push(("leaf_web", leaf == Some(Leaf::Web)));
            let ctx = Context { vars: &vars, flags: &flags };
            let rel = render_line(t.path, t.path, &ctx)?;
            let content = render(t.path, t.body, &ctx)?;
            files.push(PlannedFile { rel, content, edits_existing: false });
        }
    }
    Ok(files)
}
