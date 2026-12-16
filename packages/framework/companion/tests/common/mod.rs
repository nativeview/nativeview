//! Shared minimal `nv_guest` v1 `.wasm` builders and local loopback HTTP manifest server for
//! `nativeview-companion` integration tests.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nativeview_abi::{NV_GUEST_ABI_VERSION, NV_HOST_LOG_INFO};
use nativeview_guest_wasm::manifest::sha256_hex;
use nativeview_tables::tables::core_tables_schema_hash;

fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

/// Builds a minimal valid `nv_guest` v1 `.wasm` binary that passes ABI handshake, logs a
/// message via `nv_host_log` during `nv_guest_create`, and optionally traps (`unreachable`) on
/// `nv_guest_render` when `trap_on_render` is `true`.
pub fn build_test_guest_wasm(log_msg: &str, trap_on_render: bool) -> Vec<u8> {
    let abi_version = NV_GUEST_ABI_VERSION;
    let schema_hash = core_tables_schema_hash();
    let msg_bytes = log_msg.as_bytes();
    let msg_ptr: i64 = 256;

    let mut out = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

    // Type section:
    // 0: (i32) -> i32                       [abi_info, alloc]
    // 1: (i32, i32) -> ()                   [free]
    // 2: (i32, i32, i32, i32, i32) -> i32   [create]
    // 3: (i32) -> ()                        [destroy]
    // 4: (i32, i64) -> i64                  [render, collect_overrides]
    // 5: (i32, i32, i32) -> i32             [dispatch]
    // 6: (i32) -> i64                       [drain_captures, snapshot]
    // 7: (i32, i64, i32) -> i64             [tick]
    // 8: (i32, i32, i32, i32) -> i32        [set_props]
    // 9: (i32, i32, i64, i32, i32, i32, i32) -> i32 [direct_msg]
    // 10: (i32, i32, i32) -> ()             [nv_host_log import]
    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),
        (&[0x7F, 0x7F], &[]),
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]),
        (&[0x7F, 0x7E], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]),
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7F], &[]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    section(1, &ts, &mut out);

    // Import section: func 0 = nv_host::nv_host_log (type 10)
    let mut is = Vec::new();
    leb_u32(1, &mut is);
    leb_u32(7, &mut is);
    is.extend_from_slice(b"nv_host");
    leb_u32(11, &mut is);
    is.extend_from_slice(b"nv_host_log");
    is.push(0x00); // func import
    leb_u32(10, &mut is);
    section(2, &is, &mut out);

    // Function section: indices 1..=13
    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
    let mut fs = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs);
    for &t in fn_types {
        leb_u32(t, &mut fs);
    }
    section(3, &fs, &mut out);

    // Memory section: 1 page (64 KiB)
    section(5, &[0x01, 0x00, 0x01], &mut out);

    // Export section
    let exports: &[(&str, u8, u32)] = &[
        ("memory", 0x02, 0),
        ("nv_guest_abi_info", 0x00, 1),
        ("nv_hybrid_alloc", 0x00, 2),
        ("nv_hybrid_free", 0x00, 3),
        ("nv_guest_create", 0x00, 4),
        ("nv_guest_destroy", 0x00, 5),
        ("nv_guest_render", 0x00, 6),
        ("nv_guest_dispatch", 0x00, 7),
        ("nv_guest_drain_captures", 0x00, 8),
        ("nv_guest_tick", 0x00, 9),
        ("nv_guest_collect_overrides", 0x00, 10),
        ("nv_guest_set_props", 0x00, 11),
        ("nv_guest_snapshot", 0x00, 12),
        ("nv_guest_direct_msg", 0x00, 13),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    section(7, &es, &mut out);

    // Code section (13 bodies)
    // 1: abi_info(out_ptr)
    let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(abi_version as i64, &mut b_abi);
    b_abi.extend_from_slice(&[
        0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42,
    ]);
    leb_i64(schema_hash as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);

    // 2: alloc(len) -> 1024
    let mut b_alloc = vec![0x00, 0x41];
    leb_i64(1024, &mut b_alloc);
    b_alloc.push(0x0B);

    // 4: create(...) -> call nv_host_log(INFO, msg_ptr, msg_len); return 1
    let mut b_create = vec![0x00];
    if !msg_bytes.is_empty() {
        b_create.push(0x41);
        leb_i64(NV_HOST_LOG_INFO as i64, &mut b_create);
        b_create.push(0x41);
        leb_i64(msg_ptr, &mut b_create);
        b_create.push(0x41);
        leb_i64(msg_bytes.len() as i64, &mut b_create);
        b_create.extend_from_slice(&[0x10, 0x00]); // call func 0 (nv_host_log)
    }
    b_create.extend_from_slice(&[0x41, 0x01, 0x0B]);

    // 6: render(handle, frame) -> trap or 0
    let b_render = if trap_on_render {
        vec![0x00, 0x00, 0x0B] // unreachable
    } else {
        vec![0x00, 0x42, 0x00, 0x0B]
    };

    let bodies = vec![
        b_abi,
        b_alloc,
        vec![0x00, 0x0B],             // free
        b_create,                     // create
        vec![0x00, 0x0B],             // destroy
        b_render,                     // render
        vec![0x00, 0x41, 0x00, 0x0B], // dispatch
        vec![0x00, 0x42, 0x00, 0x0B], // drain_captures
        vec![0x00, 0x42, 0x00, 0x0B], // tick
        vec![0x00, 0x42, 0x00, 0x0B], // collect_overrides
        vec![0x00, 0x41, 0x00, 0x0B], // set_props
        vec![0x00, 0x42, 0x00, 0x0B], // snapshot
        vec![0x00, 0x41, 0x00, 0x0B], // direct_msg
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(&b);
    }
    section(10, &cs, &mut out);

    // Data section: place `log_msg` at offset `msg_ptr` in memory 0.
    if !msg_bytes.is_empty() {
        let mut ds = Vec::new();
        leb_u32(1, &mut ds); // 1 segment
        ds.push(0x00); // active segment for memory 0
        ds.push(0x41);
        leb_i64(msg_ptr, &mut ds);
        ds.push(0x0B);
        leb_u32(msg_bytes.len() as u32, &mut ds);
        ds.extend_from_slice(msg_bytes);
        section(11, &ds, &mut out);
    }

    out
}

/// Tiny loopback HTTP/1.1 server serving `/.well-known/nativeview.json` and `/guest.wasm`.
pub struct LocalManifestServer {
    pub base_url: String,
    stop: Arc<AtomicBool>,
    manifest_requested: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LocalManifestServer {
    pub fn spawn(app_name: &str, wasm_bytes: Vec<u8>) -> Self {
        Self::spawn_with_manifest_gate(app_name, wasm_bytes, Arc::new(AtomicBool::new(true)))
    }

    pub fn spawn_with_manifest_gate(app_name: &str, wasm_bytes: Vec<u8>, gate: Arc<AtomicBool>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("set nonblocking");
        let port = listener.local_addr().expect("local_addr").port();
        let base_url = format!("http://127.0.0.1:{port}");
        let sha = sha256_hex(&wasm_bytes);
        let manifest_json = format!(
            r#"{{
                "schema_version": 1,
                "app_id": "org.nativeview.test",
                "name": "{app_name}",
                "guest_abi_version": {abi},
                "asset_base": "{base_url}/",
                "routes": [
                    {{
                        "prefix": "/",
                        "wasm": {{
                            "url": "/guest.wasm",
                            "sha256": "{sha}",
                            "size_bytes": {len}
                        }}
                    }}
                ]
            }}"#,
            abi = NV_GUEST_ABI_VERSION,
            len = wasm_bytes.len()
        );

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let manifest_requested = Arc::new(AtomicBool::new(false));
        let requested = Arc::clone(&manifest_requested);
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0u8; 2048];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path == "/.well-known/nativeview.json" {
                            requested.store(true, Ordering::Release);
                            while !gate.load(Ordering::Acquire) && !stop_flag.load(Ordering::Acquire) {
                                thread::sleep(Duration::from_millis(2));
                            }
                            if stop_flag.load(Ordering::Acquire) {
                                break;
                            }
                            let body = manifest_json.as_bytes();
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(body);
                        } else if path == "/guest.wasm" {
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/wasm\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                wasm_bytes.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&wasm_bytes);
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url,
            stop,
            manifest_requested,
            handle: Some(handle),
        }
    }
}

impl LocalManifestServer {
    pub fn wait_for_manifest_request(&self) {
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !self.manifest_requested.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < until, "manifest request did not start");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for LocalManifestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
