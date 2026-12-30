//! Printing: units of linked items, the shim import, export clauses and source maps.

use super::*;

/// One output file: the items it holds, the extra names it must export, and where it goes.
pub(super) struct Unit<'a> {
    /// What the file's header comment calls it.
    pub(super) label: String,
    /// Where the file is written, which is what its source map is named after. `None` for a
    /// program printed to stdout, which has no path to hang a `.map` off.
    pub(super) path: Option<PathBuf>,
    /// The items in print order: imports, then module level bindings, then the rest.
    pub(super) items: Vec<&'a LinkItem>,
    /// Names the export clause must carry beyond the items' own linkage, because another unit
    /// imports them from this one.
    pub(super) exports: BTreeSet<&'a str>,
}

/// Prints each unit, sharing one item rename across all of them.
///
/// The rename is shared because a name that crosses a file boundary is spelled in two places: the
/// definition in the unit that owns it, and the `import` clause of every unit that reaches it. One
/// map computed over the whole set is what keeps those spellings equal; computing a map per file
/// would rename the definition and the import to two different short names.
///
/// A single unit is the ordinary case, and then the corpus is that one program, so an unsplit
/// program is renamed exactly as it was before chunks existed.
pub(super) fn print_units(sess: &Session, units: &[Unit<'_>]) -> Vec<String> {
    let opts = crate::opts::get();
    let mut bodies: Vec<(String, Vec<u32>)> = units
        .iter()
        .map(|unit| {
            let header = (!opts.minify).then(|| JsModule::prologue(&unit.label));
            write_program(
                header.as_deref().unwrap_or_default(),
                &unit.items,
                opts.minify && !opts.source_map,
                opts.source_map,
            )
        })
        .collect();

    // Short 2-char top-level aliases for hot `__rt.*` helpers & live views (`DV`, `U8`) in
    // minified builds. Runs before `item_renames` so the allocated `$`-names enter the corpus
    // and are automatically excluded from item renaming.
    if opts.minify && opts.minify_items {
        let mut excluded: BTreeSet<String> = BTreeSet::new();
        for unit in units {
            for item in &unit.items {
                if let Some(fixed) = &item.linkage.fixed_name {
                    excluded.insert(fixed.clone());
                }
            }
        }
        for (body, _) in &bodies {
            crate::minify::for_each_ident_kind(body, |_, ident, kind| {
                if kind == crate::minify::IdentKind::Code && ident.starts_with('$') {
                    excluded.insert(ident.to_owned());
                }
            });
        }
        // Module locals do not cross chunk boundaries. Reuse the same shortest names in
        // every unit. The global item allocator below still reserves their union.
        let allow_bare_dollar = opts.modules == Modules::Esm;
        for (body, _) in &mut bodies {
            *body = crate::minify::shorten_rt_helpers_with(body, &excluded, allow_bare_dollar);
        }
    }

    // The whole-program half of minification: an item name can only be shortened once every
    // reference to it is in one place, which is here and nowhere earlier. See `minify/`.
    let (renames, prop_renames) = if opts.minify {
        let corpus: String = bodies.iter().map(|(text, _)| text.as_str()).collect();
        let renames = if opts.minify_items {
            let items: Vec<&LinkItem> =
                units.iter().flat_map(|unit| unit.items.iter().copied()).collect();
            warn_short_fixed_names(sess, &items);
            crate::minify::item_renames(&corpus, &items)
        } else {
            BTreeMap::new()
        };
        let prop_renames = crate::minify::prop_renames(&corpus);
        (renames, prop_renames)
    } else {
        (BTreeMap::new(), BTreeMap::new())
    };

    let mut printed = Vec::with_capacity(units.len());
    for (unit, (body, starts)) in units.iter().zip(&bodies) {
        let mut text = crate::minify::apply_renames(body, &renames);
        if !prop_renames.is_empty() {
            text = crate::minify::apply_prop_renames(&text, &prop_renames);
        }
        if opts.minify && opts.minify_items && opts.hoist_consts {
            text = crate::minify::pool_strings(text);
        }
        // After the rename, so that the clause is written once, out of the names that survived it,
        // and never scanned as if it were an item's code.
        text.push_str(&export_clause(unit, &renames));

        if let (true, Some(path)) = (opts.source_map, &unit.path) {
            let comment = write_source_map(sess, path, &text, &unit.items, starts);
            text.push_str(&comment);
        }
        // The `.d.ts` is written here because this is where a unit's surviving items and its
        // output path are both known, which is exactly what the file describes. It is synthesized
        // rather than emitted: nothing about `text` changes, which is why `js-dts` is not an
        // emit-affecting option.
        if let (true, Some(path)) = (opts.dts, &unit.path) {
            let path = path.with_extension("d.ts");
            let contents = crate::dts::module_dts(&unit.label, &unit.items);
            if let Err(err) = fs::write(&path, contents.as_bytes()) {
                sess.dcx().err(format!("error writing `{}`: {err}", path.display()));
            }
        }
        printed.push(text);
    }
    printed
}

/// The `import { __rt } from "..."` an ES module program calls the runtime shim through.
///
/// Using a named binding (`export const __rt = globalThis.__rt;`) rather than a module namespace
/// (`import * as __rt`) hands every module the live mutable runtime object so `initWbg()`,
/// `bindWbgChunk()`, and lazy split chunk registration (`__rt.__nv_split_table`) can populate
/// bindings at runtime under ES module strict mode.
///
/// Synthesized here rather than by codegen, because it belongs to the program and not to any one
/// item: an item's own JavaScript is byte for byte the same in both module modes, which is what
/// keeps `js-modules` out of the options every object in a program must agree on.
///
/// It is deliberately not a root. `refs` already reports `__rt` for every `__rt.foo(...)` call in
/// the program — [`crate::jsast::visit_idents`] walks the object of a member expression — so the
/// reachability pass keeps this item exactly when something uses the shim, and drops it when
/// nothing does.
pub(super) fn shim_import() -> LinkItem {
    let source = crate::opts::get().shim_module.clone();
    let decl = jsast::import_named(
        vec![(SHIM_NAMESPACE.to_owned(), SHIM_NAMESPACE.to_owned())],
        source.clone(),
    );
    let style = match crate::opts::get().minify {
        true => jsast::Style::Compact,
        false => jsast::Style::Readable,
    };
    LinkItem {
        name: JsName::new(SHIM_NAMESPACE.to_owned()),
        kind: ItemKind::Import,
        js: jsast::program_to_string_styled(std::slice::from_ref(&decl), style),
        refs: Default::default(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: Linkage {
            fixed_name: Some(SHIM_NAMESPACE.to_owned()),
            root: false,
            exported: false,
        },
        debug_path: source,
        map: ItemMap::default(),
        dts: None,
    }
}

/// The trailing `export { .. };` naming the items the module exposes. Empty in script mode.
///
/// One clause at the end rather than an `export` keyword on each declaration, for the same reason
/// the import is synthesized here: an item's text must not depend on the module mode.
///
/// An item the program exposes to its host keeps its exact name, so minification never reaches it.
/// A name another chunk imports is a different case: it is internal to the program and gets
/// shortened like any other, so the clause is written out of `renames` rather than out of the
/// items, which is what makes the two ends of a cross-chunk import agree.
pub(super) fn export_clause(unit: &Unit<'_>, renames: &BTreeMap<String, String>) -> String {
    let opts = crate::opts::get();
    if opts.modules != Modules::Esm {
        return String::new();
    }
    let mut names: BTreeSet<&str> = unit
        .items
        .iter()
        .filter(|item| item.linkage.exported)
        .map(|item| item.name.as_str())
        .collect();
    names.extend(unit.exports.iter().copied());
    if names.is_empty() {
        return String::new();
    }
    let names: Vec<&str> =
        names.into_iter().map(|name| renames.get(name).map_or(name, String::as_str)).collect();
    match opts.minify {
        true => format!("export{{{}}};\n", names.join(",")),
        false => format!("export {{ {} }};\n", names.join(", ")),
    }
}

/// Warns about a fixed name a minified local could shadow.
///
/// A fixed name keeps its exact spelling, so it is the one kind of name in a minified program that
/// the local renamer cannot see and therefore cannot avoid. It only avoids the identifiers a function
/// *mentions*: a function that calls `counter_clicked` will never name a local that, but a function
/// that does not call it could — if the name were short enough for the allocator to reach, which
/// for anything past three characters it never is (that needs more than 3445 distinct locals in one
/// function). So the hazard is real only for a very short `#[no_mangle]` name, and saying so is
/// better than silently narrowing what the flag may be used on. `names.rs` documents the same
/// hazard for readable local names, which have had it all along.
pub(super) fn warn_short_fixed_names(sess: &Session, items: &[&LinkItem]) {
    let mut warned: BTreeSet<&str> = BTreeSet::new();
    for item in items {
        let Some(name) = &item.linkage.fixed_name else { continue };
        if name.len() <= 3 && !name.starts_with('$') && warned.insert(name.as_str()) {
            sess.dcx().warn(format!(
                "`{name}` keeps its exact name and is short enough that \
                 `-Cllvm-args=js-minify=on` could give a local the same one; rename it or drop \
                 the minification"
            ));
        }
    }
}

/// Writes the `.map` beside the program and returns the comment that points at it.
///
/// The comment goes last, as the format requires, and a finished program carries no `rcgjs` footer
/// for it to collide with — the footer belongs to object files, which never get a map because
/// nothing steps through an intermediate.
pub(super) fn write_source_map(
    sess: &Session,
    path: &Path,
    program: &str,
    items: &[&LinkItem],
    starts: &[u32],
) -> String {
    let file = path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let map_name = format!("{file}.map");
    let map_path = path.with_file_name(&map_name);

    let json = crate::sourcemap::build(sess, program, items, starts, &file);
    if let Err(err) = fs::write(&map_path, json.as_bytes()) {
        sess.dcx().err(format!("error writing `{}`: {err}", map_path.display()));
        return String::new();
    }
    format!("//# sourceMappingURL={map_name}\n")
}

/// Stands in for every function a reachable item calls that no item defines.
pub(super) fn stub_missing(table: &BTreeMap<JsName, LinkItem>, reachable: &[JsName]) -> Vec<LinkItem> {
    let mut missing: BTreeMap<JsName, LinkItem> = BTreeMap::new();
    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        for referenced in &item.refs {
            if table.contains_key(referenced)
                || !referenced.as_str().contains("$h")
                || missing.contains_key(referenced)
            {
                continue;
            }
            let minify = crate::opts::get().minify;
            let (js, refs) = if minify {
                let mut refs = BTreeSet::new();
                refs.insert(JsName::new(SHIM_NAMESPACE.to_owned()));
                (format!("function {name}(){{__rt.u()}}\n", name = referenced.as_str()), refs)
            } else {
                (
                    format!(
                        "\nfunction {name}() {{\n  throw new Error(\"rustc_codegen_js: `{name}` was \
                         never codegenned; the monomorphization collector proved every call to it \
                         unreachable\");\n}}\n",
                        name = referenced.as_str(),
                    ),
                    BTreeSet::new(),
                )
            };
            missing.insert(
                referenced.clone(),
                LinkItem {
                    name: referenced.clone(),
                    kind: ItemKind::Fn,
                    js,
                    refs,
                    zombies: Vec::new(),
                    seeds: Vec::new(),
                    ir: None,
                    linkage: Linkage::internal(),
                    debug_path: format!("stub for `{}`", referenced.as_str()),
                    map: ItemMap::default(),
                    dts: None,
                },
            );
        }
    }
    missing.into_values().collect()
}

/// Reports every zombie the program can reach, with the chain of items that reach it.
pub(super) fn report_zombies(
    sess: &Session,
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
    parents: &HashMap<JsName, JsName>,
    chunk: Option<&str>,
    reported: &mut BTreeSet<JsName>,
) {
    let mut named: Vec<&JsName> = reachable.iter().collect();
    named.sort();

    for name in named {
        let Some(item) = table.get(name) else { continue };
        if item.zombies.is_empty() || !reported.insert(name.clone()) {
            continue;
        }
        for zombie in &item.zombies {
            let mut diag = sess.dcx().struct_err(format!("{}: {}", zombie.loc, zombie.message));
            diag.note(format!("in `{}`", item.debug_path));
            if let Some(chunk) = chunk {
                diag.note(format!("in the chunk `{chunk}`"));
            }
            let mut current = name;
            let mut steps = 0;
            while let Some(parent) = parents.get(current) {
                let Some(parent_item) = table.get(parent) else { break };
                diag.note(format!("required by `{}`", parent_item.debug_path));
                current = parent;
                steps += 1;
                if steps == 16 {
                    diag.note("...");
                    break;
                }
            }
            diag.emit();
        }
    }
}

/// The items `names` lists, in print order: imports, then module level bindings, each after the
/// ones it reads, then everything else.
///
/// Those items and no others. A binding of another file may be read here too, but the unit imports
/// it, and a module has run by the time the one that imports it starts.
pub(super) fn order<'a>(
    table: &'a BTreeMap<JsName, LinkItem>,
    names: &'a [JsName],
) -> Vec<&'a LinkItem> {
    let mut names: Vec<&JsName> = names.iter().collect();
    names.sort();

    let mut out: Vec<&LinkItem> = Vec::with_capacity(names.len());

    let mut imports: Vec<&LinkItem> = names
        .iter()
        .filter_map(|name| table.get(*name))
        .filter(|item| item.kind == ItemKind::Import)
        .collect();
    imports.sort_by(|a, b| (&a.debug_path, &a.name).cmp(&(&b.debug_path, &b.name)));
    out.extend(imports);

    fn visit<'a>(
        name: &'a JsName,
        table: &'a BTreeMap<JsName, LinkItem>,
        waiting: &mut std::collections::HashSet<&'a JsName>,
        out: &mut Vec<&'a LinkItem>,
    ) {
        let Some(item) = table.get(name) else { return };
        if !item.kind.is_binding() || !waiting.remove(name) {
            return;
        }
        for referenced in &item.refs {
            visit(referenced, table, waiting, out);
        }
        out.push(item);
    }

    let mut waiting: std::collections::HashSet<&JsName> = names.iter().copied().collect();
    for name in &names {
        visit(name, table, &mut waiting, &mut out);
    }
    for name in &names {
        if let Some(item) = table.get(*name)
            && !item.kind.is_binding()
            && item.kind != ItemKind::Import
        {
            out.push(item);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_holds_its_own_bindings_in_reading_order_and_none_of_another_file() {
        let item = |name: &str, kind, refs: &[&str]| {
            LinkItem::for_test(name, kind, "", refs, Linkage::internal())
        };
        let table: BTreeMap<JsName, LinkItem> = [
            item("a_table", ItemKind::Const, &["common", "z_leaf", "run"]),
            item("b_cycle", ItemKind::Static, &["c_cycle"]),
            item("c_cycle", ItemKind::Static, &["b_cycle"]),
            item("common", ItemKind::Const, &["common_leaf"]),
            item("common_leaf", ItemKind::Const, &[]),
            item("run", ItemKind::Fn, &["a_table"]),
            item("shim", ItemKind::Import, &[]),
            item("z_leaf", ItemKind::Vtable, &["common_leaf"]),
        ]
        .map(|item| (item.name.clone(), item))
        .into();
        let ordered = |names: &[&str]| -> Vec<String> {
            let names: Vec<JsName> =
                names.iter().map(|name| JsName::new((*name).to_owned())).collect();
            order(&table, &names).into_iter().map(|item| item.name.as_str().to_owned()).collect()
        };

        // One file with everything in it.
        let every: Vec<&str> = table.keys().map(JsName::as_str).collect();
        assert_eq!(
            ordered(&every),
            ["shim", "common_leaf", "common", "z_leaf", "a_table", "c_cycle", "b_cycle", "run"]
        );
        // `common` and `common_leaf` are another file's: this one imports them, and a second
        // declaration of an imported name does not parse.
        assert_eq!(ordered(&["run", "a_table", "z_leaf", "shim"]), ["shim", "z_leaf", "a_table", "run"]);
        assert_eq!(ordered(&["common", "common_leaf"]), ["common_leaf", "common"]);
    }
}
