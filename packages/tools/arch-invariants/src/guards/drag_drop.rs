//! Mechanical `syn` AST guard enforcing `[INV:drag-drop-zero-idle-listeners]`:
//!
//! `packages/backends/web` MUST attach delegated HTML5 drag-and-drop listeners (`dragstart`,
//! `drag`, `dragend`, `dragenter`, `dragover`, `dragleave`, `drop`) lazily inside
//! `RootEventDelegator::sync_listeners` gated by `want_drag_source_listeners` /
//! `want_drop_target_listeners`, and MUST NEVER unconditionally attach drag listeners in
//! `RootEventDelegator::attach` on pages with zero draggable or drop-target nodes.

use syn::visit::Visit;

use crate::{line_at, RepoIndex, Violation};

const EVENTS_DOM_PATH: &str = "packages/backends/web/src/events/dom.rs";
const EVENTS_HOOKS_PATH: &str = "packages/backends/web/src/events/hooks.rs";

const DRAG_EVENT_NAMES: &[&str] = &[
    "dragstart",
    "drag",
    "dragend",
    "dragenter",
    "dragover",
    "dragleave",
    "drop",
];

fn fn_contains_ident(block: &syn::Block, needle: &str) -> bool {
    struct IdentFinder<'a> {
        needle: &'a str,
        found: bool,
    }
    impl<'ast> Visit<'ast> for IdentFinder<'_> {
        fn visit_ident(&mut self, i: &'ast syn::Ident) {
            if i == self.needle {
                self.found = true;
            }
        }
    }
    let mut f = IdentFinder { needle, found: false };
    f.visit_block(block);
    f.found
}

fn find_drag_string_literals(block: &syn::Block) -> Vec<(String, usize)> {
    struct LitFinder {
        hits: Vec<(String, usize)>,
    }
    impl<'ast> Visit<'ast> for LitFinder {
        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            let v = lit.value();
            if DRAG_EVENT_NAMES.contains(&v.as_str()) {
                self.hits.push((v, lit.span().start().line));
            }
        }
    }
    let mut f = LitFinder { hits: Vec::new() };
    f.visit_block(block);
    f.hits
}

const FORBIDDEN_ATTACH_IDENTS: &[&str] = &[
    "attach_drag_source",
    "attach_drag_sources",
    "attach_drop_targets",
    "attach_drag_move",
    "attach_dragstart",
    "attach_dragend",
    "attach_dragenter",
    "attach_dragover",
    "attach_dragleave",
    "attach_drop",
];

fn find_forbidden_drag_dom_calls(block: &syn::Block) -> Vec<(String, usize)> {
    struct DragDomCallFinder {
        hits: Vec<(String, usize)>,
    }
    impl<'ast> Visit<'ast> for DragDomCallFinder {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(ep) = &*call.func {
                let segs: Vec<String> = ep.path.segments.iter().map(|s| s.ident.to_string()).collect();
                let is_drag_dom = segs.iter().any(|s| s == "drag_dom" || s == "drag_dom_targets");
                let is_state_new = segs.len() >= 2
                    && segs[segs.len() - 2] == "DragDomState"
                    && segs[segs.len() - 1] == "new";
                if is_drag_dom && !is_state_new {
                    let ln = ep
                        .path
                        .segments
                        .last()
                        .map_or(1, |s| s.ident.span().start().line);
                    self.hits.push((segs.join("::"), ln));
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let mut f = DragDomCallFinder { hits: Vec::new() };
    f.visit_block(block);
    f.hits
}

pub fn scan_drag_drop_lazy_listeners(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    let mut saw_attach = false;
    let mut saw_sync_listeners = false;

    for item in &ast.items {
        let syn::Item::Impl(imp) = item else {
            continue;
        };
        let ty_name = match &*imp.self_ty {
            syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        if ty_name != "RootEventDelegator" {
            continue;
        }
        for member in &imp.items {
            let syn::ImplItem::Fn(method) = member else {
                continue;
            };
            let name = method.sig.ident.to_string();
            if name == "attach" {
                saw_attach = true;
                for (ev, ln) in find_drag_string_literals(&method.block) {
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        format!(
                            "RootEventDelegator::attach unconditionally registers drag listener `{ev}` ([INV:drag-drop-zero-idle-listeners]); attach lazily inside sync_listeners"
                        ),
                    ));
                }
                for &forbidden in FORBIDDEN_ATTACH_IDENTS {
                    if fn_contains_ident(&method.block, forbidden) {
                        let ln = method.sig.ident.span().start().line;
                        out.push(Violation::new(
                            rel,
                            ln,
                            line_at(raw, ln),
                            format!(
                                "RootEventDelegator::attach calls `{forbidden}` unconditionally ([INV:drag-drop-zero-idle-listeners])"
                            ),
                        ));
                    }
                }
                for (call_path, ln) in find_forbidden_drag_dom_calls(&method.block) {
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        format!(
                            "RootEventDelegator::attach calls `{call_path}` unconditionally ([INV:drag-drop-zero-idle-listeners])"
                        ),
                    ));
                }
            } else if name == "sync_listeners" {
                saw_sync_listeners = true;
                if !fn_contains_ident(&method.block, "ensure_drag_events") {
                    for required in [
                        "want_drag_source_listeners",
                        "want_drop_target_listeners",
                        "want_drag_move_listener",
                    ] {
                        if !fn_contains_ident(&method.block, required) {
                            let ln = method.sig.ident.span().start().line;
                            out.push(Violation::new(
                                rel,
                                ln,
                                line_at(raw, ln),
                                format!(
                                    "RootEventDelegator::sync_listeners must gate drag listeners via `{required}` ([INV:drag-drop-zero-idle-listeners])"
                                ),
                            ));
                        }
                    }
                }
            }
        }
    }

    if !saw_attach {
        out.push(Violation::new(
            rel,
            1,
            "",
            "missing RootEventDelegator::attach ([INV:drag-drop-zero-idle-listeners])",
        ));
    }
    if !saw_sync_listeners {
        out.push(Violation::new(
            rel,
            1,
            "",
            "missing RootEventDelegator::sync_listeners ([INV:drag-drop-zero-idle-listeners])",
        ));
    }
}

fn scan_drag_events_hook(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    let mut saw_sync = false;
    for item in &ast.items {
        let syn::Item::Impl(imp) = item else { continue; };
        let is_drag_hook = imp
            .trait_
            .as_ref()
            .and_then(|(_, path, _)| path.segments.last())
            .is_some_and(|s| s.ident == "DragEventsHook");
        if !is_drag_hook {
            continue;
        }
        for member in &imp.items {
            let syn::ImplItem::Fn(method) = member else { continue; };
            if method.sig.ident == "sync" {
                saw_sync = true;
                for required in [
                    "want_drag_source_listeners",
                    "want_drop_target_listeners",
                    "want_drag_move_listener",
                ] {
                    if !fn_contains_ident(&method.block, required) {
                        let ln = method.sig.ident.span().start().line;
                        out.push(Violation::new(
                            rel,
                            ln,
                            line_at(raw, ln),
                            format!(
                                "DragEventsHook::sync must gate drag listeners via `{required}` ([INV:drag-drop-zero-idle-listeners])"
                            ),
                        ));
                    }
                }
            }
        }
    }
    if !saw_sync {
        out.push(Violation::new(
            rel,
            1,
            "",
            "missing DragEventsHook::sync in events/hooks.rs ([INV:drag-drop-zero-idle-listeners])",
        ));
    }
}

pub fn check_drag_drop_zero_idle_listeners(idx: &RepoIndex) -> Vec<Violation> {
    let Some(parsed) = idx.parse_rust(EVENTS_DOM_PATH) else {
        return vec![Violation::new(
            EVENTS_DOM_PATH,
            1,
            "",
            "missing or unparseable events/dom.rs ([INV:drag-drop-zero-idle-listeners])",
        )];
    };
    let mut violations = Vec::new();
    scan_drag_drop_lazy_listeners(EVENTS_DOM_PATH, &parsed.raw, &parsed.ast, &mut violations);
    if parsed.raw.contains("ensure_drag_events") {
        if let Some(hooks) = idx.parse_rust(EVENTS_HOOKS_PATH) {
            scan_drag_events_hook(EVENTS_HOOKS_PATH, &hooks.raw, &hooks.ast, &mut violations);
        } else {
            violations.push(Violation::new(
                EVENTS_HOOKS_PATH,
                1,
                "",
                "missing or unparseable events/hooks.rs ([INV:drag-drop-zero-idle-listeners])",
            ));
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unconditional_drag_listener_in_attach_and_missing_sync_gates() {
        let bad_src = r#"
            impl RootEventDelegator {
                pub fn attach() {
                    on("dragover", |_| {});
                    attach_drag_source();
                    attach_dragstart();
                    attach_drop_targets();
                    crate::drag_dom::custom_install();
                }
                pub fn sync_listeners() {}
            }
        "#;
        let ast = syn::parse_file(bad_src).expect("parse synthetic");
        let mut out = Vec::new();
        scan_drag_drop_lazy_listeners(EVENTS_DOM_PATH, bad_src, &ast, &mut out);
        assert!(out.iter().any(|v| v.reason.contains("dragover")), "{out:?}");
        assert!(out.iter().any(|v| v.reason.contains("attach_drag_source")), "{out:?}");
        assert!(out.iter().any(|v| v.reason.contains("attach_dragstart")), "{out:?}");
        assert!(out.iter().any(|v| v.reason.contains("attach_drop_targets")), "{out:?}");
        assert!(out.iter().any(|v| v.reason.contains("drag_dom::custom_install")), "{out:?}");
        assert!(out.iter().any(|v| v.reason.contains("want_drag_source_listeners")), "{out:?}");
    }

    #[test]
    fn accepts_lazy_gated_sync_listeners() {
        let good_src = r#"
            impl RootEventDelegator {
                pub fn attach() {
                    let _ = crate::drag_dom::DragDomState::new();
                    on("click", |_| {});
                }
                pub fn sync_listeners() {
                    let _ = want_drag_source_listeners();
                    let _ = want_drag_move_listener();
                    let _ = want_drop_target_listeners();
                }
            }
        "#;
        let ast = syn::parse_file(good_src).expect("parse synthetic");
        let mut out = Vec::new();
        scan_drag_drop_lazy_listeners(EVENTS_DOM_PATH, good_src, &ast, &mut out);
        assert!(out.is_empty(), "expected 0 violations, got {out:?}");
    }
}
