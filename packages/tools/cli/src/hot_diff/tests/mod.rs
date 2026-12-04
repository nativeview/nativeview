//! `hot_diff` tests: shared helpers plus one module per concern.

mod eval_tests;
mod lexer_tests;
mod lowering_tests;

use super::eval::{EvalError, TypedAttrValue, evaluate};
use super::lexer::{Lex, tokenize};

/// Evaluates a standalone value snippet.
fn eval_src(src: &str) -> Result<TypedAttrValue, EvalError> {
    let tokens = tokenize(src).unwrap_or_else(|e| panic!("lex {src:?}: {}", e.as_str()));
    let lex = Lex::new(src, &tokens);
    evaluate(lex, 0, lex.len())
}
