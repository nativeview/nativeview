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
                if opts.byteset_report && seed.needs_bytes() {
                    seed_sources.push((seed, item.debug_path.clone()));
                }
            }
        }
    }
    let byte_set = crate::classify::classify_program(types, &reachable_seeds);
    let mut hybrid_lowered: BTreeSet<JsName> = BTreeSet::new();
    let needs_bytes = |seeds: &[crate::ir::ByteSeed]| seeds.iter().any(crate::ir::ByteSeed::needs_bytes);
    if !byte_set.is_empty() || needs_bytes(&reachable_seeds) || !folded_fns.is_empty() {
        let linear_unsized = crate::lower::linear_unsized_targets(
            reachable.iter().filter_map(|name| table.get(name)?.ir.as_ref()),
            types,
            &byte_set,
        );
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
                        || needs_bytes(&item.seeds)
                        || item.ir.as_ref().is_some_and(|ir| {
                            crate::lower::touches_byte_set(ir, types, &byte_set, &linear_unsized)
                        });
                    if is_hybrid || folded_fns.contains(name) {
                        if is_hybrid
                            && let Some(ir) = item.ir.as_ref()
                        {
                            crate::lower::collect_hybrid_callees(ir, &mut new_vtables, &mut new_forced);
                        }
                        crate::lower::lower_item(item, types, &byte_set, &mut lin_statics, false);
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
        // Re-lower only callers (hybrid or pure Object-model) that can transitively reach a
        // linear-promoting callee (`__rt.to_linear` / `__rt.lin_from_addr`, including via a
        // promoting vtable slot or address-taken function pointer) along non-diverging calls
        // and have borrowed owned stack locals, emitting deterministic `__rt._free_locals`
        // reclamation without bloating unrelated functions (`P1-1`).
        if !byte_set.is_empty() {
            let can_promote = collect_can_promote(&table, &reachable);
            if !can_promote.is_empty() {
                for name in &can_promote {
                    let Some(item) = table.get_mut(name) else { continue };
                    let Some(crate::ir::IrItem::Fn(ref ir_fn)) = item.ir else { continue };
                    if crate::lower::has_reclaimable_locals(ir_fn, types, &byte_set) {
                        crate::lower::lower_item(item, types, &byte_set, &mut lin_statics, true);
                        hybrid_lowered.insert(name.clone());
                    }
                }
                for ls_item in lin_statics.drain_new() {
                    table.insert(ls_item.name.clone(), ls_item);
                }
            }
        }
        // What only the first lowering of these items used is dead now, like the constants it hoisted.
        // Reachability starts over from the roots, because so far it was only ever added to.
        if !hybrid_lowered.is_empty() {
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

    if !opts.source_map && strip_unused_pin_leaves(types, &mut table, &reachable) {
        let (mut r2, mut p2) = reach(sess, &table);
        wbg_referenced_shims.clear();
        if !wbg_sections.is_empty() {
            expand_wbg(&table, &table_keys, wbg_sections, &BTreeSet::new(), &mut r2, &mut p2, &mut wbg_referenced_shims);
        }
        reachable = r2;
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
        lazy::defer_heavy_bindings(&mut table, &reachable);
    }

    if let Some(primary) =
        write_dynamic_splits(sess, &table, &reachable, wbg_sections, &table_keys, label, path)
    {
        return primary;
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
    expand_wbg_stopping_at(
        table,
        table_keys,
        wbg_sections,
        folded_fns,
        &std::collections::HashSet::new(),
        reachable,
        parents,
        wbg_referenced_shims,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn expand_wbg_stopping_at(
    table: &BTreeMap<JsName, LinkItem>,
    table_keys: &std::collections::HashSet<String>,
    wbg_sections: &[Vec<u8>],
    folded_fns: &BTreeSet<JsName>,
    stop_at: &std::collections::HashSet<JsName>,
    reachable: &mut Vec<JsName>,
    parents: &mut HashMap<JsName, JsName>,
    wbg_referenced_shims: &mut std::collections::HashSet<String>,
) {
    loop {
        let prev_len = reachable.len();
        let prev_shims = wbg_referenced_shims.len();
        for name in reachable.iter() {
            if stop_at.contains(name) {
                continue;
            }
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
        let reachable_names: std::collections::HashSet<String> = reachable
            .iter()
            .filter(|n| !stop_at.contains(*n))
            .map(|n| n.as_str().to_owned())
            .collect();
        for sym in crate::wbg::collect_extra_roots(
            wbg_sections,
            table_keys,
            &reachable_names,
            wbg_referenced_shims,
        ) {
            let key = JsName::new(sym);
            if table.contains_key(&key) && !stop_at.contains(&key) {
                extra_wbg_roots.push(key);
            }
        }
        if !extra_wbg_roots.is_empty() {
            let mut all_roots: Vec<JsName> =
                reachable.iter().filter(|n| !stop_at.contains(*n)).cloned().collect();
            all_roots.extend(extra_wbg_roots);
            let (r2, p2) = reach_from_stopping_at(table, &all_roots, stop_at);
            *reachable = r2;
            *parents = p2;
        }
        if reachable.len() == prev_len && wbg_referenced_shims.len() == prev_shims {
            break;
        }
    }
}

/// Scans lowered JS text for `__rt.__wbg_*` / `__rt.__wbindgen_*` foreign calls.
pub(super) fn collect_wbg_rt_calls(js: &str, out: &mut std::collections::HashSet<String>) {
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
// Deduplication and reachability
// -------------------------------------------------------------------------------------------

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

/// Returns all link root names (items with `linkage.root` plus `-Cllvm-args=js-root=...`).
pub(super) fn reach_roots(sess: &Session, table: &BTreeMap<JsName, LinkItem>) -> Vec<JsName> {
    let extra_roots = &crate::opts::get().roots;
    for root in extra_roots {
        if !table.contains_key(&JsName::new(root.clone())) {
            sess.dcx().warn(format!("`-Cllvm-args=js-root={root}` names no item in this program"));
        }
    }
    table
        .iter()
        .filter(|(name, item)| {
            item.linkage.root || extra_roots.iter().any(|root| root == name.as_str())
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Breadth-first search from the roots. Returns the reachable names and, for each, the item that
/// first reached it.
pub(super) fn reach(
    sess: &Session,
    table: &BTreeMap<JsName, LinkItem>,
) -> (Vec<JsName>, HashMap<JsName, JsName>) {
    let roots = reach_roots(sess, table);
    reach_from(table, &roots)
}

/// Breadth-first search from `roots`, which is what a chunk's contents are (see [`write_chunks`]).
pub(super) fn reach_from(
    table: &BTreeMap<JsName, LinkItem>,
    roots: &[JsName],
) -> (Vec<JsName>, HashMap<JsName, JsName>) {
    reach_from_stopping_at(table, roots, &std::collections::HashSet::new())
}

/// Breadth-first search from `roots` that stops traversal at any item in `stop_at`.
pub(super) fn reach_from_stopping_at(
    table: &BTreeMap<JsName, LinkItem>,
    roots: &[JsName],
    stop_at: &std::collections::HashSet<JsName>,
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
        if stop_at.contains(&name) {
            continue;
        }
        let Some(item) = table.get(&name) else { continue };
        for referenced in &item.refs {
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

fn parse_vtable_slots(js: &str, refs: &BTreeSet<JsName>) -> Vec<(usize, JsName)> {
    let Some((_, rhs)) = js.split_once('=') else { return Vec::new() };
    let Some(start) = rhs.find('[') else { return Vec::new() };
    let Some(end) = super::inline::find_matching_delim(rhs, start, b'[', b']') else { return Vec::new() };
    let body = &rhs[start + 1..end];
    let b = body.as_bytes();
    let (mut out, mut i, mut elem_start, mut depth, mut slot) = (Vec::new(), 0, 0, 0usize, 0usize);
    let mut push = |tok: &str, s: usize| {
        let t = tok.trim();
        if let Some(r) = refs.iter().find(|r| r.as_str() == t) { out.push((s, r.clone())); }
    };
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' | b'`' => {
                let q = b[i]; i += 1;
                while i < b.len() {
                    if b[i] == b'\\' { i += 2; } else if b[i] == q { i += 1; break; } else { i += 1; }
                }
            }
            b'(' | b'[' | b'{' => { depth += 1; i += 1; }
            b')' | b']' | b'}' => { depth = depth.saturating_sub(1); i += 1; }
            b',' if depth == 0 => { push(&body[elem_start..i], slot); slot += 1; i += 1; elem_start = i; }
            _ => i += 1,
        }
    }
    if elem_start < body.len() { push(&body[elem_start..], slot); }
    out
}

fn collect_can_promote(
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> BTreeSet<JsName> {
    use crate::ir::body::{IrCallee, IrCastKind, IrConst, IrOperand, IrRvalue, IrStmt, IrTerm};
    let mut can: BTreeSet<JsName> = reachable
        .iter()
        .filter(|n| table.get(*n).is_some_and(|it| it.js.contains("__rt.to_linear") || it.js.contains("__rt.lin_from_addr")))
        .cloned()
        .collect();
    if can.is_empty() { return can; }
    let mut fn_ptr_taken: BTreeSet<JsName> = BTreeSet::new();
    let mut vtable_slots: Vec<(usize, JsName)> = Vec::new();
    let add_op = |op: &IrOperand, out: &mut BTreeSet<JsName>| {
        if let IrOperand::Const(IrConst::FnPtr(f) | IrConst::ClosureOnceFnPtr(f)) = op { out.insert(f.clone()); }
    };
    for name in reachable {
        let Some(it) = table.get(name) else { continue };
        match it.kind {
            ItemKind::Vtable => vtable_slots.extend(parse_vtable_slots(&it.js, &it.refs)),
            ItemKind::Static | ItemKind::Const => fn_ptr_taken.extend(it.refs.iter().cloned()),
            _ => if let Some(crate::ir::IrItem::Fn(ir_fn)) = &it.ir {
                for b in &ir_fn.blocks {
                    for s in &b.stmts {
                        if let IrStmt::Assign { rvalue, .. } = s {
                            match rvalue {
                                IrRvalue::Cast { kind: IrCastKind::ReifyFnPointer(f) | IrCastKind::ClosureFnPointer(f), .. } => {
                                    fn_ptr_taken.insert(f.clone());
                                }
                                IrRvalue::Cast { operand: op, .. } | IrRvalue::Use(op) | IrRvalue::Repeat { operand: op, .. } => add_op(op, &mut fn_ptr_taken),
                                IrRvalue::Aggregate { operands, .. } => for op in operands { add_op(op, &mut fn_ptr_taken); },
                                _ => {}
                            }
                        }
                    }
                    if let IrTerm::Call { args, .. } = &b.term { for op in args { add_op(op, &mut fn_ptr_taken); } }
                }
            },
        }
    }
    loop {
        let prom_slots: std::collections::HashSet<usize> = vtable_slots.iter().filter(|(_, f)| can.contains(f)).map(|(s, _)| *s).collect();
        let ind = fn_ptr_taken.iter().any(|f| can.contains(f));
        let mut grew = false;
        for name in reachable {
            if can.contains(name) { continue; }
            let Some(it) = table.get(name) else { continue };
            let reaches = match &it.ir {
                Some(crate::ir::IrItem::Fn(ir_fn)) => ir_fn.blocks.iter().any(|b| match &b.term {
                    IrTerm::Call { callee, target: Some(_), .. } => {
                        callee.function().is_some_and(|f| can.contains(f))
                            || matches!(callee, IrCallee::Virtual { slot } if prom_slots.contains(slot))
                            || matches!(callee, IrCallee::Indirect(_) if ind)
                    }
                    IrTerm::Drop { drop_fn, is_dyn, .. } => {
                        drop_fn.as_ref().is_some_and(|f| can.contains(f)) || (*is_dyn && prom_slots.contains(&0))
                    }
                    _ => false,
                }),
                None => it.refs.iter().any(|r| can.contains(r)),
                _ => false,
            };
            if reaches { can.insert(name.clone()); grew = true; }
        }
        if !grew { break; }
    }
    can
}
