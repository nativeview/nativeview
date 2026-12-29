use super::*;

fn assert_positions(value: &Value, source: &str) {
    match value {
        Value::Array(items) => {
            for item in items {
                assert_positions(item, source);
            }
        }
        Value::Object(object) => {
            if object.contains_key("start") && object.contains_key("end") {
                let check = |p: &Value| {
                    let row = p["line"].as_u64().expect("unsigned line number") as usize;
                    let units = p["character"].as_u64().expect("unsigned UTF-16 column") as usize;
                    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
                    let line = normalized
                        .split('\n')
                        .nth(row)
                        .expect("range refers to an existing line");
                    let utf16 = line.encode_utf16().collect::<Vec<_>>();
                    assert!(
                        units <= utf16.len() && String::from_utf16(&utf16[..units]).is_ok(),
                        "{source:?} {p}"
                    );
                    (row, units)
                };
                assert!(check(&value["start"]) <= check(&value["end"]));
            }
            for child in object.values() {
                assert_positions(child, source);
            }
        }
        _ => {}
    }
}

fn probe(source: &str, cursor: Value) {
    let mut messages = vec![
        init(),
        open(URI, source),
        change(URI, 2, json!([{"range":span(0,0,0),"text":"界😀\r\n"}])),
    ];
    let shifted = json!({"line":cursor["line"].as_u64().expect("probe cursor has a line")+1,"character":cursor["character"]});
    for method in [
        "hover",
        "completion",
        "definition",
        "codeAction",
        "documentColor",
    ] {
        messages.push(query(method, URI, shifted.clone()));
    }
    messages.extend([close(URI), query("definition", URI, shifted)]);
    let out = exchange(messages);
    assert_eq!(out.len(), 10);
    assert_positions(&out[1], source);
    let modified = format!("界😀\r\n{source}");
    for reply in &out[2..] {
        assert!(reply.get("error").is_none(), "{reply:?}");
        assert_positions(reply, &modified);
    }
    assert_eq!(out[8]["params"]["diagnostics"], json!([]));
    assert_eq!(out[9]["result"], Value::Null);
}

#[test]
fn every_utf8_truncation_and_seeded_malformed_edits_survive_every_handler() {
    for src in [
        "😀\r\nview! { 雪::Card(title: \"💚\", class: \"md:hover:bg-[#aa11cc] item-center\") }",
        "/*界*/ tw!(r##\"dark:focus:flex gap-[calc(2px+3px)] 🎯\"##)",
        "#[story(widths = [0, 320])] fn 例() -> impl View { view!{ Text(\"雪\") } }",
        "#[component] fn 雪(#[prop(default)] 名: Prop<u8>) {} view!{ 雪(名: 1) }",
        "tw!(\"\\u{69}tem-center\\nhover:flex\")\r\n// 🧩",
    ] {
        for end in src.char_indices().map(|(i, _)| i).chain([src.len()]) {
            let prefix = &src[..end];
            probe(prefix, at(&format!("{prefix}\0"), "\0"));
        }
    }
    let mut seed = 0x9e3779b9_u32;
    let alphabet = [
        '😀', '中', 'a', '\r', '\n', '\0', '\'', '"', '\\', '[', ']', '(', ')', '{', '}', ':', '!',
        '#', '/', '*', ' ', '💡', '\u{301}',
    ];
    for i in 0..96 {
        let mut src = String::from(
            [
                "view!{ Text(",
                "tw!(\"bg-[",
                "#[",
                "recipe!{",
                "view!{Node(class: \"",
            ][i % 5],
        );
        for _ in 0..i {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            src.push(alphabet[(seed as usize) % alphabet.len()]);
        }
        probe(&src, pos(0, 5));
    }
    for source in [
        format!("{}{}", "view!{".repeat(4096), "}".repeat(4096)),
        format!("view!{{ {}{} }}", "Node{".repeat(4096), "}".repeat(4096)),
        format!("tw!(\"bg-[{}雪]\")", "[".repeat(4096)),
        "/* a /* nested */".repeat(4096),
    ] {
        probe(&source, pos(0, 0));
    }
}

#[test]
fn every_utf16_boundary_accepts_an_insertion_and_reports_the_exact_span() {
    for sep in ["\r", "\n", "\r\n"] {
        for line in ["", "😀a雪🤝", "e\u{301}👩\u{200d}💻\t"] {
            let doc = format!("前{sep}{line}{sep}終");
            for col in 0..=u32::try_from(line.encode_utf16().count()).unwrap() + 1 {
                let out = exchange([
                    init(),
                    open(URI, &doc),
                    change(
                        URI,
                        2,
                        json!([{"range":span(1,col,col),"text":" tw!(\"hovre:flex\") "}]),
                    ),
                ]);
                let count = line.encode_utf16().count();
                let upto = count.min(col as usize);
                if String::from_utf16(&line.encode_utf16().take(upto).collect::<Vec<_>>()).is_err()
                {
                    assert_eq!(out.len(), 2);
                } else {
                    let start = u32::try_from(upto).unwrap() + 6;
                    assert_eq!(
                        out[2]["params"]["diagnostics"][0]["range"],
                        span(1, start, start + 5),
                        "{doc:?} {col}"
                    );
                }
            }
        }
    }
}

#[test]
fn long_single_lines_with_sparse_multibyte_text_map_both_directions() {
    let source = format!(
        "/*{}*/ tw!(\"hover:flex item-center\")",
        "a".repeat(252) + &"🎯甲e\u{301}".repeat(142)
    );
    let out = exchange([
        init(),
        open(URI, &source),
        query("hover", URI, at(&source, "flex")),
        query("codeAction", URI, at(&source, "item-center")),
    ]);
    assert_eq!(
        out[1]["params"]["diagnostics"][0]["range"]["start"],
        at(&source, "item-center")
    );
    assert_eq!(out[2]["result"]["range"]["start"], at(&source, "hover"));
    assert_eq!(
        out[3]["result"][0]["edit"]["changes"][URI][0]["range"]["end"],
        at(&source, "\")")
    );
}
