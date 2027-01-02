use super::*;

#[test]
fn allows_fill_sinks_across_rust_and_view_macros() {
    let src = r#"
        fn ok(theme: &Theme, active: bool) {
            let bg = if active { theme.status.accent.solid } else { theme.surface.base };
            let hover_bg = theme.status.accent.solid;
            let area_fill = with_alpha(theme.status.accent.solid, 48);
            let mut background = theme.surface.base;
            background = theme.status.accent.solid;
            let s = Swatch { bg: theme.status.accent.solid, fill: theme.status.danger.solid };
            p.fill_rounded_rect(0.0, 0.0, 10.0, 10.0, 4.0, with_alpha(theme.status.accent.solid, 44));
            let css = format!("background-color: {}; color: {};", theme.status.accent.solid, theme.status.accent.on_solid);
            let css2 = format!("fill: {f};", f = theme.status.accent.solid);
            let _ = ControlColors::solid(theme, theme.status.accent);
            let _v = view! {
                Node(
                    bg: theme.status.accent.solid,
                    style: move || TypedStyle::new()
                        .bg(if active { theme.status.accent.solid } else { theme.surface.subtle }),
                    [
                        Node(fill: theme.status.success.solid),
                    ],
                )
            };
        }
    "#;
    assert_eq!(non_fill_solid_lines(src).unwrap(), Vec::<usize>::new());
}

#[test]
fn flags_non_fill_sinks_in_rust_format_and_view_macros() {
    let src = r#"
        fn bad(theme: &Theme, active: bool) {
            let border = theme.status.accent.solid;
            let mut stroke = theme.surface.base;
            stroke = theme.status.accent.solid;
            let s = Box { border_color: theme.status.accent.solid };
            let _ = TypedStyle::new()
                .bg(theme.surface.base)
                .border(1.0, theme.status.accent.solid)
                .outline(2.0, theme.status.danger.solid)
                .color(theme.status.warning.solid);
            let _ = format!("background-color: #000; border-color: {};", theme.status.accent.solid);
            let _ = format!("outline-color: {c};", c = theme.status.accent.solid);
            let _v = view! {
                Node(
                    border_color: theme.status.accent.solid,
                    style: move || TypedStyle::new()
                        .bg(theme.surface.base)
                        .border(1.0, if active { theme.status.accent.solid } else { theme.border.default }),
                )
            };
        }
    "#;
    let hits = non_fill_solid_lines(src).unwrap();
    assert_eq!(
        hits.len(),
        10,
        "expected all 10 non-fill `.solid` sinks to be caught, got lines {hits:?}"
    );
}

#[test]
fn skips_cfg_test_items_and_on_solid() {
    let src = r#"
        fn prod(t: &Theme) {
            let fg = t.status.accent.on_solid;
        }
        #[cfg(test)]
        mod tests {
            fn t(theme: &Theme) {
                let border = theme.status.accent.solid;
            }
        }
    "#;
    assert_eq!(non_fill_solid_lines(src).unwrap(), Vec::<usize>::new());
}

#[test]
fn fallback_token_walker_catches_ungrouped_solid_preserves_call_sinks_and_errors_on_bad_syntax() {
    // 1. Comma-less `view!` child blocks with `if`/`match`/`let` and aliased macros catch
    //    ungrouped `.solid` reads.
    let bad = r#"
        fn fallback_bad(theme: &Theme, flag: bool, mode: u8) {
            let _v = view! {
                Header(title: "x")
                if flag { Node(border: theme.status.accent.solid) }
                match mode { 0 => Node(color: theme.status.danger.solid), _ => Node() }
                let border = theme.status.warning.solid;
                raw_tag theme.status.info.solid
            };
            let _a = custom_view! {
                Header(title: "y")
                raw_tag theme.status.accent.solid
            };
            let _m = custom_stmt_macro! {
                let stroke = theme.status.danger.solid;
                render_line(stroke);
            };
        }
    "#;
    let hits = non_fill_solid_lines(bad).unwrap();
    assert_eq!(
        hits.len(),
        6,
        "expected all 6 fallback/aliased-macro non-fill `.solid` reads to be caught, got {hits:?}"
    );

    // 2. `Ident(...)` in fallback streams preserves fill vs non-fill call sink classification.
    let calls = r#"
        fn fallback_calls(theme: &Theme) {
            let _v = view! {
                Header(title: "ok")
                bg_box(theme.status.accent.solid)
                border_box(theme.status.danger.solid)
            };
            let _a = custom_view! {
                Header(title: "ok")
                fill_swatch(theme.status.accent.solid)
                stroke_swatch(theme.status.warning.solid)
            };
        }
    "#;
    let call_hits = non_fill_solid_lines(calls).unwrap();
    assert_eq!(
        call_hits.len(),
        2,
        "expected `bg_box`/`fill_swatch` allowed and `border_box`/`stroke_swatch` flagged, got {call_hits:?}"
    );

    // 3. Comparing against `solid` paints nothing; the compared value's own sink still counts.
    let compare = r#"
        fn compare(theme: &Theme, bg: ColorRgba) {
            let is_solid_accent = bg.a == 255 && bg == theme.status.accent.solid;
            let differs = theme.status.accent.solid != bg;
            let border = if bg == theme.surface.base { theme.status.accent.solid } else { bg };
        }
    "#;
    assert_eq!(non_fill_solid_lines(compare).unwrap(), vec![5], "only the border read is a sink");

    // 4. Unparseable Rust source returns Err loudly instead of silently returning empty.
    assert!(
        non_fill_solid_lines("fn broken( {").is_err(),
        "syntax errors must fail loudly instead of silently returning empty"
    );
}

#[test]
fn a_tuple_pattern_names_the_sink_of_each_place() {
    let src = r#"
        fn tuple(theme: &Theme, st: Status) {
            let (pct, fill) = match st {
                Status::Normal(p) => (p, theme.status.accent.solid),
                Status::Error(p) if p > 0.0 => { log(p); (p, theme.status.danger.solid) }
                _ => if st.warns() { (0.0, theme.status.warning.solid) } else { (0.0, theme.surface.base) },
            };
            let (bg, border): (ColorRgba, ColorRgba) = (theme.status.accent.solid, theme.status.accent.text);
            let (left, (bg, right)) = (1.0, (theme.status.accent.solid, 2.0));
            let (bg, border) = match st {
                Status::Normal(_) => (
                    theme.status.success.solid,
                    theme.status.success.solid,
                ),
                _ => (theme.surface.base, theme.border.strong),
            };
            let (bg, label) = pair(theme.status.accent.solid);
            let (a, b) = (theme.status.accent.solid, 1.0);
        }
    "#;
    assert_eq!(non_fill_solid_lines(src).unwrap(), vec![13, 17, 18]);
}
