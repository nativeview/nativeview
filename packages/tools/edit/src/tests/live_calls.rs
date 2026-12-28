//! Randomized `TypedStyle` builder-chain equivalence test for [`crate::live_edits`].

use nativeview_style_live::{Code, Expr, call_program};

use crate::live_edits;

/// The calls that the app ends up with are those of the new source, whichever way they got there.
#[test]
fn edits_of_calls_add_up_to_the_new_source() {
    let built =
        "a TypedStyle::new().gap(1.0).padding(2.0) b tw!(\"p-1\") c TypedStyle::new().gap(3.0) d";
    let mut state = 7u32;
    let mut random = |n: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % n
    };
    let calls = [
        "gap(1.0)",
        "gap(2.0)",
        "padding(2.0)",
        "padding(5.0)",
        "radius(1.0)",
        "opacity(0.5)",
    ];
    for _ in 0..3_000 {
        let mut chain = || {
            let n = random(5);
            let calls: Vec<&str> = (0..n).map(|_| calls[random(6) as usize]).collect();
            calls
        };
        let (first, second) = (chain(), chain());
        let code = |calls: &[&str]| calls.iter().map(|c| format!(".{c}")).collect::<String>();
        let now = format!(
            "a TypedStyle::new(){} b tw!(\"p-1\") c TypedStyle::new(){} d",
            code(&first),
            code(&second)
        );
        let edits = live_edits(built, &now).unwrap_or_else(|e| panic!("{e}\n{built}\n{now}"));
        let shown = |was: &[&str], from: usize| -> Vec<Expr> {
            let mut from = from;
            let mut shown = Vec::new();
            for call in was {
                let offset = from + built[from..].find(call).unwrap();
                from = offset + call.len();
                match edits
                    .iter()
                    .find(|e| e.column as usize == offset + 1)
                    .map(|e| &e.code)
                {
                    Some(Code::Style(Expr::Block(code))) => shown.extend(code.iter().cloned()),
                    Some(Code::Style(code)) => shown.push(code.clone()),
                    Some(other) => panic!("{other:?}"),
                    None => shown.push(call_program(call).unwrap()),
                }
            }
            shown
        };
        let expected = |calls: &[&str]| {
            calls
                .iter()
                .map(|c| call_program(c).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&["gap(1.0)", "padding(2.0)"], 0),
            expected(&first),
            "{now}"
        );
        assert_eq!(
            shown(&["gap(3.0)"], built.find(" c ").unwrap()),
            expected(&second),
            "{now}"
        );
    }
}
