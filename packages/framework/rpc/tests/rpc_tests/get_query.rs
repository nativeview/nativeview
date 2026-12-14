//! Unit & edge-case tests for `nativeview_rpc::get_query` (base64url `?q=`, URL formatting,
//! `QueryCachePolicy`, and `xxh64` `ETag` / `If-None-Match`).

use nativeview_rpc::{
    decode_get_query_param, encode_get_query_param, encoded_base64url_len, format_etag_xxh64,
    format_rpc_get_url, if_none_match_matches, GetQueryError, QueryCachePolicy,
    DEFAULT_MAX_GET_QUERY_BYTES,
};

#[test]
fn base64url_roundtrip_all_lengths_and_binary_bytes() {
    assert_eq!(DEFAULT_MAX_GET_QUERY_BYTES, 2048);

    // Empty
    let empty_enc = encode_get_query_param(&[]);
    assert_eq!(empty_enc, "");
    assert_eq!(encoded_base64url_len(0), 0);
    assert_eq!(decode_get_query_param("q=", 64).unwrap(), Vec::<u8>::new());
    assert_eq!(decode_get_query_param("q", 64).unwrap(), Vec::<u8>::new());

    // 1, 2, 3, 4, 5, 6 bytes + all 256 byte values
    let all_bytes: Vec<u8> = (0u8..=255u8).collect();
    for len in [1usize, 2, 3, 4, 5, 6, 31, 32, 33, 256] {
        let slice = &all_bytes[..len];
        let enc = encode_get_query_param(slice);
        assert_eq!(enc.len(), encoded_base64url_len(len));
        assert!(!enc.contains('='), "must be unpadded base64url");
        assert!(!enc.contains('+'), "must use URL-safe alphabet");
        assert!(!enc.contains('/'), "must use URL-safe alphabet");

        let query = format!("foo=1&q={enc}&bar=baz");
        let dec = decode_get_query_param(&query, 512).unwrap();
        assert_eq!(dec, slice);

        // Leading '?' is also accepted.
        let dec2 = decode_get_query_param(&format!("?q={enc}"), 512).unwrap();
        assert_eq!(dec2, slice);
    }
}

#[test]
fn decode_get_query_param_rejects_malformed_duplicate_padding_and_oversized() {
    assert_eq!(decode_get_query_param("", 64), Err(GetQueryError::MissingParam));
    assert_eq!(decode_get_query_param("a=1&b=2", 64), Err(GetQueryError::MissingParam));

    let enc = encode_get_query_param(b"hi");
    assert_eq!(
        decode_get_query_param(&format!("q={enc}&q={enc}"), 64),
        Err(GetQueryError::DuplicateParam)
    );

    // Padding rejected
    assert_eq!(
        decode_get_query_param("q=aGk=", 64),
        Err(GetQueryError::InvalidBase64)
    );
    // Standard base64 chars rejected
    assert_eq!(
        decode_get_query_param("q=ab+c", 64),
        Err(GetQueryError::InvalidBase64)
    );
    assert_eq!(
        decode_get_query_param("q=ab/c", 64),
        Err(GetQueryError::InvalidBase64)
    );
    // Invalid length mod 4 == 1
    assert_eq!(
        decode_get_query_param("q=A", 64),
        Err(GetQueryError::InvalidBase64)
    );
    // Non-canonical trailing bits (2-char quantum with low 4 bits non-zero)
    assert_eq!(
        decode_get_query_param("q=AB", 64),
        Err(GetQueryError::InvalidBase64)
    );
    // Non-canonical trailing bits (3-char quantum with low 2 bits non-zero)
    assert_eq!(
        decode_get_query_param("q=AAB", 64),
        Err(GetQueryError::InvalidBase64)
    );

    // Oversized cap rejected BEFORE allocating
    let big = encode_get_query_param(&[0xAB; 65]);
    assert_eq!(
        decode_get_query_param(&format!("q={big}"), 64),
        Err(GetQueryError::TooLarge { max_bytes: 64 })
    );
    assert_eq!(decode_get_query_param(&format!("q={big}"), 65).unwrap().len(), 65);
}

#[test]
fn format_rpc_get_url_and_cache_policies_and_etag() {
    let url = format_rpc_get_url("https://api.example.com/", "/rpc/", "demo.v1.Health/Ping", &[0x18, 0x2a]);
    assert_eq!(url, "https://api.example.com/rpc/demo.v1.Health/Ping?q=GCov".replace("GCov", &encode_get_query_param(&[0x18, 0x2a])));
    assert_eq!(
        format_rpc_get_url("", "/rpc", "demo.v1.Health/Ping", &[]),
        "/rpc/demo.v1.Health/Ping?q="
    );

    assert_eq!(QueryCachePolicy::default(), QueryCachePolicy::PrivateRevalidate);
    assert_eq!(
        QueryCachePolicy::PrivateRevalidate.cache_control_header(),
        "private, no-cache"
    );
    assert_eq!(
        QueryCachePolicy::PrivateRevalidate.vary_header(),
        Some("Cookie, Authorization, Accept")
    );
    assert!(QueryCachePolicy::PrivateRevalidate.emits_etag());

    assert_eq!(
        QueryCachePolicy::PrivateMaxAge {
            max_age_secs: 30,
            stale_while_revalidate_secs: 60,
        }
        .cache_control_header(),
        "private, max-age=30, stale-while-revalidate=60"
    );
    assert_eq!(
        QueryCachePolicy::Public {
            max_age_secs: 60,
            s_maxage_secs: Some(300),
            stale_while_revalidate_secs: 120,
        }
        .cache_control_header(),
        "public, max-age=60, s-maxage=300, stale-while-revalidate=120"
    );
    assert_eq!(
        QueryCachePolicy::Public {
            max_age_secs: 60,
            s_maxage_secs: None,
            stale_while_revalidate_secs: 0,
        }
        .vary_header(),
        Some("Accept")
    );
    assert_eq!(QueryCachePolicy::NoStore.cache_control_header(), "no-store");
    assert_eq!(QueryCachePolicy::NoStore.vary_header(), None);
    assert!(!QueryCachePolicy::NoStore.emits_etag());

    let tag = format_etag_xxh64(b"hello-cbor");
    assert_eq!(tag.len(), 18); // '"' + 16 hex + '"'
    assert!(tag.starts_with('"') && tag.ends_with('"'));
    assert_eq!(tag, format_etag_xxh64(b"hello-cbor"));
    assert_ne!(tag, format_etag_xxh64(b"other-cbor"));

    assert!(if_none_match_matches(&tag, &tag));
    assert!(if_none_match_matches(&format!("W/{tag}"), &tag));
    assert!(if_none_match_matches(&format!("\"0000000000000000\", {tag}"), &tag));
    assert!(if_none_match_matches("*", &tag));
    assert!(!if_none_match_matches("\"0000000000000000\"", &tag));
}
