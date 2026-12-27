//! Release engineering tooling (`nv release`) and pure-Rust cryptographic primitives:
//! - [`crypto`]: Ed25519 signing/verification, ES256/RS256 JWT minting, AWS SigV4, streaming SHA-256
//! - [`keygen`]: Ed25519 updater keypair generation (`0600` PEM) + surgical `nativeview.toml` updates
//! - [`sign`]: deterministic `SHA256SUMS.txt`, Ed25519 `.sig` files, and `--verify`
//! - [`delta`]: `NVDELTA1` zstd binary deltas (single + batch dir + sign + verify)
//! - [`manifest`]: signed multi-target `latest.json` + Sparkle `appcast.xml` + `.appinstaller` + `sw-manifest.json`
//! - [`sparkle`]: Sparkle 2 `appcast.xml` RSS feed emitter
//! - [`emitters`]: Windows MSIX `.appinstaller` XML and Web `sw-manifest.json` emitters
//! - [`ota`]: signed WASM + `NVAM0001` asset `ota-manifest.json` with store-compliance auditing

pub mod crypto;
pub mod delta;
pub mod emitters;
pub mod keygen;
pub mod layout;
pub mod manifest;
pub mod ota;
mod sigv4;
pub mod sparkle;
pub mod sign;
pub(crate) mod staging;

#[cfg(test)]
mod tests;

pub use crypto::{
    decode_ed25519_private_key_text, decode_pem_block, derive_ed25519_public_key,
    encode_pem_block, format_amz_date, generate_ed25519_keypair, mint_asc_es256_jwt,
    mint_es256_jwt, mint_google_service_account_jwt, mint_rs256_jwt,
    parse_ed25519_public_key_input, sha256_bytes_hex, sha256_file_hex, sha256_reader_hex,
    sign_aws_sigv4, sign_domain_ed25519, sign_ed25519, sign_ed25519_base64,
    verify_domain_ed25519, verify_ed25519, AwsSigV4Headers, AwsSigV4Params, CryptoError,
    Ed25519KeypairMaterial, NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN,
};
pub use delta::{
    apply_nvdelta, apply_nvdelta_file, create_nvdelta, parse_nvdelta_header, run_delta,
    validate_delta_target_len, DeltaArtifactReport, DeltaIndex, DeltaIndexEntry, DeltaMode,
    DeltaOptions, DeltaSummary, NvDeltaHeader, DEFAULT_DELTA_ZSTD_LEVEL, DELTA_INDEX_FILENAME,
    MAX_DELTA_TARGET_BYTES, NVDELTA_HEADER_LEN, NVDELTA_MAGIC, NVDELTA_VERSION,
};
pub use emitters::{
    build_sw_manifest_from_dir, build_sw_manifest_from_precache, is_immutable_pwa_asset,
    normalize_msix_arch, render_appinstaller_xml, resolve_sw_cache_prefix, semver_to_msix_version,
    should_exclude_from_sw_precache, AppInstallerXmlOptions, MsixPackageIdentity, SwManifest,
    SwPrecacheEntry, DEFAULT_SW_STRATEGY, SW_MANIFEST_FILENAME, SW_MANIFEST_SCHEMA_VERSION,
    SW_SCRIPT_FILENAME,
};
pub use keygen::{
    run_keygen, run_keygen_with_material, update_manifest_updater_pubkey, KeygenOptions,
    KeygenReport,
};
pub use layout::{
    expand_layout_template, path_ends_with_channel_segment, path_has_channel_segment, LayoutVars,
    ReleaseArtifactRole, ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
    RELEASE_PLAN_FILENAME, RELEASE_PLAN_SCHEMA_VERSION,
};
pub use manifest::{
    build_signed_envelope_json, canonical_target_platform, run_manifest,
    verify_native_manifest_bytes, verify_signed_envelope_bytes, AppInstallerEmitConfig,
    ManifestOptions, ManifestReport, NativeDeltaEntry, NativeManifestPayload, NativePlatformEntry,
    ReleasePackageArtifact, ReleasePackageManifest, SignedManifestEnvelope, SparkleEmitConfig,
    SwManifestEmitConfig, DEFAULT_EXPIRES_HOURS, MAX_MANIFEST_BYTES,
};
pub use ota::{
    detect_native_binary_magic, run_ota_manifest, validate_ota_asset, validate_ota_rel_path,
    validate_ota_wasm, verify_ota_manifest_bytes, OtaManifestOptions, OtaManifestPayload,
    OtaManifestReport, WasmGuestMeta, BANNED_NATIVE_EXTENSIONS, MAX_OTA_ASSET_BYTES,
    MAX_WASM_BYTES,
};
pub use sign::{
    collect_signable_artifacts, parse_sha256sums, resolve_private_key_der, run_sign, run_verify,
    sig_path_for, sign_artifact_file_base64, verify_artifact_sig_file, PrivateKeySource,
    SignOptions, SignReport, SignedArtifactEntry, VerifiedArtifactEntry, VerifyOptions,
    VerifyReport, SHA256SUMS_FILENAME,
};
pub use sparkle::{
    format_rfc2822_utc, render_appcast_xml, write_appcast_xml, SparkleAppcastOptions,
    SparkleAppcastReport, SparkleDeltaItem, SparkleReleaseItem, MAX_APPCAST_BYTES,
};
