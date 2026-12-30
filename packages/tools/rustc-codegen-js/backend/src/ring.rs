//! Rings: `static`s that point at each other.
//!
//! `static A: Node = Node { next: &B }` beside `static B: Node = Node { next: &A }` is ordinary Rust,
//! and so is a static that points into itself. A module level binding can only be initialized out of
//! the ones before it, so these get one more item, which builds all the values and then points them
//! at each other. Each static is a part of it:
//!
//! ```js
//! let ring$h... = (($r0, $r1) => ($r0.next = $r1, $r1.next = $r0, [$r0, $r1]))(
//!   { next: undefined },
//!   { next: undefined },
//! );
//! let A$h... = ring$h...[0];
//! ```

use std::rc::Rc;

use rustc_data_structures::fx::{FxHashSet, FxIndexSet};
use rustc_data_structures::graph::scc::Sccs;
use rustc_data_structures::graph::vec_graph::VecGraph;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::interpret::GlobalAlloc;
use rustc_middle::ty::TyCtxt;

use crate::cgu::CguCx;
use crate::jsast::{self, Expr, Stmt};

/// What the names of the members start with inside the ring.
const MEMBER: &str = "$r";

/// The member `index`, inside the ring.
pub(crate) fn member(index: usize) -> Expr {
    jsast::id(format!("{MEMBER}{index}"))
}

/// Whether `value` reads a member, and so has no value outside of the ring.
pub(crate) fn mentions_member(value: &Expr) -> bool {
    let mut found = false;
    jsast::visit_expr_idents(value, &mut |ident| {
        let index = ident.strip_prefix(MEMBER).unwrap_or_default();
        found |= !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit());
    });
    found
}

/// The statics of the ring that `def_id` is in, in an order every codegen unit agrees on. None if it
/// is in no ring.
pub(crate) fn of(cgu: &CguCx<'_>, def_id: DefId) -> Rc<[DefId]> {
    if let Some(ring) = cgu.rings.borrow().get(&def_id) {
        return Rc::clone(ring);
    }
    let mut statics = FxIndexSet::from_iter([def_id]);
    let mut edges = Vec::new();
    let mut from = 0;
    while let Some(&id) = statics.get_index(from) {
        for to in targets(cgu.tcx, id) {
            // Everything a known one leads to is known as well, so it does not lead back here.
            if !cgu.rings.borrow().contains_key(&to) {
                edges.push((from, statics.insert_full(to).0));
            }
        }
        from += 1;
    }

    let graph = VecGraph::<usize>::new(statics.len(), edges);
    let cycles = Sccs::<usize, usize>::new(&graph);
    let mut members = vec![Vec::new(); cycles.num_sccs()];
    for (index, &id) in statics.iter().enumerate() {
        let is_alone = !graph.successors(index).iter().any(|&to| cycles.scc(to) == cycles.scc(index));
        if !is_alone {
            members[cycles.scc(index)].push(id);
        }
    }
    let members: Vec<Rc<[DefId]>> = members
        .into_iter()
        .map(|mut ring| {
            ring.sort_by_cached_key(|id| cgu.namer.static_name(*id));
            ring.into()
        })
        .collect();
    let ring_of = |index| Rc::clone(&members[cycles.scc(index)]);
    cgu.rings
        .borrow_mut()
        .extend(statics.iter().enumerate().map(|(index, &id)| (id, ring_of(index))));
    ring_of(0)
}

/// The statics that `def_id` points at, itself or through the allocations it points at.
fn targets(tcx: TyCtxt<'_>, def_id: DefId) -> Vec<DefId> {
    let mut found = Vec::new();
    // Nothing in another crate or on the other side of an `extern` block points back.
    if !def_id.is_local() || tcx.is_foreign_item(def_id) {
        return found;
    }
    let Ok(alloc) = tcx.eval_static_initializer(def_id) else { return found };
    let mut seen = FxHashSet::default();
    let mut todo = vec![alloc];
    while let Some(alloc) = todo.pop() {
        for (_, prov) in alloc.inner().provenance().ptrs().iter() {
            if !seen.insert(prov.alloc_id()) {
                continue;
            }
            match tcx.global_alloc(prov.alloc_id()) {
                GlobalAlloc::Static(to) => found.push(to),
                GlobalAlloc::Memory(alloc) => todo.push(alloc),
                _ => {}
            }
        }
    }
    found
}

/// The item `name`, which builds the ring whose members have the initial `values`.
pub(crate) fn declare(name: &str, values: Vec<Expr>) -> Stmt {
    let names = (0..values.len()).map(|index| format!("{MEMBER}{index}")).collect();
    let members = (0..values.len()).map(member).collect();
    let mut links = Vec::new();
    let values = values
        .into_iter()
        .enumerate()
        .map(|(index, value)| unlinked_static(value, member(index), &mut links))
        .collect();
    links.push(jsast::array(members));
    jsast::let_(name, jsast::call(jsast::arrow(names, jsast::seq(links)), values))
}

/// `value`, the static `place`, without what reads a member: `links` adds that once all of them exist.
fn unlinked_static(value: Expr, place: Expr, links: &mut Vec<Expr>) -> Expr {
    let Expr::Call(callee, mut args) = value else { return unlinked(value, place, links) };
    if matches!(&*callee, Expr::Member(_, name) if name == "lin_static")
        && let Some(Expr::Array(targets)) = args.get_mut(2)
    {
        let (late, early): (Vec<_>, Vec<_>) = targets
            .chunks(2)
            .map(<[Expr]>::to_vec)
            .partition(|target| target.iter().any(mentions_member));
        *targets = early.concat();
        if targets.is_empty() {
            args.truncate(2);
        }
        if !late.is_empty() {
            links.push(jsast::rt_call("lin_link", vec![place, jsast::array(late.concat())]));
        }
    }
    Expr::Call(callee, args)
}

/// `value`, which is at `place`, without what reads a member.
fn unlinked(value: Expr, place: Expr, links: &mut Vec<Expr>) -> Expr {
    if !mentions_member(&value) {
        return value;
    }
    match value {
        Expr::Object(entries) => {
            let entry = |(key, value): (String, Expr)| {
                let at = jsast::member(place.clone(), key.clone());
                (key, unlinked(value, at, links))
            };
            jsast::object(entries.into_iter().map(entry).collect())
        }
        Expr::Array(items) => {
            let item = |(index, value): (usize, Expr)| {
                unlinked(value, jsast::index(place.clone(), jsast::num(index as f64)), links)
            };
            jsast::array(items.into_iter().enumerate().map(item).collect())
        }
        link => {
            links.push(jsast::assign(place, link));
            jsast::undefined()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(values: Vec<Expr>) -> String {
        let decl = declare("ring", values);
        jsast::program_to_string_styled(&[decl], jsast::Style::Compact).trim().to_owned()
    }

    #[test]
    fn the_values_come_before_the_pointers_between_them() {
        let name = |text: &str| jsast::string(text);
        let a = jsast::object_of(vec![("name", name("a")), ("next", member(1))]);
        // In an enum in an array, in a call, and to the value itself.
        let some = jsast::object_of(vec![("TAG", name("Some")), ("_0", member(0))]);
        let slot = crate::ptr::slot(jsast::member(member(1), "key"), jsast::num(3));
        let b = jsast::object_of(vec![
            ("all", jsast::array(vec![jsast::num(1), some])),
            ("boxed", jsast::rt_call("box", vec![member(0)])),
            ("inner", slot),
        ]);
        assert_eq!(
            print(vec![a, b, jsast::array(vec![member(2)])]),
            "let ring=(($r0,$r1,$r2)=>(\
             $r0.next=$r1,\
             $r1.all[1]._0=$r0,\
             $r1.boxed=__rt.box($r0),\
             $r1.inner.buf=$r1.key,\
             $r2[0]=$r2,\
             [$r0,$r1,$r2]))(\
             {name:\"a\",next:void 0},\
             {all:[1,{TAG:\"Some\",_0:void 0}],boxed:void 0,inner:{buf:void 0,off:3}},\
             [void 0]);"
        );
    }

    #[test]
    fn linear_memory_is_linked_by_address() {
        let bytes = || jsast::rt_call("b64", vec![jsast::string("AAAA")]);
        let lin = |targets: Vec<Expr>| {
            jsast::rt_call("lin_static", vec![bytes(), jsast::num(4), jsast::array(targets)])
        };
        let run = || jsast::id("run");
        assert_eq!(
            print(vec![
                lin(vec![jsast::num(0), run(), jsast::num(4), member(1)]),
                lin(vec![jsast::num(8), lin(vec![jsast::num(0), member(0)])]),
                lin(vec![jsast::num(0), run()]),
            ]),
            "let ring=(($r0,$r1,$r2)=>(\
             __rt.lin_link($r0,[4,$r1]),\
             __rt.lin_link($r1,[8,__rt.lin_static(__rt.b64(\"AAAA\"),4,[0,$r0])]),\
             [$r0,$r1,$r2]))(\
             __rt.lin_static(__rt.b64(\"AAAA\"),4,[0,run]),\
             __rt.lin_static(__rt.b64(\"AAAA\"),4),\
             __rt.lin_static(__rt.b64(\"AAAA\"),4,[0,run]));"
        );
    }

    #[test]
    fn only_a_member_is_one() {
        for (name, is_member) in [("$r0", true), ("$r12", true), ("$r", false), ("$ring", false)] {
            assert_eq!(mentions_member(&jsast::call(jsast::id(name), Vec::new())), is_member, "{name}");
        }
    }
}
