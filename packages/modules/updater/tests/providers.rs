//! Integration tests for update providers, Ed25519 key rotation, manifest expiry/downgrade
//! rejection, OTA ABI fallback to `StoreNative`, deterministic rollout bucketing, Tauri JSON,
//! and Sparkle 2 `appcast.xml`.

use std::sync::Arc;

use nativeview_codec::base64;
use nativeview_codec::json::push_string;
use nativeview_updater::crypto::{
    NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey, in_rollout, rollout_bucket,
    sha256_hex_bytes, sign_ed25519_domain_from_seed, sign_ed25519_raw_from_seed,
    validate_update_url,
};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::providers::{
    NvManifestMode, NvManifestProvider, SparkleAppcastProvider, TauriJsonProvider,
};
use nativeview_updater::{
    CheckContext, FeedFetcher, HostAbiInfo, InstallOrigin, UpdateCheckOptions, UpdateKind,
    UpdateProvider,
};

struct StaticFetcher(Vec<u8>);
impl FeedFetcher for StaticFetcher {
    fn fetch_bytes(&self, _url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdaterError> {
        if self.0.len() > max_bytes {
            return Err(UpdaterError::PayloadTooLarge {
                actual: self.0.len() as u64,
                max: max_bytes as u64,
            });
        }
        Ok(self.0.clone())
    }
}

fn sign_envelope(
    seed: &[u8; 32],
    key_id: &str,
    domain: &[u8],
    payload: &str,
) -> (Vec<u8>, TrustedPublicKey) {
    let (sig_b64, pub_bytes) =
        sign_ed25519_domain_from_seed(seed, domain, payload.as_bytes()).expect("sign envelope");
    let mut env = String::from("{\"key_id\":");
    push_string(&mut env, key_id);
    env.push_str(",\"signature\":");
    push_string(&mut env, &sig_b64);
    env.push_str(",\"payload\":");
    push_string(&mut env, payload);
    env.push('}');
    (
        env.into_bytes(),
        TrustedPublicKey {
            key_id: key_id.to_owned(),
            public_key: pub_bytes.into(),
        },
    )
}

fn default_ctx() -> CheckContext {
    CheckContext {
        current_version: "1.0.0".into(),
        current_sequence: 10,
        native_version: "1.0.0".into(),
        target_platform: "macos-arm64".into(),
        channel: "stable".into(),
        install_id: "device-abc-123".into(),
        origin: InstallOrigin::Standalone,
        now_unix_s: 1_750_000_000,
        abi_info: HostAbiInfo {
            nv_abi_version: 1,
            guest_abi_version: 1,
            table_schema_hash: 0x1234_5678,
            installed_modules: vec!["http".into(), "assets".into(), "updater".into()],
        },
        options: UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: true,
            include_native: true,
            allow_prerelease: false,
        },
        blacklisted_ids: Vec::new(),
    }
}

#[test]
fn nv_manifest_ed25519_rotation_expiry_downgrade_and_abi_fallback() {
    let seed_v1 = [1u8; 32];
    let seed_v2 = [2u8; 32];
    let seed_wrong = [9u8; 32];

    let sha = sha256_hex_bytes(b"payload-v2");
    let delta_sha = sha256_hex_bytes(b"delta-1-to-2");
    let native_payload = format!(
        r#"{{"version":"1.2.0","sequence":12,"expires_at":1800000000,"published_at":1749999000,"channel":"stable","notes":"Faster rendering","mandatory":false,"rollout_percent":100,"platforms":{{"macos-arm64":{{"url":"https://cdn.example.invalid/app-1.2.0.tar.zst","sha256":"{sha}","size_bytes":4096,"deltas":{{"1.0.0":{{"url":"https://cdn.example.invalid/1.0.0-1.2.0.nvdelta","sha256":"{delta_sha}","size_bytes":512}}}}}}}}}}"#
    );

    // 1. Valid signature with key rotation (key-v2 present alongside key-v1).
    let (_, key_v1) = sign_envelope(&seed_v1, "key-v1", NATIVE_MANIFEST_DOMAIN, &native_payload);
    let (env_v2, key_v2) =
        sign_envelope(&seed_v2, "key-v2", NATIVE_MANIFEST_DOMAIN, &native_payload);
    let provider = NvManifestProvider::new(
        "nv-native",
        NvManifestMode::Native,
        "https://updates.example.invalid/latest.json",
        vec![key_v1, key_v2],
        Arc::new(StaticFetcher(env_v2.clone())),
    );
    let ctx = default_ctx();
    let info = provider
        .evaluate_manifest_bytes(&env_v2, &ctx)
        .unwrap()
        .unwrap();
    assert_eq!(info.kind, UpdateKind::NativeDelta);
    assert_eq!(info.version, "1.2.0");
    assert_eq!(info.sequence, 12);
    assert_eq!(info.delta_size_bytes, Some(512));

    // 2. Tampered payload fails Ed25519 verification.
    let tampered = String::from_utf8(env_v2.clone())
        .unwrap()
        .replace("Faster rendering", "Tampered notes!!");
    assert!(matches!(
        provider.evaluate_manifest_bytes(tampered.as_bytes(), &ctx),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 3. Wrong signing key fails verification.
    let (env_wrong, _) =
        sign_envelope(&seed_wrong, "key-v2", NATIVE_MANIFEST_DOMAIN, &native_payload);
    assert!(matches!(
        provider.evaluate_manifest_bytes(&env_wrong, &ctx),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 4. Unknown key_id fails verification.
    let (env_unknown_id, _) =
        sign_envelope(&seed_v2, "key-v99", NATIVE_MANIFEST_DOMAIN, &native_payload);
    assert!(matches!(
        provider.evaluate_manifest_bytes(&env_unknown_id, &ctx),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 5. Expired manifest rejected.
    let mut expired_ctx = default_ctx();
    expired_ctx.now_unix_s = 1_900_000_000;
    assert!(matches!(
        provider.evaluate_manifest_bytes(&env_v2, &expired_ctx),
        Err(UpdaterError::ManifestExpired { .. })
    ));

    // 6. Downgrade attack rejected (current version 2.0.0 / seq 20 vs manifest 1.2.0 / seq 12).
    let mut newer_ctx = default_ctx();
    newer_ctx.current_version = "2.0.0".into();
    newer_ctx.current_sequence = 20;
    assert!(matches!(
        provider.evaluate_manifest_bytes(&env_v2, &newer_ctx),
        Err(UpdaterError::DowngradeRejected { .. })
    ));

    // 7. OTA ABI mismatch falls back cleanly to UpdateKind::StoreNative when fallback_store_url is set.
    let ota_payload = format!(
        r#"{{"version":"1.5.0","sequence":15,"expires_at":1800000000,"channel":"stable","nv_abi_version":2,"guest_abi_version":1,"table_schema_hash":"0x12345678","min_native_version":"2.0.0","required_modules":["http","camera"],"wasm_url":"https://cdn.example.invalid/app.wasm","wasm_sha256":"{sha}","wasm_size_bytes":2048,"fallback_store_url":"https://apps.apple.com/app/id123456"}}"#
    );
    let (ota_env, ota_key) = sign_envelope(&seed_v1, "ota-k1", OTA_MANIFEST_DOMAIN, &ota_payload);
    let ota_provider = NvManifestProvider::new(
        "nv-ota",
        NvManifestMode::Ota,
        "https://updates.example.invalid/ota.json",
        vec![ota_key],
        Arc::new(StaticFetcher(ota_env.clone())),
    );
    let fallback = ota_provider
        .evaluate_manifest_bytes(&ota_env, &ctx)
        .unwrap()
        .unwrap();
    assert_eq!(fallback.kind, UpdateKind::StoreNative);
    assert_eq!(fallback.download_url, "https://apps.apple.com/app/id123456");

    // 8. P1-1: Compatible OTA manifest preserves `assets_url` and `assets_sha256_hex`.
    let assets_sha = sha256_hex_bytes(b"NVAM0001-bundle");
    let ota_ok_payload = format!(
        r#"{{"version":"1.5.0","sequence":15,"expires_at":1800000000,"channel":"stable","nv_abi_version":1,"guest_abi_version":1,"table_schema_hash":"0x12345678","min_native_version":"1.0.0","required_modules":["http"],"wasm_url":"https://cdn.example.invalid/app.wasm","wasm_sha256":"{sha}","wasm_size_bytes":2048,"assets_url":"https://cdn.example.invalid/assets.nvmanifest","assets_sha256":"{assets_sha}","assets_size_bytes":1024}}"#
    );
    let (ota_ok_env, ota_ok_key) =
        sign_envelope(&seed_v1, "ota-k1", OTA_MANIFEST_DOMAIN, &ota_ok_payload);
    let ota_ok_provider = NvManifestProvider::new(
        "nv-ota-ok",
        NvManifestMode::Ota,
        "https://updates.example.invalid/ota.json",
        vec![ota_ok_key],
        Arc::new(StaticFetcher(ota_ok_env.clone())),
    );
    let ota_info = ota_ok_provider
        .evaluate_manifest_bytes(&ota_ok_env, &ctx)
        .unwrap()
        .unwrap();
    assert_eq!(ota_info.kind, UpdateKind::Ota);
    assert_eq!(
        ota_info.assets_url.as_deref(),
        Some("https://cdn.example.invalid/assets.nvmanifest")
    );
    assert_eq!(ota_info.assets_sha256_hex.as_deref(), Some(assets_sha.as_str()));

    // 9. P1-2: `table_schema_hash` fails closed when host_abi.table_schema_hash == 0.
    let mut zero_hash_ctx = default_ctx();
    zero_hash_ctx.abi_info.table_schema_hash = 0;
    assert!(matches!(
        ota_ok_provider.evaluate_manifest_bytes(&ota_ok_env, &zero_hash_ctx),
        Err(UpdaterError::AbiIncompatible(_))
    ));
}

#[test]
fn deterministic_rollout_bucketing_is_stable_and_balanced() {
    let b1 = rollout_bucket("install-xyz", "ota:2.0.0:5");
    let b2 = rollout_bucket("install-xyz", "ota:2.0.0:5");
    assert_eq!(b1, b2);
    assert!(b1 < 100);
    assert!(!in_rollout("install-xyz", "ota:2.0.0:5", 0));
    assert!(in_rollout("install-xyz", "ota:2.0.0:5", 100));

    let mut included_50 = 0usize;
    for i in 0..200 {
        if in_rollout(&format!("install-{i:04}"), "native:2.1.0:9", 50) {
            included_50 += 1;
        }
    }
    assert!(
        (70..=130).contains(&included_50),
        "expected ~100/200 in 50% rollout, got {included_50}"
    );
}

#[test]
fn tauri_and_sparkle_feed_providers_parse_cleanly() {
    let tauri_json = br#"{
      "version": "1.4.2",
      "notes": "Tauri migration release",
      "pub_date": "2026-07-15T08:30:00Z",
      "platforms": {
        "darwin-aarch64": {
          "signature": "dW50cnVzdGVkIGNvbW1lbnQ=",
          "url": "https://cdn.example.invalid/App_1.4.2_aarch64.app.tar.gz"
        }
      }
    }"#;
    let tauri = TauriJsonProvider::new(
        "tauri",
        "https://updates.example.invalid/tauri.json",
        Arc::new(StaticFetcher(tauri_json.to_vec())),
    );
    let ctx = default_ctx();
    let t_info = tauri
        .evaluate_manifest_bytes(tauri_json, &ctx)
        .unwrap()
        .unwrap();
    assert_eq!(t_info.version, "1.4.2");
    assert_eq!(t_info.kind, UpdateKind::NativeFull);
    assert!(t_info.published_at_unix_s.is_some());
    assert_eq!(
        t_info.download_url,
        "https://cdn.example.invalid/App_1.4.2_aarch64.app.tar.gz"
    );

    let sparkle_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>MyApp Changelog</title>
    <item>
      <title>Version 1.1.0</title>
      <sparkle:version>110</sparkle:version>
      <sparkle:shortVersionString>1.1.0</sparkle:shortVersionString>
      <enclosure url="https://cdn.example.invalid/MyApp-1.1.0.zip" length="1000" sparkle:os="macos" sparkle:edSignature="sig110==" />
    </item>
    <item>
      <title>Version 2.0.0</title>
      <description><![CDATA[Major release & improvements]]></description>
      <sparkle:version>200</sparkle:version>
      <sparkle:shortVersionString>2.0.0</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>13.0</sparkle:minimumSystemVersion>
      <enclosure url="https://cdn.example.invalid/MyApp-2.0.0.zip" length="250000" sparkle:os="macos" sparkle:edSignature="sig200==" />
      <sparkle:deltas>
        <enclosure url="https://cdn.example.invalid/MyApp-2.0.0-from-1.0.0.delta" length="12000" sparkle:deltaFrom="1.0.0" sparkle:edSignature="sigDelta==" />
      </sparkle:deltas>
    </item>
  </channel>
</rss>"#;
    let sparkle = SparkleAppcastProvider::new(
        "sparkle",
        "https://updates.example.invalid/appcast.xml",
        Arc::new(StaticFetcher(sparkle_xml.to_vec())),
    );
    let s_info = sparkle
        .evaluate_appcast_bytes(sparkle_xml, &ctx)
        .unwrap()
        .unwrap();
    assert_eq!(s_info.version, "2.0.0");
    assert_eq!(s_info.sequence, 200);
    assert_eq!(s_info.kind, UpdateKind::NativeDelta);
    assert_eq!(
        s_info.delta_url.as_deref(),
        Some("https://cdn.example.invalid/MyApp-2.0.0-from-1.0.0.delta")
    );
    assert_eq!(s_info.delta_size_bytes, Some(12_000));
    assert_eq!(
        s_info.release_notes.as_deref(),
        Some("Major release & improvements")
    );
    // Without trusted keys configured, providers honestly report supports_signatures == false.
    assert!(!tauri.capabilities().supports_signatures);
    assert!(!sparkle.capabilities().supports_signatures);
    assert_eq!(s_info.signature.as_deref(), Some("sig200=="));
    assert_eq!(s_info.delta_signature.as_deref(), Some("sigDelta=="));
}

#[test]
fn sparkle_and_tauri_signature_enforcement_and_url_scheme_validation() {
    let seed = [42u8; 32];
    let payload_bytes = b"verified-release-archive-bytes";
    let delta_bytes = b"verified-delta-patch-bytes";
    let (sig_b64, pub_bytes) = sign_ed25519_raw_from_seed(&seed, payload_bytes).unwrap();
    let (delta_sig_b64, _) = sign_ed25519_raw_from_seed(&seed, delta_bytes).unwrap();
    let trusted = vec![TrustedPublicKey {
        key_id: "release-key".into(),
        public_key: pub_bytes.into(),
    }];
    let ctx = default_ctx();

    // 1. Sparkle with trusted keys: supports_signatures == true, verifies payload & delta, rejects unsigned/tampered.
    let signed_sparkle_xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item>
  <sparkle:version>200</sparkle:version><sparkle:shortVersionString>2.0.0</sparkle:shortVersionString>
  <enclosure url="https://cdn.example.invalid/app.zip" length="30" sparkle:os="macos" sparkle:edSignature="{sig_b64}" />
  <sparkle:deltas><enclosure url="https://cdn.example.invalid/delta.bin" length="26" sparkle:deltaFrom="1.0.0" sparkle:edSignature="{delta_sig_b64}" /></sparkle:deltas>
</item></channel></rss>"#
    );
    let sparkle = SparkleAppcastProvider::new(
        "sparkle",
        "https://updates.example.invalid/appcast.xml",
        Arc::new(StaticFetcher(signed_sparkle_xml.as_bytes().to_vec())),
    )
    .with_trusted_keys(trusted.clone());
    assert!(sparkle.capabilities().supports_signatures);

    let s_info = sparkle
        .evaluate_appcast_bytes(signed_sparkle_xml.as_bytes(), &ctx)
        .unwrap()
        .unwrap();
    assert_eq!(s_info.signature.as_deref(), Some(sig_b64.as_str()));
    assert_eq!(s_info.delta_signature.as_deref(), Some(delta_sig_b64.as_str()));
    sparkle
        .verify_downloaded_payload(&s_info, payload_bytes, false)
        .unwrap();
    sparkle
        .verify_downloaded_payload(&s_info, delta_bytes, true)
        .unwrap();
    assert!(matches!(
        sparkle.verify_downloaded_payload(&s_info, b"tampered", false),
        Err(UpdaterError::InvalidSignature(_))
    ));

    let unsigned_sparkle_xml = br#"<rss><channel><item>
      <sparkle:version>200</sparkle:version><sparkle:shortVersionString>2.0.0</sparkle:shortVersionString>
      <enclosure url="https://cdn.example.invalid/app.zip" length="30" sparkle:os="macos" />
    </item></channel></rss>"#;
    assert!(matches!(
        sparkle.evaluate_appcast_bytes(unsigned_sparkle_xml, &ctx),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 2. Tauri with trusted keys: supports Minisign `Ed` signature envelope and rejects tampered/unsigned.
    let raw_sig = base64::decode(&sig_b64).unwrap();
    let mut packet = Vec::with_capacity(74);
    packet.extend_from_slice(b"Ed");
    packet.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    packet.extend_from_slice(&raw_sig);
    let mut line2 = String::new();
    base64::encode_into(&packet, &mut line2);
    let minisign_text = format!("untrusted comment: release\n{line2}\n");
    let mut minisign_b64 = String::new();
    base64::encode_into(minisign_text.as_bytes(), &mut minisign_b64);

    let tauri_signed = format!(
        r#"{{"version":"1.5.0","platforms":{{"darwin-aarch64":{{"url":"https://cdn.example.invalid/app.tar.gz","signature":"{minisign_b64}"}}}}}}"#
    );
    let tauri = TauriJsonProvider::new(
        "tauri",
        "https://updates.example.invalid/latest.json",
        Arc::new(StaticFetcher(tauri_signed.as_bytes().to_vec())),
    )
    .with_trusted_keys(trusted);
    assert!(tauri.capabilities().supports_signatures);

    let t_info = tauri
        .evaluate_manifest_bytes(tauri_signed.as_bytes(), &ctx)
        .unwrap()
        .unwrap();
    tauri
        .verify_downloaded_payload(&t_info, payload_bytes)
        .unwrap();
    assert!(matches!(
        tauri.verify_downloaded_payload(&t_info, b"tampered"),
        Err(UpdaterError::InvalidSignature(_))
    ));

    let tauri_unsigned = br#"{"version":"1.5.0","platforms":{"darwin-aarch64":{"url":"https://cdn.example.invalid/app.tar.gz","signature":""}}}"#;
    assert!(matches!(
        tauri.evaluate_manifest_bytes(tauri_unsigned, &ctx),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 3. P1-19 URL scheme validation: allows https and loopback http, rejects file/javascript/remote http/userinfo.
    assert!(validate_update_url("url", "https://cdn.example.com/a.wasm").is_ok());
    assert!(validate_update_url("url", "http://127.0.0.1:8080/a.wasm").is_ok());
    assert!(validate_update_url("url", "http://localhost:3000/a.wasm").is_ok());
    assert!(validate_update_url("url", "http://[::1]:9000/a.wasm").is_ok());
    for bad in [
        "http://cdn.example.com/a.wasm",
        "http://localhost.evil.com/a.wasm",
        "http://localhost@evil.com/a.wasm",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:application/octet-stream;base64,AA==",
        "https://",
        "",
    ] {
        assert!(
            validate_update_url("url", bad).is_err(),
            "expected disallowed URL `{bad}` to be rejected"
        );
    }
}

#[test]
fn minisign_ed_prehashed_blake2b_verification_and_provider_feed_url_validation() {
    use nativeview_updater::providers::{
        sign_minisign_prehashed_from_seed, verify_tauri_or_minisign_signature,
    };

    let seed = [77u8; 32];
    let key_id = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    let payload = b"tauri-v2-signed-release-tarball-payload-bytes";
    let (minisign_ed_b64, pub_bytes) = sign_minisign_prehashed_from_seed(
        &seed,
        key_id,
        payload,
        "signature from minisign secret key",
        "timestamp:1750000000\tfile:app.tar.gz\thashed",
    )
    .unwrap();

    let trusted = vec![TrustedPublicKey {
        key_id: "tauri-prod".into(),
        public_key: pub_bytes.into(),
    }];
    let ctx = default_ctx();

    // 1. Real Minisign `ED` prehashed vector passes through TauriJsonProvider.
    let tauri_json = format!(
        r#"{{"version":"2.0.0","platforms":{{"darwin-aarch64":{{"url":"https://cdn.example.invalid/app.tar.gz","signature":"{minisign_ed_b64}"}}}}}}"#
    );
    let tauri = TauriJsonProvider::new(
        "tauri-ed",
        "https://updates.example.invalid/latest.json",
        Arc::new(StaticFetcher(tauri_json.as_bytes().to_vec())),
    )
    .with_trusted_keys(trusted.clone());

    let info = tauri.check(&ctx).unwrap().unwrap();
    tauri.verify_downloaded_payload(&info, payload).unwrap();

    // 2. Tampered payload fails BLAKE2b-512 prehash check.
    assert!(matches!(
        tauri.verify_downloaded_payload(&info, b"tampered-payload"),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 3. Tampered `trusted comment:` fails global signature check even with valid primary sig!
    let raw_text = String::from_utf8(base64::decode(&minisign_ed_b64).unwrap()).unwrap();
    let tampered_comment_text = raw_text.replace("app.tar.gz", "evil.tar.gz");
    let mut tampered_comment_b64 = String::new();
    base64::encode_into(tampered_comment_text.as_bytes(), &mut tampered_comment_b64);
    assert!(matches!(
        verify_tauri_or_minisign_signature(&trusted, payload, &tampered_comment_b64),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 4. Minisign `ED` missing line 3/4 (`trusted comment:` + global signature) fails closed!
    let truncated_lines: String = raw_text.lines().take(2).collect::<Vec<_>>().join("\n");
    let mut truncated_b64 = String::new();
    base64::encode_into(truncated_lines.as_bytes(), &mut truncated_b64);
    assert!(matches!(
        verify_tauri_or_minisign_signature(&trusted, payload, &truncated_b64),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 5. Wrong public key fails verification.
    let wrong_key = vec![TrustedPublicKey {
        key_id: "wrong".into(),
        public_key: [3u8; 32].into(),
    }];
    assert!(matches!(
        verify_tauri_or_minisign_signature(&wrong_key, payload, &minisign_ed_b64),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // 6. P1-19: Feed endpoint URLs are validated in check() across all 3 built-in providers.
    let bad_url = "http://insecure.example.com/feed.json";
    let nv_bad = NvManifestProvider::new(
        "nv-bad",
        NvManifestMode::Native,
        bad_url,
        trusted.clone(),
        Arc::new(StaticFetcher(Vec::new())),
    );
    assert!(matches!(nv_bad.check(&ctx), Err(UpdaterError::InvalidArg(_))));

    let tauri_bad = TauriJsonProvider::new(
        "tauri-bad",
        "file:///etc/passwd",
        Arc::new(StaticFetcher(Vec::new())),
    );
    assert!(matches!(tauri_bad.check(&ctx), Err(UpdaterError::InvalidArg(_))));

    let sparkle_bad = SparkleAppcastProvider::new(
        "sparkle-bad",
        bad_url,
        Arc::new(StaticFetcher(Vec::new())),
    );
    assert!(matches!(sparkle_bad.check(&ctx), Err(UpdaterError::InvalidArg(_))));
}
