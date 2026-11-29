#!/usr/bin/env python3
"""Live `wasmtime serve` E2E for the WASI P2 issues component (used by `suite_rust_wasip2`).

Usage: wasip2_serve_e2e.py <component.wasm>
"""

import http.client
import socket
import subprocess
import sys
import time

wasm_path = sys.argv[1]
with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]

addr = f"127.0.0.1:{port}"
proc = subprocess.Popen(
    ["wasmtime", "serve", "-S", "common", "--addr", addr, wasm_path],
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
)
try:
    deadline = time.monotonic() + 10.0
    ready = False
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate(timeout=2)
            raise RuntimeError(f"wasmtime serve exited early ({proc.returncode}): {err.decode('utf-8', 'replace')}")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                ready = True
                break
        except OSError:
            time.sleep(0.05)
    if not ready:
        raise RuntimeError(f"wasmtime serve failed to bind {addr} within 10s")

    # 1. Authenticated CBOR POST /rpc/issues.v1.Issues/List (empty CBOR map 0xa0) -> 200 application/cbor.
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    conn.request(
        "POST",
        "/rpc/issues.v1.Issues/List",
        body=b"\xa0",
        headers={
            "Content-Type": "application/cbor",
            "Authorization": "Bearer native-demo-bearer",
        },
    )
    resp = conn.getresponse()
    body = resp.read()
    assert resp.status == 200, f"expected 200, got {resp.status}: {body!r}"
    assert resp.getheader("content-type", "").startswith("application/cbor"), resp.getheaders()
    assert len(body) > 0, "expected non-empty CBOR issue list"

    # 2. Unauthenticated CBOR POST -> 401 protocol error.
    conn.request(
        "POST",
        "/rpc/issues.v1.Issues/List",
        body=b"\xa0",
        headers={
            "Content-Type": "application/cbor",
            "Origin": "http://127.0.0.1:8080",
        },
    )
    resp2 = conn.getresponse()
    _ = resp2.read()
    assert resp2.status == 401, f"expected 401, got {resp2.status}"

    # 3. OPTIONS CORS preflight -> 204 No Content with Access-Control-Allow-Origin.
    conn.request(
        "OPTIONS",
        "/rpc/issues.v1.Issues/List",
        headers={
            "Origin": "http://127.0.0.1:8080",
            "Access-Control-Request-Method": "POST",
        },
    )
    resp3 = conn.getresponse()
    body3 = resp3.read()
    assert resp3.status == 204, f"expected 204, got {resp3.status}: {body3!r}"
    assert resp3.getheader("access-control-allow-origin") == "http://127.0.0.1:8080", resp3.getheaders()

    # 4. > 64 KiB response body via stateless FixtureBlob (CBOR u32(98304) = 0x1a00018000) -> 200.
    conn.request(
        "POST",
        "/rpc/wasi.v1.Fixture/Blob",
        body=b"\x1a\x00\x01\x80\x00",
        headers={
            "Content-Type": "application/cbor",
            "Authorization": "Bearer native-demo-bearer",
        },
    )
    resp4 = conn.getresponse()
    body4 = resp4.read()
    assert resp4.status == 200, f"expected 200 for 96 KiB blob, got {resp4.status}"
    assert len(body4) > 96 * 1024, f"expected > 96 KiB CBOR blob, got {len(body4)} bytes"

    # 5. Chunked request body (Transfer-Encoding: chunked) -> 200.
    conn.putrequest("POST", "/rpc/issues.v1.Issues/List")
    conn.putheader("Content-Type", "application/cbor")
    conn.putheader("Authorization", "Bearer native-demo-bearer")
    conn.putheader("Transfer-Encoding", "chunked")
    conn.endheaders()
    conn.send(b"1\r\n\xa0\r\n0\r\n\r\n")
    resp5 = conn.getresponse()
    body5 = resp5.read()
    assert resp5.status == 200, f"expected 200 for chunked body, got {resp5.status}: {body5!r}"
    assert len(body5) > 0

    # 6. Oversized body (> 1 MiB ServerConfig::max_body_bytes) -> 413 Payload Too Large + CORS.
    conn.request(
        "POST",
        "/rpc/issues.v1.Issues/List",
        body=b"\x00" * (1024 * 1024 + 64),
        headers={
            "Content-Type": "application/cbor",
            "Origin": "http://127.0.0.1:8080",
            "Authorization": "Bearer native-demo-bearer",
        },
    )
    resp6 = conn.getresponse()
    _ = resp6.read()
    assert resp6.status == 413, f"expected 413 for oversized body, got {resp6.status}"
    assert resp6.getheader("access-control-allow-origin") == "http://127.0.0.1:8080", resp6.getheaders()
    conn.close()
finally:
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
