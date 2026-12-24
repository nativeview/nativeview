use nativeview_store::{FlatResource, ValidatedWords};

use super::{
    calc_field, CalcEvalEnv, CalcExpr, CalcOp, CalcTable, MAX_CALC_ENTRIES,
    MAX_CALC_PROGRAM_WORDS, MAX_CALC_STACK, OP_ADD, OP_PX,
};

#[test]
fn calc_table_roundtrip_eval_and_merge() {
    let mut tbl = CalcTable::new();
    // width: calc(100% - 24px)
    tbl.set(
        calc_field::WIDTH,
        CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(24.0), CalcOp::Sub]),
    );
    // height: clamp(12px, 4vw, 32px)
    tbl.set(
        calc_field::HEIGHT,
        CalcExpr::new([
            CalcOp::Px(12.0),
            CalcOp::Vw(4.0),
            CalcOp::Px(32.0),
            CalcOp::Clamp,
        ]),
    );
    // padding_bottom: calc(100dvh - safe_bottom - kb_bottom)
    tbl.set(
        calc_field::PADDING_BOTTOM,
        CalcExpr::new([
            CalcOp::Dvh(100.0),
            CalcOp::SafeBottom,
            CalcOp::Sub,
            CalcOp::KbBottom,
            CalcOp::Sub,
        ]),
    );

    let mut words = Vec::new();
    assert!(tbl.write_words(&mut words));
    assert!(CalcTable::validate(&words));
    let view = CalcTable::view(ValidatedWords::try_new(&words).expect("valid"));
    assert_eq!(view.len(), 3);
    assert!(view.has_viewport_or_env_unit());
    assert!(!view.has_container_unit());

    let env = CalcEvalEnv {
        vw: 500.0,
        vh: 800.0,
        dvh: 740.0,
        svh: 700.0,
        lvh: 820.0,
        cq_w: 300.0,
        cq_h: 200.0,
        safe_top: 44.0,
        safe_right: 0.0,
        safe_bottom: 34.0,
        safe_left: 0.0,
        kb_bottom: 260.0,
    };

    let w_expr = view.get(calc_field::WIDTH).expect("width calc");
    assert!(w_expr.uses_percent());
    assert!(!w_expr.uses_viewport_or_env_unit());
    assert_eq!(w_expr.eval(400.0, &env), 376.0);

    let h_expr = view.get(calc_field::HEIGHT).expect("height calc");
    assert!(!h_expr.uses_percent());
    assert!(h_expr.uses_viewport_or_env_unit());
    assert_eq!(h_expr.eval(0.0, &env), 20.0); // 4% of 500 = 20, clamped in [12, 32]
    assert_eq!(h_expr.eval(0.0, &CalcEvalEnv { vw: 100.0, ..env }), 12.0);
    assert_eq!(h_expr.eval(0.0, &CalcEvalEnv { vw: 1000.0, ..env }), 32.0);

    let pb_expr = view.get(calc_field::PADDING_BOTTOM).expect("pb calc");
    assert_eq!(pb_expr.eval(0.0, &env), 740.0 - 34.0 - 260.0);

    // CSS clamp(min, val, max) where min > max: min wins!
    let mut inv_clamp = CalcTable::new();
    inv_clamp.set(
        0,
        CalcExpr::new([
            CalcOp::Px(100.0),
            CalcOp::Px(50.0),
            CalcOp::Px(40.0),
            CalcOp::Clamp,
        ]),
    );
    let mut cw = Vec::new();
    assert!(inv_clamp.write_words(&mut cw));
    let cv = CalcTable::view(ValidatedWords::try_new(&cw).unwrap());
    assert_eq!(cv.get(0).unwrap().eval(0.0, &env), 100.0);

    // Merge preserves untouched base slots and overrides matching slot.
    let mut overlay = CalcTable::new();
    overlay.set(calc_field::WIDTH, CalcExpr::new([CalcOp::Px(99.0)]));
    overlay.set(calc_field::MIN_WIDTH, CalcExpr::new([CalcOp::Cqw(25.0)]));
    let merged = tbl.merged_with(&overlay);
    assert_eq!(merged.entries.len(), 4);
    let mut mw = Vec::new();
    assert!(merged.write_words(&mut mw));
    let mv = CalcTable::view(ValidatedWords::try_new(&mw).unwrap());
    assert!(mv.has_container_unit());
    assert_eq!(mv.get(calc_field::WIDTH).unwrap().eval(400.0, &env), 99.0);
    assert_eq!(mv.get(calc_field::HEIGHT).unwrap().eval(0.0, &env), 20.0);
    assert_eq!(mv.get(calc_field::MIN_WIDTH).unwrap().eval(0.0, &env), 75.0);
}

#[test]
fn calc_table_security_and_ingress_validation() {
    // Empty slice / truncated
    assert!(!CalcTable::validate(&[]));
    assert!(!CalcTable::validate(&[1]));
    // Oversized entry count
    assert!(!CalcTable::validate(&[(MAX_CALC_ENTRIES + 1) as u32]));
    // Zero-length program
    assert!(!CalcTable::validate(&[1, 0]));
    // Oversized program
    let mut huge = vec![1, ((MAX_CALC_PROGRAM_WORDS + 1) as u32) << 16];
    huge.resize(huge.len() + MAX_CALC_PROGRAM_WORDS + 1, OP_ADD);
    assert!(!CalcTable::validate(&huge));
    // Duplicate or unsorted slots rejected
    assert!(!CalcTable::validate(&[
        2,
        (2u32 << 16) | 5, OP_PX, 1.0f32.to_bits(),
        (2u32 << 16) | 5, OP_PX, 2.0f32.to_bits(),
    ]));
    assert!(!CalcTable::validate(&[
        2,
        (2u32 << 16) | 5, OP_PX, 1.0f32.to_bits(),
        (2u32 << 16) | 3, OP_PX, 2.0f32.to_bits(),
    ]));
    // NaN / Inf operands rejected
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!CalcTable::validate(&[1, 2u32 << 16, OP_PX, bad.to_bits()]));
    }
    // Stack underflow (Add with 1 value)
    assert!(!CalcTable::validate(&[1, 3u32 << 16, OP_PX, 1.0f32.to_bits(), OP_ADD]));
    // Final stack depth != 1 (2 values left on stack)
    assert!(!CalcTable::validate(&[
        1,
        4u32 << 16,
        OP_PX, 1.0f32.to_bits(),
        OP_PX, 2.0f32.to_bits(),
    ]));
    // Stack overflow (> MAX_CALC_STACK = 16 pushes)
    let mut overflow_ops = vec![CalcOp::SafeTop; MAX_CALC_STACK + 1];
    for _ in 0..MAX_CALC_STACK {
        overflow_ops.push(CalcOp::Add);
    }
    let mut bad_tbl = CalcTable::new();
    bad_tbl.set(0, CalcExpr::new(overflow_ops));
    let mut out = Vec::new();
    let cap_before = out.capacity();
    assert!(!bad_tbl.write_words(&mut out));
    assert_eq!(out.capacity(), cap_before, "zero-reserve-on-invalid violated");
    assert!(out.is_empty());

    // Division by zero evaluates safely to 0.0 (never NaN/Inf).
    let mut div0 = CalcTable::new();
    div0.set(0, CalcExpr::new([CalcOp::Px(100.0), CalcOp::Number(0.0), CalcOp::Div]));
    let mut dw = Vec::new();
    assert!(div0.write_words(&mut dw));
    let dv = CalcTable::view(ValidatedWords::try_new(&dw).unwrap());
    assert_eq!(dv.get(0).unwrap().eval(0.0, &CalcEvalEnv::default()), 0.0);
}
