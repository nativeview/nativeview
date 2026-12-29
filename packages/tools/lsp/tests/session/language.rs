use super::*;

fn item<'a>(reply: &'a Value, label: &str) -> &'a Value {
    reply["result"]
        .as_array()
        .expect("completion result is an array")
        .iter()
        .find(|i| i["label"] == label)
        .expect("expected completion label")
}

#[test]
fn view_references_use_qualified_open_module_signatures_docs_and_live_locations() {
    let module = "file:///src/panel.rs";
    let card = "/// 😀 Panel.\r\n/// # Examples\r\n/// ```rust\r\n/// Card(title: \"雪\")\r\n/// ```\r\n#[nativeview::component]\r\npub(crate) fn Card<T>(\r\n    /// Visible heading.\r\n    /// # Examples\r\n    /// - `\"雪\"` — Snow\r\n    #[prop(default = \"雪\")] title: &'static str,\r\n    data: Result<T, Error>,\r\n) -> impl View { todo!() }";
    let src = "/*😀*/ view!{ panel::Card(title: \"雪\", da) }";
    let out = exchange([
        init(),
        open(module, card),
        open(
            "file:///src/other.rs",
            "#[component] fn Card(other: bool) {}",
        ),
        open(URI, src),
        query("definition", URI, at(src, "Card")),
        query("definition", URI, at(src, "title")),
        query("hover", URI, at(src, "Card")),
        query("hover", URI, at(src, "title")),
        query("completion", URI, at(src, ")")),
        query("completion", URI, at(src, "Card")),
        change(
            module,
            2,
            json!([{"range":span(0,0,0),"text":"// new line\n"}]),
        ),
        query("definition", URI, at(src, "title")),
        close(module),
        query("definition", URI, at(src, "title")),
    ]);
    assert_eq!(out[0]["result"]["capabilities"]["definitionProvider"], true);
    assert_eq!(out[4]["result"]["uri"], module);
    assert_eq!(out[4]["result"]["range"]["start"], at(card, "Card<T>"));
    assert_eq!(
        out[5]["result"]["range"]["start"],
        at(card, "title: &'static")
    );
    let hover = |n: usize| out[n]["result"]["contents"]["value"].as_str().unwrap();
    assert!(hover(6).contains("# Examples") && hover(6).contains("Panel."));
    assert!(
        hover(7).contains("Visible heading.")
            && hover(7).contains("# Examples")
            && hover(7).contains("Snow")
    );
    assert!(hover(7).contains("&'static str") && hover(7).contains("\"雪\""));
    let data = item(&out[8], "data");
    assert_eq!(data["textEdit"]["newText"], "data: ");
    assert_eq!(data["textEdit"]["range"]["start"], at(src, "da)"));
    assert!(
        data["detail"]
            .as_str()
            .unwrap()
            .contains("Result<T, Error>")
    );
    assert_eq!(item(&out[9], "Card")["kind"], 3);
    assert_eq!(out[11]["result"]["range"]["start"]["line"], 11);
    assert_eq!(out[13]["result"], Value::Null);
}

#[test]
fn prop_typos_duplicate_keys_and_invalid_view_syntax_have_precise_ranges() {
    let src = "#[component] fn Card(title: String) {}\nview!{ Card(titel: \"A\") Card(title: \"A\", title: \"B\") Node(class:) }";
    let out = exchange([
        init(),
        open(URI, src),
        query("codeAction", URI, at(src, "titel")),
    ]);
    let diagnostics = out[1]["params"]["diagnostics"].as_array().unwrap();
    for (code, needle) in [
        ("unknown-prop", "titel"),
        ("duplicate-prop", "title: \"B\""),
        ("view-syntax", ":)"),
    ] {
        assert!(
            diagnostics
                .iter()
                .any(|d| d["code"] == code && d["range"]["start"] == at(src, needle)),
            "{diagnostics:?}"
        );
    }
    assert_eq!(
        out[2]["result"][0]["edit"]["changes"][URI][0]["newText"],
        "title"
    );
}

#[test]
fn story_options_and_generated_story_references_are_indexed() {
    let src = "/// Compact layout\n#[story(name = \"Small\", widths = [0, 390], group = \"List\", group = \"Twice\", contetxs = [])]\nfn compact(arg: u8) -> impl View { todo!() }\nlet _ = compact_story();";
    let out = exchange([
        init(),
        open(URI, src),
        query("hover", URI, at(src, "story(")),
        query("hover", URI, at(src, "widths")),
        query("definition", URI, at(src, "compact_story")),
        query("codeAction", URI, at(src, "contetxs")),
        change(URI, 2, json!([{"text":"#[story(name = \"Small\", wi"}])),
        query("completion", URI, pos(0, 26)),
    ]);
    let diagnostics = out[1]["params"]["diagnostics"].as_array().unwrap();
    for needle in ["0,", "group = \"Twice\"", "contetxs", "arg:"] {
        assert!(
            diagnostics
                .iter()
                .any(|d| d["range"]["start"] == at(src, needle)),
            "{diagnostics:?}"
        );
    }
    assert!(
        out[2]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Compact layout")
    );
    assert!(
        out[3]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("16384")
    );
    assert_eq!(out[4]["result"]["range"]["start"], at(src, "compact("));
    assert_eq!(
        out[5]["result"][0]["edit"]["changes"][URI][0]["newText"],
        "contexts"
    );
    assert_eq!(item(&out[7], "widths")["textEdit"]["newText"], "widths = ");
}

#[test]
fn unfinished_classes_retain_completions_and_ignore_unrelated_fields() {
    for text in [
        "tw!(\"md:hover:items-ce",
        "view!{ Node(class: r#\"md:hover:items-ce",
        "tw!(\"md:hover:items-ce\") /*",
    ] {
        let start = at(text, "items-ce");
        let end = pos(
            0,
            u32::try_from(text.find("items-ce").unwrap() + 8).unwrap(),
        );
        let out = exchange([
            init(),
            open(URI, text),
            query("completion", URI, end.clone()),
        ]);
        assert_eq!(
            item(&out[2], "items-center")["textEdit"]["range"],
            json!({"start":start,"end":end})
        );
    }
    let src = "let data = Foo { class: \"item-center\" }; // tw!(\"bad\")\nview!{ Text(\"item-center\") }";
    let out = exchange([
        init(),
        open(URI, src),
        query("completion", URI, at(src, "item-center")),
    ]);
    assert_eq!(out[1]["params"]["diagnostics"], json!([]));
    assert_eq!(out[2]["result"], json!([]));
}

#[test]
fn escaped_spelling_and_arbitrary_values_keep_their_source_boundaries() {
    let src = r##"tw!("dark\u{3a}bg-[#ff0000] md:\u{69}tems-ce bg-[url(foo:bar)]")"##;
    let out = exchange([
        init(),
        open(URI, src),
        query("hover", URI, at(src, "#ff")),
        query("documentColor", URI, pos(0, 0)),
        query("completion", URI, at(src, " bg-[")),
        query("completion", URI, at(src, "bar")),
        query("completion", URI, at(src, "69}")),
        query("hover", URI, at(src, "tw!")),
    ]);
    assert!(
        out[2]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("#ff0000")
    );
    assert_eq!(out[3]["result"][0]["range"]["start"], at(src, "bg-[#"));
    assert_eq!(out[3]["result"][0]["range"]["end"], at(src, " md:"));
    assert_eq!(
        item(&out[4], "items-center")["textEdit"]["range"]["start"],
        at(src, r"\u{69}")
    );
    assert_eq!(out[5]["result"], json!([]));
    assert_eq!(out[6]["result"], json!([]));
    assert!(
        out[7]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("tw!")
    );
}

#[test]
fn semantic_color_edits_keep_state_prefixes_and_alpha() {
    let source = r##"tw!("md:focus:bg-pri/80 hover:text-[#ff0000]")"##;
    let range = json!({"start":at(source,"text-"),"end":at(source,"\")")});
    let color = json!({"red":0.0,"green":0.5,"blue":1.0,"alpha":0.25});
    let out = exchange([
        init(),
        open(URI, source),
        query("completion", URI, at(source, "/80")),
        json!({"method":"textDocument/colorPresentation","id":"color","params":{"textDocument":{"uri":URI},"range":range,"color":color}}),
    ]);
    let edit = &item(&out[2], "bg-primary")["textEdit"];
    assert_eq!(edit["range"]["start"], at(source, "bg-pri"));
    assert_eq!(edit["range"]["end"], at(source, "/80"));
    assert_eq!(
        out[3]["result"][0]["textEdit"],
        json!({"range":range,"newText":"text-[#0080ff40]"})
    );
}

#[test]
fn dependent_diagnostics_follow_edits_close_and_reopen_without_guessing_ambiguous_names() {
    let src = "view!{ Panel(titel: \"Snow\") }";
    let module = "file:///panel.rs";
    let other = "file:///second.rs";
    let decl = "#[component] fn Panel(title: String) {}";
    let out = exchange([
        init(),
        open(URI, src),
        open(module, decl),
        change(
            module,
            2,
            json!([{"text":"#[component] fn Panel(titel: String) {}"}]),
        ),
        close(module),
        open(module, decl),
        open(other, decl),
        query("definition", URI, at(src, "Panel")),
        close(other),
        close(module),
    ]);
    let updates = out
        .iter()
        .filter(|m| m["params"]["uri"] == URI)
        .map(|m| m["params"]["diagnostics"].as_array().unwrap().len())
        .collect::<Vec<_>>();
    assert_eq!(updates, [0, 1, 0, 1, 0, 1, 0]);
    assert!(
        out.iter()
            .any(|m| m["id"] == "definition" && m["result"].is_null())
    );
}

#[test]
fn unicode_symbols_and_lone_cr_separate_real_nodes_from_prose_and_comments() {
    let source = "// 😀\r#[component] fn 雪(標題: String) {}\rview!{ 雪(標題: \"abc\") /* 雪 */ }";
    let out = exchange([
        init(),
        open(URI, source),
        query("definition", URI, pos(2, 7)),
        query("definition", URI, pos(2, 9)),
        query("completion", URI, pos(2, 24)),
    ]);
    assert_eq!(out[2]["result"]["range"], span(1, 16, 17));
    assert_eq!(out[3]["result"]["range"], span(1, 18, 20));
    assert_eq!(out[4]["result"], json!([]));
}

#[test]
fn filter_quick_fixes_and_reject_reversed_and_split_ranges() {
    let source = "😀tw!(\"hovre:flex\")";
    let mut m = query("codeAction", URI, pos(0, 8));
    m["params"]["context"] = json!({"only":["refactor"]});
    let mut reversed = query("codeAction", URI, pos(0, 11));
    reversed["params"]["range"]["end"] = pos(0, 8);
    let out = exchange([
        init(),
        open(URI, source),
        m,
        reversed,
        query("codeAction", URI, pos(0, 1)),
    ]);
    for reply in &out[2..] {
        assert_eq!(reply["result"], json!([]));
    }
}

#[test]
fn uri_escaped_percent_and_windows_slashes() {
    let uri = "file:///C:/Dir/a%2520.rs";
    let out = exchange([
        init(),
        open(uri, "tw!(\"flex\")"),
        query("hover", "file:///c%3A\\Dir\\a%2520.rs", pos(0, 5)),
        query("hover", "file:///C:/Dir/a%20.rs", pos(0, 5)),
    ]);
    assert_eq!(out[2]["result"]["range"], span(0, 5, 9));
    assert_eq!(out[3]["result"], Value::Null);
}

#[test]
fn no_story_fix_can_duplicate_an_existing_option_and_where_clauses_are_rejected() {
    for args in [
        "widths = [300], widhts = [640]",
        "widhts = [640], widths = [300]",
    ] {
        let s = format!("#[story({args})] fn demo() -> impl View where A: B {{}}");
        let out = exchange([
            init(),
            open(URI, &s),
            query("codeAction", URI, at(&s, "widhts")),
        ]);
        assert_eq!(out[2]["result"], json!([]));
        assert!(
            out[1]["params"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["range"]["start"] == at(&s, "where"))
        );
    }
}

#[test]
fn only_view_arguments_are_style_sites_and_malformed_escapes_have_diagnostics() {
    let source = r#"view!{ { let model = Model {class: "item-center"}; model } } tw!("flex\q")"#;
    let out = exchange([init(), open(URI, source)]);
    let errors = out[1]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["range"]["start"], at(source, "flex"));
    assert!(errors[0]["message"].as_str().unwrap().contains("escape"));
}

#[test]
fn primitive_completion_and_incomplete_prop_hover_survive_while_typing() {
    let src = "#[component] fn Card(title: String) {} view!{ Card(title:";
    let out = exchange([
        init(),
        open(URI, src),
        query("hover", URI, pos(0, 52)),
        change(URI, 2, json!([{"text":"view!{ Node(cl"}])),
        query("completion", URI, pos(0, 14)),
    ]);
    assert!(
        out[2]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("title: String")
    );
    assert_eq!(item(&out[4], "class")["textEdit"]["newText"], "class: ");
}
