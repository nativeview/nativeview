//! Strict AST-predicate verification of compile-time `#[repr(C)]` layout, alignment, and
//! `offset_of!` locks for `packages/framework/sync` (`[INV:sync-layout-locks]`).

use std::collections::{BTreeMap, BTreeSet};

use syn::punctuated::Punctuated;
use syn::{Attribute, BinOp, Expr, Fields, Item, Lit, Stmt, Token, Type, Visibility};

use crate::ast_layout::{has_attr_list_ident, last_type_ident};
use crate::{is_cfg_test_attr, Violation};

const REQUIRED_SYNC_LAYOUT_LOCKS: &[(&str, usize, Option<usize>)] = &[
    ("SyncSlotMeta", 64, Some(64)),
    ("PresenceSlotMeta", 48, None),
    ("PresenceFrameHeader", 16, None),
    ("PresenceEntryHeader", 24, None),
];

struct SyncReprCStruct {
    rel: String,
    name: String,
    line: usize,
    named_fields: Vec<String>,
}

#[derive(Default)]
struct SyncLayoutLocks {
    sizes: BTreeMap<String, BTreeSet<usize>>,
    aligns: BTreeMap<String, BTreeSet<usize>>,
    offsets: BTreeMap<(String, String), BTreeSet<usize>>,
}

struct CollectedAssert {
    rel: String,
    line: usize,
    cond: Expr,
    is_cfg_gated: bool,
    snippet: String,
}

/// Mechanically verifies compile-time `#[repr(C)]` layout, cache-line alignment, and `offset_of!`
/// locks for EVERY `pub #[repr(C)]` struct in `packages/framework/sync/src` (`[INV:sync-layout-locks]`):
/// - Rejects any `#[cfg(...)]` / `#[cfg_attr(...)]` attribute on layout-lock `const` blocks,
///   inner blocks/statements, or enclosing modules (locks must compile unconditionally).
/// - Parses real `assert!` / `const_assert!` AST equality predicates (`size_of::<T>() == N`,
///   `align_of::<T>() == M`, `offset_of!(T, field) == K`) rather than raw token substrings.
/// - Enforces exact required sizes/alignments on `SyncSlotMeta` (64B, align 64),
///   `PresenceSlotMeta` (48B), `PresenceFrameHeader` (16B), and `PresenceEntryHeader` (24B),
///   plus full size/align/offset coverage on any additional `pub #[repr(C)]` struct.
pub fn scan_sync_layout_locks(sync_files: &[(String, &syn::File)]) -> Vec<Violation> {
    let mut structs = Vec::new();
    let mut usize_consts = BTreeMap::new();
    let mut collected_asserts: Vec<CollectedAssert> = Vec::new();
    let mut violations = Vec::new();

    for (rel, ast) in sync_files {
        if is_cfg_test_attr(&ast.attrs) {
            continue;
        }
        let file_has_cfg = has_any_cfg_attr(&ast.attrs);
        collect_sync_items(
            rel,
            &ast.items,
            file_has_cfg,
            &mut structs,
            &mut usize_consts,
            &mut collected_asserts,
        );
    }

    // Pass 2 (with all `usize_consts` resolved across all files): reject any cfg-gated layout
    // assert directly, and accumulate unconditional layout predicates into `locks`.
    let mut locks = SyncLayoutLocks::default();
    for item in &collected_asserts {
        if item.is_cfg_gated {
            if expr_mentions_layout_metric(&item.cond, &usize_consts) {
                violations.push(Violation::new(
                    &item.rel,
                    item.line,
                    item.snippet.clone(),
                    "Layout-lock assert must be unconditional (zero #[cfg(...)] attributes)",
                ));
            }
        } else {
            extract_layout_predicates(&item.cond, &usize_consts, &mut locks);
        }
    }

    // 1. Verify the 4 core named structs exist with exact required size/alignment & field locks.
    let mut checked_names = BTreeSet::new();
    for &(ty, expected_size, expected_align) in REQUIRED_SYNC_LAYOUT_LOCKS {
        checked_names.insert(ty);
        let Some(st) = structs.iter().find(|s| s.name == ty) else {
            violations.push(Violation::new(
                "packages/framework/sync/src",
                0,
                format!("expected pub #[repr(C)] struct `{ty}`"),
                format!("Missing pub #[repr(C)] struct `{ty}` required by [INV:sync-layout-locks]"),
            ));
            continue;
        };
        check_struct_locks(st, Some(expected_size), expected_align, &locks, &mut violations);
    }

    // 2. Verify EVERY other `pub #[repr(C)]` struct in `packages/framework/sync/src`.
    for st in &structs {
        if checked_names.contains(st.name.as_str()) {
            continue;
        }
        check_struct_locks(st, None, None, &locks, &mut violations);
    }

    violations
}

fn check_struct_locks(
    st: &SyncReprCStruct,
    expected_size: Option<usize>,
    expected_align: Option<usize>,
    locks: &SyncLayoutLocks,
    violations: &mut Vec<Violation>,
) {
    let has_size = match expected_size {
        Some(n) => locks.sizes.get(&st.name).is_some_and(|s| s.contains(&n)),
        None => locks.sizes.get(&st.name).is_some_and(|s| !s.is_empty()),
    };
    let has_align = match expected_align {
        Some(n) => locks.aligns.get(&st.name).is_some_and(|s| s.contains(&n)),
        None => locks.aligns.get(&st.name).is_some_and(|s| !s.is_empty()),
    };
    let missing_offsets: Vec<&str> = st
        .named_fields
        .iter()
        .filter(|f| {
            !locks
                .offsets
                .get(&(st.name.clone(), (*f).clone()))
                .is_some_and(|s| !s.is_empty())
        })
        .map(String::as_str)
        .collect();
    if !(has_size && has_align && missing_offsets.is_empty()) {
        violations.push(Violation::new(
            &st.rel,
            st.line,
            format!("pub struct {}", st.name),
            format!(
                "`{}` must declare unconditional compile-time assert! locks for size_of ({expected_size:?}), align_of ({expected_align:?}), and every field offset_of! (size={has_size}, align={has_align}, missing_offsets={missing_offsets:?})",
                st.name
            ),
        ));
    }
}

fn collect_sync_items(
    rel: &str,
    items: &[Item],
    in_cfg_scope: bool,
    structs: &mut Vec<SyncReprCStruct>,
    usize_consts: &mut BTreeMap<String, usize>,
    collected_asserts: &mut Vec<CollectedAssert>,
) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    let next_cfg = in_cfg_scope || has_any_cfg_attr(&m.attrs);
                    collect_sync_items(rel, sub, next_cfg, structs, usize_consts, collected_asserts);
                }
            }
            Item::Struct(st) if !is_cfg_test_attr(&st.attrs) => {
                if matches!(st.vis, Visibility::Public(_))
                    && has_attr_list_ident(&st.attrs, "repr", "C")
                {
                    let named_fields = match &st.fields {
                        Fields::Named(n) => n
                            .named
                            .iter()
                            .filter_map(|f| f.ident.as_ref().map(ToString::to_string))
                            .collect(),
                        _ => Vec::new(),
                    };
                    structs.push(SyncReprCStruct {
                        rel: rel.to_string(),
                        name: st.ident.to_string(),
                        line: st.ident.span().start().line,
                        named_fields,
                    });
                }
            }
            Item::Const(c) if !is_cfg_test_attr(&c.attrs) => {
                let item_cfg = in_cfg_scope || has_any_cfg_attr(&c.attrs);
                if !item_cfg
                    && last_type_ident(&c.ty).as_deref() == Some("usize")
                    && let Expr::Lit(l) = &*c.expr
                    && let Lit::Int(int) = &l.lit
                    && let Ok(v) = int.base10_parse::<usize>()
                {
                    usize_consts.insert(c.ident.to_string(), v);
                }
                collect_assert_exprs_in_const_expr(
                    rel,
                    &c.expr,
                    item_cfg,
                    structs,
                    usize_consts,
                    collected_asserts,
                );
            }
            Item::Macro(m) if !is_cfg_test_attr(&m.attrs) => {
                if is_assert_macro_path(&m.mac.path)
                    && let Some(cond) = parse_assert_cond(&m.mac.tokens)
                {
                    let item_cfg = in_cfg_scope || has_any_cfg_attr(&m.attrs);
                    collected_asserts.push(CollectedAssert {
                        rel: rel.to_string(),
                        line: m.mac.bang_token.span.start().line,
                        cond,
                        is_cfg_gated: item_cfg,
                        snippet: "const_assert!(...)".to_string(),
                    });
                }
            }
            _ => {}
        }
    }
}

fn has_any_cfg_attr(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
}

fn is_assert_macro_path(path: &syn::Path) -> bool {
    path.segments
        .last()
        .is_some_and(|seg| matches!(seg.ident.to_string().as_str(), "assert" | "const_assert"))
}

fn parse_assert_cond(tokens: &proc_macro2::TokenStream) -> Option<Expr> {
    let args: Punctuated<Expr, Token![,]> =
        syn::parse::Parser::parse2(Punctuated::parse_terminated, tokens.clone()).ok()?;
    args.into_iter().next()
}

fn collect_assert_exprs_in_const_expr(
    rel: &str,
    expr: &Expr,
    in_cfg_scope: bool,
    structs: &mut Vec<SyncReprCStruct>,
    usize_consts: &mut BTreeMap<String, usize>,
    out: &mut Vec<CollectedAssert>,
) {
    match expr {
        Expr::Block(b) => {
            let next_cfg = in_cfg_scope || has_any_cfg_attr(&b.attrs);
            for stmt in &b.block.stmts {
                match stmt {
                    Stmt::Expr(e, _) => {
                        collect_assert_exprs_in_const_expr(
                            rel,
                            e,
                            next_cfg,
                            structs,
                            usize_consts,
                            out,
                        );
                    }
                    Stmt::Item(it) => {
                        collect_sync_items(
                            rel,
                            std::slice::from_ref(it),
                            next_cfg,
                            structs,
                            usize_consts,
                            out,
                        );
                    }
                    Stmt::Macro(m) if is_assert_macro_path(&m.mac.path) => {
                        if let Some(cond) = parse_assert_cond(&m.mac.tokens) {
                            let stmt_cfg = next_cfg || has_any_cfg_attr(&m.attrs);
                            out.push(CollectedAssert {
                                rel: rel.to_string(),
                                line: m.mac.bang_token.span.start().line,
                                cond,
                                is_cfg_gated: stmt_cfg,
                                snippet: "assert!(...)".to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        Expr::Macro(m) if is_assert_macro_path(&m.mac.path) => {
            if let Some(cond) = parse_assert_cond(&m.mac.tokens) {
                let mac_cfg = in_cfg_scope || has_any_cfg_attr(&m.attrs);
                out.push(CollectedAssert {
                    rel: rel.to_string(),
                    line: m.mac.bang_token.span.start().line,
                    cond,
                    is_cfg_gated: mac_cfg,
                    snippet: "assert!(...)".to_string(),
                });
            }
        }
        Expr::Group(g) => {
            let next_cfg = in_cfg_scope || has_any_cfg_attr(&g.attrs);
            collect_assert_exprs_in_const_expr(rel, &g.expr, next_cfg, structs, usize_consts, out);
        }
        Expr::Paren(p) => {
            let next_cfg = in_cfg_scope || has_any_cfg_attr(&p.attrs);
            collect_assert_exprs_in_const_expr(rel, &p.expr, next_cfg, structs, usize_consts, out);
        }
        _ => {}
    }
}

fn expr_mentions_layout_metric(expr: &Expr, usize_consts: &BTreeMap<String, usize>) -> bool {
    let mut tmp = SyncLayoutLocks::default();
    extract_layout_predicates(expr, usize_consts, &mut tmp);
    if !tmp.sizes.is_empty() || !tmp.aligns.is_empty() || !tmp.offsets.is_empty() {
        return true;
    }
    expr_mentions_layout_metric_syntactic(expr)
}

fn expr_mentions_layout_metric_syntactic(expr: &Expr) -> bool {
    match unwrap_groups(expr) {
        Expr::Binary(b) => {
            expr_mentions_layout_metric_syntactic(&b.left)
                || expr_mentions_layout_metric_syntactic(&b.right)
        }
        other => {
            match_metric_call(other, "size_of").is_some()
                || match_metric_call(other, "align_of").is_some()
                || match_offset_of_macro(other).is_some()
        }
    }
}

fn extract_layout_predicates(
    expr: &Expr,
    usize_consts: &BTreeMap<String, usize>,
    locks: &mut SyncLayoutLocks,
) {
    match expr {
        Expr::Paren(p) => extract_layout_predicates(&p.expr, usize_consts, locks),
        Expr::Group(g) => extract_layout_predicates(&g.expr, usize_consts, locks),
        Expr::Binary(b) if matches!(b.op, BinOp::And(_)) => {
            extract_layout_predicates(&b.left, usize_consts, locks);
            extract_layout_predicates(&b.right, usize_consts, locks);
        }
        Expr::Binary(b) if matches!(b.op, BinOp::Eq(_)) => {
            record_eq_predicate(&b.left, &b.right, usize_consts, locks);
            record_eq_predicate(&b.right, &b.left, usize_consts, locks);
        }
        _ => {}
    }
}

fn record_eq_predicate(
    lhs: &Expr,
    rhs: &Expr,
    usize_consts: &BTreeMap<String, usize>,
    locks: &mut SyncLayoutLocks,
) {
    let Some(val) = eval_usize_expr(rhs, usize_consts) else {
        return;
    };
    if let Some(ty) = match_metric_call(lhs, "size_of") {
        locks.sizes.entry(ty).or_default().insert(val);
    } else if let Some(ty) = match_metric_call(lhs, "align_of") {
        locks.aligns.entry(ty).or_default().insert(val);
    } else if let Some((ty, field)) = match_offset_of_macro(lhs) {
        locks.offsets.entry((ty, field)).or_default().insert(val);
    }
}

fn match_metric_call(expr: &Expr, metric: &str) -> Option<String> {
    let Expr::Call(call) = unwrap_groups(expr) else {
        return None;
    };
    if !call.args.is_empty() {
        return None;
    }
    let Expr::Path(ep) = unwrap_groups(&call.func) else {
        return None;
    };
    let seg = ep.path.segments.last()?;
    if seg.ident != metric {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    if args.args.len() != 1 {
        return None;
    }
    let syn::GenericArgument::Type(ty) = args.args.first()? else {
        return None;
    };
    last_type_ident(ty)
}

fn match_offset_of_macro(expr: &Expr) -> Option<(String, String)> {
    let Expr::Macro(m) = unwrap_groups(expr) else {
        return None;
    };
    if !m
        .mac
        .path
        .segments
        .last()
        .is_some_and(|s| s.ident == "offset_of")
    {
        return None;
    }
    struct OffsetArgs {
        ty: Type,
        field: syn::Ident,
    }
    impl syn::parse::Parse for OffsetArgs {
        fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
            let ty: Type = input.parse()?;
            let _: Token![,] = input.parse()?;
            let field: syn::Ident = input.parse()?;
            let _ = input.parse::<Option<Token![,]>>()?;
            if !input.is_empty() {
                return Err(input.error("unexpected extra tokens in offset_of!"));
            }
            Ok(Self { ty, field })
        }
    }
    let parsed: OffsetArgs = syn::parse2(m.mac.tokens.clone()).ok()?;
    let ty_name = last_type_ident(&parsed.ty)?;
    Some((ty_name, parsed.field.to_string()))
}

fn eval_usize_expr(expr: &Expr, usize_consts: &BTreeMap<String, usize>) -> Option<usize> {
    match unwrap_groups(expr) {
        Expr::Lit(l) => match &l.lit {
            Lit::Int(int) => int.base10_parse::<usize>().ok(),
            _ => None,
        },
        Expr::Path(ep) => {
            let ident = ep.path.segments.last()?.ident.to_string();
            usize_consts.get(&ident).copied()
        }
        _ => None,
    }
}

fn unwrap_groups(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            Expr::Group(g) => expr = &g.expr,
            _ => return expr,
        }
    }
}
