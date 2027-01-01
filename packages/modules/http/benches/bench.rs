//! Criterion micro-benchmarks for `nativeview-http` (SSRF IPv4/IPv6 CIDR classification,
//! URL parsing, redirect resolution, and binary wire encode/decode of `HttpRequest`/`HttpResponse`).

#![allow(clippy::unwrap_used)]

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::codec::{ByteWriter, NvDecode, NvEncode};
    use nativeview_http::{
        HttpHeader, HttpRequest, HttpResponse, MAX_URL_BYTES, NdjsonParser, ResumeToken, SseParser,
        SsrfPolicy, is_ip_allowed, parse_http_date_ms, parse_url, resolve_redirect,
    };

    fn bench_http_hot_paths(c: &mut Criterion) {
        let ips = [
            IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
            IpAddr::V4(Ipv4Addr::new(100, 64, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V6(Ipv6Addr::new(0x2606, 0x2800, 0x0220, 0x0001, 0, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xFFFF, 0x7F00, 0x0001)),
            IpAddr::V6(Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1)),
        ];

        c.bench_function("http_ssrf_classify_6_ips", |b| {
            b.iter(|| {
                let mut allowed = 0u32;
                for &ip in black_box(&ips) {
                    if is_ip_allowed(ip, SsrfPolicy::BlockNonGlobal) {
                        allowed += 1;
                    }
                }
                black_box(allowed)
            });
        });

        let sample_url = "https://api.nativeview.org:8443/v1/docs/search?q=camera&limit=20";
        c.bench_function("http_parse_url", |b| {
            b.iter(|| {
                let parsed = parse_url(black_box(sample_url), MAX_URL_BYTES as usize)
                    .expect("valid sample URL");
                black_box(parsed.port)
            });
        });

        let base = parse_url(sample_url, MAX_URL_BYTES as usize).expect("base URL");
        c.bench_function("http_resolve_redirect", |b| {
            b.iter(|| {
                let next = resolve_redirect(
                    black_box(&base),
                    black_box("/v2/docs/search?q=camera"),
                    MAX_URL_BYTES as usize,
                )
                .expect("valid redirect");
                black_box(next.path_and_query.len())
            });
        });

        let mut req = HttpRequest::post(sample_url, vec![0xA5; 128]);
        req.headers = vec![
            HttpHeader {
                name: "Content-Type".into(),
                value: "application/cbor".into(),
            },
            HttpHeader {
                name: "Accept".into(),
                value: "application/cbor".into(),
            },
        ];
        req.timeout_ms = 15_000;
        req.max_response_bytes = 1024 * 1024;
        req.follow_redirects = false;
        let resp = HttpResponse {
            status: 200,
            headers: vec![HttpHeader {
                name: "Content-Type".into(),
                value: "application/cbor".into(),
            }],
            body: vec![0x5A; 256],
            final_url: sample_url.to_owned(),
            protocol: nativeview_http::HttpProtocol::Http11,
            metrics: None,
        };

        c.bench_function("http_wire_codec_roundtrip", |b| {
            let mut buf = ByteWriter::with_capacity(1024);
            b.iter(|| {
                buf.clear();
                NvEncode::encode(black_box(&req), &mut buf).expect("encode req");
                let dec_req =
                    HttpRequest::decode_exact(black_box(buf.as_slice())).expect("decode req");
                buf.clear();
                NvEncode::encode(black_box(&resp), &mut buf).expect("encode resp");
                let dec_resp =
                    HttpResponse::decode_exact(black_box(buf.as_slice())).expect("decode resp");
                black_box((dec_req.body.len(), dec_resp.body.len()))
            });
        });

        let sse_sample =
            b"event: token\nid: 1\ndata: hello world\n\nevent: token\nid: 2\ndata: streaming\n\n";
        c.bench_function("http_sse_parse_2_events", |b| {
            b.iter(|| {
                let mut p = SseParser::new();
                p.push_bytes(black_box(sse_sample));
                let mut count = 0usize;
                while p.next_event().is_some() {
                    count += 1;
                }
                black_box(count)
            });
        });

        let ndjson_sample = b"{\"id\":1,\"text\":\"hello\"}\n{\"id\":2,\"text\":\"world\"}\n";
        c.bench_function("http_ndjson_parse_2_lines", |b| {
            b.iter(|| {
                let mut p = NdjsonParser::new(4096);
                p.push_bytes(black_box(ndjson_sample)).expect("benchmark setup");
                let mut count = 0usize;
                while p.next_line().is_some() {
                    count += 1;
                }
                black_box(count)
            });
        });

        let token = ResumeToken {
            url: sample_url.to_owned(),
            etag: Some("\"etag-v1\"".into()),
            last_modified: Some("Sun, 06 Nov 1994 08:49:37 GMT".into()),
            bytes_written: 1_048_576,
            temp_path: "/tmp/file.nvpart".into(),
            dest_path: "/tmp/file.bin".into(),
            total_bytes: Some(8_388_608),
            service_task: None,
        };
        c.bench_function("http_resume_token_cbor_roundtrip", |b| {
            b.iter(|| {
                let enc = black_box(&token).encode_cbor().expect("benchmark setup");
                let dec = ResumeToken::decode_cbor(black_box(&enc)).expect("benchmark setup");
                black_box(dec.bytes_written)
            });
        });

        c.bench_function("http_date_parse_imf", |b| {
            b.iter(|| {
                black_box(parse_http_date_ms(black_box(
                    "Sun, 06 Nov 1994 08:49:37 GMT",
                )))
            });
        });
    }

    criterion_group!(benches, bench_http_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
