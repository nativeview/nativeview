//! Link-time pool that hoists and deduplicates immutable `__rt.lin_static(...)` constants into
//! lazy module-level helper functions (`lin_static$N()`), cached in `globalThis.__rt._ls`.

use std::collections::{BTreeSet, HashMap};

use base64::Engine as _;

use crate::ir::{TypeId, TypeTable};
use crate::item::{ItemKind, ItemMap, JsName, LinkItem, Linkage};
use crate::jsast::{self, BinOp, Expr, Stmt, Style};

/// Deduplicates and hoists `__rt.lin_static(...)` allocations across all link-time lowered
/// functions in a program.
#[derive(Default)]
pub(crate) struct LinStaticPool {
    by_key: HashMap<String, JsName>,
    pending: Vec<LinkItem>,
    next_id: usize,
}

impl LinStaticPool {
    /// Interns an immutable linear static allocation and returns a call expression `lin_static$N()`
    /// that lazily allocates and caches its linear address in `__rt._ls[N]`.
    pub(crate) fn intern(&mut self, bytes: &[u8], align: u32, targets: &[(u32, Expr)]) -> Expr {
        let raw_call = build_lin_static_call(bytes, align, targets);
        let key = jsast::program_to_string_styled(
            std::slice::from_ref(&jsast::expr_stmt(raw_call.clone())),
            Style::Compact,
        );
        if let Some(existing) = self.by_key.get(&key) {
            return jsast::call(jsast::id(existing.as_str()), Vec::new());
        }
        let idx = self.next_id;
        self.next_id += 1;
        let name = JsName::new(format!("lin_static${idx}"));
        let slot = jsast::index(
            jsast::member(jsast::id("__rt"), "_ls"),
            jsast::num(idx as f64),
        );
        let init_expr = jsast::binary(
            BinOp::Or,
            slot.clone(),
            jsast::assign(slot, raw_call),
        );
        let init = jsast::function(name.as_str(), Vec::new(), vec![jsast::ret(init_expr)]);
        self.push(key, name.clone(), ItemKind::Fn, &init, format!("lin_static${idx}"));
        jsast::call(jsast::id(name.as_str()), Vec::new())
    }

    /// Interns a constant that many functions of the program mention (an enum's variant names, an
    /// element kind) as a module level `const` named after `stem`, so that they share one minified
    /// identifier, and one identity.
    pub(crate) fn intern_const(&mut self, stem: &str, value: Expr) -> Expr {
        let key = format!("{stem}:{}", jsast::expr_to_string_styled(&value, Style::Compact));
        if let Some(existing) = self.by_key.get(&key) {
            return jsast::id(existing.as_str());
        }
        let name = JsName::new(format!("{stem}${}", self.next_id));
        self.next_id += 1;
        let stmt = jsast::const_(name.as_str(), value);
        self.push(key, name.clone(), ItemKind::Const, &stmt, name.as_str().to_owned());
        jsast::id(name.as_str())
    }

    /// A copy of `value`, a `ty`, that shares nothing with it ([`crate::copy`]).
    pub(crate) fn copy(&mut self, types: &TypeTable, ty: TypeId, value: Expr) -> Expr {
        let mut needed = Vec::new();
        let copy = crate::copy::copy(types, ty, value, &mut needed);
        self.declare_copies(types, needed);
        copy
    }

    /// The function that copies a `ty`, unless reading one is enough.
    pub(crate) fn copy_fn(&mut self, types: &TypeTable, ty: TypeId) -> Option<Expr> {
        let mut needed = Vec::new();
        let function = crate::copy::function(types, ty, &mut needed);
        self.declare_copies(types, needed);
        function
    }

    fn declare_copies(&mut self, types: &TypeTable, mut needed: Vec<TypeId>) {
        while let Some(ty) = needed.pop() {
            let name = crate::copy::name(ty);
            let key = name.as_str().to_owned();
            if !self.by_key.contains_key(&key) {
                // One that was compiled already has the same name, and does the same.
                let decl = crate::copy::declare(types, ty, &mut needed);
                self.push(key.clone(), name, ItemKind::Fn, &decl, key);
            }
        }
    }

    /// Interns the `Location` of a call, which many calls of the program share once it is stripped.
    pub(crate) fn intern_loc(&mut self, file: &str, line: u32, column: u32) -> Expr {
        let field = crate::naming::Namer::field_ident;
        let location = jsast::object(vec![
            (field("filename"), jsast::string(file)),
            (field("line"), jsast::num(line)),
            (field("col"), jsast::num(column)),
        ]);
        self.intern_const(crate::naming::LOCATION_PREFIX, location)
    }

    fn push(&mut self, key: String, name: JsName, kind: ItemKind, decl: &Stmt, debug_path: String) {
        let style = if crate::opts::get().minify { Style::Compact } else { Style::Readable };
        let mut refs = BTreeSet::new();
        jsast::visit_idents(decl, &mut |ident| {
            if ident != name.as_str() {
                refs.insert(JsName::new(ident.to_owned()));
            }
        });
        self.by_key.insert(key, name.clone());
        self.pending.push(LinkItem {
            name,
            kind,
            js: jsast::program_to_string_styled(std::slice::from_ref(decl), style),
            refs,
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage: Linkage::internal(),
            debug_path,
            map: ItemMap::default(),
            dts: None,
        });
    }

    /// Drains newly interned `LinkItem`s created since the last drain.
    pub(crate) fn drain_new(&mut self) -> Vec<LinkItem> {
        std::mem::take(&mut self.pending)
    }
}

/// `__rt.lin_static(bytes, align[, targets])`: the bytes in linear memory. `targets` are the offsets of
/// the pointers among them, each with the address that the offset there is relative to, or with the
/// JavaScript value that takes its place.
pub(crate) fn build_lin_static_call(bytes: &[u8], align: u32, targets: &[(u32, Expr)]) -> Expr {
    let byte_arr = if bytes.len() > 64 {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        jsast::rt_call("b64", vec![jsast::string(encoded)])
    } else {
        jsast::new(
            jsast::id("Uint8Array"),
            vec![jsast::array(bytes.iter().map(|&b| jsast::num(f64::from(b))).collect())],
        )
    };
    let mut args = vec![byte_arr, jsast::num(align as f64)];
    if !targets.is_empty() {
        let pairs = targets.iter().flat_map(|(at, to)| [jsast::num(f64::from(*at)), to.clone()]);
        args.push(jsast::array(pairs.collect()));
    }
    jsast::rt_call("lin_static", args)
}
