//! Mechanical `syn` AST guard enforcing `[INV:dynamic-type-no-fixed-text-height]`:
//! Text-bearing `nativeview-ui` components under `packages/framework/ui/src/components/` MUST NOT use
//! fixed pixel `.height_px(...)`, `.height(Dimension::Points(...))`, `.max_height_px(...)`, or
//! `.max_height(Dimension::Points(...))` constraints that clip 150%–300% Dynamic Type.
//!
//! Permitted:
//! - a literal height of at most [`RULE_MAX_PX`] (hairlines, handle bars): too thin to hold text
//! - `primitives/icon.rs::Icon`: square vector icon sized via `dim = size.resolved_px(&theme)` (`theme.scaled_control_px`)
//! - `forms.rs::Switch`: `track_style` (`track_h`) & `thumb_style` (`thumb_dim`) scaled geometry only
//! - `sheet/mod.rs::Sheet`: `sheet_style` (`sheet_h`) detent only
//! - Anchored overlay viewport clamping (`overlays/helpers.rs::apply_anchored_viewport_bounds`):
//!   the single shared helper applying viewport-computed `.max_height_px(mh)` to anchored overlays
//! - [`GEOMETRY`]: audited functions whose heights are geometry (divider thickness, hardware pane
//!   sizes, document or canvas coordinates), never a text box

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, RepoIndex, Violation};

const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";

/// A literal height at most this thin is a rule or handle bar, never a text box.
const RULE_MAX_PX: f64 = 4.0;

/// `(file, function or "" for the whole file, why)`: audited geometry, never a text box.
pub const GEOMETRY: &[(&str, &str, &str)] = &[
    ("packages/framework/ui/src/components/layout/split_pane.rs", "", "viewport and divider geometry"),
    ("packages/framework/ui/src/components/layout/dock/mod.rs", "place", "where the dock places its parts"),
    ("packages/framework/ui/src/components/layout/dock/group.rs", "square", "the picture of a button, as large as the scaled text"),
    ("packages/framework/ui/src/components/layout/foldable.rs", "TwoPaneFoldable", "pane and hinge sizes reported by the device posture"),
    ("packages/framework/ui/src/components/document/preview.rs", "render_sheet", "page and shape boxes in document coordinates"),
    ("packages/framework/ui/src/components/canvas_viewport/mod.rs", "InfiniteCanvas", "viewport size and item bounds in canvas coordinates"),
    ("packages/framework/ui/src/components/craft/blur_morph.rs", "apply_edge_box", "decorative edge blur strip geometry"),
    ("packages/framework/ui/src/components/craft/blur_morph.rs", "ButtonToInputMorph", "transient morph interpolation frame"),
    ("packages/framework/ui/src/components/craft/error_message.rs", "ErrorMessage", "transient reveal collapse from measured intrinsic height"),
    ("packages/framework/ui/src/components/craft/pull_to_refresh.rs", "PullToRefresh", "pull-distance indicator reveal geometry"),
    ("packages/framework/ui/src/components/inputs/auto_resize.rs", "AutoResizeTextarea", "max_rows cap derived from scaled theme line height"),
    ("packages/framework/ui/src/components/layout/disclosure.rs", "Disclosure", "transient ClipUncover animation from measured intrinsic height"),
    ("packages/framework/ui/src/components/overlays/sheet/parts.rs", "resolve_sheet_root_style", "sheet detent and viewport extent geometry"),
    ("packages/framework/ui/src/components/overlays/sheet/dock/morph.rs", "apply_morph_style", "transient sheet-to-dock morph frame"),
    ("packages/framework/ui/src/components/collection/cell/options.rs", "list", "viewport of a virtual list, as high as its scaled rows"),
    ("packages/framework/ui/src/components/collection/cell/several.rs", "line", "one line of wrapped chips, as high as the scaled text"),
    ("packages/framework/ui/src/components/collection/list/mod.rs", "view", "viewport of a virtual list, as high as its scaled rows"),
    ("packages/framework/ui/src/components/collection/list/mod.rs", "place_in_page", "an empty box where a row is, for the page around it to scroll to"),
    ("packages/framework/ui/src/components/collection/list/card.rs", "card", "the surface behind a card, as high as the measured row"),
    ("packages/framework/ui/src/components/collection/list/card.rs", "mark", "the line where a card is dropped, as high as the measured row"),
    ("packages/framework/ui/src/components/craft/media_header.rs", "MediaHeader", "the square of the artwork, scaled with the text"),
    ("packages/framework/ui/src/components/layout/sliding_panes/spine.rs", "build_spine_view", "the dot that shows a status, beside the title"),
    ("packages/framework/ui/src/components/reading/anchored_margin/follow.rs", "viewport", "scroll viewport, as high as the measured surface"),
    ("packages/framework/ui/src/components/collection/picture.rs", "cover", "a picture, not higher than a part of the page"),
];

fn is_geometry(rel: &str, func: &str) -> bool {
    GEOMETRY.iter().any(|&(p, f, _)| p == rel && (f.is_empty() || f == func))
}

pub(crate) fn unwrap_expr(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        match expr {
            syn::Expr::Paren(p) => expr = &p.expr,
            syn::Expr::Group(g) => expr = &g.expr,
            _ => return expr,
        }
    }
}

pub(crate) fn literal_f64(expr: &syn::Expr) -> Option<f64> {
    match unwrap_expr(expr) {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(f),
            ..
        }) => f.base10_parse::<f64>().ok(),
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i.base10_parse::<i64>().ok().map(|v| v as f64),
        _ => None,
    }
}

fn single_ident(expr: &syn::Expr) -> Option<String> {
    match unwrap_expr(expr) {
        syn::Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
            Some(p.path.segments[0].ident.to_string())
        }
        _ => None,
    }
}

fn is_dimension_points_call(expr: &syn::Expr) -> bool {
    match unwrap_expr(expr) {
        syn::Expr::Call(call) => match unwrap_expr(&call.func) {
            syn::Expr::Path(p) => p
                .path
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "Points"),
            _ => false,
        },
        _ => false,
    }
}

fn pat_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(pi) => Some(pi.ident.to_string()),
        syn::Pat::Type(pt) => pat_ident(&pt.pat),
        _ => None,
    }
}

pub fn scan_dynamic_type_fixed_height(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    out: &mut Vec<Violation>,
) {
    if is_cfg_test_attr(&ast.attrs) || is_geometry(rel, "") {
        return;
    }

    struct HeightCallVisitor<'a> {
        rel: &'a str,
        raw: &'a str,
        current_fn: Option<String>,
        current_binding: Option<String>,
        out: &'a mut Vec<Violation>,
    }

    impl HeightCallVisitor<'_> {
        fn is_allowed_height_call(&self, method: &str, arg: Option<&syn::Expr>) -> bool {
            let fn_name = self.current_fn.as_deref().unwrap_or("");
            let binding = self.current_binding.as_deref().unwrap_or("");
            if is_geometry(self.rel, fn_name) {
                return true;
            }
            if method == "height_px" {
                if arg.and_then(literal_f64).is_some_and(|v| (0.0..=RULE_MAX_PX).contains(&v)) {
                    return true;
                }
                if self.rel == "packages/framework/ui/src/components/primitives/icon.rs"
                    && fn_name == "Icon"
                {
                    return arg.and_then(single_ident).as_deref() == Some("dim");
                }
                if self.rel == "packages/framework/ui/src/components/inputs/forms.rs"
                    && fn_name == "Switch"
                {
                    return matches!(
                        (binding, arg.and_then(single_ident).as_deref()),
                        ("track_style", Some("track_h")) | ("thumb_style", Some("thumb_dim"))
                    );
                }
                if self.rel == "packages/framework/ui/src/components/overlays/sheet/mod.rs"
                    && fn_name == "Sheet"
                {
                    return binding == "sheet_style"
                        && arg.and_then(single_ident).as_deref() == Some("sheet_h");
                }
            }
            if method == "max_height_px" && arg.and_then(single_ident).as_deref() == Some("mh") {
                return matches!(
                    (self.rel, fn_name, binding),
                    (
                        "packages/framework/ui/src/components/overlays/helpers.rs",
                        "apply_anchored_viewport_bounds",
                        "style"
                    )
                );
            }
            false
        }
    }

    impl HeightCallVisitor<'_> {
        /// Runs `walk` as the body of the function `name`.
        fn inside(&mut self, name: &syn::Ident, walk: impl FnOnce(&mut Self)) {
            let prev_fn = self.current_fn.replace(name.to_string());
            let prev_binding = self.current_binding.take();
            walk(self);
            self.current_fn = prev_fn;
            self.current_binding = prev_binding;
        }
    }

    impl<'ast> Visit<'ast> for HeightCallVisitor<'_> {
        fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
            if is_cfg_test_attr(&m.attrs) {
                return;
            }
            visit::visit_item_mod(self, m);
        }

        fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
            if is_cfg_test_attr(&f.attrs) {
                return;
            }
            self.inside(&f.sig.ident, |v| visit::visit_item_fn(v, f));
        }

        fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
            if is_cfg_test_attr(&f.attrs) {
                return;
            }
            self.inside(&f.sig.ident, |v| visit::visit_impl_item_fn(v, f));
        }

        fn visit_local(&mut self, local: &'ast syn::Local) {
            let prev = self.current_binding.clone();
            if let Some(name) = pat_ident(&local.pat) {
                self.current_binding = Some(name);
            }
            visit::visit_local(self, local);
            self.current_binding = prev;
        }

        fn visit_expr_assign(&mut self, assign: &'ast syn::ExprAssign) {
            let prev = self.current_binding.clone();
            if let Some(name) = single_ident(&assign.left) {
                self.current_binding = Some(name);
            }
            visit::visit_expr_assign(self, assign);
            self.current_binding = prev;
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let method = call.method.to_string();
            let arg = call.args.first();
            let is_fixed_height_call = match method.as_str() {
                "height_px" | "max_height_px" => true,
                "height" | "max_height" => arg.is_some_and(is_dimension_points_call),
                _ => false,
            };
            if is_fixed_height_call && !self.is_allowed_height_call(&method, arg) {
                let ln = call.method.span().start().line;
                let fn_name = self.current_fn.as_deref().unwrap_or("");
                let reason = format!(
                    "Fixed `.{method}(...)` in `{fn_name}` clips 150%–300% Dynamic Type ([INV:dynamic-type-no-fixed-text-height]); use `.min_height_px(theme.scaled_control_px(...))` or viewport-relative `%` with scroll instead"
                );
                self.out.push(Violation::at(self.rel, self.raw, ln, reason));
            }
            visit::visit_expr_method_call(self, call);
        }
    }

    let mut visitor = HeightCallVisitor {
        rel,
        raw,
        current_fn: None,
        current_binding: None,
        out,
    };
    visitor.visit_file(ast);
}

pub fn check_dynamic_type_no_fixed_text_height(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let files = idx.rs_files_under(UI_COMPONENTS_DIR);
    assert!(
        !files.is_empty(),
        "expected production component sources under {UI_COMPONENTS_DIR}"
    );
    for rel in files {
        if idx.is_test_tooling(&rel) {
            continue;
        }
        if let Some(parsed) = idx.parse_rust(&rel) {
            scan_dynamic_type_fixed_height(&rel, &parsed.raw, &parsed.ast, &mut violations);
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_fixed_height_points_max_height_switch_and_bottom_sheet_loopholes() {
        let bad_actions = r#"
            fn IconButton() {
                let s = TypedStyle::new().height_px(36.0);
                let s2 = TypedStyle::new().height(Dimension::Points(36.0));
                let s3 = TypedStyle::new().max_height_px(40.0);
                let s4 = TypedStyle::new().max_height(Dimension::Points(40.0));
                let ok_pct = TypedStyle::new().height(Dimension::Percent(100.0)).max_height(Dimension::Auto);
                let ok = TypedStyle::new().min_height_px(36.0);
            }
            #[cfg(test)]
            mod tests {
                fn helper() {
                    let _ = TypedStyle::new().height_px(24.0);
                }
            }
        "#;
        let ast = syn::parse_file(bad_actions).expect("parse synthetic actions");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/inputs/actions.rs",
            bad_actions,
            &ast,
            &mut out,
        );
        assert_eq!(out.len(), 4, "expected 4 violations in IconButton, got {out:?}");

        let switch_src = r#"
            fn Switch() {
                const H: f32 = 24.0;
                let track_style = TypedStyle::new().height_px(track_h);
                let thumb_style = TypedStyle::new().height_px(thumb_dim);
                let bad_lit = TypedStyle::new().height_px(24.0);
                let lbl_style = TypedStyle::new().height_px(H);
                let bad_expr = TypedStyle::new().height_px(20.0 + 4.0);
            }
            fn Checkbox() {
                let bad_cb = TypedStyle::new().height_px(box_dim);
            }
        "#;
        let ast = syn::parse_file(switch_src).expect("parse synthetic forms");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/inputs/forms.rs",
            switch_src,
            &ast,
            &mut out,
        );
        assert_eq!(
            out.len(),
            4,
            "expected literal, const-binding, expr Switch + Checkbox violations, got {out:?}"
        );

        let sheet_src = r#"
            fn Sheet() {
                let sheet_style = TypedStyle::new().height_px(sheet_h);
                let handle_bar_style = TypedStyle::new().height_px(4.0);
                let title_style = TypedStyle::new().height_px(28.0);
                let detent_alias = TypedStyle::new().height_px(sheet_h);
            }
        "#;
        let ast = syn::parse_file(sheet_src).expect("parse synthetic sheet");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/overlays/sheet/mod.rs",
            sheet_src,
            &ast,
            &mut out,
        );
        assert_eq!(
            out.len(),
            2,
            "expected Sheet title_style + unbound detent violations, got {out:?}"
        );

        let overlay_src = r#"
            fn apply_anchored_viewport_bounds() {
                style = style.max_height_px(mh);
                style = style.max_height_px(240.0);
                let title_style = TypedStyle::new().max_height_px(mh);
            }
            fn Popover() {
                panel_style = panel_style.max_height_px(mh);
            }
        "#;
        let ast = syn::parse_file(overlay_src).expect("parse synthetic overlays");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/overlays/helpers.rs",
            overlay_src,
            &ast,
            &mut out,
        );
        assert_eq!(
            out.len(),
            3,
            "expected literal max_height_px + title_style + direct Popover violations, got {out:?}"
        );

        let sep_src = r#"
            fn Separator() {
                let ok = TypedStyle::new().height_px(1.0);
                let handle = TypedStyle::new().height_px(4.0);
                let bad = TypedStyle::new().height_px(12.0);
                let bad_thin_expr = TypedStyle::new().height_px(lh - 4.0);
            }
        "#;
        let ast = syn::parse_file(sep_src).expect("parse synthetic layout");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/layout/mod.rs",
            sep_src,
            &ast,
            &mut out,
        );
        assert_eq!(out.len(), 2, "expected 12px + non-literal Separator violations, got {out:?}");

        // Audited geometry is scoped to its function: the same file's text boxes still count.
        let dock_src = r#"
            fn place() { let sb = TypedStyle::new().height_px(ds); }
            fn render_tab_strip() { let tab = TypedStyle::new().height_px(28.0); }
        "#;
        let ast = syn::parse_file(dock_src).expect("parse synthetic dock");
        let mut out = Vec::new();
        scan_dynamic_type_fixed_height(
            "packages/framework/ui/src/components/layout/dock/mod.rs",
            dock_src,
            &ast,
            &mut out,
        );
        assert_eq!(out.len(), 1, "expected the tab strip violation only, got {out:?}");
    }
}
