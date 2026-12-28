//! Macro-body free-variable analysis for nested `view!`, `matches!`, `vec![x; n]`, format/log
//! named arguments (`format!("{label}", label = title)`), and conservative token-stream fallback.

use std::collections::BTreeSet;

use nativeview_view_syntax::{
    LexTables, StringAnalysis, Tok, analyze_string_literal, analyze_unescaped_template,
    is_rust_keyword, parse_view_body,
};
use syn::visit::Visit;
use syn::{Expr, Pat};

use super::{Analyzer, collect_syn_pat_idents};

impl Analyzer<'_> {
    pub(super) fn visit_macro_tokens(&mut self, mac: &syn::Macro) {
        let mac_name = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();

        // 1. Nested `view! { ... }` macro invocations inside props/expressions.
        if mac_name == "view" {
            let body = mac.tokens.to_string();
            if let Ok(block) = parse_view_body(&body) {
                self.visit_view_block(&block);
                return;
            }
            self.visit_raw_macro_text(&body);
            return;
        }

        // 2. `matches!(expr, pat [if guard])`
        if mac_name == "matches"
            && let Ok((expr, pat, guard)) = mac.parse_body_with(parse_matches_macro_body)
        {
            self.visit_expr(&expr);
            let mut bound = BTreeSet::new();
            collect_syn_pat_idents(&pat, &mut bound);
            self.push_scope(bound);
            if let Some(g) = guard {
                self.visit_expr(&g);
            }
            self.pop_scope();
            return;
        }

        // 3. Format/log/assert macros: handle named format args (`label = expr`) without
        //    misclassifying `label` as a free variable or mutable assignment!
        let is_format_like = matches!(
            mac_name.as_str(),
            "format"
                | "format_args"
                | "print"
                | "println"
                | "eprint"
                | "eprintln"
                | "write"
                | "writeln"
                | "panic"
                | "todo"
                | "unimplemented"
                | "assert"
                | "assert_eq"
                | "assert_ne"
                | "debug_assert"
                | "debug_assert_eq"
                | "debug_assert_ne"
                | "trace"
                | "debug"
                | "info"
                | "warn"
                | "error"
        );
        if let Ok(args) = mac
            .parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated)
        {
            if is_format_like {
                let mut named_args = BTreeSet::new();
                for arg in &args {
                    if let Expr::Assign(assign) = arg
                        && let Some(label) = single_path_ident(&assign.left)
                    {
                        named_args.insert(label);
                    }
                }
                let fmt_idx = match mac_name.as_str() {
                    "write" | "writeln" | "assert" | "debug_assert" => Some(1),
                    "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => Some(2),
                    "trace" | "debug" | "info" | "warn" | "error" => None,
                    _ => Some(0),
                };
                for (idx, arg) in args.iter().enumerate() {
                    if let Expr::Assign(assign) = arg
                        && single_path_ident(&assign.left).is_some()
                    {
                        // Named format/tracing argument: visit ONLY the RHS expression.
                        self.visit_expr(&assign.right);
                        continue;
                    }
                    let is_fmt_str = fmt_idx.is_none_or(|fi| fi == idx);
                    if is_fmt_str
                        && let Expr::Lit(el) = arg
                        && let syn::Lit::Str(s) = &el.lit
                        && let Ok(analysis) = analyze_unescaped_template(&s.value())
                    {
                        self.push_scope(named_args.clone());
                        self.visit_interp(&analysis);
                        self.pop_scope();
                        continue;
                    }
                    self.visit_expr(arg);
                }
            } else {
                for arg in &args {
                    self.visit_expr(arg);
                }
            }
            return;
        }

        // 4. `vec![elem; count]` repeat syntax.
        if let Ok((elem, count)) = mac.parse_body_with(parse_repeat_macro_body) {
            self.visit_expr(&elem);
            self.visit_expr(&count);
            return;
        }

        // 5. Single expression or conservative token scan so captures in custom macros
        //    (e.g. `tracing::info!(%item, "...")`) are never silently missed.
        if let Ok(expr) = mac.parse_body::<Expr>() {
            self.visit_expr(&expr);
        } else {
            let body = mac.tokens.to_string();
            self.visit_raw_macro_text(&body);
        }
    }

    fn visit_raw_macro_text(&mut self, body: &str) {
        let Ok(tables) = LexTables::tokenize(body) else {
            return;
        };
        let lex = tables.lex(body);
        for i in 0..lex.len() {
            if lex.is_string_lit(i) {
                let is_raw = lex.kind(i) == Tok::RawStr;
                if let Ok(analysis @ StringAnalysis::Dynamic(_)) =
                    analyze_string_literal(lex.text(i), is_raw)
                {
                    self.visit_interp(&analysis);
                }
                continue;
            }
            let Some(name) = lex.ident(i) else {
                continue;
            };
            if is_rust_keyword(name) {
                continue;
            }
            let after_dot = i > 0 && lex.is_punct(i - 1, b'.');
            let after_colon_colon =
                i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':');
            let before_bang = i + 1 < lex.len() && lex.is_punct(i + 1, b'!');
            let before_single_colon_or_eq = i + 1 < lex.len()
                && ((lex.is_punct(i + 1, b':')
                    && !(i + 2 < lex.len() && lex.is_punct(i + 2, b':')))
                    || (lex.is_punct(i + 1, b'=')
                        && !(i + 2 < lex.len() && lex.is_punct(i + 2, b'='))));
            if !after_dot && !after_colon_colon && !before_bang && !before_single_colon_or_eq {
                self.record_ident(name, false);
            }
        }
    }
}

fn single_path_ident(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(ep)
            if ep.qself.is_none()
                && ep.path.leading_colon.is_none()
                && ep.path.segments.len() == 1
                && ep.path.segments[0].arguments.is_none() =>
        {
            Some(ep.path.segments[0].ident.to_string())
        }
        _ => None,
    }
}

fn parse_matches_macro_body(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<(Expr, Pat, Option<Expr>)> {
    let expr: Expr = input.parse()?;
    let _: syn::Token![,] = input.parse()?;
    let pat = Pat::parse_multi_with_leading_vert(input)?;
    let guard = if input.peek(syn::Token![if]) {
        let _: syn::Token![if] = input.parse()?;
        Some(input.parse::<Expr>()?)
    } else {
        None
    };
    let _ = input.parse::<Option<syn::Token![,]>>()?;
    if !input.is_empty() {
        return Err(input.error("unexpected trailing tokens in matches!"));
    }
    Ok((expr, pat, guard))
}

fn parse_repeat_macro_body(input: syn::parse::ParseStream<'_>) -> syn::Result<(Expr, Expr)> {
    let elem: Expr = input.parse()?;
    let _: syn::Token![;] = input.parse()?;
    let count: Expr = input.parse()?;
    if !input.is_empty() {
        return Err(input.error("unexpected trailing tokens in repeat macro"));
    }
    Ok((elem, count))
}
