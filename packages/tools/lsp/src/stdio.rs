//! Canonical stdio `Content-Length` JSON-RPC 2.0 transport shared by `nativeview-lsp` and
//! `nv lsp`.

use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};

use serde_json::{Value, json};

use crate::server::Server;

const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

/// Reads one `Content-Length` framed JSON-RPC payload, returning `Ok(None)` on clean EOF.
///
/// Distinguishes truncated headers/bodies (`UnexpectedEof`) from malformed or oversized headers
/// (`InvalidData`).
pub fn read_frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut header_bytes = 0usize;
    let mut content_length: Option<usize> = None;

    loop {
        let mut line = String::new();
        let remaining = MAX_HEADER_BYTES.saturating_sub(header_bytes) as u64;
        let n = input.by_ref().take(remaining).read_line(&mut line)?;
        if n == 0 {
            if header_bytes == 0 {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated LSP header before body",
            ));
        }
        if !line.ends_with('\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "LSP header exceeded 8 KiB limit or lacked newline",
            ));
        }
        header_bytes += n;

        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((key, value)) = trimmed.split_once(':')
            && key.trim().eq_ignore_ascii_case("Content-Length")
        {
            if content_length.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate Content-Length header",
                ));
            }
            let parsed = value.trim().parse::<usize>().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length value")
            })?;
            content_length = Some(parsed);
        }
    }

    let size = content_length.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length header")
    })?;
    if size > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("LSP payload length {size} exceeds 32 MiB limit"),
        ));
    }
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Writes one `Content-Length` framed JSON-RPC payload and flushes immediately.
pub fn write_frame(out: &mut impl Write, body: &str) -> io::Result<()> {
    write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    out.flush()
}

/// Drives one LSP session over arbitrary buffered streams and returns the LSP process exit code
/// (`0` after `shutdown` + `exit` or clean EOF, `1` on premature `exit` before `shutdown`).
pub fn serve_stream(input: &mut impl BufRead, out: &mut impl Write) -> io::Result<i32> {
    let mut server = Server::default();
    while let Some(bytes) = read_frame(input)? {
        let response = match serde_json::from_slice::<Value>(&bytes) {
            Ok(m) if m["method"] == "exit" => {
                return Ok(if server.shutdown { 0 } else { 1 });
            }
            Ok(m) => server.receive(m),
            Err(_) => Some(json!({
                "id": null,
                "error": {"code": -32700, "message": "Parse error"},
            })),
        };
        if let Some(mut response) = response {
            response["jsonrpc"] = json!("2.0");
            write_frame(out, &response.to_string())?;
        }
    }
    Ok(0)
}

/// Runs the NativeView Language Server over process stdin/stdout, writing transport errors
/// exclusively to stderr so stdout LSP framing stays intact.
#[must_use]
pub fn run_stdio() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = BufReader::new(stdin.lock());
    let mut out = BufWriter::new(stdout.lock());
    match serve_stream(&mut input, &mut out) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("nativeview-lsp: {err}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(messages: &[Value]) -> Vec<u8> {
        let mut wire = Vec::new();
        for msg in messages {
            write_frame(&mut wire, &msg.to_string()).expect("write frame");
        }
        wire
    }

    fn unframe(mut bytes: &[u8]) -> Vec<Value> {
        let mut out = Vec::new();
        while let Some(raw) = read_frame(&mut bytes).expect("read frame") {
            out.push(serde_json::from_slice(&raw).expect("valid JSON"));
        }
        out
    }

    #[test]
    fn serve_stream_handles_server_info_border_radius_hover_notifications_and_eof() {
        let src = "view! { Node(class: \"rounded-lg\") }";
        let col = src.find("rounded").expect("needle");
        let uri = "file:///demo.rs";
        let input = frame(&[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            json!({"jsonrpc":"2.0","method":"$/setTrace","params":{"value":"off"}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"text":src,"version":1}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":0,"character":col}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ]);

        let mut out = Vec::new();
        assert_eq!(serve_stream(&mut Cursor::new(input), &mut out).expect("serve"), 0);
        let frames = unframe(&out);
        assert_eq!(frames.len(), 4, "frames={frames:?}");
        assert_eq!(frames[0]["result"]["serverInfo"]["name"], "nativeview-lsp");
        assert_eq!(frames[1]["method"], "textDocument/publishDiagnostics");
        assert!(
            frames[2]["result"]["contents"]["value"]
                .as_str()
                .unwrap_or("")
                .contains("border-radius:")
        );
        assert_eq!(frames[3], json!({"jsonrpc":"2.0","id":3,"result":null}));
    }

    #[test]
    fn read_frame_distinguishes_unexpected_eof_from_invalid_data() {
        let mut truncated_header = Cursor::new(b"Content-Length: 10\r\n");
        assert_eq!(
            read_frame(&mut truncated_header)
                .expect_err("truncated header")
                .kind(),
            io::ErrorKind::UnexpectedEof
        );

        let mut truncated_body = Cursor::new(b"Content-Length: 10\r\n\r\nhi");
        assert_eq!(
            read_frame(&mut truncated_body)
                .expect_err("truncated body")
                .kind(),
            io::ErrorKind::UnexpectedEof
        );

        let mut missing_len = Cursor::new(b"Content-Type: application/json\r\n\r\n");
        assert_eq!(
            read_frame(&mut missing_len)
                .expect_err("missing Content-Length")
                .kind(),
            io::ErrorKind::InvalidData
        );

        let mut clean_eof = Cursor::new(b"");
        assert!(read_frame(&mut clean_eof).expect("clean eof").is_none());
    }
}
