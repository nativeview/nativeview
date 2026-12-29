//! The queue over hand-built statements: which copies it folds and what it moves past one.

use super::*;

struct NoScrut(Expr);

impl ScrutExpr for NoScrut {
    fn expr(&self) -> &Expr {
        &self.0
    }

    fn expr_mut(&mut self) -> &mut Expr {
        &mut self.0
    }
}

/// Runs the pass over one block in which every name of `temps` may be inlined.
fn run_block(temps: &[&str], stmts: Vec<Stmt>) -> String {
    let config = IrQueueConfig {
        immutable: HashSet::new(),
        inlinable: temps.iter().map(|name| (*name).to_owned()).collect(),
        dead: HashSet::new(),
        ret: "_0".to_owned(),
        ret_read: jsast::id("_0"),
        ret_boxed: false,
        unit_return: false,
        rewrite_return: true,
    };
    let Flow::Block(stmts) = run_ir::<NoScrut>(config, Flow::Block(stmts)) else {
        panic!("a block stays a block");
    };
    stmts.iter().map(jsast::stmt_to_string).collect()
}

fn set(name: &str, value: Expr) -> Stmt {
    jsast::assign_stmt(jsast::id(name), value)
}

fn copy(helper: &str, name: &str) -> Expr {
    jsast::rt_call(helper, vec![jsast::id(name)])
}

fn pair() -> Expr {
    jsast::array(vec![jsast::id("a"), jsast::id("b")])
}

#[test]
fn a_literal_moved_into_a_copy_replaces_it() {
    assert_eq!(
        run_block(&["t"], vec![set("t", pair()), set("x", copy("shallow_copy", "t"))]),
        "x = [a, b];\n"
    );
}

#[test]
fn a_literal_holding_names_keeps_its_deep_copy() {
    assert_eq!(
        run_block(&["t"], vec![set("t", pair()), set("x", copy("clone_val", "t"))]),
        "x = __rt.clone_val([a, b]);\n"
    );
}

#[test]
fn a_literal_read_twice_keeps_its_copy() {
    let stmts = vec![set("t", pair()), set("x", copy("shallow_copy", "t")), set("y", jsast::id("t"))];
    assert_eq!(run_block(&["t"], stmts), "t = [a, b];\nx = __rt.shallow_copy(t);\ny = t;\n");
}

#[test]
fn a_read_moves_past_a_copy() {
    for helper in ["shallow_copy", "clone_val"] {
        let stmts = vec![
            set("t", jsast::member(jsast::id("p"), "x")),
            set("c", copy(helper, "q")),
            set("x", jsast::array(vec![jsast::id("t"), jsast::id("c")])),
        ];
        assert_eq!(run_block(&["t", "c"], stmts), format!("x = [p.x, __rt.{helper}(q)];\n"));
    }
}

#[test]
fn a_copy_stays_ahead_of_a_write_to_its_source() {
    for helper in ["shallow_copy", "clone_val"] {
        let stmts = vec![
            set("c", copy(helper, "q")),
            jsast::assign_stmt(jsast::member(jsast::id("q"), "x"), jsast::num(1)),
            set("y", jsast::id("c")),
        ];
        assert_eq!(run_block(&["c"], stmts), format!("c = __rt.{helper}(q);\nq.x = 1;\ny = c;\n"));
    }
}

#[test]
fn a_copy_stays_ahead_of_a_call() {
    let stmts = vec![
        set("c", copy("shallow_copy", "q")),
        jsast::expr_stmt(jsast::call(jsast::id("f"), vec![jsast::id("q")])),
        set("y", jsast::id("c")),
    ];
    assert_eq!(run_block(&["c"], stmts), "c = __rt.shallow_copy(q);\nf(q);\ny = c;\n");
}

#[test]
fn nullish_coalescing_does_not_substitute_into_rhs() {
    let stmts = vec![
        set("t", jsast::call(jsast::id("side"), vec![])),
        set("y", jsast::binary(jsast::BinOp::Nullish, jsast::id("a"), jsast::id("t"))),
    ];
    assert_eq!(run_block(&["t"], stmts), "t = side();\ny = a ?? t;\n");
}
