use super::*;

#[test]
fn headers_are_bounded_ascii_and_lengths_are_unsigned_decimal_bytes() {
    use std::io::ErrorKind::{InvalidData, UnexpectedEof};
    for head in [
        "Content-Length: +2",
        "Content-Length: -2",
        "Content-Length: 0x02",
        "Content-Length: 33554433",
        "Content-Length: 18446744073709551616",
        "Content-Length: 2\r\ncontent-length: 2",
        "Content-Length: 2\r\ngarbage",
        "Content-Length: 2\r\nX-Invalid: 雪",
        "Content-Length: 2\r\n: empty",
        "Content-Length: 2\r\nContent-Type: application/vscode-jsonrpc; charset=utf-16",
        "Content-Length: 2\r\nX-Test: \0",
        "Content-Length: 2\r",
        &format!("Content-Length: 2\r\nX-Test: {}", "a".repeat(8192)),
    ] {
        let wire = format!("{head}\r\n\r\n{{}}");
        assert_eq!(
            read_frame(&mut wire.as_bytes()).unwrap_err().kind(),
            InvalidData,
            "{head}"
        );
    }
    for bytes in [
        "Content-Length: 1",
        "Content-Length: 2\r\n",
        "Content-Length: 4\r\n\r\n雪",
    ] {
        assert_eq!(
            read_frame(&mut bytes.as_bytes()).unwrap_err().kind(),
            UnexpectedEof
        );
    }
    let mut valid =
        "cONTent-length: 3\r\nContent-Type: application/vscode-jsonrpc; charset=UTF8\r\n\r\n雪"
            .as_bytes();
    assert_eq!(read_frame(&mut valid).unwrap().unwrap(), "雪".as_bytes());
}

#[test]
fn lifecycle_validation_and_cancellation_do_not_mutate_future_requests() {
    let out = exchange([
        open(URI, "tw!(\"flex\")"),
        query("hover", URI, pos(0, 5)),
        init(),
        init(),
        query("hover", URI, pos(0, 5)),
        json!({"method":"$/cancelRequest","params":{"id":"hover"}}),
        json!({"method":"shutdown"}),
        json!({"method":"exit","id":9}),
        open(URI, "tw!(\"flex\")"),
        query("hover", URI, pos(0, 5)),
        json!({"method":"textDocument/hover","params":{},"id":2}),
        json!({"method":"textDocument/didClose","id":3,"params":{"textDocument":{"uri":URI}}}),
        json!({"method":"shutdown","id":4}),
        query("hover", URI, pos(0, 5)),
        json!({"method":"exit"}),
    ]);
    assert_eq!(out.len(), 11, "{out:?}");
    assert_eq!(out[0]["error"]["code"], -32002);
    assert_eq!(out[1]["result"]["capabilities"]["textDocumentSync"], 2);
    assert_eq!(out[2]["error"]["code"], -32600);
    assert_eq!(out[3]["result"], Value::Null);
    assert_eq!(out[4]["error"]["code"], -32600);
    assert_eq!(out[5]["method"], "textDocument/publishDiagnostics");
    assert_eq!(out[6]["result"]["range"], span(0, 5, 9));
    assert_eq!(out[7]["error"]["code"], -32602);
    assert_eq!(out[8]["error"]["code"], -32600);
    assert_eq!(out[9]["result"], Value::Null);
    assert_eq!(out[10]["error"]["code"], -32600);
}

#[test]
fn malformed_payloads_are_framed_errors_and_recover_at_the_next_boundary() {
    let mut wire = Vec::new();
    for payload in [
        "{",
        "null",
        "[]",
        "true",
        r#"{"jsonrpc":"1.0","id":9,"method":"initialize"}"#,
        r#"{"jsonrpc":"2.0","id":[],"method":"initialize"}"#,
        r#"{"jsonrpc":"2.0","id":1.25,"method":"initialize"}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
    ] {
        write_frame(&mut wire, payload).unwrap();
    }
    let mut response = Vec::new();
    assert_eq!(
        serve_stream(&mut wire.as_slice(), &mut response).unwrap(),
        0
    );
    let mut bytes = response.as_slice();
    for code in [-32700, -32600, -32600, -32600, -32600, -32600, -32600] {
        let msg: Value = serde_json::from_slice(&read_frame(&mut bytes).unwrap().unwrap()).unwrap();
        assert_eq!(msg["error"]["code"], code);
    }
    let ok: Value = serde_json::from_slice(&read_frame(&mut bytes).unwrap().unwrap()).unwrap();
    assert_eq!(ok["result"]["serverInfo"]["name"], "nativeview-lsp");
    assert!(bytes.is_empty());
}
