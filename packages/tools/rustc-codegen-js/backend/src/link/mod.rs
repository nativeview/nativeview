//! Whole-program linking: reachability, zombie reporting and emission.
//!
//! # What "linking" means here
//!
//! There is no linker. A program is the set of JavaScript items reachable from its roots, printed
//! in an order that respects module level initialization. So the link step is a graph walk:
//!
//! 1. collect every item from this crate's compiled modules and from each linked rlib;
//! 2. deduplicate — the same generic instantiation may be codegenned in several crates, which is
//!    fine as long as the two spellings agree, and an outright bug if they do not;
//! 3. mark the roots: the `#[no_mangle]`/`#[export_name]`/`#[used]` items **of the crate being
//!    linked** and any `--js-root=NAME`;
//! 4. breadth-first search over `refs` **intersected with the item table**, remembering which item
//!    first reached each one;
//! 5. report the zombies in reachable items only, each with the chain that made it reachable;
//! 6. print the reachable items, module level bindings first.
//!
//! Step 4 is where the naming invariants earn their keep: `refs` is every identifier the item's
//! JavaScript mentions, `Object` and `_3` and `bb` included, and the intersection is what turns
//! that into a call graph. See `naming.rs`.
//!
//! # Two entry points
//!
//! [`link`] is the real one, used for `--crate-type bin`/`cdylib`. Rlibs delegate to rustc's own
//! `link_binary`, which packs the objects into an archive for a later link to read back.
//!
//! [`prune_objects`] handles the single-crate `--emit=obj` path that `scripts/compile.sh` uses,
//! which never reaches [`link`] at all. It runs the same graph walk over the objects that were
//! just written and rewrites them in place, so a plain `rustc --emit=obj -o out.js` gets the same
//! dead-code elimination and the same zombie reporting as a real link.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use rustc_codegen_ssa::back::archive::ArArchiveBuilderBuilder;
use rustc_codegen_ssa::back::link::{each_linked_rlib, link_binary};
use rustc_codegen_ssa::diagnostics::LinkRlibError;
use rustc_codegen_ssa::{CompiledModules, CrateInfo};
use rustc_errors::DiagCtxtHandle;
use rustc_metadata::EncodedMetadata;
use rustc_session::Session;
use rustc_session::config::{OutFileName, OutputFilenames};
use rustc_session::output::{OutputType, out_filename};
use rustc_structures::CrateType;

use crate::driver::JsModule;
use crate::item::{ItemKind, ItemMap, JsName, Linkage, LinkItem, read_object, write_program};
use crate::jsast;
use crate::opts::Modules;

mod chunks;
mod const_fold;
mod graph;
mod icf;
mod inline;
mod lazy;
mod print;

use chunks::*;
use graph::*;
use print::*;

/// The name the runtime shim is bound to. Emitted calls are `__rt.<symbol>(...)`, in either mode.
const SHIM_NAMESPACE: &str = "__rt";

/// The `CodegenBackend::link` hook.
pub(crate) fn link(
    sess: &Session,
    compiled_modules: CompiledModules,
    crate_info: CrateInfo,
    metadata: EncodedMetadata,
    outputs: &OutputFilenames,
) {
    // An rlib is not a program: it is a bag of objects for a later link to pick from, and rustc
    // already knows how to build one. Deleting unreachable items here would delete exactly the
    // items the downstream crate is about to ask for.
    if !crate_info.crate_types.iter().any(is_program) {
        link_binary(
            sess,
            &ArArchiveBuilderBuilder,
            compiled_modules,
            crate_info,
            metadata,
            outputs,
            "js",
        );
        return;
    }

    let mut items = Vec::new();
    let mut types = crate::ir::TypeTable::default();
    let mut wbg_programs = Vec::new();
    for module in &compiled_modules.modules {
        if let Some(path) = &module.object {
            read_into(sess.dcx(), path, &mut types, &mut items, &mut wbg_programs);
        }
    }
    if let Some(module) = &compiled_modules.allocator_module
        && let Some(path) = &module.object {
            read_into(sess.dcx(), path, &mut types, &mut items, &mut wbg_programs);
        }

    // Everything this crate depends on, in the archives rustc built for them.
    //
    // A dependency's exports are *not* this program's roots. That is how a static archive behaves
    // everywhere else — a member is pulled in when something needs it, not because it defines a
    // public symbol — and here it is the difference between a hello-world and all of `core`:
    // `compiler_builtins` marks a few hundred items `#[no_mangle]`, and rooting them would drag in
    // `libm`, `fmt` and the whole panic machinery for a program that never calls any of it.
    let crate_type = crate_info.crate_types.iter().copied().find(is_program);
    if let Err(err) = each_linked_rlib(&crate_info, crate_type, &mut |_, path| {
        let first = items.len();
        read_archive_into(sess.dcx(), path, &mut types, &mut items, &mut wbg_programs);
        for item in &mut items[first..] {
            item.linkage.demote();
        }
    }) {
        // The error type is not `Debug`; its variants all mean the same thing here, which is
        // that a dependency has no rlib to read items out of.
        let reason = match err {
            LinkRlibError::MissingFormat => "no dependency format was computed",
            LinkRlibError::IncompatibleDependencyFormats { .. } => {
                "the crate types disagree about how dependencies are linked"
            }
            LinkRlibError::NotFound { .. } => "a dependency's rlib is missing",
            LinkRlibError::OnlyRmetaFound { .. } => "a dependency has metadata but no rlib",
        };
        sess.dcx().err(format!("rustc_codegen_js cannot read the linked rlibs: {reason}"));
    }

    let path = match crate_type {
        Some(ct) => out_filename(sess, ct, outputs, crate_info.local_crate_name),
        None => outputs.path(OutputType::Exe),
    };
    match &path {
        OutFileName::Real(path) => {
            let program = resolve(sess, &types, items, &wbg_programs, "program", Some(path.as_path()));
            if let Err(err) = fs::write(path, program.as_bytes()) {
                sess.dcx().err(format!("error writing `{}`: {err}", path.display()));
            }
        }
        // Nothing to hang a `.map` off: a program on stdout has no path to name one after.
        OutFileName::Stdout => {
            let program = resolve(sess, &types, items, &wbg_programs, "program", None);
            print!("{program}");
        }
    }
}

/// Whether a crate type produces a finished program rather than an intermediate archive.
fn is_program(crate_type: &CrateType) -> bool {
    matches!(crate_type, CrateType::Executable | CrateType::Cdylib | CrateType::Dylib)
}

/// Prunes the objects a single-crate `--emit=obj` run just wrote.
///
/// The whole crate's items are gathered, the graph walk runs once, and the result replaces the
/// first object's contents; any further object is emptied, because rustc only ever copies one of
/// them onto the `-o` path.
///
/// The final `-o` path comes first in the candidate list on purpose: `join()` has already run
/// `produce_final_output_artifacts`, which *renames* a single codegen unit's object onto it, so
/// the temporary path the module still points at is usually gone by now.
pub(crate) fn prune_objects(sess: &Session, outputs: &OutputFilenames, modules: &CompiledModules) {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let OutFileName::Real(path) = outputs.path(OutputType::Object) {
        candidates.push(path);
    }
    for module in modules.modules.iter().chain(&modules.allocator_module) {
        if let Some(path) = &module.object
            && !candidates.contains(path) {
                candidates.push(path.clone());
            }
    }
    candidates.retain(|path| path.exists());

    let Some((first, rest)) = candidates.split_first() else {
        return;
    };

    let mut items = Vec::new();
    let mut types = crate::ir::TypeTable::default();
    let mut wbg_programs = Vec::new();
    for path in &candidates {
        read_into(sess.dcx(), path, &mut types, &mut items, &mut wbg_programs);
    }

    let program = resolve(sess, &types, items, &wbg_programs, "program", Some(first.as_path()));
    if let Err(err) = fs::write(first, program.as_bytes()) {
        sess.dcx().err(format!("error writing `{}`: {err}", first.display()));
    }
    for path in rest {
        let _ = fs::write(path, JsModule::prologue("(empty)").as_bytes());
    }
}

/// Whether this compilation writes a standalone object that nothing will link afterwards.
///
/// `--emit=obj` alone is `scripts/compile.sh`'s mode: rustc copies the single codegen unit's
/// object onto `-o` and stops. `--emit=link` (the default) means an rlib or a program is coming,
/// and pruning has to wait for [`link`], which can see the whole program.
pub(crate) fn is_standalone_object(sess: &Session) -> bool {
    let types = &sess.opts.output_types;
    types.contains_key(&OutputType::Object) && !types.contains_key(&OutputType::Exe)
}

// -------------------------------------------------------------------------------------------
// Reading
// -------------------------------------------------------------------------------------------

fn read_into(
    dcx: DiagCtxtHandle<'_>,
    path: &Path,
    types: &mut crate::ir::TypeTable,
    out: &mut Vec<LinkItem>,
    wbg_out: &mut Vec<Vec<u8>>,
) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            dcx.err(format!("error reading `{}`: {err}", path.display()));
            return;
        }
    };
    match read_object(&text) {
        Ok(Some(parsed)) => {
            types.merge(parsed.types);
            out.extend(parsed.items);
            wbg_out.extend(parsed.wbg_sections);
        }
        // No footer: not one of ours, or already a finished program. Nothing to link.
        Ok(None) => {}
        Err(err) => {
            dcx.err(format!("`{}`: {err}", path.display()));
        }
    }
}

/// Reads every `rcgjs` object out of an `ar` archive.
fn read_archive_into(
    dcx: DiagCtxtHandle<'_>,
    path: &Path,
    types: &mut crate::ir::TypeTable,
    out: &mut Vec<LinkItem>,
    wbg_out: &mut Vec<Vec<u8>>,
) {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            dcx.err(format!("error reading `{}`: {err}", path.display()));
            return;
        }
    };
    let archive = match object::read::archive::ArchiveFile::parse(&*bytes) {
        Ok(archive) => archive,
        Err(err) => {
            dcx.err(format!("`{}` is not a readable archive: {err}", path.display()));
            return;
        }
    };
    for member in archive.members() {
        let Ok(member) = member else { continue };
        let Ok(data) = member.data(&*bytes) else { continue };
        // Metadata and anything else that is not UTF-8 is not one of our objects.
        let Ok(text) = std::str::from_utf8(data) else { continue };
        match read_object(text) {
            Ok(Some(parsed)) => {
                types.merge(parsed.types);
                out.extend(parsed.items);
                wbg_out.extend(parsed.wbg_sections);
            }
            Ok(None) => {}
            Err(err) => {
                dcx.err(format!(
                    "`{}`, member `{}`: {err}",
                    path.display(),
                    String::from_utf8_lossy(member.name())
                ));
            }
        }
    }
}

// -------------------------------------------------------------------------------------------
// The graph walk
// -------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::graph::strip_unused_pin_leaves;
    use crate::item::{ItemKind, JsName, LinkItem, Linkage};
    use std::collections::BTreeMap;

    fn item(name: &str, js: &str, refs: &[&str]) -> (JsName, LinkItem) {
        let li = LinkItem::for_test(name, ItemKind::Fn, js, refs, Linkage::internal());
        (li.name.clone(), li)
    }

    #[test]
    fn strip_unused_pin_leaves_keeps_fl_for_expose_plus_to_linear_and_strips_without_expose() {
        let f = JsName::new("f".to_owned());
        let g = JsName::new("g".to_owned());
        let l0 = JsName::new("leaves$0".to_owned());
        let body = "function f(b){let p=__rt._pin(b,\"a\",0,16,leaves$0);let q={buf:p,off:\"y\",fo:8,fs:16,fl:leaves$0};return __rt.expose(__rt.to_linear(q,8,\"u64\"),8);}";
        let mut with_expose = BTreeMap::from([
            item("f", body, &["leaves$0"]),
            item("leaves$0", "const leaves$0=[[0,[\"x\"],\"u64\"]];", &[]),
        ]);
        assert!(!strip_unused_pin_leaves(&mut with_expose, &[f.clone(), l0.clone()]));
        assert!(with_expose[&f].js.contains("leaves$0"));

        let no_expose = "function g(b){let p=__rt._pin(b,\"a\",0,16,leaves$0);let q={buf:p,off:\"y\",fo:8,fs:16,fl:leaves$0};return __rt.to_linear(q,8,\"u64\");}";
        let mut without_expose = BTreeMap::from([
            item("g", no_expose, &["leaves$0"]),
            item("leaves$0", "const leaves$0=[[0,[\"x\"],\"u64\"]];", &[]),
        ]);
        assert!(strip_unused_pin_leaves(&mut without_expose, &[g.clone(), l0.clone()]));
        assert!(!without_expose[&g].js.contains("leaves$0"));
        assert!(!without_expose[&g].refs.contains(&l0));
    }
}
