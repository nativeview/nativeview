//! Shared AST helpers for `new URL(..., import.meta.url)` matching and runtime-reference
//! validation inside flattened dependency snippets.

use std::path::Path;

use oxc::ast::ast::{Argument, Expression, ImportExpression, NewExpression, Program};
use oxc::ast_visit::{Visit, walk};

use super::graph::is_relative_specifier;

/// Returns `true` for `URL` or `<globalThis|window|self>.URL`.
pub(crate) fn is_url_ctor(callee: &Expression<'_>) -> bool {
    match callee {
        Expression::Identifier(id) => id.name.as_str() == "URL",
        Expression::StaticMemberExpression(member) if member.property.name.as_str() == "URL" => {
            matches!(
                &member.object,
                Expression::Identifier(obj)
                    if matches!(obj.name.as_str(), "globalThis" | "window" | "self")
            )
        }
        _ => false,
    }
}

/// Returns `true` when `arg` is `import.meta.url`.
pub(crate) fn is_import_meta_url(arg: &Argument<'_>) -> bool {
    let Argument::StaticMemberExpression(member) = arg else {
        return false;
    };
    if member.property.name.as_str() != "url" {
        return false;
    }
    matches!(&member.object, Expression::ImportMeta(_))
}

/// Validates that a flattened non-entry snippet does not contain relative dynamic `import('./...')`
/// or non-WASM relative `new URL('./...', import.meta.url)` expressions that would silently 404
/// once the `snippets/` directory is removed.
pub(crate) fn validate_snippet_runtime_refs(
    program: &Program<'_>,
    module_path: &Path,
    wasm_from_filename: Option<&str>,
) -> Result<(), String> {
    let mut visitor = SnippetRefValidator {
        module_path,
        wasm_from_filename,
        error: None,
    };
    visitor.visit_program(program);
    match visitor.error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

struct SnippetRefValidator<'a> {
    module_path: &'a Path,
    wasm_from_filename: Option<&'a str>,
    error: Option<String>,
}

impl<'a> Visit<'a> for SnippetRefValidator<'_> {
    fn visit_import_expression(&mut self, expr: &ImportExpression<'a>) {
        if self.error.is_some() {
            return;
        }
        if let Expression::StringLiteral(lit) = &expr.source
            && let Some(spec) = lit.value.as_str()
            && is_relative_specifier(spec)
        {
            self.error = Some(format!(
                "flattened snippet {} contains relative dynamic import('{spec}'), which cannot resolve after snippet flattening",
                self.module_path.display()
            ));
            return;
        }
        walk::walk_import_expression(self, expr);
    }

    fn visit_new_expression(&mut self, expr: &NewExpression<'a>) {
        if self.error.is_some() {
            return;
        }
        if is_url_ctor(&expr.callee)
            && expr.arguments.len() == 2
            && is_import_meta_url(&expr.arguments[1])
            && let Argument::StringLiteral(lit) = &expr.arguments[0]
            && let Some(raw) = lit.value.as_str()
            && is_relative_url_asset(raw)
        {
            let stripped = raw.strip_prefix("./").unwrap_or(raw);
            let is_rewritten_wasm = self
                .wasm_from_filename
                .is_some_and(|wasm_name| stripped == wasm_name);
            if !is_rewritten_wasm {
                self.error = Some(format!(
                    "flattened snippet {} contains non-WASM relative `new URL('{raw}', import.meta.url)`, which cannot resolve after snippet flattening",
                    self.module_path.display()
                ));
                return;
            }
        }
        walk::walk_new_expression(self, expr);
    }
}

fn is_relative_url_asset(raw: &str) -> bool {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.starts_with('#')
        || raw.starts_with('?')
    {
        return false;
    }
    if is_relative_specifier(raw) {
        return true;
    }
    !has_url_scheme(raw)
}

fn has_url_scheme(s: &str) -> bool {
    let Some(colon) = s.find(':') else {
        return false;
    };
    let scheme = &s[..colon];
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}
