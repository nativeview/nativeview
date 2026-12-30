//! Positive-controlled `CountingAlloc` zero-allocation guards for `nativeview-http`
//! SSRF classification and header validation hot paths.

use std::hint::black_box;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use nativeview_http::policy::lists_header;
use nativeview_http::{
    HttpMethod, ORIGIN_BOUND_HEADERS, SseParser, SsrfPolicy, is_ip_allowed, validate_header_name,
    validate_header_value,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_http::{NdjsonParser, parse_http_date_ms};
use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

fn confirm_counting_allocator() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 alloc"
    );
}

#[test]
fn ssrf_and_header_validation_hot_paths_allocate_zero_bytes() {
    confirm_counting_allocator();
    let ips = [
        IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
        IpAddr::V4(Ipv4Addr::new(100, 64, 1, 1)),
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V6(Ipv4Addr::new(169, 254, 169, 254).to_ipv6_mapped()),
        IpAddr::V6(Ipv6Addr::new(0x0064, 0xFF9B, 0, 0, 0, 0, 0x7F00, 0x0001)),
        IpAddr::V6(Ipv6Addr::new(0x2606, 0x2800, 0x0220, 0x0001, 0, 0, 0, 1)),
    ];

    let (_, allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            for &ip in black_box(&ips) {
                black_box(is_ip_allowed(ip, SsrfPolicy::BlockNonGlobal));
                black_box(is_ip_allowed(ip, SsrfPolicy::AllowLoopback));
            }
            let _ = black_box(validate_header_name("Authorization"));
            let _ = black_box(validate_header_value("Bearer abcdef0123456789"));
            for name in ["Authorization", "If-None-Match", "X-Trace-Id"] {
                black_box(lists_header(&ORIGIN_BOUND_HEADERS, black_box(name)));
            }
            black_box(HttpMethod::Options.as_str());
        }
    });
    assert_eq!(
        allocs, 0,
        "SSRF & header validation hot paths must allocate 0 bytes, observed {allocs}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn http_date_parser_allocates_zero_bytes_and_matches_rfc9110() {
    confirm_counting_allocator();
    let (res, allocs) = count_allocs(|| {
        let mut last = None;
        for _ in 0..1_000 {
            last = black_box(parse_http_date_ms(black_box(
                "Sun, 06 Nov 1994 08:49:37 GMT",
            )));
            black_box(parse_http_date_ms(black_box(
                "Sunday, 06-Nov-94 08:49:37 GMT",
            )));
            black_box(parse_http_date_ms(black_box("Sun Nov  6 08:49:37 1994")));
        }
        last
    });
    assert_eq!(res, Some(784_111_777_000));
    assert_eq!(
        allocs, 0,
        "parse_http_date_ms must allocate 0 bytes, observed {allocs}"
    );
}

#[test]
fn sse_parser_steady_state_allocates_zero_bytes() {
    confirm_counting_allocator();

    // Warm up line_buf capacity once, then verify steady-state comments + split UTF-8
    // completion allocate zero bytes (no chunk-wide `.concat()`, no `mem::take` reallocation).
    let mut sse = SseParser::new();
    sse.try_push_bytes(b": warmup-comment-buffer-capacity-padding-1234567890\r\n")
        .unwrap();
    let crab = "🦀".as_bytes();
    let (_, sse_allocs) = count_allocs(|| {
        for _ in 0..500 {
            sse.try_push_bytes(black_box(b": keepalive ")).unwrap();
            sse.try_push_bytes(black_box(&crab[..2])).unwrap();
            sse.try_push_bytes(black_box(&crab[2..])).unwrap();
            sse.try_push_bytes(black_box(b"\r\n")).unwrap();
        }
    });
    assert_eq!(
        sse_allocs, 0,
        "steady-state SseParser keepalive + split UTF-8 must allocate 0 bytes, observed {sse_allocs}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn ndjson_parser_steady_state_allocates_zero_bytes() {
    confirm_counting_allocator();
    // Warm up NdjsonParser line buffer once, then verify steady-state blank lines allocate 0 bytes.
    let mut ndjson = NdjsonParser::new(1024);
    ndjson
        .push_bytes(b"                                                                \r\n")
        .unwrap();
    let (_, ndjson_allocs) = count_allocs(|| {
        for _ in 0..500 {
            ndjson.push_bytes(black_box(b"   \r\n\n\t  \n")).unwrap();
        }
    });
    assert_eq!(
        ndjson_allocs, 0,
        "steady-state NdjsonParser blank-line scanning must allocate 0 bytes, observed {ndjson_allocs}"
    );
}
