use super::*;
use std::time::Instant;

fn completion_labels(reply: &Value) -> Vec<&str> {
    reply["result"]
        .as_array()
        .expect("completion result is an array")
        .iter()
        .filter_map(|i| i["label"].as_str())
        .collect()
}

fn find_item<'a>(reply: &'a Value, label: &str) -> &'a Value {
    reply["result"]
        .as_array()
        .expect("completion result is an array")
        .iter()
        .find(|i| i["label"] == label)
        .expect("expected completion label")
}

fn color_pres(uri: &str, id: &str, range: Value, color: Value) -> Value {
    json!({
        "id": id,
        "method": "textDocument/colorPresentation",
        "params": {
            "textDocument": { "uri": uri },
            "range": range,
            "color": color,
        }
    })
}

#[test]
fn p1_1_color_presentation_validates_closed_docs_and_never_errors_on_valid_requests() {
    let valid_color = json!({"red": 0.0, "green": 0.5, "blue": 1.0, "alpha": 1.0});
    let closed_uri = "file:///closed.rs";
    let src = "😀 tw!(\"bg-primry flex bg-primary\")";

    let out = exchange([
        init(),
        // Closed doc with invalid params -> MUST return -32602.
        json!({"id":"c-missing-color","method":"textDocument/colorPresentation","params":{"textDocument":{"uri":closed_uri},"range":span(0,0,1)}}),
        color_pres(closed_uri, "c-bad-range", json!({"start":{"line":-1,"character":0},"end":pos(0,1)}), valid_color.clone()),
        color_pres(closed_uri, "c-bad-channel", span(0, 0, 1), json!({"red":1.5,"green":0.0,"blue":0.0,"alpha":1.0})),
        color_pres(closed_uri, "c-neg-channel", span(0, 0, 1), json!({"red":0.0,"green":0.0,"blue":0.0,"alpha":-0.1})),
        // Closed doc with valid params -> MUST return [].
        color_pres(closed_uri, "c-valid", span(0, 0, 1), valid_color.clone()),
        // Open doc with malformed token, reversed range, OOB line, mid-surrogate, non-color token, valid color token.
        open(URI, src),
        color_pres(URI, "o-malformed", json!({"start":at(src,"bg-primry"),"end":at(src," flex")}), valid_color.clone()),
        color_pres(URI, "o-reversed", json!({"start":pos(0,12),"end":pos(0,6)}), valid_color.clone()),
        color_pres(URI, "o-oob", span(99, 0, 1), valid_color.clone()),
        color_pres(URI, "o-surrogate", span(0, 1, 2), valid_color.clone()),
        color_pres(URI, "o-noncolor", json!({"start":at(src,"flex"),"end":at(src," bg-primary")}), valid_color.clone()),
        color_pres(URI, "o-valid", json!({"start":at(src,"bg-primary"),"end":at(src,"\")")}), valid_color),
    ]);

    let by_id = |id: &str| out.iter().find(|m| m["id"] == id).expect(id);
    for id in ["c-missing-color", "c-bad-range", "c-bad-channel", "c-neg-channel"] {
        assert_eq!(by_id(id)["error"]["code"], -32602, "{id}: {}", by_id(id));
    }
    for id in ["c-valid", "o-malformed", "o-reversed", "o-oob", "o-surrogate", "o-noncolor"] {
        assert_eq!(by_id(id)["result"], json!([]), "{id}: {}", by_id(id));
        assert!(by_id(id).get("error").is_none(), "{id}: {}", by_id(id));
    }
    assert_eq!(
        by_id("o-valid")["result"][0]["textEdit"]["newText"],
        "bg-[#0080ff]"
    );
}

#[test]
fn p1_2_comment_exclusions_block_line_comment_eol_and_allow_code_between_comments() {
    // 1. Cursor at end of // line comments (EOF and before \n / \r\n) must NOT leak completions.
    for (src, cursor) in [
        ("view! { // No", pos(0, 13)),
        ("view! { // No\n}", pos(0, 13)),
        ("view! { // No\r\n}", pos(0, 13)),
        ("view! { Node( // ,cl)}", pos(0, 20)),
        ("view! { Node( // ,cl)}", pos(0, 22)),
        ("view! { Node( // ,cl\n)}", pos(0, 20)),
        ("view! { /* a /* nested */ c */ }", pos(0, 27)),
        ("view! { \"No", pos(0, 11)),
    ] {
        let out = exchange([init(), open(URI, src), query("completion", URI, cursor.clone())]);
        assert_eq!(out[2]["result"], json!([]), "leaked completions for {src:?} at {cursor}");
    }

    // 2. Blank / code lines between two comments MUST still offer completions.
    let between_lines = "#[component] fn Badge() {}\nview! {\n    // header\n\n    // footer\n}";
    let between_blocks = "view! { /* a */   /* b */ }";
    let between_node_blocks = "view! { Node( /* a */   /* b */ ) }";
    let between_node_lines = "view! { Node(\n    // header\n\n    // footer\n) }";
    let before_line_comment = "view! { No// comment\n}";
    let before_block_comment = "view! { No/* comment */ }";

    for (src, cursor, expected) in [
        (between_lines, pos(3, 0), "Badge"),
        (between_lines, pos(3, 0), "Node"),
        (between_blocks, pos(0, 16), "Node"),
        (between_node_blocks, pos(0, 22), "class"),
        (between_node_lines, pos(2, 0), "class"),
        (before_line_comment, pos(0, 10), "Node"),
        (before_block_comment, pos(0, 10), "Node"),
    ] {
        let out = exchange([init(), open(URI, src), query("completion", URI, cursor.clone())]);
        let labels = completion_labels(&out[2]);
        assert!(
            labels.contains(&expected),
            "expected `{expected}` in {labels:?} for {src:?} at {cursor}"
        );
    }
}

#[test]
fn p1_3_zero_width_escaped_class_diagnostics_and_completion() {
    for (src, needle) in [
        (r#"tw!("\u{3a}flex")"#, r"\u{3a}"),
        (r#"tw!("hover:\u{3a}flex")"#, r"\u{3a}"),
        (r#"tw!("dark\u{3a}:flex")"#, ":flex"),
    ] {
        let out = exchange([init(), open(URI, src)]);
        let diags = out[1]["params"]["diagnostics"].as_array().unwrap();
        assert_eq!(diags.len(), 1, "{src}: {diags:?}");
        assert_eq!(diags[0]["code"], "invalid-class", "{src}");
        let expected = at(src, needle);
        assert_eq!(diags[0]["range"], json!({"start": expected, "end": expected}), "{src}");
    }

    let comp_src = r#"tw!("dark\u{3a}/50")"#;
    let cursor = at(comp_src, "/50");
    let out = exchange([
        init(),
        open(URI, comp_src),
        query("completion", URI, cursor.clone()),
    ]);
    let flex = find_item(&out[2], "flex");
    assert_eq!(
        flex["textEdit"]["range"],
        json!({"start": cursor, "end": cursor})
    );
}

#[test]
fn p1_4_repeatable_node_modifiers_and_cfg_gated_props_avoid_false_duplicate_prop() {
    let valid_src = r#"
#[component]
fn Card(title: String) -> impl View { todo!() }

fn app() -> impl View {
    view! {
        Node(
            with: mod_a,
            with: mod_b,
            when: cond_a,
            when: cond_b,
            when_table: t_a,
            when_table: t_b,
            on_event: e_a,
            on_event: e_b,
            on_press: p_a,
            on_press: p_b,
            class: "flex",
            class: extra_class,
            data_flag: "active",
            data_flag: "open",
        )
        Card(
            #[cfg(target_os = "macos")]
            title: "Mac",
            #[cfg(not(target_os = "macos"))]
            title: "Other",
        )
        Card(
            title: "Default",
            #[cfg(feature = "alt")]
            title: "Alt",
        )
    }
}
"#;
    let out = exchange([init(), open(URI, valid_src)]);
    let diags = out[1]["params"]["diagnostics"].as_array().unwrap();
    let dupes: Vec<_> = diags.iter().filter(|d| d["code"] == "duplicate-prop").collect();
    assert!(dupes.is_empty(), "unexpected duplicate-prop diagnostics: {dupes:#?}");

    // Non-repeatable props, non-cfg attrs, and identically cfg-gated duplicates STILL diagnose.
    let invalid_src = r#"
#[component]
fn Card(title: String) -> impl View { todo!() }

fn app() -> impl View {
    view! {
        Node(style: s1, style: s2, test_id: "a", test_id: "b")
        Card(#[allow(deprecated)] title: "A", title: "B")
        Card(#[cfg(unix)] title: "A", #[cfg(unix)] title: "B")
    }
}
"#;
    let out = exchange([init(), open(URI, invalid_src)]);
    let dupes: Vec<_> = out[1]["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "duplicate-prop")
        .collect();
    assert_eq!(dupes.len(), 4, "expected 4 real duplicate-prop errors: {dupes:#?}");

    // Repeatable Node modifiers and cfg-gated component props remain offered in completion.
    for (src, cursor, expected) in [
        ("view! { Node(with: a, w", pos(0, 23), "with"),
        ("view! { Node(on_press: a, on_", pos(0, 29), "on_press"),
        ("view! { Node(class: \"flex\", cl", pos(0, 30), "class"),
        (
            "#[component] fn Card(title: String) {}\nview! { Card(#[cfg(unix)] title: \"A\", #[cfg(not(unix))] ti",
            pos(1, 59),
            "title",
        ),
    ] {
        let out = exchange([init(), open(URI, src), query("completion", URI, cursor.clone())]);
        let labels = completion_labels(&out[2]);
        assert!(labels.contains(&expected), "expected `{expected}` in {labels:?} for {src:?}");
    }
}

#[test]
fn p1_5_batched_incremental_did_change_handles_crlf_and_scales_subquadratically() {
    // 1. Exact CRLF merge/split + surrogate pair + rangeLength + atomic rejection semantics.
    let out = exchange([
        init(),
        open(URI, "a\r\nb\n😀tw!(\"flex\")"),
        change(
            URI,
            2,
            json!([
                // Replace "\r\n" (2 UTF-16 units) with "\r" -> "a\rb\n😀tw!(\"flex\")"
                {"range": {"start": pos(0, 1), "end": pos(1, 0)}, "rangeLength": 2, "text": "\r"},
                // Insert "\n" at start of line 1 -> merges with preceding "\r" into ONE CRLF!
                {"range": span(1, 0, 0), "rangeLength": 0, "text": "\n"},
                // Line 2 is STILL "😀tw!(\"flex\")" (not line 3!). Replace "flex" with "hovre:flex".
                {"range": span(2, 7, 11), "rangeLength": 4, "text": "hovre:flex"},
            ]),
        ),
        // Atomic rejection: valid edits followed by a bad rangeLength MUST leave doc untouched.
        change(
            URI,
            3,
            json!([
                {"range": span(2, 7, 12), "text": "hover"},
                {"range": span(0, 0, 1), "rangeLength": 99, "text": "x"},
            ]),
        ),
    ]);
    assert_eq!(out.len(), 3, "{out:#?}");
    assert_eq!(out[2]["params"]["diagnostics"][0]["range"], span(2, 7, 12));

    // 2. Scale regression: 10,000 small incremental edits in one didChange on a ~100 KiB file.
    let line = "    let _ = tw!(\"flex p-4 gap-2 items-center\");\n";
    let initial = format!("fn big() {{\n{}}}\n", line.repeat(2_000));
    let mut edits = Vec::with_capacity(10_000);
    for i in 0..10_000u32 {
        let row = 1 + (i % 2_000);
        edits.push(json!({
            "range": span(row, 4, 4),
            "text": " ",
        }));
    }
    edits.push(json!({
        "range": span(1, 22, 26),
        "text": "hovre:flex",
    }));

    let started = Instant::now();
    let out = exchange([
        init(),
        open(URI, &initial),
        change(URI, 2, Value::Array(edits)),
    ]);
    let elapsed = started.elapsed();
    assert_eq!(out.len(), 3);
    let diags = out[2]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0]["code"], "invalid-class");
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "10,000 batched incremental edits took {elapsed:?} (quadratic regression)"
    );
}

#[test]
fn p2_1_mid_word_completion_before_alpha_preserves_alpha() {
    for (src, cursor_needle, replace_start, replace_end, expected_label) in [
        (r#"tw!("md:focus:bg-pri/80")"#, "ri/80", "bg-pri", "/80", "bg-primary"),
        (r#"tw!("bg-pri/[0.45]")"#, "ri/[0.45]", "bg-pri", "/[0.45]", "bg-primary"),
        (r#"tw!("md:focus:\u{62}g-pri/80")"#, "ri/80", r"\u{62}g-pri", "/80", "bg-primary"),
    ] {
        let out = exchange([
            init(),
            open(URI, src),
            query("completion", URI, at(src, cursor_needle)),
        ]);
        let item = find_item(&out[2], expected_label);
        assert_eq!(
            item["textEdit"]["range"],
            json!({"start": at(src, replace_start), "end": at(src, replace_end)}),
            "{src}"
        );
    }

    // Variant completion before `:` with `/` inside the variant keeps the full variant span.
    let variant_src = r#"tw!("group/card:flex")"#;
    let out = exchange([
        init(),
        open(URI, variant_src),
        query("completion", URI, at(variant_src, "up/card")),
    ]);
    let item = find_item(&out[2], "group-hover:");
    assert_eq!(
        item["textEdit"]["range"],
        json!({"start": at(variant_src, "group/card:"), "end": at(variant_src, "flex")})
    );
}

#[test]
fn p2_2_story_widths_validation_matches_view_macros_integer_rules() {
    let bad = r#"#[story(widths = [_320, 320invalid, 320u999, 320i32, 0x10invalid, 0X10, 0b12, 0o89, 0x_, 320.0, 3e2, 0, 16385, "320", -320])] fn demo() -> impl View { todo!() }"#;
    let out = exchange([init(), open(URI, bad)]);
    let diags = out[1]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 15, "all 15 invalid widths must diagnose: {diags:#?}");

    let good = "#[story(widths = [1, 320, 320u32, 3_20_u32, 0x140, 0x140u32, 0o500, 0b101000000, 16384])] fn demo() -> impl View { todo!() }";
    let out = exchange([init(), open(URI, good)]);
    let diags = out[1]["params"]["diagnostics"].as_array().unwrap();
    assert!(diags.is_empty(), "valid widths must not diagnose: {diags:#?}");
}

#[test]
fn p2_3_recovered_trailing_backslash_strings_handle_completion_and_diagnostics() {
    let tw_src = r#"tw!("flex\"#;
    let story_src = r#"#[story(widths = ["\"#;
    let out = exchange([
        init(),
        open(URI, tw_src),
        query("completion", URI, pos(0, 10)),
        query("completion", URI, pos(0, 9)),
        change(URI, 2, json!([{"text": story_src}])),
        query("completion", URI, pos(0, 20)),
    ]);
    assert_eq!(out[2]["result"], json!([]));
    assert_eq!(
        find_item(&out[3], "flex-col")["textEdit"]["range"],
        span(0, 5, 10)
    );
    assert!(out[1]["params"]["diagnostics"].as_array().unwrap().iter().all(|d| {
        d["range"]["end"]["character"].as_u64().unwrap() <= 10
    }));
    assert!(out[4]["params"]["diagnostics"].as_array().unwrap().iter().all(|d| {
        d["range"]["end"]["character"].as_u64().unwrap() <= 20
    }));
}

#[test]
fn p2_4_code_action_only_filter_supports_empty_kind_and_dot_prefixes() {
    let src = r#"tw!("hovre:flex")"#;
    let action_req = |id: &str, only: Value| {
        json!({
            "id": id,
            "method": "textDocument/codeAction",
            "params": {
                "textDocument": {"uri": URI},
                "range": {"start": at(src, "hovre"), "end": at(src, ":flex")},
                "context": {"only": only},
            }
        })
    };
    let out = exchange([
        init(),
        open(URI, src),
        action_req("empty-kind", json!([""])),
        action_req("mixed-empty", json!(["refactor", ""])),
        action_req("quickfix", json!(["quickfix"])),
        action_req("bad-prefix", json!(["quick"])),
        action_req("subkind", json!(["quickfix.other"])),
        action_req("empty-arr", json!([])),
    ]);
    let by_id = |id: &str| out.iter().find(|m| m["id"] == id).expect(id);
    for id in ["empty-kind", "mixed-empty", "quickfix"] {
        assert_eq!(by_id(id)["result"].as_array().unwrap().len(), 1, "{id}");
    }
    for id in ["bad-prefix", "subkind", "empty-arr"] {
        assert_eq!(by_id(id)["result"], json!([]), "{id}");
    }
}

#[test]
fn p2_5_doc_comments_after_component_and_story_attrs_are_collected() {
    let src = r#"
#[component]
/// Primary button doc after attr.
pub fn ActionBtn(label: String) -> impl View { todo!() }

/// Before attr.
#[component]
/// Between attrs.
#[allow(non_snake_case)]
/// After attrs before pub fn.
pub fn MultiDoc() -> impl View { todo!() }

#[story]
/// Story doc after attr.
fn preview_btn() -> impl View { todo!() }

fn use_site() {
    let _ = view! { ActionBtn(label: "Go") MultiDoc() };
    let _ = preview_btn_story();
}
"#;
    let out = exchange([
        init(),
        open(URI, src),
        query("hover", URI, at(src, "ActionBtn(label")),
        query("hover", URI, at(src, "MultiDoc()")),
        query("hover", URI, at(src, "story]")),
        query("hover", URI, at(src, "preview_btn_story")),
    ]);
    let hover = |i: usize| out[i]["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover(2).contains("Primary button doc after attr."),
        "ActionBtn hover missing post-attr doc: {:?}",
        hover(2)
    );
    assert!(
        hover(3).contains("Before attr.")
            && hover(3).contains("Between attrs.")
            && hover(3).contains("After attrs before pub fn."),
        "MultiDoc hover missing docs: {:?}",
        hover(3)
    );
    assert!(
        hover(4).contains("Story doc after attr."),
        "story attr hover missing post-attr doc: {:?}",
        hover(4)
    );
    assert!(
        hover(5).contains("Story doc after attr."),
        "story call hover missing post-attr doc: {:?}",
        hover(5)
    );
}
