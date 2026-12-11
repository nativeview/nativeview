//! Criterion micro-benchmarks for `nativeview-http` (SSRF IPv4/IPv6 CIDR classification,
//! URL parsing, redirect resolution, and binary wire encode/decode of `HttpRequest`/`HttpResponse`).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::codec::{ByteWriter, NvDecode, NvEncode};
    use nativeview_http::{
        HttpHeader, HttpMethod, HttpRequest, HttpResponse, MAX_URL_BYTES, SsrfPolicy,
        is_ip_allowed, parse_url, resolve_redirect,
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

        let req = HttpRequest {
            method: HttpMethod::Post,
            url: sample_url.to_owned(),
            headers: vec![
                HttpHeader {
                    name: "Content-Type".into(),
                    value: "application/cbor".into(),
                },
                HttpHeader {
                    name: "Accept".into(),
                    value: "application/cbor".into(),
                },
            ],
            body: vec![0xA5; 128],
            timeout_ms: 15_000,
            max_response_bytes: 1024 * 1024,
            follow_redirects: false,
        };
        let resp = HttpResponse {
            status: 200,
            headers: vec![HttpHeader {
                name: "Content-Type".into(),
                value: "application/cbor".into(),
            }],
            body: vec![0x5A; 256],
            final_url: sample_url.to_owned(),
        };

        c.bench_function("http_wire_codec_roundtrip", |b| {
            let mut buf = ByteWriter::with_capacity(1024);
            b.iter(|| {
                buf.clear();
                NvEncode::encode(black_box(&req), &mut buf).expect("encode req");
                let dec_req = HttpRequest::decode_exact(black_box(buf.as_slice())).expect("decode req");
                buf.clear();
                NvEncode::encode(black_box(&resp), &mut buf).expect("encode resp");
                let dec_resp = HttpResponse::decode_exact(black_box(buf.as_slice())).expect("decode resp");
                black_box((dec_req.body.len(), dec_resp.body.len()))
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
