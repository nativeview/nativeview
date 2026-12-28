//! NativeView language server. Diagnostics and edits use full-document synchronization.
mod preview;
mod server;
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

fn frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length = None;
    let mut budget = 8192_u64;
    loop {
        let mut line = String::new();
        let n = input.by_ref().take(budget).read_line(&mut line)?;
        if n == 0 && budget == 8192 {
            return Ok(None);
        }
        if !line.ends_with('\n') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        budget -= n as u64;
        if line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            if length.is_some() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| io::ErrorKind::InvalidData)?,
            );
        }
    }
    let size = length
        .filter(|&n| n <= 32 * 1024 * 1024)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

fn main() -> io::Result<()> {
    let (mut input, mut out) = (io::stdin().lock(), io::stdout().lock());
    let mut server = server::Server::default();
    while let Some(bytes) = frame(&mut input)? {
        let response = match serde_json::from_slice::<Value>(&bytes) {
            Ok(m) if m["method"] == "exit" => {
                if !server.shutdown {
                    std::process::exit(1)
                }
                break;
            }
            Ok(m) => server.receive(m),
            Err(_) => Some(json!({"id":null,"error":{"code":-32700,"message":"Parse error"}})),
        };
        if let Some(mut response) = response {
            response["jsonrpc"] = json!("2.0");
            let body = response.to_string();
            write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
            out.flush()?;
        }
    }
    Ok(())
}
