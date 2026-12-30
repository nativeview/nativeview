#![cfg(feature = "server")]

use nativeview_lsp::{read_frame, serve_stream, write_frame};
use serde_json::{Value, json};

#[path = "session/language.rs"]
mod language;
#[path = "session/protocol.rs"]
mod protocol;
#[path = "session/regressions.rs"]
mod regressions;
#[path = "session/stress.rs"]
mod stress;

const URI: &str = "file:///app.rs";

fn exchange(messages: impl IntoIterator<Item = Value>) -> Vec<Value> {
    let mut input = Vec::new();
    for mut message in messages {
        message["jsonrpc"] = json!("2.0");
        write_frame(&mut input, &message.to_string()).expect("encode request frame");
    }
    let mut output = Vec::new();
    assert_eq!(
        serve_stream(&mut input.as_slice(), &mut output).expect("serve framed requests"),
        0
    );
    let mut bytes = output.as_slice();
    let mut replies = Vec::new();
    while let Some(payload) = read_frame(&mut bytes).expect("read response frame") {
        let reply: Value = serde_json::from_slice(&payload).expect("decode JSON response");
        assert_eq!(reply["jsonrpc"], "2.0");
        replies.push(reply);
    }
    replies
}

fn init() -> Value {
    json!({"method":"initialize","id":0})
}

fn open(uri: &str, text: &str) -> Value {
    json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"text":text,"version":1}}})
}

fn change(uri: &str, version: i32, changes: Value) -> Value {
    json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":changes}})
}

fn close(uri: &str) -> Value {
    json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}})
}

fn query(method: &str, uri: &str, pos: Value) -> Value {
    json!({"id":method,"method":format!("textDocument/{method}"),"params":{"textDocument":{"uri":uri},"position":pos,"range":{"start":pos,"end":pos}}})
}

fn pos(line: u32, character: u32) -> Value {
    json!({"line":line,"character":character})
}

fn span(line: u32, start: u32, end: u32) -> Value {
    json!({"start":pos(line,start),"end":pos(line,end)})
}

#[test]
fn edits_use_the_previous_result_and_publish_only_the_final_version() {
    let out = exchange([
        init(),
        open(URI, "old"),
        change(
            URI,
            3,
            json!([
                {"text":"界\r\n😀tw!(\"flex\")"},
                {"range":span(1,2,2),"text":"中\r"},
                {"range":span(2,5,9),"text":"hover:flex"},
                {"range":span(2,5,10),"text":"hovre"},
                {"range":{"start":pos(0,1),"end":pos(2,0)},"text":"😀"}
            ]),
        ),
        query("codeAction", URI, pos(0, 9)),
        close(URI),
    ]);
    assert_eq!(out.len(), 5);
    assert_eq!(out[2]["params"]["diagnostics"][0]["range"], span(0, 8, 13));
    assert_eq!(out[2]["params"]["version"], 3);
    assert_eq!(
        out[3]["result"][0]["edit"]["changes"][URI][0],
        json!({"range":span(0,8,13),"newText":"hover"})
    );
    assert_eq!(out[4]["params"]["diagnostics"], json!([]));
}

#[test]
fn invalid_batches_are_atomic_and_versions_cannot_resurrect_closed_documents() {
    let source = "😀tw!(\"flex\")";
    let mut messages = vec![init(), open(URI, source)];
    for invalid in [
        json!({"range":span(0,1,1),"text":"bad"}),
        json!({"range":span(0,9,8),"text":"bad"}),
        json!({"range":span(1,0,0),"text":"bad"}),
        json!({"range":null,"text":"bad"}),
        json!({"range":span(0,0,2),"rangeLength":1,"text":"bad"}),
        json!({"text":17}),
    ] {
        messages.push(change(
            URI,
            2,
            json!([{"range":span(0,7,11),"text":"grid"},invalid]),
        ));
    }
    messages.extend([
        change(URI, 2, json!([])),
        query("hover", URI, pos(0, 8)),
        change(URI, 2, json!([{"range":span(0,7,11),"text":"grid"}])),
        change(URI, 1, json!([{"text":""}])),
        change(URI, 2, json!([{"text":""}])),
        query("hover", URI, pos(0, 9)),
        close(URI),
        change(URI, 3, json!([{"text":source}])),
        query("hover", URI, pos(0, 8)),
    ]);
    let out = exchange(messages);
    assert_eq!(out.len(), 7, "{out:#?}");
    assert!(
        out[2]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .starts_with("flex")
    );
    assert!(
        out[4]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .starts_with("grid")
    );
    assert_eq!(out[6]["result"], Value::Null);
}

#[test]
fn equivalent_file_uris_share_the_open_buffer_but_opaque_uris_stay_distinct() {
    for (opened, alias) in [
        ("file:///c%3A/dir/A%20B.rs", "file:///C:/dir/./A B.rs"),
        (
            "file:///Users/%E9%9B%AA/a.rs",
            "file://localhost/Users/雪/sub/../a.rs",
        ),
        ("file://SERVER/share/abc.rs", "file://server/share/%61bc.rs"),
    ] {
        let out = exchange([
            init(),
            open(opened, "tw!(\"flex\")"),
            query("hover", alias, pos(0, 5)),
            change(
                alias,
                2,
                json!([{"range":span(0,5,9),"text":"item-center"}]),
            ),
            query("codeAction", opened, pos(0, 5)),
            close(alias),
            query("hover", opened, pos(0, 5)),
        ]);
        assert_eq!(out[2]["result"]["range"], span(0, 5, 9));
        assert_eq!(out[3]["params"]["uri"], opened);
        assert_eq!(
            out[4]["result"][0]["edit"]["changes"][opened][0]["newText"],
            "items-center"
        );
        assert_eq!(out[5]["params"]["uri"], opened);
        assert_eq!(out[6]["result"], Value::Null);
    }
    for (a, b) in [
        ("untitled:A", "untitled:%41"),
        ("file:///a%23b", "file:///a#b"),
        ("file:///a%2fb", "file:///a/b"),
        ("file:///X", "file:///x"),
    ] {
        let out = exchange([
            init(),
            open(a, "tw!(\"flex\")"),
            query("hover", b, pos(0, 5)),
        ]);
        assert_eq!(out[2]["result"], Value::Null);
    }
}

fn at(src: &str, needle: &str) -> Value {
    let (prefix, _) = src
        .split_once(needle)
        .expect("fixture contains the requested text");
    let line = prefix.matches('\n').count();
    let col = prefix
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .encode_utf16()
        .count();
    json!({"line":line,"character":col})
}
