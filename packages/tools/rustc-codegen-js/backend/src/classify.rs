//! Whole-program fixed-point type classification for the hybrid memory model.
//!
//! Given the merged [`TypeTable`] of a program and the [`ByteSeed`]s collected from its
//! **reachable** items only, [`classify_program`] computes the minimal [`ByteSet`] of types
//! that must live in linear `ArrayBuffer` memory. Every other type stays an idiomatic JS value.
//!
//! # Propagation rules
//!
//! 1. **Seeds**: every non-ZST type named by a reachable [`ByteSeed`] enters `B`.
//! 2. **Downward containment (inline fields only)**: if `S ∈ B`, every non-ZST inline field of
//!    `S` (struct, union, tuple, closure, enum/coroutine variant, array element, slice element)
//!    enters `B`, **stopping at pointer boundaries** (`TypeKind::Ptr`). A pointer to an
//!    Object-model type `U ∉ B` stored inside `S ∈ B` is encoded as a 32-bit handle via
//!    `__rt.handle_of` / `__rt.from_handle`, so putting `&Widget` or `Box<Widget>` into a
//!    `HashMap` never forces `Widget` into linear memory.
//! 3. **Transparent wrapper equivalence**: if `W` is a transparent wrapper over `F`
//!    (`MaybeUninit<T>`, `ManuallyDrop<T>`, newtype), `W ∈ B ⇔ F ∈ B`. Note that for `Box<T>`
//!    and `NonNull<T>`, `F` is `Ptr { pointee: T }`, which does *not* pull `T` into `B`.
//! 4. **Array consistency**: if `T ∈ B`, any `[T; N]` in the type table enters `B` so arrays
//!    of byte-backed elements are contiguous in linear memory.

use std::collections::{BTreeSet, VecDeque};

use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};

/// The set of monomorphic types that must use the linear `ArrayBuffer` representation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ByteSet {
    types: BTreeSet<TypeId>,
}

impl ByteSet {
    pub(crate) fn contains(&self, id: TypeId) -> bool {
        self.types.contains(&id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.types.len()
    }

    fn insert(&mut self, id: TypeId) -> bool {
        self.types.insert(id)
    }
}

/// Computes the minimal [`ByteSet`] for a linked program.
pub(crate) fn classify_program(table: &TypeTable, seeds: &[ByteSeed]) -> ByteSet {
    let inline_parents = build_inline_parents(table);
    classify_with_parents(table, &inline_parents, seeds)
}

/// Summary counts for `-C llvm-args=js-byteset-report=on`.
pub(crate) struct ByteSetReportCounts {
    pub(crate) total_fns: usize,
    pub(crate) hybrid_fns: usize,
    pub(crate) total_items: usize,
    pub(crate) hybrid_items: usize,
}

/// Formats a diagnostic report of `ByteSet` contagion and the top 20 `ByteSeed`s for
/// `-C llvm-args=js-byteset-report=on`.
pub(crate) fn format_byteset_report(
    label: &str,
    table: &TypeTable,
    byte_set: &ByteSet,
    seed_sources: &[(ByteSeed, String)],
    counts: ByteSetReportCounts,
) -> String {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;

    let ByteSetReportCounts { total_fns, hybrid_fns, total_items, hybrid_items } = counts;
    let obj_fns = total_fns.saturating_sub(hybrid_fns);
    let pct_hybrid = if total_fns == 0 { 0.0 } else { (hybrid_fns as f64) * 100.0 / (total_fns as f64) };
    let pct_obj = if total_fns == 0 { 0.0 } else { (obj_fns as f64) * 100.0 / (total_fns as f64) };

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

    // Group seeds by canonical ByteSeed, tracking occurrence count and sample emitter path.
    let mut grouped: BTreeMap<ByteSeed, (usize, String)> = BTreeMap::new();
    for (seed, path) in seed_sources {
        let entry = grouped.entry(*seed).or_insert_with(|| (0, path.clone()));
        entry.0 += 1;
    }

    // Partition `byte_set` into undirected inline-containment connected components ONCE so each
    // seed's isolated pull-in size is an O(1) lookup instead of O(|ByteSet|) per distinct seed.
    let inline_parents = build_inline_parents(table);
    let mut comp_of: std::collections::HashMap<TypeId, usize> =
        std::collections::HashMap::with_capacity(byte_set.len());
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
    for (i, (pulled_len, count, seed, sample_path, sample_types)) in ranked.iter().take(20).enumerate() {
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
    // Print top-15 highest-degree non-boundary hub types inside `ByteSet` (by number of
    // `inline_parents` also in `ByteSet`) to pinpoint contagion hubs.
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

fn build_inline_parents(table: &TypeTable) -> std::collections::HashMap<TypeId, Vec<TypeId>> {
    let mut inline_parents: std::collections::HashMap<TypeId, Vec<TypeId>> =
        std::collections::HashMap::new();
    for (&id, info) in &table.types {
        for child in inline_children(info) {
            if !is_pointer_or_scalar_boundary(table, child) {
                inline_parents.entry(child).or_default().push(id);
            }
        }
        if let Some(inner) = transparent_inner(info)
            && !is_pointer_or_scalar_boundary(table, inner)
        {
            inline_parents.entry(inner).or_default().push(id);
        }
    }
    inline_parents
}

fn classify_with_parents(
    table: &TypeTable,
    inline_parents: &std::collections::HashMap<TypeId, Vec<TypeId>>,
    seeds: &[ByteSeed],
) -> ByteSet {
    let mut set = ByteSet::default();
    let mut queue = VecDeque::new();
    // Never enqueue ZSTs, bare scalars, pointers, or transparent wrappers over scalars/pointers:
    // scalars have identical JS representations in both models and pointers cross the boundary via
    // the 32-bit handle table, so enqueuing `u8`/`u32`/`f32`/`u128`/`Atomic<usize>`/`NonNull<T>`
    // would spuriously force every `[u8]` / `*const u8` / `ArcInner<T>` into hybrid lowering.
    let enqueue = |id: TypeId, set: &mut ByteSet, queue: &mut VecDeque<TypeId>| {
        let Some(info) = table.get(id) else { return };
        if info.is_zst || is_pointer_or_scalar_boundary(table, id) {
            return;
        }
        if set.insert(id) {
            queue.push_back(id);
        }
    };
    for &seed in seeds {
        match seed {
            ByteSeed::Transmute { from, to } => {
                if !is_scalar(table, from) || !is_scalar(table, to) {
                    enqueue(from, &mut set, &mut queue);
                    enqueue(to, &mut set, &mut queue);
                }
            }
            ByteSeed::PtrCast { from, to } => {
                enqueue(from, &mut set, &mut queue);
                enqueue(to, &mut set, &mut queue);
            }
            ByteSeed::ByteIntrinsic { ty } | ByteSeed::MultiFieldUnion { ty } => {
                enqueue(ty, &mut set, &mut queue);
            }
        }
    }
    while let Some(id) = queue.pop_front() {
        let Some(info) = table.get(id) else { continue };
        for child in inline_children(info) {
            if !is_pointer_or_scalar_boundary(table, child) {
                enqueue(child, &mut set, &mut queue);
            }
        }
        if let Some(inner) = transparent_inner(info)
            && !is_pointer_or_scalar_boundary(table, inner)
        {
            enqueue(inner, &mut set, &mut queue);
        }
        if let Some(parents) = inline_parents.get(&id) {
            for &parent in parents {
                enqueue(parent, &mut set, &mut queue);
            }
        }
    }
    set
}

fn describe_seed(table: &TypeTable, seed: ByteSeed) -> String {
    match seed {
        ByteSeed::Transmute { from, to } => {
            format!("Transmute({} -> {})", describe_type(table, from, 2), describe_type(table, to, 2))
        }
        ByteSeed::PtrCast { from, to } => {
            format!("PtrCast({} -> {})", describe_type(table, from, 2), describe_type(table, to, 2))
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
            crate::ir::types::ScalarKind::Int { bits, signed } => {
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
            let vnames: Vec<&str> = variants.iter().take(3).map(|v| v.name.as_str()).collect();
            let more = if variants.len() > 3 { ",.." } else { "" };
            format!("Enum(sz={},{}v:{}{more})", info.size, variants.len(), vnames.join("|"))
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

fn transparent_inner(info: &TypeInfo) -> Option<TypeId> {
    match &info.kind {
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            fields.get(*idx).map(|f| f.ty)
        }
        _ => None,
    }
}

fn peel_transparent_id(table: &TypeTable, mut id: TypeId) -> TypeId {
    for _ in 0..16 {
        let Some(info) = table.get(id) else { break };
        if let Some(inner) = transparent_inner(info) {
            id = inner;
        } else {
            break;
        }
    }
    id
}

fn is_scalar(table: &TypeTable, id: TypeId) -> bool {
    let peeled = peel_transparent_id(table, id);
    matches!(table.get(peeled).map(|info| &info.kind), Some(TypeKind::Scalar(_)))
}

fn is_pointer_or_scalar_boundary(table: &TypeTable, id: TypeId) -> bool {
    let peeled = peel_transparent_id(table, id);
    matches!(
        table.get(peeled).map(|info| &info.kind),
        Some(
            TypeKind::Ptr { .. }
                | TypeKind::Scalar(_)
                | TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. }
                | TypeKind::Str
                | TypeKind::DynTrait
                | TypeKind::Zst
        )
    )
}

fn inline_children(info: &TypeInfo) -> Vec<TypeId> {
    match &info.kind {
        TypeKind::Array { elem, .. } | TypeKind::Slice(elem) => vec![*elem],
        TypeKind::Struct { fields, .. }
        | TypeKind::Union { fields, .. }
        | TypeKind::Tuple { fields } => fields.iter().map(|f| f.ty).collect(),
        TypeKind::Closure { upvars } => upvars.iter().map(|f| f.ty).collect(),
        TypeKind::Enum { variants, .. } | TypeKind::Coroutine { variants, .. } => {
            variants.iter().flat_map(|v| v.fields.iter().map(|f| f.ty)).collect()
        }
        TypeKind::Zst
        | TypeKind::Scalar(_)
        | TypeKind::Ptr { .. }
        | TypeKind::Str
        | TypeKind::DynTrait
        | TypeKind::Opaque => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::types::{FieldLayout, ScalarKind};

    fn scalar(bits: u16, signed: bool) -> TypeInfo {
        let bytes = u32::from(bits / 8);
        TypeInfo {
            size: bytes,
            align: bytes.max(1),
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Int { bits, signed }),
        }
    }

    fn ptr(pointee: TypeId) -> TypeInfo {
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee, is_raw: true, is_mut: true },
        }
    }

    fn struct_of(fields: Vec<(&str, TypeId, u32)>, size: u32, transparent: Option<usize>) -> TypeInfo {
        TypeInfo {
            size,
            align: 4,
            is_sized: true,
            is_zst: size == 0,
            is_indirect_js: transparent.is_none(),
            kind: TypeKind::Struct {
                fields: fields
                    .into_iter()
                    .map(|(n, ty, offset)| FieldLayout { name: n.to_owned(), ty, offset })
                    .collect(),
                transparent_field: transparent,
                unsized_tail: None,
            },
        }
    }

    #[test]
    fn pointer_boundary_isolates_object_types_via_handle_table() {
        let mut table = TypeTable::default();
        let u32_id = TypeId(1);
        let widget_id = TypeId(2);
        let ptr_widget_id = TypeId(3);
        let bucket_id = TypeId(4);

        table.insert(u32_id, scalar(32, false));
        table.insert(widget_id, struct_of(vec![("id", u32_id, 0)], 4, None));
        table.insert(ptr_widget_id, ptr(widget_id));
        table.insert(
            bucket_id,
            struct_of(vec![("key", u32_id, 0), ("val", ptr_widget_id, 4)], 8, None),
        );

        let set = classify_program(&table, &[ByteSeed::ByteIntrinsic { ty: bucket_id }]);
        assert!(set.contains(bucket_id));
        // Scalars are not propagated into `ByteSet` via downward containment.
        assert!(!set.contains(u32_id));
        // `Widget` stays in the Object model; `bucket.val` is stored as a 32-bit handle.
        assert!(!set.contains(widget_id));
        assert!(!set.contains(ptr_widget_id));
    }

    #[test]
    fn transparent_wrapper_and_array_propagate_both_ways() {
        let mut table = TypeTable::default();
        let u32_id = TypeId(1);
        let string_id = TypeId(2);
        let maybe_uninit_string_id = TypeId(3);
        let arr_maybe_uninit_id = TypeId(4);

        table.insert(u32_id, scalar(32, false));
        table.insert(string_id, struct_of(vec![("len", u32_id, 0)], 12, None));
        table.insert(
            maybe_uninit_string_id,
            TypeInfo {
                size: 12,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Union {
                    fields: vec![FieldLayout {
                        name: "value".to_owned(),
                        ty: string_id,
                        offset: 0,
                    }],
                    transparent_field: Some(0),
                },
            },
        );
        table.insert(
            arr_maybe_uninit_id,
            TypeInfo {
                size: 48,
                align: 4,
                is_sized: true,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Array { elem: maybe_uninit_string_id, len: 4 },
            },
        );

        // Seeding `MaybeUninit<String>` promotes `String` AND `[MaybeUninit<String>; 4]`.
        let set = classify_program(&table, &[ByteSeed::PtrCast { from: u32_id, to: maybe_uninit_string_id }]);
        assert!(set.contains(maybe_uninit_string_id));
        assert!(set.contains(string_id));
        assert!(set.contains(arr_maybe_uninit_id));
    }

    #[test]
    fn empty_seeds_keep_program_pure_object_model() {
        let mut table = TypeTable::default();
        let u32_id = TypeId(1);
        table.insert(u32_id, scalar(32, false));
        let set = classify_program(&table, &[]);
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
    }

    #[test]
    fn bare_scalars_and_transparent_scalar_wrappers_do_not_enter_byteset() {
        let mut table = TypeTable::default();
        let u8_id = TypeId(1);
        let usize_id = TypeId(2);
        let atomic_usize_id = TypeId(3);
        let slice_u8_id = TypeId(4);
        let arc_a_id = TypeId(5);
        let arc_b_id = TypeId(6);

        table.insert(u8_id, scalar(8, false));
        table.insert(usize_id, scalar(32, false));
        table.insert(atomic_usize_id, struct_of(vec![("v", usize_id, 0)], 4, Some(0)));
        table.insert(
            slice_u8_id,
            TypeInfo {
                size: 0,
                align: 1,
                is_sized: false,
                is_zst: false,
                is_indirect_js: true,
                kind: TypeKind::Slice(u8_id),
            },
        );
        table.insert(arc_a_id, struct_of(vec![("strong", atomic_usize_id, 0)], 4, None));
        table.insert(arc_b_id, struct_of(vec![("strong", atomic_usize_id, 0)], 4, None));

        // Seeding `PtrCast(u8 -> arc_a)` must enqueue `arc_a` only: never `u8`, `[u8]`,
        // `Atomic<usize>`, or sibling `arc_b`.
        let set = classify_program(&table, &[ByteSeed::PtrCast { from: u8_id, to: arc_a_id }]);
        assert!(set.contains(arc_a_id));
        assert!(!set.contains(u8_id));
        assert!(!set.contains(slice_u8_id));
        assert!(!set.contains(atomic_usize_id));
        assert!(!set.contains(arc_b_id));
    }
}
