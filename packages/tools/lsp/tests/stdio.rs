use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::process::{Command, Stdio};

fn session(messages: Vec<Value>) -> Vec<Value> {
    exchange(
        messages
            .into_iter()
            .map(|mut body| {
                body["jsonrpc"] = json!("2.0");
                body.to_string()
            })
            .collect(),
        0,
    )
}
fn exchange(messages: Vec<String>, exit: i32) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nativeview-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn nativeview-lsp");
    let mut stdin = child.stdin.take().expect("take child stdin");
    for body in messages {
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).expect("write LSP frame");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("wait nativeview-lsp");
    assert_eq!(output.status.code(), Some(exit));
    let mut data = &output.stdout[..];
    let mut out = vec![];
    while !data.is_empty() {
        let mut line = String::new();
        data.read_line(&mut line).expect("read header line");
        let n: usize = line
            .trim()
            .strip_prefix("Content-Length: ")
            .expect("Content-Length header")
            .parse()
            .expect("parse Content-Length");
        let mut bytes = vec![0; n + 2];
        data.read_exact(&mut bytes).expect("read LSP body");
        assert_eq!(&bytes[..2], b"\r\n");
        out.push(serde_json::from_slice(&bytes[2..]).expect("parse LSP JSON"));
    }
    out
}

#[test]
fn editor_roundtrip_has_utf16_ranges_and_only_repairs_the_variant() {
    let text = "/*😀*/ view!{ Node(class: \"hovre:flex bg-[#ff0000] items-ce\") }";
    let position = |word: &str| json!({"line":0,"character":text[..text.find(word).unwrap()].encode_utf16().count()});
    let uri = "file:///app.rs";
    let doc = json!({"uri":uri,"text":text,"version":1});
    let range = json!({"start":position("hovre"),"end":position(":flex")});
    let responses = session(vec![
        json!({"method":"initialize","id":0,"params":{}}),
        json!({"method":"textDocument/didOpen","params":{"textDocument":doc}}),
        json!({"method":"textDocument/codeAction","id":1,"params":{"textDocument":doc,"range":range}}),
        json!({"method":"textDocument/hover","id":2,"params":{"textDocument":doc,"position":position("#ff")}}),
        json!({"method":"textDocument/documentColor","id":3,"params":{"textDocument":doc}}),
        json!({"method":"textDocument/completion","id":4,"params":{"textDocument":doc,"position":position("\")")}}),
        json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":"tw!(\"flex\")"}]}}),
        json!({"method":"textDocument/didClose","params":{"textDocument":doc}}),
        json!({"method":"shutdown","id":5}),
        json!({"method":"exit"}),
    ]);
    assert_eq!(responses.len(), 9);
    assert_eq!(
        responses[0]["result"]["capabilities"]["textDocumentSync"],
        2
    );
    assert_eq!(responses[1]["params"]["diagnostics"][0]["range"], range);
    let actions = responses[2]["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(
        actions[0]["edit"]["changes"][uri][0],
        json!({"range":range,"newText":"hover"})
    );
    assert!(
        responses[3]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("#ff0000")
    );
    assert_eq!(
        responses[4]["result"][0]["color"],
        json!({"red":1.0,"green":0.0,"blue":0.0,"alpha":1.0})
    );
    assert!(
        responses[5]["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["label"] == "items-center")
    );
    for response in &responses[6..8] {
        assert_eq!(response["params"]["diagnostics"], json!([]));
    }
    assert_eq!(responses[8], json!({"jsonrpc":"2.0","id":5,"result":null}));
}

#[test]
fn partial_rust_and_surrogate_midpoints_are_safe() {
    let doc = json!({"uri":"file:///x","text":"😀 tw!(\"abc"});
    let out = session(vec![
        json!({"id":"init","method":"initialize"}),
        json!({"method":"textDocument/didOpen","params":{"textDocument":doc}}),
        json!({"method":"textDocument/hover","id":"h","params":{"textDocument":doc,"position":{"line":0,"character":1}}}),
        json!({"method":"bogus","id":"x"}),
        json!({"method":"shutdown","id":9}),
        json!({"method":"exit"}),
    ]);
    assert!(out[2]["result"].is_null());
    assert_eq!(out[3]["error"]["code"], -32601);
}

#[test]
fn variant_completion_keeps_the_utility_and_actions_clamp_eol() {
    let doc = json!({"uri":"file:///x","text":"tw!(\"hovre:flex\")\r\n"});
    let out = session(vec![
        json!({"method":"initialize","id":0}),
        json!({"method":"textDocument/didOpen","params":{"textDocument":doc}}),
        json!({"method":"textDocument/completion","id":1,"params":{"textDocument":doc,"position":{"line":0,"character":8}}}),
        json!({"method":"textDocument/codeAction","id":2,"params":{"textDocument":doc,"range":{"start":{"line":0,"character":10},"end":{"line":0,"character":10}}}}),
        json!({"method":"textDocument/codeAction","id":3,"params":{"textDocument":doc,"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":4294967295u32}}}}),
        json!({"method":"shutdown","id":4}),
        json!({"method":"exit"}),
    ]);
    let item = out[2]["result"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "hover:")
        .unwrap();
    assert_eq!(item["textEdit"]["range"]["end"]["character"], 11);
    assert_eq!(item["textEdit"]["newText"], "hover:");
    for r in &out[3..5] {
        assert_eq!(r["result"].as_array().unwrap().len(), 1)
    }
}

#[test]
fn protocol_lifecycle_and_recovery() {
    assert!(
        exchange(
            vec![json!({"jsonrpc":"2.0","method":"exit"}).to_string()],
            1
        )
        .is_empty()
    );
    let out = exchange(
        vec![
            "{".into(),
            json!({"id":8}).to_string(),
            json!({"jsonrpc":"2.0","method":"initialize","id":7}).to_string(),
            json!({"jsonrpc":"2.0","method":"shutdown","id":9}).to_string(),
            json!({"jsonrpc":"2.0","method":"initialize","id":10}).to_string(),
            json!({"jsonrpc":"2.0","method":"exit"}).to_string(),
        ],
        0,
    );
    assert_eq!(out[0]["error"]["code"], -32700);
    assert_eq!(out[1]["error"]["code"], -32600);
    assert_eq!(out[4]["error"]["code"], -32600);
}
