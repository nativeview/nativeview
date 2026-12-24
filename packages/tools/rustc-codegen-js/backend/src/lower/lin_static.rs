//! Link-time pool that hoists and deduplicates immutable `__rt.lin_static(...)` constants into
//! lazy module-level helper functions (`lin_static$N()`), cached in `globalThis.__rt._ls`.

use std::collections::{BTreeSet, HashMap};

use base64::Engine as _;

use crate::ir::body::{IrReloc, IrRelocTarget};
use crate::item::{ItemKind, ItemMap, JsName, LinkItem, Linkage};
use crate::jsast::{self, BinOp, Expr, Stmt, Style};

use super::operand::closure_once_wrapper;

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
    pub(crate) fn intern(&mut self, bytes: &[u8], align: u32, relocs: &[IrReloc]) -> Expr {
        let raw_call = build_lin_static_call(bytes, align, relocs, Some(self));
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
        let fn_stmt = jsast::function(name.as_str(), Vec::new(), vec![jsast::ret(init_expr)]);
        let style = if crate::opts::get().minify { Style::Compact } else { Style::Readable };
        let js = jsast::program_to_string_styled(std::slice::from_ref(&fn_stmt), style);
        let mut refs = BTreeSet::new();
        jsast::visit_idents(&fn_stmt, &mut |ident| {
            if ident != name.as_str() {
                refs.insert(JsName::new(ident.to_owned()));
            }
        });
        self.by_key.insert(key, name.clone());
        self.pending.push(LinkItem {
            name: name.clone(),
            kind: ItemKind::Fn,
            js,
            refs,
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage: Linkage::internal(),
            debug_path: format!("lin_static${idx}"),
            map: ItemMap::default(),
            dts: None,
        });
        jsast::call(jsast::id(name.as_str()), Vec::new())
    }

    /// Interns an immutable JS string array (e.g. enum variant names) into a hoisted `const`
    /// `ItemKind::Const` binding so repeated linear enum loads/stores share one minified name.
    pub(crate) fn intern_strings(&mut self, names: &[&str]) -> Expr {
        let arr = jsast::array(names.iter().map(|s| jsast::string((*s).to_owned())).collect());
        let key = format!(
            "strarr:{}",
            jsast::program_to_string_styled(
                std::slice::from_ref(&jsast::expr_stmt(arr.clone())),
                Style::Compact,
            )
        );
        if let Some(existing) = self.by_key.get(&key) {
            return jsast::id(existing.as_str());
        }
        let idx = self.next_id;
        self.next_id += 1;
        let name = JsName::new(format!("tag_names${idx}"));
        let stmt = Stmt::Const(name.as_str().to_owned(), arr);
        let style = if crate::opts::get().minify { Style::Compact } else { Style::Readable };
        let js = jsast::program_to_string_styled(std::slice::from_ref(&stmt), style);
        self.by_key.insert(key, name.clone());
        self.pending.push(LinkItem {
            name: name.clone(),
            kind: ItemKind::Const,
            js,
            refs: BTreeSet::new(),
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage: Linkage::internal(),
            debug_path: format!("tag_names${idx}"),
            map: ItemMap::default(),
            dts: None,
        });
        jsast::id(name.as_str())
    }

    /// Interns a single shared stripped `Location` constant (`{ filename: "", line: 0, col: 0 }`)
    /// so hybrid-lowered panic sites share one minified identifier and fold via ICF.
    pub(crate) fn intern_empty_loc(&mut self) -> Expr {
        const KEY: &str = "empty_loc";
        if let Some(existing) = self.by_key.get(KEY) {
            return jsast::id(existing.as_str());
        }
        let name = JsName::new("loc$empty".to_owned());
        let obj = jsast::object(vec![
            (crate::naming::Namer::field_ident("filename"), jsast::string("")),
            (crate::naming::Namer::field_ident("line"), jsast::num(0.0)),
            (crate::naming::Namer::field_ident("col"), jsast::num(0.0)),
        ]);
        let stmt = Stmt::Const(name.as_str().to_owned(), obj);
        let style = if crate::opts::get().minify { Style::Compact } else { Style::Readable };
        let js = jsast::program_to_string_styled(std::slice::from_ref(&stmt), style);
        self.by_key.insert(KEY.to_owned(), name.clone());
        self.pending.push(LinkItem {
            name: name.clone(),
            kind: ItemKind::Const,
            js,
            refs: BTreeSet::new(),
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage: Linkage::internal(),
            debug_path: "stripped caller location".to_owned(),
            map: ItemMap::default(),
            dts: None,
        });
        jsast::id(name.as_str())
    }

    /// Drains newly interned `LinkItem`s created since the last drain.
    pub(crate) fn drain_new(&mut self) -> Vec<LinkItem> {
        std::mem::take(&mut self.pending)
    }
}

/// Builds a direct `__rt.lin_static(bytes, align[, relocs])` call expression. When `pool` is
/// `Some`, nested `IrRelocTarget::Alloc` payloads are recursively interned via `pool`.
pub(crate) fn build_lin_static_call(
    bytes: &[u8],
    align: u32,
    relocs: &[IrReloc],
    mut pool: Option<&mut LinStaticPool>,
) -> Expr {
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
    if !relocs.is_empty() {
        let mut flat = Vec::with_capacity(relocs.len() * 2);
        for r in relocs {
            flat.push(jsast::num(f64::from(r.offset)));
            let target = match &r.target {
                IrRelocTarget::Static(name) | IrRelocTarget::Fn(name) => jsast::id(name.as_str()),
                IrRelocTarget::ClosureOnceFn(name) => closure_once_wrapper(name.as_str()),
                IrRelocTarget::Alloc { bytes, relocs } => match pool.as_deref_mut() {
                    Some(p) => p.intern(bytes, 4, relocs),
                    None => build_lin_static_call(bytes, 4, relocs, None),
                },
            };
            flat.push(target);
        }
        args.push(jsast::array(flat));
    }
    jsast::rt_call("lin_static", args)
}
