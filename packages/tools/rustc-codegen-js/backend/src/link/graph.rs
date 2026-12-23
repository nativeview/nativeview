//! The graph walk: deduplicating items, reaching from the roots, stubbing what is missing and
//! reporting the zombies a program reaches.

use super::*;

/// Deduplicates, walks, reports and prints. The whole link step, once the items are in hand.
///
/// `path` is where the program is about to be written, which is what a source map is named after
/// and what the `sourceMappingURL` comment points at. Writing the `.map` happens here rather than
/// at the call site because this is the only place that holds both the program text and the line
/// each item landed on.
pub(super) fn resolve(
    sess: &Session,
    types: &crate::ir::TypeTable,
    mut items: Vec<LinkItem>,
    wbg_sections: &[Vec<u8>],
    label: &str,
    path: Option<&Path>,
) -> String {
    let opts = crate::opts::get();
    if opts.modules == Modules::Esm {
        items.push(shim_import());
    }

    let mut table = dedup(sess, items);
    let split = !opts.chunks.is_empty();

    let (mut reachable, mut parents) = reach(sess, &table);
    let mut wbg_referenced_shims = std::collections::HashSet::new();
    let table_keys: std::collections::HashSet<String> = if wbg_sections.is_empty() {
        std::collections::HashSet::new()
    } else {
        table.keys().map(|k| k.as_str().to_owned()).collect()
    };
    if !wbg_sections.is_empty() {
        expand_wbg(
            &table,
            &table_keys,
            wbg_sections,
            &BTreeSet::new(),
            &mut reachable,
            &mut parents,
            &mut wbg_referenced_shims,
        );
    }

    // Link-time write-never static boolean folding (`UsageWitness`) & constant propagation.
    let folded_fns = if !opts.source_map {
        const_fold::fold_program(
            &mut table,
            types,
            &mut reachable,
            &mut parents,
            |tbl, folded, r, p| {
                let (mut r2, mut p2) = reach(sess, tbl);
                wbg_referenced_shims.clear();
                if !wbg_sections.is_empty() {
                    expand_wbg(
                        tbl,
                        &table_keys,
                        wbg_sections,
                        folded,
                        &mut r2,
                        &mut p2,
                        &mut wbg_referenced_shims,
                    );
                }
                *r = r2;
                *p = p2;
            },
        )
    } else {
        BTreeSet::new()
    };

    let mut reachable_seeds: Vec<crate::ir::ByteSeed> = Vec::new();
    let mut seed_sources: Vec<(crate::ir::ByteSeed, String)> = Vec::new();
    for name in &reachable {
        if let Some(item) = table.get(name) {
            for &seed in &item.seeds {
                reachable_seeds.push(seed);
                if opts.byteset_report {
                    seed_sources.push((seed, item.debug_path.clone()));
                }
            }
        }
    }
    let byte_set = crate::classify::classify_program(types, &reachable_seeds);
    let mut hybrid_lowered: BTreeSet<JsName> = BTreeSet::new();
    if !byte_set.is_empty() || !reachable_seeds.is_empty() || !folded_fns.is_empty() {
        let mut linear_unsized: std::collections::HashSet<crate::ir::TypeId> =
            std::collections::HashSet::new();
        for name in &reachable {
            if let Some(ir) = table.get(name).and_then(|it| it.ir.as_ref()) {
                crate::lower::collect_linear_unsized_targets(
                    ir,
                    types,
                    &byte_set,
                    &mut linear_unsized,
                );
            }
        }
        let mut forced_hybrid: BTreeSet<JsName> = BTreeSet::new();
        let mut visited_vtables: BTreeSet<JsName> = BTreeSet::new();
        let mut lin_statics = crate::lower::LinStaticPool::default();
        loop {
            let mut any_lowered = false;
            let mut new_vtables: Vec<JsName> = Vec::new();
            let mut new_forced: Vec<JsName> = Vec::new();
            for name in &reachable {
                if hybrid_lowered.contains(name) {
                    continue;
                }
                if let Some(item) = table.get_mut(name) {
                    let is_hybrid = forced_hybrid.contains(name)
                        || !item.seeds.is_empty()
                        || item.ir.as_ref().is_some_and(|ir| {
                            crate::lower::touches_byte_set(ir, types, &byte_set, &linear_unsized)
                        });
                    if is_hybrid || folded_fns.contains(name) {
                        if is_hybrid
                            && let Some(ir) = item.ir.as_ref()
                        {
                            crate::lower::collect_hybrid_callees(ir, &mut new_vtables, &mut new_forced);
                        }
                        crate::lower::lower_item(item, types, &byte_set, &mut lin_statics);
                        hybrid_lowered.insert(name.clone());
                        any_lowered = true;
                    }
                }
            }
            for ls_item in lin_statics.drain_new() {
                table.insert(ls_item.name.clone(), ls_item);
            }
            let mut added_forced = false;
            for target in new_forced {
                if forced_hybrid.insert(target.clone()) && !hybrid_lowered.contains(&target) {
                    added_forced = true;
                }
            }
            while let Some(vt) = new_vtables.pop() {
                if !visited_vtables.insert(vt.clone()) {
                    continue;
                }
                if let Some(vt_item) = table.get(&vt) {
                    for r in &vt_item.refs {
                        if table.get(r).is_some_and(|it| it.kind == ItemKind::Vtable) {
                            new_vtables.push(r.clone());
                        } else if forced_hybrid.insert(r.clone()) && !hybrid_lowered.contains(r) {
                            added_forced = true;
                        }
                    }
                }
            }
            if !any_lowered && !added_forced {
                break;
            }
            let prev_len = reachable.len();
            let (r2, p2) = reach_from(&table, &reachable);
            reachable = r2;
            parents = p2;
            if !wbg_sections.is_empty() {
                expand_wbg(
                    &table,
                    &table_keys,
                    wbg_sections,
                    &BTreeSet::new(),
                    &mut reachable,
                    &mut parents,
                    &mut wbg_referenced_shims,
                );
            }
            if !added_forced && reachable.len() == prev_len {
                break;
            }
        }
        // After lowering folded items, re-run reachability from true roots so any dead items
        // dropped by re-lowering (e.g. old Pass-1 hoisted constants) are reclaimed.
        if !folded_fns.is_empty() {
            let (mut r2, mut p2) = reach(sess, &table);
            wbg_referenced_shims.clear();
            if !wbg_sections.is_empty() {
                expand_wbg(
                    &table,
                    &table_keys,
                    wbg_sections,
                    &BTreeSet::new(),
                    &mut r2,
                    &mut p2,
                    &mut wbg_referenced_shims,
                );
            }
            reachable = r2;
            parents = p2;
        }
    }
    if opts.byteset_report {
        let mut total_fns = 0usize;
        let mut hybrid_fns = 0usize;
        let mut hybrid_items = 0usize;
        for name in &reachable {
            let is_hybrid = hybrid_lowered.contains(name);
            if is_hybrid {
                hybrid_items += 1;
            }
            if table.get(name).is_some_and(|item| item.kind == ItemKind::Fn) {
                total_fns += 1;
                if is_hybrid {
                    hybrid_fns += 1;
                }
            }
        }
        eprint!(
            "{}",
            crate::classify::format_byteset_report(
                label,
                types,
                &byte_set,
                &seed_sources,
                crate::classify::ByteSetReportCounts {
                    total_fns,
                    hybrid_fns,
                    total_items: reachable.len(),
                    hybrid_items,
                },
            )
        );
    }
    // With chunks the same zombie would otherwise be reported twice, once here and once for the
    // chunk that reaches it. The per-chunk report is the more useful of the two: its chain names
    // the entry point that pulled the item in.
    if !split {
        report_zombies(sess, &table, &reachable, &parents, None, &mut BTreeSet::new());
    }

    // Insert missing unreachable stubs before ICF so in minified builds all identical
    // `function stub(){__rt.u()}` bodies collapse into a single representative.
    let stubs = stub_missing(&table, &reachable);
    for stub in stubs {
        let name = stub.name.clone();
        table.insert(name.clone(), stub);
        reachable.push(name);
    }

    if !opts.source_map {
        icf::fold_identical_functions(&mut table, &mut reachable);
        if opts.minify && inline::inline_tiny_functions(&mut table, &mut reachable) > 0 {
            icf::fold_identical_functions(&mut table, &mut reachable);
        }
    }

    let ordered = order(&table, &reachable);
    let unit = Unit {
        label: label.to_owned(),
        path: path.map(Path::to_path_buf),
        items: ordered,
        exports: BTreeSet::new(),
    };
    let mut printed = print_units(sess, std::slice::from_ref(&unit));

    if split {
        match path {
            Some(path) => write_chunks(sess, &table, path),
            None => {
                sess.dcx().err(
                    "`-Cllvm-args=js-chunk` needs an output path to write the chunk files beside",
                );
            }
        }
    }

    let mut out = printed.pop().unwrap_or_default();
    if !wbg_sections.is_empty() {
        let reachable_names: std::collections::HashSet<String> =
            reachable.iter().map(|n| n.as_str().to_owned()).collect();
        out.push_str(&crate::wbg::emit_wbg_programs(
            wbg_sections,
            &reachable_names,
            &wbg_referenced_shims,
        ));
    }
    out
}

/// Iteratively discovers `__rt.__wbg_*` / `__rt.__wbindgen_*` shims referenced by reachable
/// items, plus `__wbindgen_describe_*` functions and live `#[wasm_bindgen]` struct methods/frees,
/// expanding `reachable` until fixpoint.
fn expand_wbg(
    table: &BTreeMap<JsName, LinkItem>,
    table_keys: &std::collections::HashSet<String>,
    wbg_sections: &[Vec<u8>],
    folded_fns: &BTreeSet<JsName>,
    reachable: &mut Vec<JsName>,
    parents: &mut HashMap<JsName, JsName>,
    wbg_referenced_shims: &mut std::collections::HashSet<String>,
) {
    loop {
        let prev_len = reachable.len();
        let prev_shims = wbg_referenced_shims.len();
        for name in reachable.iter() {
            if let Some(item) = table.get(name) {
                if folded_fns.contains(name)
                    && let Some(crate::ir::IrItem::Fn(ir_fn)) = &item.ir
                {
                    const_fold::collect_ir_wbg_calls(ir_fn, wbg_referenced_shims);
                } else {
                    collect_wbg_rt_calls(&item.js, wbg_referenced_shims);
                }
            }
        }
        let mut extra_wbg_roots: Vec<JsName> = Vec::new();
        for core_rt in [
            "__wbindgen_malloc",
            "__wbindgen_realloc",
            "__wbindgen_free",
            "__wbindgen_exn_store",
            "__wbindgen_destroy_closure",
            "__wbindgen_jspi_set_rejected",
        ] {
            let key = JsName::new(core_rt.to_owned());
            if table.contains_key(&key) {
                extra_wbg_roots.push(key);
            }
        }
        for shim in wbg_referenced_shims.iter() {
            let desc = JsName::new(format!("__wbindgen_describe_{shim}"));
            if table.contains_key(&desc) {
                extra_wbg_roots.push(desc);
            }
        }
        let reachable_names: std::collections::HashSet<String> =
            reachable.iter().map(|n| n.as_str().to_owned()).collect();
        for sym in crate::wbg::collect_extra_roots(
            wbg_sections,
            table_keys,
            &reachable_names,
            wbg_referenced_shims,
        ) {
            let key = JsName::new(sym);
            if table.contains_key(&key) {
                extra_wbg_roots.push(key);
            }
        }
        if !extra_wbg_roots.is_empty() {
            let mut all_roots: Vec<JsName> = reachable.clone();
            all_roots.extend(extra_wbg_roots);
            let (r2, p2) = reach_from(table, &all_roots);
            *reachable = r2;
            *parents = p2;
        }
        if reachable.len() == prev_len && wbg_referenced_shims.len() == prev_shims {
            break;
        }
    }
}

/// Scans lowered JS text for `__rt.__wbg_*` / `__rt.__wbindgen_*` foreign calls.
fn collect_wbg_rt_calls(js: &str, out: &mut std::collections::HashSet<String>) {
    let bytes = js.as_bytes();
    let needle = b"__rt.__wb";
    let mut i = 0;
    while let Some(pos) = js[i..].find("__rt.__wb") {
        let start = i + pos + 5; // skip "__rt."
        let mut end = start;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'$')
        {
            end += 1;
        }
        out.insert(js[start..end].to_owned());
        i = end.max(i + pos + needle.len());
    }
}

// -------------------------------------------------------------------------------------------
// Printing
// -------------------------------------------------------------------------------------------

/// Stands in for every function a reachable item calls that no item defines.
///
/// rustc's monomorphization collector walks *mono-reachable* blocks: it folds the switch conditions
/// that are constant once the instance is known and never descends into a block the fold proves
/// dead. `core` is full of those — every `assert_unsafe_precondition!` compiles to
/// `if false { precondition_check(..) }` in a release build — so the collector deliberately does
/// not produce the callee, while this backend, which emits blocks rather than pruning them, still
/// prints the call.
///
/// The call is unreachable, so any body would do; a body that throws is the one that keeps the
/// property worth having, namely that a *reachable* call to a function the collector never produced
/// says so, loudly, at the point of the mistake instead of as a bare `ReferenceError`.
pub(super) fn stub_missing(table: &BTreeMap<JsName, LinkItem>, reachable: &[JsName]) -> Vec<LinkItem> {
    let mut missing: BTreeMap<JsName, LinkItem> = BTreeMap::new();
    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        for referenced in &item.refs {
            // The namer's `$h` infix is what makes an identifier certainly an item's name rather
            // than a local, a property or a JavaScript builtin. See `naming.rs`.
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

/// One entry per name. Identical duplicates are dropped; conflicting ones are an error.
pub(super) fn dedup(sess: &Session, items: Vec<LinkItem>) -> BTreeMap<JsName, LinkItem> {
    let mut table: BTreeMap<JsName, LinkItem> = BTreeMap::new();
    for item in items {
        match table.get(&item.name) {
            None => {
                table.insert(item.name.clone(), item);
            }
            // The same instantiation codegenned in two crates: expected, and harmless. Only the
            // code is compared — see `LinkItem::code`. When neither item is an exported symbol
            // (linkonce_odr generic instantiations across crates with different opt-levels),
            // keep the first definition.
            Some(existing)
                if existing.code() == item.code()
                    || (!existing.linkage.exported && !item.linkage.exported) => {}
            Some(existing) => {
                let mut diag = sess.dcx().struct_err(format!(
                    "rustc_codegen_js: two different definitions of `{}` (`{}` and `{}`) \
                     reached the same program",
                    item.name, existing.debug_path, item.debug_path
                ));
                // By far the likeliest cause, and one whose message is otherwise baffling: the two
                // crates that codegenned this instantiation printed it under different backend
                // options. Every option that changes an item's *text* — `js-minify`,
                // `js-structure`, `js-queue` — has to be the same for the whole program, the
                // sysroot's `core` included.
                diag.note(
                    "every object in a program must be compiled with the same `-Cllvm-args=js-*` \
                     options; rebuild the sysroot with the ones this crate uses \
                     (`JS_EXTRA_ARGS='...' scripts/build_sysroot.sh`)",
                );
                diag.emit();
            }
        }
    }
    table
}

/// Breadth-first search from the roots. Returns the reachable names and, for each, the item that
/// first reached it.
pub(super) fn reach(
    sess: &Session,
    table: &BTreeMap<JsName, LinkItem>,
) -> (Vec<JsName>, HashMap<JsName, JsName>) {
    let extra_roots = &crate::opts::get().roots;
    for root in extra_roots {
        if !table.contains_key(&JsName::new(root.clone())) {
            sess.dcx().warn(format!("`-Cllvm-args=js-root={root}` names no item in this program"));
        }
    }

    let roots: Vec<JsName> = table
        .iter()
        .filter(|(name, item)| {
            item.linkage.root || extra_roots.iter().any(|root| root == name.as_str())
        })
        .map(|(name, _)| name.clone())
        .collect();

    reach_from(table, &roots)
}

/// Breadth-first search from `roots`, which is what a chunk's contents are (see [`write_chunks`]).
pub(super) fn reach_from(
    table: &BTreeMap<JsName, LinkItem>,
    roots: &[JsName],
) -> (Vec<JsName>, HashMap<JsName, JsName>) {
    let mut queue: VecDeque<JsName> = VecDeque::new();
    let mut seen: Vec<JsName> = Vec::new();
    let mut in_set: std::collections::HashSet<JsName> = std::collections::HashSet::new();
    let mut parents: HashMap<JsName, JsName> = HashMap::new();

    for root in roots {
        if table.contains_key(root) && in_set.insert(root.clone()) {
            queue.push_back(root.clone());
        }
    }

    while let Some(name) = queue.pop_front() {
        seen.push(name.clone());
        let Some(item) = table.get(&name) else { continue };
        for referenced in &item.refs {
            // The intersection: an identifier that names no item is a local, a JS builtin or a
            // property, and none of those keep anything alive. A namer-shaped name (its `$h` hash
            // infix) that no item defines is a call the monomorphization collector proved
            // unreachable and therefore never produced; `stub_missing` gives it a body that
            // throws. Either way there is nothing to walk into.
            if !table.contains_key(referenced) {
                continue;
            }
            if in_set.insert(referenced.clone()) {
                parents.insert(referenced.clone(), name.clone());
                queue.push_back(referenced.clone());
            }
        }
    }

    (seen, parents)
}

// -------------------------------------------------------------------------------------------
// Chunks
// -------------------------------------------------------------------------------------------

/// Reports every zombie the program can reach, with the chain of items that reach it.
///
/// `chunk` names the chunk the walk started from, so a split program says which entry point is the
/// one that cannot be built. `reported` carries across the chunks of one program: an item two
/// chunks reach is one mistake, and is reported by the first chunk that reaches it.
pub(super) fn report_zombies(
    sess: &Session,
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
    parents: &HashMap<JsName, JsName>,
    chunk: Option<&str>,
    reported: &mut BTreeSet<JsName>,
) {
    // Deterministic order: `reachable` is discovery order, which depends on the BFS; sorting by
    // name makes two runs of the same compilation report the same way.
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
            // Walk back to the root, so the report says why this item is in the program at all.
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

/// The reachable items: imports, then module level bindings, then everything else.
///
/// Imports come first because a module's bindings are its header, and because an imported name may
/// be read by a binding's initializer. They are ordered by `(module, binding)` — an import item's
/// `debug_path` is the module it imports from — which depends on nothing but the items themselves.
///
/// Function declarations hoist, so their order never matters. A `let` does not: a binding that
/// reads another binding has to come after it. The dependency order among bindings is a
/// depth-first post-order over `refs`; a cycle (which Rust's `static` rules make impossible) would
/// simply keep the discovery order.
pub(super) fn order<'a>(
    table: &'a BTreeMap<JsName, LinkItem>,
    reachable: &'a [JsName],
) -> Vec<&'a LinkItem> {
    let mut names: Vec<&JsName> = reachable.iter().collect();
    names.sort();

    let mut out: Vec<&LinkItem> = Vec::with_capacity(names.len());
    let mut placed: std::collections::HashSet<&JsName> = std::collections::HashSet::new();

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
        placed: &mut std::collections::HashSet<&'a JsName>,
        out: &mut Vec<&'a LinkItem>,
    ) {
        let Some((key, item)) = table.get_key_value(name) else { return };
        if !item.kind.is_binding() || !placed.insert(key) {
            return;
        }
        for referenced in &item.refs {
            if table.get(referenced).is_some_and(|item| item.kind.is_binding()) {
                visit(referenced, table, placed, out);
            }
        }
        out.push(item);
    }

    for name in &names {
        visit(name, table, &mut placed, &mut out);
    }
    for name in &names {
        if let Some(item) = table.get(*name)
            && !item.kind.is_binding() && item.kind != ItemKind::Import {
                out.push(item);
            }
    }
    out
}
