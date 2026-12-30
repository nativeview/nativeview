//! Diagnostic report formatting for `-C llvm-args=js-byteset-report=on`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt::Write as _;

use crate::ir::{ByteSeed, TypeId, TypeKind, TypeTable};

use super::{
    ByteSet, ByteSetReportCounts, build_inline_parents, inline_children, is_scalar,
    transparent_inner,
};

/// Formats a diagnostic report of `ByteSet` contagion and the top 20 `ByteSeed`s for
/// `-C llvm-args=js-byteset-report=on`.
pub(crate) fn format_byteset_report(
    label: &str,
    table: &TypeTable,
    byte_set: &ByteSet,
    seed_sources: &[(ByteSeed, String)],
    counts: ByteSetReportCounts,
) -> String {
    let ByteSetReportCounts { total_fns, hybrid_fns, total_items, hybrid_items } = counts;
    let obj_fns = total_fns.saturating_sub(hybrid_fns);
    let pct_hybrid =
        if total_fns == 0 { 0.0 } else { (hybrid_fns as f64) * 100.0 / (total_fns as f64) };
    let pct_obj =
        if total_fns == 0 { 0.0 } else { (obj_fns as f64) * 100.0 / (total_fns as f64) };

    let mut out = String::new();
    let _ = writeln!(out, "[js-byteset-report] {label}");
    let _ = writeln!(
        out,
        "  functions: {total_fns} total | {hybrid_fns} hybrid ({pct_hybrid:.1}%) | {obj_fns} object ({pct_obj:.1}%)"
    );
    let _ = writeln!(out, "  items:     {total_items} total | {hybrid_items} hybrid");
    let _ = writeln!(
        out,
        "  ByteSet:   {} types (of {} in TypeTable)",
        byte_set.len(),
        table.types.len()
    );

    let mut grouped: BTreeMap<ByteSeed, (usize, String)> = BTreeMap::new();
    for (seed, path) in seed_sources {
        let entry = grouped.entry(*seed).or_insert_with(|| (0, path.clone()));
        entry.0 += 1;
    }

    let inline_parents = build_inline_parents(table);
    let mut comp_of: HashMap<TypeId, usize> = HashMap::with_capacity(byte_set.len());
    let mut comp_sizes: Vec<usize> = Vec::new();
    let mut comp_samples: Vec<Vec<TypeId>> = Vec::new();
    for &root in &byte_set.types {
        if comp_of.contains_key(&root) {
            continue;
        }
        let cid = comp_sizes.len();
        let mut size = 0usize;
        let mut samples = Vec::new();
        let mut q = VecDeque::new();
        comp_of.insert(root, cid);
        q.push_back(root);
        while let Some(id) = q.pop_front() {
            size += 1;
            if samples.len() < 5 {
                samples.push(id);
            }
            if let Some(info) = table.get(id) {
                for child in inline_children(info) {
                    if byte_set.contains(child) && comp_of.insert(child, cid).is_none() {
                        q.push_back(child);
                    }
                }
                if let Some(inner) = transparent_inner(info)
                    && byte_set.contains(inner)
                    && comp_of.insert(inner, cid).is_none()
                {
                    q.push_back(inner);
                }
            }
            if let Some(parents) = inline_parents.get(&id) {
                for &parent in parents {
                    if byte_set.contains(parent) && comp_of.insert(parent, cid).is_none() {
                        q.push_back(parent);
                    }
                }
            }
        }
        comp_sizes.push(size);
        comp_samples.push(samples);
    }

    let seed_roots = |seed: ByteSeed| -> [Option<TypeId>; 2] {
        match seed {
            ByteSeed::Transmute { from, to } => {
                if is_scalar(table, from) && is_scalar(table, to) {
                    [None, None]
                } else {
                    [Some(from), Some(to)]
                }
            }
            ByteSeed::PtrCast { from, to } => [Some(from), Some(to)],
            ByteSeed::ByteIntrinsic { ty } | ByteSeed::MultiFieldUnion { ty } => [Some(ty), None],
            ByteSeed::Alias { .. } => [None, None],
        }
    };

    let mut ranked: Vec<(usize, usize, ByteSeed, String, Vec<TypeId>)> = grouped
        .into_iter()
        .map(|(seed, (count, sample_path))| {
            let roots = seed_roots(seed);
            let c0 = roots[0].and_then(|id| comp_of.get(&id).copied());
            let c1 = roots[1].and_then(|id| comp_of.get(&id).copied());
            let (pulled_len, sample_types) = match (c0, c1) {
                (Some(a), Some(b)) if a != b => {
                    let mut s = comp_samples[a].clone();
                    for &t in &comp_samples[b] {
                        if s.len() < 5 {
                            s.push(t);
                        }
                    }
                    (comp_sizes[a] + comp_sizes[b], s)
                }
                (Some(a), _) | (None, Some(a)) => (comp_sizes[a], comp_samples[a].clone()),
                (None, None) => (0, Vec::new()),
            };
            (pulled_len, count, seed, sample_path, sample_types)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));

    let _ = writeln!(
        out,
        "  ByteSeeds: {} occurrences ({} distinct) — top {}:",
        seed_sources.len(),
        ranked.len(),
        ranked.len().min(20)
    );
    for (i, (pulled_len, count, seed, sample_path, sample_types)) in ranked.iter().take(20).enumerate()
    {
        let desc = describe_seed(table, *seed);
        let sample_desc: Vec<String> =
            sample_types.iter().map(|&id| describe_type(table, id, 1)).collect();
        let _ = writeln!(
            out,
            "    {:2}. [pulls {:4} types, x{:3}] {}  (e.g. {})",
            i + 1,
            pulled_len,
            count,
            desc,
            sample_path
        );
        if !sample_desc.is_empty() {
            let _ = writeln!(out, "        -> {}", sample_desc.join(", "));
        }
    }

    let mut hubs: Vec<(usize, TypeId)> = byte_set
        .types
        .iter()
        .filter_map(|&id| {
            let deg = inline_parents
                .get(&id)
                .map_or(0, |ps| ps.iter().filter(|p| byte_set.contains(**p)).count());
            (deg > 0).then_some((deg, id))
        })
        .collect();
    hubs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if !hubs.is_empty() {
        let _ = writeln!(out, "  Top ByteSet hubs (by ByteSet parent count):");
        for (i, (deg, id)) in hubs.iter().take(15).enumerate() {
            let _ = writeln!(out, "    {:2}. [parents {:4}] {}", i + 1, deg, describe_type(table, *id, 2));
        }
    }
    out
}

fn describe_seed(table: &TypeTable, seed: ByteSeed) -> String {
    match seed {
        ByteSeed::Transmute { from, to } => {
            format!("Transmute({} -> {})", describe_type(table, from, 2), describe_type(table, to, 2))
        }
        ByteSeed::PtrCast { from, to } => {
            format!("PtrCast({} -> {})", describe_type(table, from, 2), describe_type(table, to, 2))
        }
        ByteSeed::Alias { from, to } => {
            format!("Alias({}, {})", describe_type(table, from, 2), describe_type(table, to, 2))
        }
        ByteSeed::ByteIntrinsic { ty } => {
            format!("ByteIntrinsic({})", describe_type(table, ty, 2))
        }
        ByteSeed::MultiFieldUnion { ty } => {
            format!("MultiFieldUnion({})", describe_type(table, ty, 2))
        }
    }
}

fn describe_type(table: &TypeTable, id: TypeId, depth: u8) -> String {
    let Some(info) = table.get(id) else {
        return format!("ty#{:08x}", id.0 as u32);
    };
    match &info.kind {
        TypeKind::Zst => "()".to_owned(),
        TypeKind::Scalar(s) => match s {
            crate::ir::types::ScalarKind::Int(crate::ir::types::Int { bits, signed }) => {
                format!("{}{bits}", if *signed { "i" } else { "u" })
            }
            crate::ir::types::ScalarKind::Float { bits } => format!("f{bits}"),
            crate::ir::types::ScalarKind::Bool => "bool".to_owned(),
            crate::ir::types::ScalarKind::Char => "char".to_owned(),
            crate::ir::types::ScalarKind::FnPtr => "fn".to_owned(),
        },
        TypeKind::Ptr { pointee, is_raw, is_mut } => {
            let pfx = match (*is_raw, *is_mut) {
                (true, true) => "*mut ",
                (true, false) => "*const ",
                (false, true) => "&mut ",
                (false, false) => "&",
            };
            if depth == 0 {
                format!("{pfx}...")
            } else {
                format!("{pfx}{}", describe_type(table, *pointee, depth - 1))
            }
        }
        TypeKind::Str => "str".to_owned(),
        TypeKind::Slice(elem) => {
            if depth == 0 {
                "[...]".to_owned()
            } else {
                format!("[{}]", describe_type(table, *elem, depth - 1))
            }
        }
        TypeKind::Array { elem, len } => {
            if depth == 0 {
                format!("[..;{len}]")
            } else {
                format!("[{};{len}]", describe_type(table, *elem, depth - 1))
            }
        }
        TypeKind::Struct { fields, transparent_field, .. } => {
            let tag = if transparent_field.is_some() { "StructT" } else { "Struct" };
            let fnames: Vec<&str> = fields.iter().take(4).map(|f| f.name.as_str()).collect();
            let more = if fields.len() > 4 { ",.." } else { "" };
            format!("{tag}(sz={},{}{more})", info.size, fnames.join(","))
        }
        TypeKind::Union { fields, transparent_field } => {
            let tag = if transparent_field.is_some() { "UnionT" } else { "Union" };
            let fnames: Vec<&str> = fields.iter().take(3).map(|f| f.name.as_str()).collect();
            format!("{tag}(sz={},{})", info.size, fnames.join(","))
        }
        TypeKind::Enum { variants, .. } => {
            let vdescs: Vec<String> = variants
                .iter()
                .take(3)
                .map(|v| {
                    if depth == 0 || v.fields.is_empty() {
                        v.name.clone()
                    } else {
                        let ftys: Vec<String> = v
                            .fields
                            .iter()
                            .take(2)
                            .map(|f| describe_type(table, f.ty, depth - 1))
                            .collect();
                        format!("{}({})", v.name, ftys.join(","))
                    }
                })
                .collect();
            let more = if variants.len() > 3 { ",.." } else { "" };
            format!("Enum(sz={},{}v:{}{more})", info.size, variants.len(), vdescs.join("|"))
        }
        TypeKind::Tuple { fields } => format!("Tuple(sz={},{}f)", info.size, fields.len()),
        TypeKind::Closure { upvars } => format!("Closure(sz={},{}u)", info.size, upvars.len()),
        TypeKind::Coroutine { variants, .. } => {
            format!("Coroutine(sz={},{}v)", info.size, variants.len())
        }
        TypeKind::DynTrait => "dyn".to_owned(),
        TypeKind::Opaque => format!("Opaque(sz={})", info.size),
    }
}
