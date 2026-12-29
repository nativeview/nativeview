//! Printing expressions: precedence driven parenthesization, calls, arguments and parameters.

use super::*;

impl Printer {
    /// Writes an expression, parenthesizing it when it binds looser than `min_prec`.
    pub(super) fn expr(&mut self, expr: &Expr, min_prec: u8) {
        let parens = self.prec_of(expr) < min_prec;
        if parens {
            self.out.push('(');
        }
        self.expr_bare(expr);
        if parens {
            self.out.push(')');
        }
    }

    pub(super) fn expr_bare(&mut self, expr: &Expr) {
        match expr {
            Expr::Num(n) => {
                if self.compact() {
                    write_number_compact(&mut self.out, *n);
                } else {
                    write_number(&mut self.out, *n);
                }
            }
            Expr::BigInt(digits) => {
                if self.compact() {
                    write_bigint_compact(&mut self.out, digits);
                } else {
                    self.out.push_str(digits);
                    self.out.push('n');
                }
            }
            Expr::Str(s) => write_js_string(&mut self.out, s),
            // `!0`/`!1` are the shortest spellings of the booleans, and `void 0` of `undefined`,
            // which is also how this backend spells unit and every zero sized type.
            Expr::Bool(b) => self.out.push_str(match (self.compact(), b) {
                (false, true) => "true",
                (false, false) => "false",
                (true, true) => "!0",
                (true, false) => "!1",
            }),
            Expr::Undefined => {
                self.out.push_str(if self.compact() { "void 0" } else { "undefined" })
            }
            Expr::Null => self.out.push_str("null"),
            Expr::Ident(name) => self.out.push_str(name),
            Expr::Member(obj, name) => {
                self.object_of_access(obj);
                if is_plain_ident(name) {
                    self.out.push('.');
                    self.out.push_str(name);
                } else {
                    self.out.push('[');
                    write_js_string(&mut self.out, name);
                    self.out.push(']');
                }
            }
            Expr::Index(obj, index) => {
                self.object_of_access(obj);
                self.out.push('[');
                self.expr(index, 0);
                self.out.push(']');
            }
            Expr::Call(callee, args) => {
                self.object_of_access(callee);
                self.args(args);
            }
            Expr::New(callee, args) => {
                self.spaced("new");
                let start = self.out.len();
                if callee.head_is_call() {
                    self.out.push('(');
                    self.expr_bare(callee);
                    self.out.push(')');
                } else {
                    self.object_of_access(callee);
                }
                self.glue(start);
                self.args(args);
            }
            Expr::Unary(op, operand) => {
                let symbol = op.symbol();
                if self.compact() {
                    self.out.push_str(symbol.trim_end());
                } else {
                    self.out.push_str(symbol);
                }
                let start = self.out.len();
                self.expr(operand, PREC_UNARY);
                // `- -x` and `+ +x` need the space, otherwise they read as `--` and `++`; so does
                // `typeof x`, once the word operator has lost its trailing space.
                self.glue(start);
            }
            Expr::Binary(op, lhs, rhs) => {
                let prec = op.prec();
                // JS forbids mixing `??` directly with `&&` or `||` without parentheses.
                let lhs_min = if *op == BinOp::Nullish
                    && matches!(&**lhs, Expr::Binary(BinOp::And | BinOp::Or, _, _))
                {
                    PREC_BIT_OR
                } else {
                    prec
                };
                let rhs_min = if *op == BinOp::Nullish
                    && matches!(&**rhs, Expr::Binary(BinOp::And | BinOp::Or, _, _))
                {
                    PREC_BIT_OR
                } else {
                    prec + 1
                };
                self.expr(lhs, lhs_min);
                self.spaced_around(op.symbol());
                let start = self.out.len();
                self.expr(rhs, rhs_min);
                self.glue(start);
            }
            Expr::Assign(target, value) => {
                self.expr(target, PREC_CALL);
                self.spaced_around("=");
                self.expr(value, PREC_ASSIGN);
            }
            Expr::Cond(test, consequent, alternate) => {
                self.expr(test, PREC_COND + 1);
                self.spaced_around("?");
                self.expr(consequent, PREC_ASSIGN);
                self.spaced_around(":");
                self.expr(alternate, PREC_ASSIGN);
            }
            Expr::Object(entries) => {
                if entries.is_empty() {
                    self.out.push_str("{}");
                    return;
                }
                self.out.push('{');
                if !self.compact() {
                    self.out.push(' ');
                }
                for (i, (key, value)) in entries.iter().enumerate() {
                    if i > 0 {
                        self.separator();
                    }
                    if is_plain_ident(key) {
                        self.out.push_str(key);
                    } else {
                        write_js_string(&mut self.out, key);
                    }
                    self.spaced(":");
                    self.expr(value, PREC_ASSIGN);
                }
                if !self.compact() {
                    self.out.push(' ');
                }
                self.out.push('}');
            }
            Expr::Array(items) => {
                if self.compact()
                    && let Some(fill_expr) = compact_array_fill(items)
                {
                    self.out.push_str(&fill_expr);
                    return;
                }
                self.out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.separator();
                    }
                    self.expr(item, PREC_ASSIGN);
                }
                self.out.push(']');
            }
            Expr::Arrow(params, body) => {
                // `a => ..` rather than `(a) => ..`. Only for exactly one parameter, which is the
                // only shape the grammar allows bare — and the only shape this AST can build,
                // having no destructuring and no defaults.
                match (self.compact(), params.as_slice()) {
                    (true, [only]) if !only.starts_with("...") => self.out.push_str(only),
                    _ => self.params(params),
                }
                match body {
                    // An object literal body would read as a block, so it needs parens.
                    ArrowBody::Expr(value) if matches!(**value, Expr::Object(_)) => {
                        self.spaced_around("=>");
                        self.out.push('(');
                        self.expr_bare(value);
                        self.out.push(')');
                    }
                    ArrowBody::Expr(value) => {
                        self.spaced_around("=>");
                        self.expr(value, PREC_ASSIGN);
                    }
                }
            }
            Expr::Seq(items) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.separator();
                    }
                    self.expr(item, PREC_ASSIGN);
                }
            }
        }
    }

    /// Writes the object of a member access, an index or a call. A number literal always gets
    /// parentheses so that `1 .toString()` never comes out as `1.toString()`.
    pub(super) fn object_of_access(&mut self, obj: &Expr) {
        if matches!(obj, Expr::Num(_) | Expr::BigInt(_)) {
            self.out.push('(');
            self.expr_bare(obj);
            self.out.push(')');
        } else {
            self.expr(obj, PREC_CALL);
        }
    }

    /// The `, ` between list elements, without the space in compact output.
    pub(super) fn separator(&mut self) {
        self.spaced(",");
    }

    pub(super) fn args(&mut self, args: &[Expr]) {
        self.out.push('(');
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                self.separator();
            }
            self.expr(arg, PREC_ASSIGN);
        }
        self.out.push(')');
    }

    pub(super) fn params(&mut self, params: &[String]) {
        self.out.push('(');
        for (i, param) in params.iter().enumerate() {
            if i > 0 {
                self.separator();
            }
            self.out.push_str(param);
        }
        self.out.push(')');
    }
}

/// Formats a repeated immutable-primitive array literal as `Array(N).fill(...)` when strictly
/// shorter than `[v,v,...]`. Never runs on objects/arrays/expressions to preserve aliasing.
pub(super) fn compact_array_fill(items: &[Expr]) -> Option<String> {
    if items.len() < 3 {
        return None;
    }
    let first = &items[0];
    let is_immutable_prim = match first {
        Expr::Undefined | Expr::Null | Expr::Bool(_) | Expr::BigInt(_) => true,
        Expr::Num(n) => !n.is_nan(),
        _ => false,
    };
    if !is_immutable_prim {
        return None;
    }
    let all_equal = items[1..].iter().all(|item| match (first, item) {
        (Expr::Num(a), Expr::Num(b)) => a.to_bits() == b.to_bits(),
        _ => item == first,
    });
    if !all_equal {
        return None;
    }
    let elem = expr_to_string_styled(first, Style::Compact);
    let inline_len = 1 + items.len() * (elem.len() + 1);
    let candidate = if matches!(first, Expr::Undefined) {
        format!("Array({}).fill()", items.len())
    } else {
        format!("Array({}).fill({elem})", items.len())
    };
    (candidate.len() < inline_len).then_some(candidate)
}
