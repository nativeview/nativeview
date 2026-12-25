//! Integration tests for update providers, Ed25519 key rotation, manifest expiry/downgrade
//! rejection, OTA ABI fallback to `StoreNative`, deterministic rollout bucketing, Tauri JSON,
//! and Sparkle 2 `appcast.xml`.

use std::sync::Arc;

use nativeview_codec::json::push_string;
use nativeview_updater::crypto::{
    NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey, in_rollout, rollout_bucket,
    sha256_hex_bytes, sign_ed25519_domain_from_seed,
};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::providers::{
    NvManifestMode, NvManifestProvider, SparkleAppcastProvider, TauriJsonProvider,
};
use nativeview_updater::{
    CheckContext, FeedFetcher, HostAbiInfo, InstallOrigin, UpdateCheckOptions, UpdateKind,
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
        sign_ed25519_domain_from_seed(seed, domain, payload.as_bytes()).unwrap();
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
            public_key: pub_bytes,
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
}
