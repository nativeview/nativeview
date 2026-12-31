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
mod pin_fl;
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
// Pin-leaf stripping
// -------------------------------------------------------------------------------------------

/// Drops unused `fl` (parent-leaves) metadata from `__rt._pin` / `__rt._pin_made` calls
/// (preserving any trailing numeric array element stride `aes` used by `ptr::eq` / `fieldPlace`),
/// `{ ..., fl: leaves$... }` field slots, and `__rt.erase(..., leaves$...)` layout metadata unless
/// reachable items require them (`P0-4`, `P0-7`).
pub(super) fn strip_unused_pin_leaves(
    types: &crate::ir::TypeTable,
    table: &mut BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> bool {
    let any_has = |needle: &str| {
        reachable.iter().any(|n| table.get(n).is_some_and(|it| it.js.contains(needle)))
    };
    let has_thin = any_has("__rt.thin");
    let has_to_linear = any_has("__rt.to_linear");
    let has_expose = any_has("__rt.expose");
    let has_from_addr = any_has("__rt.from_addr") || any_has("__rt.lin_from_addr");
    let has_scale = any_has("__rt.scale");
    let has_unscale = any_has("__rt.unscale");
    let has_offset = any_has("__rt.offset");
    let has_wrap = any_has("__rt.wrap");
    let has_typed_recast = reachable.iter().any(|n| {
        table.get(n).is_some_and(|it| has_typed_recast_call(&it.js))
    });
    let has_field_window = reachable.iter().any(|n| {
        table.get(n).is_some_and(|it| has_field_window_call(&it.js))
    });
    let keep_all_fl = has_to_linear || (has_expose && has_from_addr);
    let keep_field_fl = keep_all_fl
        || (has_unscale && (has_scale || has_offset))
        || (has_offset && (has_typed_recast || has_wrap || has_field_window))
        || has_field_window;
    let opaque_leaves: std::collections::HashSet<String> = reachable
        .iter()
        .filter(|n| n.as_str().starts_with("leaves$"))
        .filter(|n| {
            table.get(*n).is_some_and(|it| {
                it.kind == ItemKind::Const
                    && it.js.split_once('=').is_some_and(|(_, rhs)| {
                        let r = rhs.trim();
                        r.starts_with("[[0, [], \"\",") || r.starts_with("[[0,[],\"\",")
                    })
            })
        })
        .map(|n| n.as_str().to_owned())
        .collect();
    if keep_all_fl && has_thin && opaque_leaves.is_empty() {
        return false;
    }
    let keep_pin_leaves = (!keep_all_fl && keep_field_fl && !types.types.is_empty())
        .then(|| pin_fl::collect_lift_parent_leaves(types, table, reachable));
    let cfg = StripCfg {
        keep_all_fl, keep_field_fl, keep_erase_leaves: has_thin,
        strip_opaque_thin: !has_expose && !opaque_leaves.is_empty(),
        strip_small_fs: !keep_field_fl && !has_expose,
        opaque_leaves: &opaque_leaves, keep_leaves: keep_pin_leaves.as_ref(),
    };
    let mut changed = false;
    for name in reachable {
        let Some(item) = table.get_mut(name) else { continue };
        let Some(rewritten) = strip_pin_fl_in_js(&item.js, &cfg) else { continue };
        let mut live = std::collections::HashSet::new();
        crate::minify::for_each_ident_kind(&rewritten, |_, ident, kind| {
            if kind == crate::minify::IdentKind::Code { live.insert(ident.to_owned()); }
        });
        item.refs.retain(|r| live.contains(r.as_str()));
        item.js = rewritten;
        changed = true;
    }
    changed
}

fn has_typed_recast_call(js: &str) -> bool {
    let mut pos = 0;
    while let Some(i) = js[pos..].find("__rt.recast(") {
        let open = pos + i + 11;
        if let Some(close) = inline::find_matching_delim(js, open, b'(', b')')
            && let Some(c1) = nth_top_level_comma(&js[open + 1..close], 1)
        {
            let a2_start = open + 1 + c1 + 1;
            let a2_end = nth_top_level_comma(&js[a2_start..close], 1)
                .map_or(close, |n| a2_start + n);
            if !matches!(js[a2_start..a2_end].trim(), "undefined" | "void 0") {
                return true;
            }
        }
        pos = open + 1;
    }
    false
}

fn has_field_window_call(js: &str) -> bool {
    let mut pos = 0;
    while let Some(i) = js[pos..].find("__rt.window(") {
        let open = pos + i + 11;
        if let Some(close) = inline::find_matching_delim(js, open, b'(', b')') {
            let a1_end = nth_top_level_comma(&js[open + 1..close], 1)
                .map_or(close, |n| open + 1 + n);
            let a1 = js[open + 1..a1_end].trim();
            let is_box_uninit = a1.contains("box_new_uninit");
            let is_unerase_recast = a1.starts_with("__rt.recast(") && !has_typed_recast_call(a1);
            if !is_box_uninit && !is_unerase_recast {
                return true;
            }
        }
        pos = open + 1;
    }
    false
}

struct StripCfg<'a> {
    keep_all_fl: bool,
    keep_field_fl: bool,
    keep_erase_leaves: bool,
    strip_opaque_thin: bool,
    strip_small_fs: bool,
    opaque_leaves: &'a std::collections::HashSet<String>,
    keep_leaves: Option<&'a pin_fl::KeepLiftLeaves>,
}

fn strip_pin_fl_in_js(js: &str, cfg: &StripCfg<'_>) -> Option<String> {
    let StripCfg {
        keep_all_fl, keep_field_fl, keep_erase_leaves, strip_opaque_thin, strip_small_fs,
        opaque_leaves, keep_leaves,
    } = *cfg;
    if (keep_all_fl || (!js.contains("__rt._pin") && !js.contains("fl:")))
        && ((keep_erase_leaves && opaque_leaves.is_empty() && !js.contains("__rt.addr(__rt.erase("))
            || !js.contains("__rt.erase("))
        && (!strip_opaque_thin || !js.contains("__rt.thin("))
    {
        return None;
    }
    let bytes = js.as_bytes();
    let mut removals: Vec<(usize, usize)> = Vec::new();
    crate::minify::for_each_ident_kind(js, |at, ident, kind| {
        let rest = at + ident.len();
        if kind == crate::minify::IdentKind::Code && ident == "__rt" {
            if strip_opaque_thin && bytes[rest..].starts_with(b".thin(") {
                let open = rest + 5;
                if let Some(close) = inline::find_matching_delim(js, open, b'(', b')')
                    && let Some(c4) = nth_top_level_comma(&js[open + 1..close], 4)
                {
                    let arg5 = open + 1 + c4;
                    let leaf_ident = js[arg5 + 1..close].trim().trim_end_matches("()");
                    if leaf_ident.starts_with("leaves$") && opaque_leaves.contains(leaf_ident) {
                        let cut = if let Some(c3) = nth_top_level_comma(&js[open + 1..close], 3)
                            && matches!(js[open + 1 + c3 + 1..arg5].trim(), "void 0" | "undefined")
                        {
                            if let Some(c2) = nth_top_level_comma(&js[open + 1..close], 2)
                                && matches!(js[open + 1 + c2 + 1..open + 1 + c3].trim(), "void 0" | "undefined")
                            {
                                open + 1 + c2
                            } else {
                                open + 1 + c3
                            }
                        } else {
                            arg5
                        };
                        removals.push((cut, close));
                    }
                }
                return;
            }
            if bytes[rest..].starts_with(b".erase(") {
                let open = rest + 6;
                if let Some(close) = inline::find_matching_delim(js, open, b'(', b')')
                    && let Some(c3) = nth_top_level_comma(&js[open + 1..close], 3)
                {
                    let arg4 = open + 1 + c3;
                    let leaf_ident = js[arg4 + 1..close].trim().trim_end_matches("()");
                    let in_addr = js[..at].trim_end().ends_with("__rt.addr(");
                    if leaf_ident.starts_with("leaves$")
                        && (!keep_erase_leaves || in_addr || opaque_leaves.contains(leaf_ident))
                    {
                        if let Some(c2) = nth_top_level_comma(&js[open + 1..close], 2)
                            && matches!(js[open + 1 + c2 + 1..arg4].trim(), "void 0" | "undefined")
                            && let Some(c1) = nth_top_level_comma(&js[open + 1..close], 1)
                        {
                            // Bare-struct `__rt.erase(ref, sz, undefined, leaves$N)` -> `ref`
                            // when `!has_thin`, inside `__rt.addr(...)`, or pure opaque (`[[0,[],"",N]]`).
                            removals.push((at, open + 1));
                            removals.push((open + 1 + c1, close + 1));
                        } else {
                            removals.push((arg4, close));
                        }
                    }
                }
                return;
            }
            if keep_all_fl { return; }
            let spec = if bytes[rest..].starts_with(b"._pin(") {
                Some((5, 2, 4))
            } else if bytes[rest..].starts_with(b"._pin_made(") {
                Some((10, 3, 5))
            } else {
                None
            };
            if let Some((open_off, fo_commas, arg_commas)) = spec {
                let open = rest + open_off;
                if let Some(close) = inline::find_matching_delim(js, open, b'(', b')') {
                    let inner = &js[open + 1..close];
                    let fo_c = nth_top_level_comma(inner, fo_commas);
                    let fs_c = nth_top_level_comma(inner, fo_commas + 1);
                    let numeric_fo = fo_c.is_some_and(|fc| {
                        let fo_end = fs_c.unwrap_or(inner.len());
                        !matches!(inner[fc + 1..fo_end].trim(), "void 0" | "undefined")
                    });
                    if let Some(comma) = nth_top_level_comma(inner, arg_commas) {
                        let arg_start = open + 1 + comma;
                        if js[arg_start + 1..close].trim_start().starts_with("leaves$") {
                            let end = nth_top_level_comma(&js[arg_start + 1..close], 1)
                                .map_or(close, |next| arg_start + 1 + next);
                            let leaf_ident = js[arg_start + 1..end].trim().trim_end_matches("()");
                            let keep_this = keep_field_fl && numeric_fo
                                && keep_leaves.is_none_or(|k| k.pin.contains(leaf_ident));
                            if !keep_this {
                                let small_fs = strip_small_fs && numeric_fo && end == close
                                    && fs_c.is_some_and(|fsc| {
                                        inner[fsc + 1..comma].trim().parse::<u64>().is_ok_and(|n| n <= 256)
                                    });
                                removals.push((if small_fs { open + 1 + fs_c.unwrap_or(comma) } else { arg_start }, end));
                            }
                        }
                    } else if strip_small_fs && numeric_fo && let Some(fsc) = fs_c
                        && inner[fsc + 1..].trim().parse::<u64>().is_ok_and(|n| n <= 256)
                    {
                        removals.push((open + 1 + fsc, close));
                    }
                }
                return;
            }
        }
        if kind == crate::minify::IdentKind::Property && ident == "fl" {
            if keep_all_fl || (keep_field_fl && keep_leaves.is_none()) { return; }
            let mut comma = at;
            while comma > 0 && bytes[comma - 1].is_ascii_whitespace() { comma -= 1; }
            if comma == 0 || bytes[comma - 1] != b',' { return; }
            let mut val = rest;
            while val < bytes.len() && bytes[val].is_ascii_whitespace() { val += 1; }
            if bytes.get(val) != Some(&b':') { return; }
            val += 1;
            while val < bytes.len() && bytes[val].is_ascii_whitespace() { val += 1; }
            if !bytes[val..].starts_with(b"leaves$") { return; }
            let mut end = val + 7;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'$')
            {
                end += 1;
            }
            let leaf_ident = &js[val..end];
            if keep_field_fl && keep_leaves.is_some_and(|k| k.field.contains(leaf_ident)) {
                return;
            }
            if bytes[end..].starts_with(b"()") { end += 2; }
            removals.push((comma - 1, end));
        }
    });
    if removals.is_empty() { return None; }
    removals.sort_unstable_by_key(|&(start, _)| start);
    let mut out = String::with_capacity(js.len());
    let mut cursor = 0usize;
    for (start, end) in removals {
        if start < cursor { continue; }
        out.push_str(&js[cursor..start]);
        cursor = end;
    }
    out.push_str(&js[cursor..]);
    Some(out)
}

fn nth_top_level_comma(s: &str, target: usize) -> Option<usize> {
    let b = s.as_bytes();
    let (mut i, mut depth, mut commas) = (0usize, 0usize, 0usize);
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' { i += 2; } else if b[i] == q { i += 1; break; } else { i += 1; }
                }
            }
            b'(' | b'[' | b'{' => { depth += 1; i += 1; }
            b')' | b']' | b'}' => { depth = depth.saturating_sub(1); i += 1; }
            b',' if depth == 0 => {
                commas += 1;
                if commas == target { return Some(i); }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::strip_unused_pin_leaves;
    use crate::ir::TypeTable;
    use crate::item::{ItemKind, JsName, Linkage, LinkItem};

    fn item(name: &str, js: &str, refs: &[&str]) -> (JsName, LinkItem) {
        let kind = if name.starts_with("leaves$") { ItemKind::Const } else { ItemKind::Fn };
        let li = LinkItem::for_test(name, kind, js, refs, Linkage::internal());
        (li.name.clone(), li)
    }

    #[test]
    fn strip_unused_pin_leaves_keeps_fl_for_to_linear_without_expose_and_strips_unused() {
        let empty = TypeTable::default();
        let (f, g, h, q) = (
            JsName::new("f".to_owned()),
            JsName::new("g".to_owned()),
            JsName::new("h".to_owned()),
            JsName::new("q".to_owned()),
        );
        let l0 = JsName::new("leaves$0".to_owned());

        let to_lin_only = "function g(b){let p=__rt._pin(b,\"a\",0,16,leaves$0);let q={buf:p,off:\"y\",fo:8,fs:16,fl:leaves$0};return __rt.to_linear(q,8,\"u64\");}";
        let mut with_to_lin = BTreeMap::from([
            item("g", to_lin_only, &["leaves$0"]),
            item("leaves$0", "const leaves$0=[[0,[\"x\"],\"u64\"]];", &[]),
        ]);
        assert!(!strip_unused_pin_leaves(&empty, &mut with_to_lin, &[g.clone(), l0.clone()]));
        assert!(with_to_lin[&g].js.contains("leaves$0"));

        let expose_and_from = "function f(b){let p=__rt._pin(b,\"a\",0,16,leaves$0);return __rt.from_addr(__rt.expose(p,16),8);}";
        let mut with_expose_from = BTreeMap::from([
            item("f", expose_and_from, &["leaves$0"]),
            item("leaves$0", "const leaves$0=[[0,[\"x\"],\"u64\"]];", &[]),
        ]);
        assert!(!strip_unused_pin_leaves(&empty, &mut with_expose_from, &[f.clone(), l0.clone()]));

        let ptr_eq_only = "function q(b){let p=__rt._pin(b,\"arr\",4,12,leaves$0,4);return __rt.ptr_eq(p,b);}";
        let mut with_ptr_eq = BTreeMap::from([
            item("q", ptr_eq_only, &["leaves$0"]),
            item("leaves$0", "const leaves$0=[[4,[\"arr\"],\"u32\",2]];", &[]),
        ]);
        assert!(strip_unused_pin_leaves(&empty, &mut with_ptr_eq, &[q.clone(), l0.clone()]));
        assert!(!with_ptr_eq[&q].js.contains("leaves$0"));
        assert!(with_ptr_eq[&q].js.contains("__rt._pin(b,\"arr\",4,12,4)"));

        let unused = "function h(b){let p=__rt._pin(b,\"a\",0,16,leaves$0);let q={buf:p,off:\"y\",fo:8,fs:16,fl:leaves$0};return __rt.expose(q,8);}";
        let mut stripped = BTreeMap::from([
            item("h", unused, &["leaves$0"]),
            item("leaves$0", "const leaves$0=[[0,[\"x\"],\"u64\"]];", &[]),
        ]);
        assert!(strip_unused_pin_leaves(&empty, &mut stripped, &[h.clone(), l0.clone()]));
        assert!(!stripped[&h].js.contains("leaves$0"));
        assert!(!stripped[&h].refs.contains(&l0));
    }
}
