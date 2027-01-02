//! Unit tests for App Store Connect REST API v1 client (`build::apple::asc_api`).

use std::fs;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{
    EcdsaKeyPair, KeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_FIXED,
    ECDSA_P256_SHA256_FIXED_SIGNING,
};
use serde_json::{json, Value};

use crate::net::{RequestBody, HttpMethod, MockHttpTransport};
use crate::release::encode_pem_block;

use super::*;

fn req_body_json(body: &RequestBody) -> Value {
    match body {
        RequestBody::Bytes(b) => serde_json::from_slice(b).expect("valid JSON request body"),
        other => panic!("expected RequestBody::Bytes, got {other:?}"),
    }
}

#[test]
fn mint_asc_jwt_signs_and_verifies_pure_rust_es256_jwt() {
    let dir = tempfile::tempdir().unwrap();
    let p8_key = dir.path().join("AuthKey_TEST123456.p8");
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
        .unwrap();
    let pem = encode_pem_block("PRIVATE KEY", pkcs8.as_ref());
    fs::write(&p8_key, &pem).unwrap();

    let auth = AscAuthKey {
        key_path: p8_key,
        key_id: "CP9A4D64H7".to_owned(),
        issuer_id: "4db1ad6e-5448-4a92-9990-b1a66ac43303".to_owned(),
    };
    let jwt = mint_asc_jwt(&auth, 1_700_000_000).unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3, "JWT must have 3 dot-separated segments");
    assert_eq!(parts[2].len(), 86, "ES256 signature must be 64 raw bytes (86 base64url chars)");

    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let sig_bytes = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, kp.public_key().as_ref())
        .verify(signing_input.as_bytes(), &sig_bytes)
        .expect("pure-Rust ES256 signature must verify");
}

#[test]
fn submit_ios_creates_version_attaches_build_and_submits_review() {
    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"data": [{"id": "6846677578"}]}), vec![])
        .push_json(
            200,
            &json!({"data": [{"id": "b-1", "attributes": {"processingState": "PROCESSING"}}]}),
            vec![],
        )
        .push_json(
            200,
            &json!({"data": [{"id": "b-1", "attributes": {"processingState": "VALID"}}]}),
            vec![],
        )
        .push_json(200, &json!({"data": []}), vec![])
        .push_json(201, &json!({"data": {"id": "ver-1"}}), vec![])
        .push_json(204, &Value::Null, vec![])
        .push_json(201, &json!({"data": {"id": "sub-1"}}), vec![])
        .push_json(201, &json!({"data": {"id": "item-1"}}), vec![])
        .push_json(
            200,
            &json!({"data": {"id": "sub-1", "attributes": {"state": "WAITING_FOR_REVIEW"}}}),
            vec![],
        );

    let req = AscSubmitRequest {
        platform: AscPlatform::Ios,
        bundle_id: "com.example.app".to_owned(),
        app_store_id: None,
        short_version: "1.0.0".to_owned(),
        build_number: "42".to_owned(),
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_secs(10),
    };
    let mut sleeps = 0usize;
    let out = submit_build_with_transport(
        &mut mock,
        || Ok("fake-jwt-secret".to_owned()),
        |_| sleeps += 1,
        &req,
    )
    .unwrap();

    assert_eq!(sleeps, 1);
    assert_eq!(out.app_id, "6846677578");
    assert_eq!(out.build_id, "b-1");
    assert_eq!(out.version_id, "ver-1");
    assert_eq!(out.submission_id, "sub-1");
    assert_eq!(mock.requests().len(), 9);
    assert_eq!(mock.requests()[8].method, HttpMethod::Patch);
    assert!(mock.requests()[8].url.ends_with("/reviewSubmissions/sub-1"));
    assert_eq!(
        req_body_json(&mock.requests()[8].body)["data"]["attributes"]["submitted"],
        json!(true)
    );
    // Verify Authorization is strictly in secret_headers, never plain headers.
    for recorded in mock.requests() {
        assert!(
            !recorded.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")),
            "Authorization must never be in non-secret headers"
        );
        assert!(recorded.secret_headers.iter().any(|(k, _)| k == "Authorization"));
    }
}

#[test]
fn submit_macos_uses_mac_os_platform_everywhere() {
    let mut mock = MockHttpTransport::new();
    mock.push_json(
        200,
        &json!({"data": [{"id": "b-mac-1", "attributes": {"processingState": "VALID"}}]}),
        vec![],
    )
    .push_json(200, &json!({"data": []}), vec![])
    .push_json(201, &json!({"data": {"id": "ver-mac-1"}}), vec![])
    .push_json(204, &Value::Null, vec![])
    .push_json(201, &json!({"data": {"id": "sub-mac-1"}}), vec![])
    .push_json(201, &json!({"data": {"id": "item-mac-1"}}), vec![])
    .push_json(200, &json!({"data": {"id": "sub-mac-1"}}), vec![]);

    let req = AscSubmitRequest {
        platform: AscPlatform::Macos,
        bundle_id: "com.example.macapp".to_owned(),
        app_store_id: Some("99999".to_owned()),
        short_version: "2.0.0".to_owned(),
        build_number: "200".to_owned(),
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_secs(10),
    };
    let out = submit_build_with_transport(
        &mut mock,
        || Ok("fake-jwt".to_owned()),
        |_| {},
        &req,
    )
    .unwrap();

    assert_eq!(out.submission_id, "sub-mac-1");
    assert!(
        mock.requests()[0].url.contains("filter[preReleaseVersion.platform]=MAC_OS"),
        "build query must scope by platform: {}",
        mock.requests()[0].url
    );
    assert!(mock.requests()[1].url.contains("filter[platform]=MAC_OS"));
    assert_eq!(
        req_body_json(&mock.requests()[2].body)["data"]["attributes"]["platform"],
        json!("MAC_OS")
    );
    assert_eq!(
        req_body_json(&mock.requests()[4].body)["data"]["attributes"]["platform"],
        json!("MAC_OS")
    );
}

#[test]
fn submit_reuses_or_updates_existing_editable_version() {
    let mut mock = MockHttpTransport::new();
    mock.push_json(
        200,
        &json!({"data": [{"id": "b-2", "attributes": {"processingState": "VALID"}}]}),
        vec![],
    )
    .push_json(
        200,
        &json!({"data": [{"id": "ver-old", "attributes": {"versionString": "1.0.0"}}]}),
        vec![],
    )
    .push_json(200, &json!({"data": {"id": "ver-old"}}), vec![])
    .push_json(204, &Value::Null, vec![])
    .push_json(201, &json!({"data": {"id": "sub-2"}}), vec![])
    .push_json(201, &json!({"data": {"id": "item-2"}}), vec![])
    .push_json(200, &json!({"data": {"id": "sub-2"}}), vec![]);

    let req = AscSubmitRequest {
        platform: AscPlatform::Ios,
        bundle_id: "com.example.app".to_owned(),
        app_store_id: Some("12345".to_owned()),
        short_version: "1.1.0".to_owned(),
        build_number: "2".to_owned(),
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_secs(10),
    };
    let out = submit_build_with_transport(
        &mut mock,
        || Ok("fake-jwt".to_owned()),
        |_| {},
        &req,
    )
    .unwrap();

    assert_eq!(out.version_id, "ver-old");
    assert_eq!(mock.requests()[2].method, HttpMethod::Patch);
    assert!(mock.requests()[2].url.ends_with("/appStoreVersions/ver-old"));
    assert_eq!(
        req_body_json(&mock.requests()[2].body)["data"]["attributes"]["versionString"],
        json!("1.1.0")
    );
}

#[test]
fn submit_fails_immediately_on_invalid_build_state() {
    let mut mock = MockHttpTransport::new();
    mock.push_json(
        200,
        &json!({"data": [{"id": "b-bad", "attributes": {"processingState": "INVALID"}}]}),
        vec![],
    );
    let req = AscSubmitRequest {
        platform: AscPlatform::Ios,
        bundle_id: "com.example.app".to_owned(),
        app_store_id: Some("12345".to_owned()),
        short_version: "1.0.0".to_owned(),
        build_number: "5".to_owned(),
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_secs(10),
    };
    let err = submit_build_with_transport(
        &mut mock,
        || Ok("fake-jwt".to_owned()),
        |_| panic!("should not sleep on INVALID build"),
        &req,
    )
    .unwrap_err();
    assert!(err.contains("INVALID"), "{err}");
}

#[test]
fn submit_formats_structured_asc_api_errors() {
    let msg = format_asc_api_error(
        "PATCH",
        "https://api.appstoreconnect.apple.com/v1/reviewSubmissions/sub-1",
        409,
        r#"{"errors":[{"status":"409","code":"STATE_ERROR","title":"Cannot submit","detail":"Missing App Store screenshots."}]}"#,
    );
    assert!(msg.contains("409"), "{msg}");
    assert!(msg.contains("STATE_ERROR"), "{msg}");
    assert!(msg.contains("Missing App Store screenshots."), "{msg}");
}

#[test]
fn asc_build_query_filters_ios_platform_and_scrubs_jwt_from_errors() {
    let secret_jwt = "eyJhbGciOiJFUzI1NiJ9.SUPER_SECRET_ASC_JWT.sig";
    let mut mock = MockHttpTransport::new();
    mock.push_json(
        401,
        &json!({
            "errors": [{
                "status": "401",
                "code": "NOT_AUTHORIZED",
                "title": "Unauthorized",
                "detail": format!("Rejected token {secret_jwt}")
            }]
        }),
        vec![],
    );

    let req = AscSubmitRequest {
        platform: AscPlatform::Ios,
        bundle_id: "com.example.app".to_owned(),
        app_store_id: Some("12345".to_owned()),
        short_version: "1.0.0".to_owned(),
        build_number: "9".to_owned(),
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_secs(10),
    };
    let err = submit_build_with_transport(
        &mut mock,
        || Ok(secret_jwt.to_owned()),
        |_| {},
        &req,
    )
    .unwrap_err();
    assert!(
        mock.requests()[0].url.contains("filter[preReleaseVersion.platform]=IOS"),
        "iOS build query must filter by platform=IOS: {}",
        mock.requests()[0].url
    );
    assert!(!err.contains(secret_jwt), "JWT leaked into ASC error: {err}");
    assert!(err.contains("<redacted:ASC_JWT>"), "expected redaction placeholder: {err}");
}
