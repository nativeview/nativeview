//! Template instantiation: cloning a template and filling its holes with the values a marker call
//! carries.

use super::*;

/// Where one hole of an instantiated template writes.
#[derive(Clone)]
pub(super) struct HoleTarget {
    /// The node the hole's walk reaches.
    pub(super) node: Expr,
    /// For a [`HoleKind::Child`] whose walk reached an anchor, the element it inserts into. `None`
    /// when the value is the element's sole child and `node` is that element.
    ///
    /// [`HoleKind::Child`]: crate::template::HoleKind::Child
    pub(super) parent: Option<Expr>,
    /// For a hydratable [`HoleKind::Child`], the `_$getNextMarker` pair the walk named for it:
    /// the `<!/>` that closes the hole and the server nodes between the two markers.
    ///
    /// [`HoleKind::Child`]: crate::template::HoleKind::Child
    pub(super) pair: Option<Expr>,
}

/// One template instantiated in this function, kept until its holes have been filled.
pub(crate) struct Instantiation {
    pub(super) template: crate::template::Template,
    /// One entry per hole, in hole order. `Err` carries why that hole could not be located, so the
    /// zombie names the hole rather than the whole template.
    pub(super) targets: Vec<Result<HoleTarget, String>>,
    /// The holes of each shared effect that have not been filled yet, by group. A group is here
    /// only while it has more than one member; see [`FnCx::codegen_fill`].
    pub(super) awaited: std::collections::BTreeMap<u32, Vec<usize>>,
    /// The holes of each shared effect that have been filled, in the order they arrived.
    pub(super) arrived: std::collections::BTreeMap<u32, Vec<Write>>,
}

impl Instantiation {
    /// Whether any shared effect is still waiting for a hole.
    ///
    /// Asked once the body has been lowered: a group that never completed is one whose writes were
    /// buffered and never emitted, which is a miscompilation rather than a missing optimization.
    pub(crate) fn incomplete_group(&self) -> Option<u32> {
        self.awaited.iter().find(|(_, holes)| !holes.is_empty()).map(|(group, _)| *group)
    }
}

/// One hole's write, held until the rest of its shared effect arrives.
pub(super) struct Write {
    pub(super) hole: crate::template::Hole,
    pub(super) target: HoleTarget,
    pub(super) fill: Fill,
}

/// What a hole is filled with: a value written once, or a closure the runtime re-runs.
pub(super) enum Fill {
    /// The value of a `hole` call, already lowered.
    Once(Expr),
    /// The closure of an `effect` call, in the two forms a sink may want it in.
    Tracked {
        /// `() => closure$body(env)`, for a sink that subscribes to a function it is given.
        accessor: Expr,
        /// `closure$body(env)`, for a sink that takes a value and is called inside an effect.
        value: Expr,
    },
}

impl Fill {
    /// The expression to hand a sink that takes an accessor.
    ///
    /// `_$insert` is the one that does: it takes a value or a function and subscribes to the
    /// function itself, so a reactive child hole needs no `_$effect` around it. An event handler is
    /// the other: the sink calls what it is given.
    pub(super) fn accessor(&self) -> Expr {
        match self {
            Fill::Once(value) | Fill::Tracked { accessor: value, .. } => value.clone(),
        }
    }

    /// The expression to hand a sink that takes a value.
    ///
    /// Every reactive sink other than `_$insert` is written inside an effect, and what it writes is
    /// the value the closure returned, not the closure.
    pub(super) fn value(&self) -> Expr {
        match self {
            Fill::Once(value) | Fill::Tracked { value, .. } => value.clone(),
        }
    }

    /// Whether the runtime re-runs this fill, which is what puts a sink inside an `_$effect`.
    pub(super) fn is_tracked(&self) -> bool {
        matches!(self, Fill::Tracked { .. })
    }
}

/// The record key of the `index`th write of a shared effect (CONTRACT-DOM 6.3).
///
/// The alphabet is upstream's `getNumberedId`, frequency ordered, and the index is written in it
/// as a numeral of its length. (CONTRACT-DOM's heading says base 53 and the string it quotes is 54
/// characters long; the string is what upstream divides by, and it is what this follows.) The
/// record is private to one effect, so any unique scheme would be correct; this one makes the
/// emitted code diffable against the reference output.
pub(super) fn record_key(index: usize) -> String {
    const ALPHABET: &[u8] = b"etaoinshrdlucwmfygpbTAOISWCBvkxjqzPHFMDRELNGUKVYJQZX_$";

    let mut out = Vec::new();
    let mut left = index;
    loop {
        out.push(ALPHABET[left % ALPHABET.len()]);
        left /= ALPHABET.len();
        if left == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).expect("the alphabet is ASCII")
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// `template(&DATA)`: the cloner, the walk, and the record the holes are filled through.
    pub(super) fn codegen_template(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        use crate::template::{NodeKind, Step, Template, Walk, dom_import};

        // The imports below are ES module items. In script output they would be a syntax error in
        // the file rather than a wrong value, so the whole instantiation is refused instead.
        if crate::opts::get().modules != crate::opts::Modules::Esm {
            return vec![jsast::expr_stmt(self.zombie(
                "a `view!` template needs the dom-expressions runtime, which is imported: compile \
                 with `-Cllvm-args=js-modules=esm`"
                    .to_string(),
            ))];
        }

        let Some(def_id) = self.static_argument(args.first()) else {
            return vec![jsast::expr_stmt(self.zombie(
                "the first argument of `view_abi::template` is not a reference to a `static`"
                    .to_string(),
            ))];
        };
        let template = match Template::read(self.tcx, def_id) {
            Ok(template) => template,
            Err(err) => {
                let path = self.tcx.def_path_str(def_id);
                return vec![jsast::expr_stmt(self.zombie(format!(
                    "the `view!` template `{path}` cannot be read: {err}"
                )))];
            }
        };

        // The root: a clone of the interned cloner, or the server-rendered node it claims. The
        // cloner is declared where the `view!` that built it was written, which is the order the
        // reference compiler declares its own in.
        let cloner = template.cloner(self.cgu, self.source_order(def_id));
        let root_call = match template.hydratable {
            true => jsast::call(dom_import(self.cgu, "getNextElement"), vec![cloner]),
            false => jsast::call(cloner, Vec::new()),
        };
        let mut out = self.write_place(destination, root_call);
        let root = self.read(&self.codegen_place(destination).0);

        // Every walk the holes need: a hole's own node, and for an anchored child also the element
        // it inserts into. `Walk::plan` names the prefixes they share exactly once.
        let tree = template.tree();
        let mut wanted: Vec<&[Step]> = Vec::new();
        // A hydratable child hole also needs the `<!/>` closing its pair, which the walk names by
        // calling `_$getNextMarker`; asking for it here is what puts that call in the walk, where
        // any step taken after the pair can re-base on it. Kept alive for `wanted`'s borrows.
        let closing: Vec<Vec<Step>> = template
            .holes
            .iter()
            .filter(|hole| {
                hole.kind.inserts_a_node()
                    && tree.kind_at(&hole.path) == Some(NodeKind::MarkerOpen)
            })
            .map(|hole| {
                let mut path = hole.path.clone();
                path.push(Step::NextSibling);
                path
            })
            .collect();
        for hole in &template.holes {
            wanted.push(&hole.path);
            if hole.kind.inserts_a_node()
                && tree.kind_at(&hole.path).is_some_and(NodeKind::is_comment)
                && let Some(parent) = hole.anchor_parent() {
                    wanted.push(parent);
                }
        }
        wanted.extend(closing.iter().map(Vec::as_slice));
        // Both of the planner's callbacks emit a statement, so they share one buffer rather than
        // borrowing `out` twice.
        let steps = std::cell::RefCell::new(Vec::new());
        let walk = Walk::plan(
            root,
            &tree,
            &wanted,
            |expr| {
                let (bind, name) = self.temp(expr);
                steps.borrow_mut().push(bind);
                name
            },
            |expr| {
                let (bind, name) = self.temp(jsast::call(
                    dom_import(self.cgu, "getNextMarker"),
                    vec![expr],
                ));
                steps.borrow_mut().push(bind);
                name
            },
        );
        out.extend(steps.into_inner());

        let targets = template
            .holes
            .iter()
            .map(|hole| {
                let rendered = crate::template::render_path(&hole.path);
                // A walk that reaches no node is a payload whose HTML and whose paths disagree.
                // Reported, because guessing would silently write into the wrong node.
                let Some(kind) = tree.kind_at(&hole.path) else {
                    return Err(format!(
                        "its walk `{rendered}` leaves the template `{}`",
                        template.html
                    ));
                };
                let node = walk.at(&hole.path).expect("every hole's walk was planned");
                // A hole that inserts a node and reaches a comment is anchored before it; one
                // reaching anything else is the sole child of the element it reached.
                let anchored = hole.kind.inserts_a_node() && kind.is_comment();
                let parent = match anchored {
                    true => Some(hole.anchor_parent().and_then(|path| walk.at(path)).ok_or_else(
                        || {
                            format!(
                                "the anchor its walk `{rendered}` reaches is not inside an \
                                 element of the template `{}`",
                                template.html
                            )
                        },
                    )?),
                    false => None,
                };
                Ok(HoleTarget { node, parent, pair: walk.marker_pair(&hole.path) })
            })
            .collect();

        // The delegated events this template needs. Placed here, with the instantiation, rather
        // than at module scope: the reference compiler emits one union at the end of the module,
        // and a program this backend produces has no module scope to run code in.
        // The payload claims its events are deduplicated and sorted; they are canonicalized here
        // anyway, because a duplicate would register the same delegated listener twice.
        let events = crate::template::delegated_events(std::iter::once(&template));
        if !events.is_empty() {
            let names = events.into_iter().map(jsast::string).collect();
            out.push(jsast::expr_stmt(jsast::call(
                dom_import(self.cgu, "delegateEvents"),
                vec![jsast::array(names)],
            )));
        }

        // The shared effects this template's holes are meant to collapse into: one entry per group
        // with more than one member, holding the holes still to arrive. A group of one is written
        // as it arrives, like an ungrouped hole, because a record with one key buys nothing.
        let mut awaited: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
        for (index, hole) in template.holes.iter().enumerate() {
            if let Some(group) = hole.effect_group {
                awaited.entry(group).or_default().push(index);
            }
        }
        awaited.retain(|_, holes| holes.len() > 1);

        if let Some(local) = destination.as_local() {
            self.templates.borrow_mut().insert(
                local,
                Instantiation { template, targets, awaited, arrived: Default::default() },
            );
        }
        out
    }

    /// `hole(&root, index, value)` and `effect(&root, index, closure)`.
    pub(super) fn codegen_fill(&self, args: &[Spanned<mir::Operand<'tcx>>], tracked: bool) -> Vec<Stmt> {
        use crate::template::HoleKind;

        let [root, index, value] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("a `view-abi` hole marker takes three arguments".to_string()),
            )];
        };

        let Some(local) = self.node_local(&root.node) else {
            return vec![jsast::expr_stmt(self.zombie(
                "the `root` of a `view-abi` hole marker does not name an instantiated template"
                    .to_string(),
            ))];
        };
        let Some(index) = self.constant_u32(&index.node) else {
            return vec![jsast::expr_stmt(
                self.zombie("the index of a `view-abi` hole marker is not a constant".to_string()),
            )];
        };

        let templates = self.templates.borrow();
        let Some(instantiation) = templates.get(&local) else {
            return vec![jsast::expr_stmt(self.zombie(
                "the `root` of a `view-abi` hole marker does not name an instantiated template"
                    .to_string(),
            ))];
        };
        let Some(hole) = instantiation.template.holes.get(index as usize) else {
            return vec![jsast::expr_stmt(self.zombie(format!(
                "hole {index} is past the end of a template with {} holes",
                instantiation.template.holes.len()
            )))];
        };
        let target = match &instantiation.targets[index as usize] {
            Ok(target) => target.clone(),
            Err(err) => {
                return vec![jsast::expr_stmt(
                    self.zombie(format!("hole {index} cannot be filled: {err}")),
                )];
            }
        };
        let hole = hole.clone();
        let shared = hole.effect_group.filter(|group| instantiation.awaited.contains_key(group));
        drop(templates);

        // What the sink is decides how the value is lowered, not just whether the hole is
        // reactive: an event sink takes a JavaScript function whether or not it re-runs, and a
        // Rust closure is an environment object until something names its body. A component is the
        // third: `_$createComponent` calls what it is given, inside the nested hydration context it
        // installs, so the component call has to reach it as a function rather than as a value.
        let as_function = tracked
            || matches!(
                hole.kind,
                HoleKind::DelegatedEvent | HoleKind::Event | HoleKind::Component
            );
        let fill = match as_function {
            true => match self.closure_thunk(&value.node) {
                Ok((accessor, value)) => match tracked {
                    true => Fill::Tracked { accessor, value },
                    false => Fill::Once(accessor),
                },
                Err(err) => return vec![jsast::expr_stmt(self.zombie(err))],
            },
            false => Fill::Once(self.at(value.span, || self.codegen_operand(&value.node))),
        };

        // A hole of a shared effect waits for the rest of its group and the last one to arrive
        // emits all of them, because one effect cannot be written before every write it carries is
        // known. `codegen_body` reports a group that never completed.
        let Some(group) = shared else {
            return self.write_hole(&hole, &target, fill);
        };
        let mut templates = self.templates.borrow_mut();
        let Some(instantiation) = templates.get_mut(&local) else { return Vec::new() };
        instantiation.awaited.entry(group).or_default().retain(|waiting| *waiting != index as usize);
        instantiation.arrived.entry(group).or_default().push(Write { hole, target, fill });
        if !instantiation.awaited[&group].is_empty() {
            return Vec::new();
        }
        let writes = instantiation.arrived.remove(&group).unwrap_or_default();
        drop(templates);
        self.write_group(writes)
    }

    /// One `_$effect` carrying every write of a shared effect group, with its `_p$` record.
    ///
    /// CONTRACT-DOM 6.2: the values are read into locals first, and each write is guarded by a
    /// comparison against the key of the record the effect is seeded with, so a property whose
    /// value did not change is not written again. `classList` and `style` are the exception the
    /// same section names: they take the previous value and their result *is* what is recorded, so
    /// they are called unconditionally.
    pub(super) fn write_group(&self, writes: Vec<Write>) -> Vec<Stmt> {
        use crate::template::{HoleKind, dom_import};

        /// The record parameter, and the name of the local holding hole `index`'s value. Both are
        /// upstream's spelling, so that a diff against the reference output is about the code.
        const RECORD: &str = "_p$";

        let value_name = |index: usize| match index {
            0 => "_v$".to_owned(),
            n => format!("_v${}", n + 1),
        };

        let mut body = Vec::new();
        let decls: Vec<(String, Option<Expr>)> = writes
            .iter()
            .enumerate()
            .map(|(index, write)| (value_name(index), Some(write.fill.value())))
            .collect();
        body.push(jsast::lets(decls));

        for (index, write) in writes.iter().enumerate() {
            let key = record_key(index);
            let slot = jsast::member(jsast::id(RECORD), key);
            let value = jsast::id(value_name(index));
            let node = write.target.node.clone();
            let name = jsast::string(write.hole.name.clone());
            match write.hole.kind {
                // The helper diffs against what it returned last time and the record keeps that,
                // never the value that was handed in.
                HoleKind::ClassList | HoleKind::Style => {
                    let helper = match write.hole.kind {
                        HoleKind::ClassList => "classList",
                        _ => "style",
                    };
                    let call = jsast::call(
                        dom_import(self.cgu, helper),
                        vec![node, value, slot.clone()],
                    );
                    body.push(jsast::assign_stmt(slot, call));
                }
                _ => {
                    let stored = jsast::assign(slot.clone(), value.clone());
                    let write_call = match write.hole.kind {
                        HoleKind::Property => jsast::assign(jsast::index(node, name), stored),
                        _ => jsast::call(
                            dom_import(self.cgu, "setAttribute"),
                            vec![node, name, stored],
                        ),
                    };
                    body.push(jsast::expr_stmt(jsast::binary(
                        jsast::BinOp::And,
                        jsast::binary(jsast::BinOp::StrictNe, value, slot),
                        write_call,
                    )));
                }
            }
        }
        body.push(jsast::ret(jsast::id(RECORD)));

        let seed = (0..writes.len())
            .map(|index| (record_key(index), jsast::undefined()))
            .collect();
        vec![jsast::expr_stmt(jsast::call(
            dom_import(self.cgu, "effect"),
            vec![jsast::arrow_block(vec![RECORD.to_owned()], body), jsast::object(seed)],
        ))]
    }

    /// The statements that fill one located hole.
    pub(super) fn write_hole(&self, hole: &crate::template::Hole, target: &HoleTarget, fill: Fill) -> Vec<Stmt> {
        use crate::template::{HoleKind, dom_import};

        let node = target.node.clone();
        let name = || jsast::string(hole.name.clone());
        // A reactive sink other than `_$insert` is written inside an effect, and what it writes is
        // the value the closure returned. Holes that share an `effect_group` never reach here: one
        // effect carries all of them, and `write_group` is what builds it.
        let reactive = fill.is_tracked();
        let wrap = |body: Expr| match reactive {
            true => jsast::expr_stmt(jsast::call(
                dom_import(self.cgu, "effect"),
                vec![jsast::arrow(Vec::new(), body)],
            )),
            false => jsast::expr_stmt(body),
        };
        // `_$classList` and `_$style` diff against what they returned last time, so a reactive one
        // takes the effect's previous value as a third argument (CONTRACT-DOM 6.2).
        let wrap_diffing = |helper: &str| {
            let previous = "_$p";
            let mut arguments = vec![node.clone(), fill.value()];
            if reactive {
                arguments.push(jsast::id(previous));
            }
            let call = jsast::call(dom_import(self.cgu, helper), arguments);
            match reactive {
                true => jsast::expr_stmt(jsast::call(
                    dom_import(self.cgu, "effect"),
                    vec![jsast::arrow(vec![previous.to_owned()], call)],
                )),
                false => jsast::expr_stmt(call),
            }
        };

        match hole.kind {
            // `_$insert` takes a value or an accessor and subscribes to the accessor itself, so a
            // reactive child needs no effect around it.
            //
            // A component is inserted the same three ways, around a value that is the component
            // call rather than the hole's own. `_$createComponent(thunk)` is upstream's boundary:
            // it swaps `sharedConfig.context` for a nested one, runs the call, and restores the
            // parent context, which is what makes a component's hydration keys nest (CONTRACT-DOM
            // 9.5). The props object is inside the thunk, not an argument to `createComponent`:
            // a Topcoat client component is a plain Rust fn taking one props struct, and a struct
            // argument is a JS object keyed by field name, so the thunk is
            // `() => card$fn({ title: .., count: 3 })` and the callee destructures it. Passing no
            // second argument is what upstream's `Comp(props || {})` is written for.
            HoleKind::Child | HoleKind::Component => {
                let value = match hole.kind {
                    HoleKind::Component => jsast::call(
                        dom_import(self.cgu, "createComponent"),
                        vec![fill.accessor()],
                    ),
                    _ => fill.accessor(),
                };
                let Some(parent) = target.parent.clone() else {
                    return vec![jsast::expr_stmt(jsast::call(
                        dom_import(self.cgu, "insert"),
                        vec![node, value],
                    ))];
                };
                let Some(pair) = target.pair.clone() else {
                    return vec![jsast::expr_stmt(jsast::call(
                        dom_import(self.cgu, "insert"),
                        vec![parent, value, node],
                    ))];
                };
                // The walk reached the opening `<!$>` and named the `_$getNextMarker` pair for it:
                // the `<!/>` that closes the hole, and the server nodes between the two. `_$insert`
                // takes both, and adopts those nodes rather than replacing them.
                vec![jsast::expr_stmt(jsast::call(
                    dom_import(self.cgu, "insert"),
                    vec![
                        parent,
                        value,
                        jsast::index(pair.clone(), jsast::num(0)),
                        jsast::index(pair, jsast::num(1)),
                    ],
                ))]
            }
            HoleKind::Attribute => vec![wrap(jsast::call(
                dom_import(self.cgu, "setAttribute"),
                vec![node.clone(), name(), fill.value()],
            ))],
            HoleKind::Property => {
                vec![wrap(jsast::assign(jsast::index(node.clone(), name()), fill.value()))]
            }
            // A delegated handler is a property the runtime's one document listener reads, never
            // a listener of its own (CONTRACT-DOM 7.2).
            HoleKind::DelegatedEvent => vec![jsast::assign_stmt(
                jsast::index(node, jsast::string(format!("$${}", hole.name))),
                fill.accessor(),
            )],
            HoleKind::Event => vec![jsast::expr_stmt(jsast::method_call(
                node,
                "addEventListener",
                vec![name(), fill.accessor()],
            ))],
            HoleKind::ClassList => vec![wrap_diffing("classList")],
            HoleKind::Style => vec![wrap_diffing("style")],
            HoleKind::Spread => vec![jsast::expr_stmt(jsast::call(
                dom_import(self.cgu, "spread"),
                vec![node, fill.accessor(), jsast::boolean(false), jsast::boolean(false)],
            ))],
        }
    }
}
