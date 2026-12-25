use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{
    EcdsaKeyPair, KeyPair, RsaKeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_FIXED,
    ECDSA_P256_SHA256_FIXED_SIGNING, RSA_PKCS1_2048_8192_SHA256,
};
use serde_json::{json, Value};

use super::*;

// Synthetic unit-test-only 2048-bit RSA PKCS#8 DER fixture (base64, never used outside tests).
const TEST_RSA_2048_PKCS8_DER_B64: &str = concat!(
    "MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCjRr/OtJPRu/hn/Dfq5sfECFj6",
    "75xW6jvKTLmQGyTDheA8mEp+GHwgHEsR/hz7pLLn4YRlLtzZWW6e1J28kbxH6OxmmD0WbAD69oY4",
    "EfHMf5DLUdxYFs4UwAIb+a238ChEtOv+SWmrC53ScdVjmhHCWsiS9YrBW/yDl6AA6NGGj4hY/Twl",
    "70b+erfKj/2F5IJb4lDRU8ry0v3M4VTqbfGo2Hja5FCQTgcBCQR2efUXNkv5PBsAtc2ur2F9fHmm",
    "tGq5w8VISvZWnwtQeVKpXaw8qBRnhXsE8dDIC+OziKNLJwPu4NEIHTM4ojYgxCZyXZAh40ELYqxu",
    "IdJqMGLTNyhtAgMBAAECgf8CqE7MOSQuxbXFUNWYJ9QYh1+WC1BVbyU0pbW0zWb2cmIJRRvxRsoT",
    "u7d9E3sP8sj2p9+qcJjSRiJcHhnId+wYlNyZeYuE/JJc2KZWmJ7W3+dQvS8DlVtv+wVjGdfkpoQB",
    "RPCSXZ+FU9W9wcc3V8qc3zK53EU7NcQRCua6cmT2oQNoOH9TbopwoEqjpha2aKxoiQj0NYqmTCMx",
    "+92Q+9q9ZonhWJcX1WMt2R0s4hml1JdMzGdHGX730WMiK+4v40IpgqwIuv62nRNbRps4HlfZ0UZM",
    "fqQQ/mLAvKsDi7qJ+6f7VungPnuwoq1hl1wdNnf8Vjwc3VpQZllLSBuxOzsCgYEA4A8mxwlSngUh",
    "kxcmiqCAt0h0fCvpZvqTKe1euaMCU0dpU3LaUefryh72Z0cvfS+n5H94ut8asjLifI8cARY9BNBV",
    "3PqtHKRFeeVUOw3DYUwSLYFWsX+OFr/00Q5cx1OwkfFJriE5NrRXDr65vLx9dHpcwPtKzy44qQrM",
    "Y9vSmzcCgYEAuo1hcj+vF0EDPVrqzVYtW20ArFj6Bj+UluJLrKzW4o81FCdyNZiWooGusDm0a8Lb",
    "5JUIzBcuIZF5oDyudwIKGyrUQboCdsApGF/LNqJEikLgHTHMF7BSMACMkpgIepiJLHi8SN00Un0B",
    "Y8xsPl9+3ELVHMJNLm3U6kLk4dhKk3sCgYEA33GcvU9pydbaJcMnl4X6901VhWORTzZCvsRO/Bg5",
    "QG3t9t+KI7aC6b25A0P1cwWsjG4nK01FZULjpU5eoiLYVU2i405Gh1K3SpnOR1oxZ32ifykGGNtZ",
    "Cw0Bi96j3dBzPQgA75uIYCq2yyifOD5NanSAvZ+dekHhFYuES220eT8CgYBxI/vcsZj8TnariG9t",
    "V32svEAzRsdkcL0qgVaKBE1THK2BaqcOsFtzdZk/0c+Fp6l7SZQLS2ez/im4r/TTwo3kiiYvMqP5",
    "53NFEBwMJ3/QJt0Ld78jAtHlwP+AjOpfiBFxwkvXGSl5ec0U/M8NSReEeJgNmB39Mal25lkwS+B2",
    "7wKBgQCdRM/sCk8JOM/ehK1CNymSeqMb74KmyFBS+poqEPrpDnjx/MhE3MEgC9tik2wuxSlllJtZ",
    "iBETQT+YATUYUZdum0BEeouwIBjqdu57wcfhJrMyn3xmW57qdaRx5iNlCVvJFK0zoAO0ZFB+n9ZY",
    "VAh744P3n4Vog2uo1hChwQoang=="
);

#[test]
fn ed25519_keygen_sign_verify_and_domain_separation() {
    let kp = generate_ed25519_keypair().expect("keygen succeeds");
    assert_eq!(kp.public_key_bytes.len(), 32);
    assert_eq!(kp.key_id.len(), 16);
    assert!(kp.pkcs8_pem.starts_with("-----BEGIN PRIVATE KEY-----\n"));
    assert!(!format!("{kp:?}").contains(&kp.pkcs8_pem));

    let msg = b"nativeview-release-payload-v1";
    let sig_from_pem = sign_ed25519(kp.pkcs8_pem.as_bytes(), msg).expect("sign from pem");
    let sig_from_der = sign_ed25519(&kp.pkcs8_der, msg).expect("sign from der");
    assert_eq!(sig_from_pem, sig_from_der);

    verify_ed25519(&kp.public_key_base64, msg, &sig_from_pem).expect("verify ok");

    // Tampered message or tampered signature must fail.
    assert!(verify_ed25519(&kp.public_key_base64, b"tampered", &sig_from_pem).is_err());
    let mut bad_sig = sig_from_pem;
    bad_sig[0] ^= 0x01;
    assert!(verify_ed25519(&kp.public_key_base64, msg, &bad_sig).is_err());

    // Wrong key must fail.
    let other = generate_ed25519_keypair().expect("other keypair");
    assert!(verify_ed25519(&other.public_key_base64, msg, &sig_from_pem).is_err());

    // Domain separation: signature under domain A must not validate under domain B or raw message.
    let domain_a = b"nativeview-ota-manifest-v1\0";
    let domain_b = b"nativeview-release-manifest-v1\0";
    let dsig = sign_domain_ed25519(kp.pkcs8_pem.as_bytes(), domain_a, msg).expect("domain sign");
    verify_domain_ed25519(&kp.public_key_base64, domain_a, msg, &dsig).expect("domain verify ok");
    assert!(verify_domain_ed25519(&kp.public_key_base64, domain_b, msg, &dsig).is_err());
    assert!(verify_ed25519(&kp.public_key_base64, msg, &dsig).is_err());
    assert!(sign_domain_ed25519(kp.pkcs8_pem.as_bytes(), b"", msg).is_err());
}

#[test]
fn es256_jwt_round_trip_verifies_with_ring_p256() {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
        .expect("generate p256");
    let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
        .expect("parse p256");
    let pem = encode_pem_block("PRIVATE KEY", pkcs8.as_ref());

    let jwt = mint_asc_es256_jwt(&pem, "KEY1234567", "issuer-uuid-1234", 1_700_000_000, 900)
        .expect("mint es256 jwt");
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);

    let header: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).expect("b64 header"))
            .expect("header json");
    let claims: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).expect("b64 claims"))
            .expect("claims json");
    let sig_bytes = URL_SAFE_NO_PAD.decode(parts[2]).expect("b64 sig");

    assert_eq!(header["alg"], "ES256");
    assert_eq!(header["kid"], "KEY1234567");
    assert_eq!(claims["iss"], "issuer-uuid-1234");
    assert_eq!(claims["aud"], "appstoreconnect-v1");
    assert_eq!(claims["iat"], 1_700_000_000);
    assert_eq!(claims["exp"], 1_700_000_900);
    assert_eq!(sig_bytes.len(), 64);

    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let pub_key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, kp.public_key().as_ref());
    pub_key.verify(signing_input.as_bytes(), &sig_bytes).expect("ES256 signature verifies");

    // Tampered payload fails verification.
    let tampered = format!("{}.{}", parts[0], URL_SAFE_NO_PAD.encode(b"{\"iss\":\"evil\"}"));
    assert!(pub_key.verify(tampered.as_bytes(), &sig_bytes).is_err());
}

#[test]
fn rs256_jwt_round_trip_verifies_with_ring_rsa() {
    let der = STANDARD.decode(TEST_RSA_2048_PKCS8_DER_B64).expect("decode test rsa der");
    let kp = RsaKeyPair::from_pkcs8(&der).expect("parse test rsa keypair");
    let pem = encode_pem_block("PRIVATE KEY", &der);

    let jwt = mint_google_service_account_jwt(
        &pem,
        "publisher@test-project.iam.gserviceaccount.com",
        "https://www.googleapis.com/auth/androidpublisher",
        "https://oauth2.googleapis.com/token",
        1_700_000_000,
        3600,
    )
    .expect("mint rs256 jwt");

    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).expect("b64 header"))
            .expect("header json");
    let claims: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).expect("b64 claims"))
            .expect("claims json");
    let sig_bytes = URL_SAFE_NO_PAD.decode(parts[2]).expect("b64 sig");

    assert_eq!(header["alg"], "RS256");
    assert_eq!(claims["iss"], "publisher@test-project.iam.gserviceaccount.com");
    assert_eq!(claims["scope"], "https://www.googleapis.com/auth/androidpublisher");
    assert_eq!(claims["exp"], 1_700_003_600);
    assert_eq!(sig_bytes.len(), 256);

    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let pub_key = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, kp.public().as_ref());
    pub_key.verify(signing_input.as_bytes(), &sig_bytes).expect("RS256 signature verifies");

    // Reject tamper.
    let mut bad_sig = sig_bytes;
    bad_sig[10] ^= 0xFF;
    assert!(pub_key.verify(signing_input.as_bytes(), &bad_sig).is_err());

    // Direct mint_rs256_jwt with custom header/claims works too.
    let custom = mint_rs256_jwt(&pem, &json!({"alg": "RS256", "kid": "k1"}), &json!({"sub": "s"}))
        .expect("custom rs256");
    assert_eq!(custom.split('.').count(), 3);
}

#[test]
fn aws_sigv4_matches_official_s3_test_vectors_and_supports_path_style_and_sts() {
    // Official AWS S3 SigV4 Example 1: GET Object (virtual-host style)
    let empty_hash = sha256_bytes_hex(b"");
    let get_res = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "https://examplebucket.s3.amazonaws.com/test.txt",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AKIAIOSFODNN7EXAMPLE",
        secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        session_token: None,
        amz_date: "20130524T000000Z",
        content_sha256: &empty_hash,
        extra_headers: &[("Range", "bytes=0-9")],
    })
    .expect("sigv4 get");
    assert_eq!(get_res.host, "examplebucket.s3.amazonaws.com");
    assert_eq!(get_res.signed_headers, "host;range;x-amz-content-sha256;x-amz-date");
    assert_eq!(
        get_res.signature,
        "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
    );

    // Official AWS S3 SigV4 Example 2: PUT Object with URI-encoded '$' (%24) and extra headers
    let put_hash = sha256_bytes_hex(b"Welcome to Amazon S3.");
    assert_eq!(put_hash, "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072");
    let put_res = sign_aws_sigv4(&AwsSigV4Params {
        method: "PUT",
        url: "https://examplebucket.s3.amazonaws.com/test$file.text",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AKIAIOSFODNN7EXAMPLE",
        secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        session_token: None,
        amz_date: "20130524T000000Z",
        content_sha256: &put_hash,
        extra_headers: &[
            ("Date", "Fri, 24 May 2013 00:00:00 GMT"),
            ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
        ],
    })
    .expect("sigv4 put");
    assert_eq!(
        put_res.signature,
        "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
    );

    // Official AWS S3 SigV4 Example 3: GET Bucket ListObjects with unsorted query params
    let list_res = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "https://examplebucket.s3.amazonaws.com/?prefix=J&max-keys=2",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AKIAIOSFODNN7EXAMPLE",
        secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        session_token: None,
        amz_date: "20130524T000000Z",
        content_sha256: &empty_hash,
        extra_headers: &[],
    })
    .expect("sigv4 list");
    assert_eq!(
        list_res.signature,
        "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
    );

    // Path-style R2/S3 URL with STS session token & UNSIGNED-PAYLOAD
    let r2_res = sign_aws_sigv4(&AwsSigV4Params {
        method: "PUT",
        url: "https://account123.r2.cloudflarestorage.com/my-bucket/releases/1.0.0/app.tar.zst",
        region: "auto",
        service: "s3",
        access_key_id: "R2ACCESSKEY",
        secret_access_key: "R2SECRETKEY",
        session_token: Some("sts-session-token-xyz"),
        amz_date: "20260401T123045Z",
        content_sha256: "UNSIGNED-PAYLOAD",
        extra_headers: &[("Cache-Control", "public, max-age=31536000, immutable")],
    })
    .expect("sigv4 path-style r2");
    assert_eq!(r2_res.host, "account123.r2.cloudflarestorage.com");
    assert_eq!(r2_res.security_token.as_deref(), Some("sts-session-token-xyz"));
    assert!(r2_res.signed_headers.contains("x-amz-security-token"));
    assert!(r2_res.authorization.contains("Credential=R2ACCESSKEY/20260401/auto/s3/aws4_request"));

    // format_amz_date sanity check on known epoch (2013-05-24T00:00:00Z = 1369353600)
    assert_eq!(format_amz_date(UNIX_EPOCH + Duration::from_secs(1_369_353_600)), "20130524T000000Z");
    assert_eq!(format_amz_date(UNIX_EPOCH), "19700101T000000Z");

    // Canonical Host lowercasing, default port stripping (:443 / :80), non-default port retention,
    // and `%2F` per-segment encoding without decoding `%2F` into literal `/`.
    let upper_https = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "https://EXAMPLEBUCKET.S3.AMAZONAWS.COM:443/test.txt",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AKIAIOSFODNN7EXAMPLE",
        secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        session_token: None,
        amz_date: "20130524T000000Z",
        content_sha256: &empty_hash,
        extra_headers: &[("Range", "bytes=0-9")],
    })
    .expect("sigv4 uppercase https:443");
    assert_eq!(upper_https.host, "examplebucket.s3.amazonaws.com");
    assert_eq!(upper_https.signature, get_res.signature);

    let http_default_port = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "http://MINIO.LOCAL:80/bucket/file.bin",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AK",
        secret_access_key: "SK",
        session_token: None,
        amz_date: "20260401T120000Z",
        content_sha256: &empty_hash,
        extra_headers: &[],
    })
    .expect("sigv4 http:80");
    assert_eq!(http_default_port.host, "minio.local");

    let custom_port = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "http://MINIO.LOCAL:9000/bucket/file.bin",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AK",
        secret_access_key: "SK",
        session_token: None,
        amz_date: "20260401T120000Z",
        content_sha256: &empty_hash,
        extra_headers: &[],
    })
    .expect("sigv4 http:9000");
    assert_eq!(custom_port.host, "minio.local:9000");

    let encoded_slash = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "https://examplebucket.s3.amazonaws.com/dir/a%2Fb",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AK",
        secret_access_key: "SK",
        session_token: None,
        amz_date: "20260401T120000Z",
        content_sha256: &empty_hash,
        extra_headers: &[],
    })
    .expect("sigv4 encoded slash");
    let literal_slash = sign_aws_sigv4(&AwsSigV4Params {
        method: "GET",
        url: "https://examplebucket.s3.amazonaws.com/dir/a/b",
        region: "us-east-1",
        service: "s3",
        access_key_id: "AK",
        secret_access_key: "SK",
        session_token: None,
        amz_date: "20260401T120000Z",
        content_sha256: &empty_hash,
        extra_headers: &[],
    })
    .expect("sigv4 literal slash");
    assert_ne!(
        encoded_slash.signature, literal_slash.signature,
        "%2F inside a path segment must stay encoded and not collapse into a literal /"
    );
}

#[test]
fn streaming_sha256_file_matches_in_memory_digest_across_multiple_chunks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("chunked.bin");
    // 200 KiB > 64 KiB read buffer to exercise multi-chunk streaming.
    let data: Vec<u8> = (0..200_000u32).map(|i| ((i.wrapping_mul(31) ^ (i >> 3)) & 0xFF) as u8).collect();
    fs::write(&file_path, &data).expect("write file");

    let (hex, size) = sha256_file_hex(&file_path).expect("stream sha256");
    assert_eq!(size, data.len() as u64);
    assert_eq!(hex, sha256_bytes_hex(&data));
}
