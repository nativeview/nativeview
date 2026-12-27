//! Unit tests for Microsoft Store safe pending-submission preservation, architecture-scoped
//! package replacement, writable payload sanitization, and dry-run plan reporting.

use std::fs;
use std::path::Path;
use std::time::Duration;

use nativeview_cli::manifest::NvManifest;
use serde_json::{json, Value};

use crate::build::package::zip::{write_zip_entries, ZipCompression, ZipEntryInput};
use crate::net::{HttpBody, HttpMethod, MapEnv, MockHttpTransport, RetryPolicy};

use super::payload::{
    classify_msix_arch, inspect_msix_package, update_submission_packages, MsixArchKey,
    WritableStoreSubmission, READ_ONLY_SUBMISSION_FIELDS,
};
use super::MicrosoftStoreDeployProvider;
use super::super::{DeployArtifact, DeployOptions, DeployProvider};

fn write_test_msix_with_meta(path: &Path, identity: &str, arch: &str, tdfs: &[&str]) {
    let deps: String = tdfs
        .iter()
        .map(|t| format!(r#"<TargetDeviceFamily Name="{t}" MinVersion="10.0.17763.0" MaxVersionTested="10.0.22621.0"/>"#))
        .collect();
    let xml = format!(
        r#"<?xml version="1.0"?><Package><Identity Name="{identity}" Publisher="CN=Acme" Version="2.0.0.0" ProcessorArchitecture="{arch}"/><Dependencies>{deps}</Dependencies></Package>"#
    );
    write_zip_entries(
        &[ZipEntryInput {
            path: "AppxManifest.xml".to_owned(),
            data: xml.into_bytes(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        path,
    )
    .expect("write test msix zip");
}

fn write_test_msix(path: &Path, arch: &str) {
    write_test_msix_with_meta(path, "Acme.App", arch, &["Windows.Desktop"]);
}

fn write_test_msixbundle_with_meta(path: &Path, identity: &str, arches: &[&str], tdfs: &[&str]) {
    let deps: String = tdfs
        .iter()
        .map(|t| format!(r#"<TargetDeviceFamily Name="{t}" MinVersion="10.0.17763.0" MaxVersionTested="10.0.22621.0"/>"#))
        .collect();
    let pkgs: String = arches
        .iter()
        .map(|a| format!(r#"<Package Type="application" Architecture="{a}" FileName="app_{a}.msix"/>"#))
        .collect();
    let xml = format!(
        r#"<?xml version="1.0"?><Bundle><Identity Name="{identity}" Publisher="CN=Acme" Version="2.0.0.0"/><Dependencies>{deps}</Dependencies><Packages>{pkgs}</Packages></Bundle>"#
    );
    write_zip_entries(
        &[ZipEntryInput {
            path: "AppxMetadata/AppxBundleManifest.xml".to_owned(),
            data: xml.into_bytes(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Deflate,
        }],
        path,
    )
    .expect("write test msixbundle zip");
}

fn write_test_msixbundle(path: &Path, arches: &[&str]) {
    write_test_msixbundle_with_meta(path, "Acme.App", arches, &["Windows.Desktop"]);
}

fn ms_env() -> MapEnv {
    MapEnv::from_pairs(&[
        ("NV_MS_STORE_TENANT_ID", "tenant-1"),
        ("NV_MS_STORE_CLIENT_ID", "client-1"),
        ("NV_MS_STORE_CLIENT_SECRET", "SECRET_MS_CRED"),
        ("NV_MS_STORE_APP_ID", "9NBLGGH4R315"),
    ])
}

fn zero_retry() -> RetryPolicy {
    RetryPolicy { max_attempts: 3, base_delay: Duration::ZERO, max_delay: Duration::ZERO }
}

fn body_json(body: &HttpBody) -> Value {
    match body {
        HttpBody::Bytes(b) => serde_json::from_slice(b).expect("valid JSON body"),
        other => panic!("expected HttpBody::Bytes, got {other:?}"),
    }
}

#[test]
fn microsoft_store_preserves_pending_submission_by_default_and_replaces_only_with_flag() {
    let dir = tempfile::tempdir().unwrap();
    let msix = dir.path().join("Acme_2.0.0_x64.msix");
    write_test_msix(&msix, "x64");

    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "2.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&msix).unwrap()];
    opts.retry_policy = zero_retry();
    assert!(!opts.replace_pending, "replace_pending MUST default to false");

    let provider = MicrosoftStoreDeployProvider::new();

    // 1. Default (replace_pending=false): fails cleanly with pending submission ID, ZERO DELETEs!
    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"access_token": "tok"}), vec![])
        .push_json(
            200,
            &json!({"id": "9NBLGGH4R315", "pendingApplicationSubmission": {"id": "sub-pending-99"}}),
            vec![],
        );

    let err = provider.deploy(&opts, &ms_env(), &mut mock).unwrap_err();
    assert!(err.contains("sub-pending-99"), "{err}");
    assert!(err.contains("--replace-pending"), "{err}");
    assert!(
        mock.requests().iter().all(|r| r.method != HttpMethod::Delete),
        "must NEVER DELETE pending submission when replace_pending=false"
    );

    // 2. Dry-run plan reports pending submission preservation policy and arch replacement scope.
    let plan = provider.plan(&opts, &ms_env()).unwrap();
    let plan_txt = format!("{} | {}", plan.summary, plan.actions.join(" | "));
    assert!(plan_txt.contains("replace_pending=false"), "{plan_txt}");
    assert!(plan_txt.contains("preserve existing pending submission"), "{plan_txt}");
    assert!(plan_txt.contains("Acme_2.0.0_x64.msix (x64)"), "{plan_txt}");
    assert!(plan_txt.contains("arch [x64]"), "{plan_txt}");
    assert!(plan_txt.contains("keep all other architectures"), "{plan_txt}");
}

#[test]
fn microsoft_store_replaces_only_matching_arch_and_strips_readonly_fields_on_put() {
    assert_eq!(classify_msix_arch(Some("x86_64"), "App.msix"), MsixArchKey::X64);
    assert_eq!(classify_msix_arch(Some("aarch64"), "App.msix"), MsixArchKey::Arm64);
    assert_eq!(classify_msix_arch(None, "App_1.0.0_arm64.msix"), MsixArchKey::Arm64);
    assert_eq!(classify_msix_arch(None, "App_1.0.0.msixbundle"), MsixArchKey::Bundle);

    let dir = tempfile::tempdir().unwrap();
    let x64_msix = dir.path().join("Acme_2.0.0_x64.msix");
    write_test_msix(&x64_msix, "x64");

    let mut x64_art = DeployArtifact::from_path(&x64_msix).unwrap();
    x64_art.arch = Some("x86_64".to_owned());

    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "2.0.0");
    opts.artifacts = vec![x64_art];
    opts.retry_policy = zero_retry();

    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"access_token": "tok"}), vec![])
        .push_json(200, &json!({"id": "9NBLGGH4R315"}), vec![])
        .push_json(
            201,
            &json!({
                "id": "sub-202",
                "fileUploadUrl": "https://blob.core.windows.net/uploads/sub.zip?sig=SECRET_SAS_XYZ",
                "status": "PendingCommit",
                "statusDetails": {"errors": [], "warnings": []},
                "applicationId": "9NBLGGH4R315",
                "createdDate": "2026-12-25T00:00:00Z",
                "pricing": {"priceId": "Free"},
                "listings": {"en-us": {"baseListing": {"title": "Acme"}}},
                "applicationPackages": [
                    {"fileName": "Acme_1.0.0_x64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "x64", "fileStatus": "Uploaded"},
                    {"fileName": "Acme_1.0.0_arm64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "arm64", "fileStatus": "Uploaded"}
                ]
            }),
            vec![],
        )
        .push_json(201, &Value::Null, vec![])
        .push_json(200, &json!({"id": "sub-202"}), vec![])
        .push_json(202, &json!({"status": "CommitStarted"}), vec![]);

    let out = MicrosoftStoreDeployProvider::new()
        .deploy(&opts, &ms_env(), &mut mock)
        .unwrap();
    assert_eq!(mock.remaining(), 0);
    assert!(
        out.notes.iter().any(|n| n.contains("kept=[Acme_1.0.0_arm64.msix (arm64)]")),
        "outcome notes should record kept arm64 package: {:?}",
        out.notes
    );

    let put_body = body_json(&mock.requests()[4].body);
    // Read-only & credential-bearing fields MUST be stripped before PUT!
    for ro in READ_ONLY_SUBMISSION_FIELDS {
        assert!(
            put_body.get(*ro).is_none(),
            "read-only field '{ro}' leaked into PUT submission body: {put_body}"
        );
    }
    // Pricing & listings preserved verbatim.
    assert_eq!(put_body["pricing"]["priceId"], json!("Free"));
    assert_eq!(put_body["listings"]["en-us"]["baseListing"]["title"], json!("Acme"));

    // Existing x64 -> PendingDelete; existing arm64 -> KEPT as Uploaded; new x64 -> PendingUpload!
    let pkgs = put_body["applicationPackages"].as_array().unwrap();
    assert_eq!(pkgs.len(), 3);
    assert_eq!(pkgs[0]["fileName"], json!("Acme_1.0.0_x64.msix"));
    assert_eq!(pkgs[0]["fileStatus"], json!("PendingDelete"));
    assert_eq!(pkgs[1]["fileName"], json!("Acme_1.0.0_arm64.msix"));
    assert_eq!(pkgs[1]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[2]["fileName"], json!("Acme_2.0.0_x64.msix"));
    assert_eq!(pkgs[2]["fileStatus"], json!("PendingUpload"));
}

#[test]
fn msixbundle_replaces_only_provably_covered_packages_and_writable_wrapper_strips_sas() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Acme_2.0.0.msixbundle");
    write_test_msixbundle(&bundle, &["x64", "arm64"]);
    let art = DeployArtifact::from_path(&bundle).unwrap();

    let mut sub = json!({
        "id": "sub-1",
        "fileUploadUrl": "https://blob.core.windows.net/x.zip?sig=TOPSECRET",
        "status": "PendingCommit",
        "applicationPackages": [
            {"fileName": "Acme_1.0.0_x64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "Acme_1.0.0_arm64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "arm64", "fileStatus": "Uploaded"}
        ]
    });
    let diff = update_submission_packages(&mut sub, false, &[&art], None).unwrap();
    assert_eq!(diff.replaced.len(), 2);
    assert!(diff.kept.is_empty());
    assert_eq!(diff.added, vec!["Acme_2.0.0.msixbundle (bundle[x64+arm64])"]);

    let writable = WritableStoreSubmission::from_cloned_submission(&sub)
        .unwrap()
        .into_value();
    assert!(writable.get("fileUploadUrl").is_none());
    assert!(writable.get("status").is_none());
    assert!(writable.get("id").is_none());
    assert!(writable.get("applicationPackages").is_some());
}

#[test]
fn microsoft_store_redacts_sas_signature_and_client_secret_on_blob_failure() {
    let dir = tempfile::tempdir().unwrap();
    let msix = dir.path().join("Acme.msix");
    write_test_msix(&msix, "x64");

    let mut opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "1.0.0");
    opts.artifacts = vec![DeployArtifact::from_path(&msix).unwrap()];
    opts.retry_policy = zero_retry();

    let env = MapEnv::from_pairs(&[
        ("AZURE_TENANT_ID", "t1"),
        ("AZURE_CLIENT_ID", "c1"),
        ("AZURE_CLIENT_SECRET", "SUPER_SECRET_AZURE_CRED"),
        ("MS_STORE_APP_ID", "APP123"),
    ]);

    let sas_url = "https://blob.core.windows.net/uploads/sub.zip?sv=2022&sig=SECRET_SAS_TOKEN_999";
    let mut mock = MockHttpTransport::new();
    mock.push_json(200, &json!({"access_token": "BEARER_SECRET_XYZ"}), vec![])
        .push_json(200, &json!({"id": "APP123"}), vec![])
        .push_json(
            201,
            &json!({
                "id": "sub-err",
                "fileUploadUrl": sas_url,
                "applicationPackages": []
            }),
            vec![],
        )
        .push_json(403, &json!({"message": format!("AuthFailed for {sas_url}")}), vec![]);

    let err = MicrosoftStoreDeployProvider::new().deploy(&opts, &env, &mut mock).unwrap_err();
    assert!(!err.contains("SECRET_SAS_TOKEN_999"), "SAS signature leaked: {err}");
    assert!(!err.contains("SUPER_SECRET_AZURE_CRED"), "client secret leaked: {err}");
    assert!(!err.contains("BEARER_SECRET_XYZ"), "bearer token leaked: {err}");
    assert!(err.contains("<redacted-query>"), "{err}");
}

#[test]
fn microsoft_store_fails_closed_on_corrupt_bundle_and_never_deletes_uncovered_arches() {
    // x86_64 / amd64 / win64 filenames MUST classify as X64, NEVER X86!
    assert_eq!(classify_msix_arch(None, "Acme-1.0.0-x86_64.msix"), MsixArchKey::X64);
    assert_eq!(classify_msix_arch(None, "Acme_1.0.0_amd64.msix"), MsixArchKey::X64);
    assert_eq!(classify_msix_arch(None, "Acme-win64.msix"), MsixArchKey::X64);
    assert_eq!(classify_msix_arch(None, "Acme-1.0.0-x86.msix"), MsixArchKey::X86);

    let dir = tempfile::tempdir().unwrap();

    // 1. Corrupt / non-ZIP `.msixbundle` MUST fail closed BEFORE any Partner Center API call!
    let corrupt_bundle = dir.path().join("Acme-corrupt.msixbundle");
    fs::write(&corrupt_bundle, b"NOT-A-ZIP-CORRUPT-BUNDLE").unwrap();
    let corrupt_art = DeployArtifact::from_path(&corrupt_bundle).unwrap();
    let corrupt_err = inspect_msix_package(&corrupt_art).unwrap_err();
    assert!(corrupt_err.contains("fail-closed") || corrupt_err.contains("valid ZIP"), "{corrupt_err}");

    let mut corrupt_opts = DeployOptions::new(NvManifest::default(), "com.acme.app", "Acme", "2.0.0");
    corrupt_opts.artifacts = vec![corrupt_art.clone()];
    corrupt_opts.retry_policy = zero_retry();
    let mut empty_mock = MockHttpTransport::new();
    assert!(MicrosoftStoreDeployProvider::new()
        .deploy(&corrupt_opts, &ms_env(), &mut empty_mock)
        .is_err());
    assert!(
        empty_mock.requests().is_empty(),
        "corrupt .msixbundle must fail closed before making any HTTP call"
    );

    // 2. Valid ZIP `.msixbundle` missing AppxBundleManifest.xml MUST also fail closed!
    let empty_manifest_bundle = dir.path().join("Acme-missing-manifest.msixbundle");
    write_zip_entries(
        &[ZipEntryInput {
            path: "readme.txt".to_owned(),
            data: b"no manifest".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        }],
        &empty_manifest_bundle,
    )
    .unwrap();
    let missing_err =
        inspect_msix_package(&DeployArtifact::from_path(&empty_manifest_bundle).unwrap())
            .unwrap_err();
    assert!(missing_err.contains("AppxBundleManifest.xml"), "{missing_err}");

    // 3. Single-arch `.msix` MUST NOT delete an existing multi-arch `.msixbundle`!
    let single_msix = dir.path().join("Acme-2.0.0-x86_64.msix");
    write_test_msix(&single_msix, "x64");
    let single_art = DeployArtifact::from_path(&single_msix).unwrap();

    let mut sub = json!({
        "id": "sub-bundle-keep",
        "applicationPackages": [
            {"fileName": "Acme_1.0.0.msixbundle", "fileStatus": "Uploaded"}
        ]
    });
    let diff = update_submission_packages(&mut sub, false, &[&single_art], None).unwrap();
    assert!(diff.replaced.is_empty(), "existing .msixbundle must NOT be deleted: {diff:?}");
    assert_eq!(diff.kept, vec!["Acme_1.0.0.msixbundle (bundle)"]);
    assert_eq!(sub["applicationPackages"][0]["fileStatus"], json!("Uploaded"));
    assert_eq!(sub["applicationPackages"][1]["architecture"], json!("x64"));

    // 4. Partial `.msixbundle` covering ONLY x64 preserves uncovered arm64 AND preserves an
    //    existing opaque/broader `.msixbundle` (even if `--replace-pending` was used on deploy)!
    let partial_bundle = dir.path().join("Acme-2.0.0.msixbundle");
    write_test_msixbundle(&partial_bundle, &["x64"]);
    let bundle_art = DeployArtifact::from_path(&partial_bundle).unwrap();
    let mut sub2 = json!({
        "id": "sub-partial-bundle",
        "applicationPackages": [
            {"fileName": "Acme_1.0.0_x64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "Acme_1.0.0_arm64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "arm64", "fileStatus": "Uploaded"},
            {"fileName": "Acme_1.0.0.msixbundle", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architectures": ["x64", "arm64"], "fileStatus": "Uploaded"}
        ]
    });
    let diff2 = update_submission_packages(&mut sub2, false, &[&bundle_art], None).unwrap();
    assert_eq!(diff2.replaced, vec!["Acme_1.0.0_x64.msix (x64)"]);
    assert_eq!(
        diff2.kept,
        vec![
            "Acme_1.0.0_arm64.msix (arm64)",
            "Acme_1.0.0.msixbundle (bundle)",
        ]
    );
    assert_eq!(sub2["applicationPackages"][0]["fileStatus"], json!("PendingDelete"));
    assert_eq!(sub2["applicationPackages"][1]["fileStatus"], json!("Uploaded"));
    assert_eq!(sub2["applicationPackages"][2]["fileStatus"], json!("Uploaded"));
}

#[test]
fn microsoft_store_refuses_same_filename_partial_arch_bundle_and_unrecognized_bundle_arches() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Incoming `Acme.msixbundle` (x64 ONLY) has the EXACT SAME filename as existing
    //    `Acme.msixbundle` (x64 + arm64) -> MUST fail closed and NOT mark PendingDelete!
    let x64_only_bundle = dir.path().join("Acme.msixbundle");
    write_test_msixbundle(&x64_only_bundle, &["x64"]);
    let x64_art = DeployArtifact::from_path(&x64_only_bundle).unwrap();
    let mut sub = json!({
        "id": "sub-same-name-partial",
        "applicationPackages": [
            {"fileName": "Acme.msixbundle", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architectures": ["x64", "arm64"], "fileStatus": "Uploaded"}
        ]
    });
    let err = update_submission_packages(&mut sub, false, &[&x64_art], None).unwrap_err();
    assert!(err.contains("same-filename") && err.contains("fail-closed"), "{err}");
    assert_eq!(
        sub["applicationPackages"][0]["fileStatus"],
        json!("Uploaded"),
        "failed same-filename check must NEVER mark existing package PendingDelete"
    );

    // 2. Same filename against an existing bundle whose architecture set is unknown -> MUST fail closed!
    let mut opaque_sub = json!({
        "id": "sub-same-name-opaque",
        "applicationPackages": [
            {"fileName": "Acme.msixbundle", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "fileStatus": "Uploaded"}
        ]
    });
    let opaque_err =
        update_submission_packages(&mut opaque_sub, false, &[&x64_art], None).unwrap_err();
    assert!(opaque_err.contains("unknown") && opaque_err.contains("fail-closed"), "{opaque_err}");
    assert_eq!(opaque_sub["applicationPackages"][0]["fileStatus"], json!("Uploaded"));

    // 3. Same filename WITH full superset coverage (x64 + arm64 >= x64 + arm64) succeeds cleanly!
    let full_bundle = dir.path().join("AcmeFull.msixbundle");
    write_test_msixbundle(&full_bundle, &["x64", "arm64"]);
    let mut full_art = DeployArtifact::from_path(&full_bundle).unwrap();
    full_art.filename = "Acme.msixbundle".to_owned();
    let mut full_sub = json!({
        "id": "sub-same-name-full",
        "applicationPackages": [
            {"fileName": "Acme.msixbundle", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architectures": ["x64", "arm64"], "fileStatus": "Uploaded"}
        ]
    });
    let diff = update_submission_packages(&mut full_sub, false, &[&full_art], None).unwrap();
    assert_eq!(diff.replaced, vec!["Acme.msixbundle (bundle)"]);
    assert_eq!(full_sub["applicationPackages"][0]["fileStatus"], json!("PendingDelete"));

    // 4. AppxBundleManifest.xml containing ANY unrecognized application Architecture MUST fail closed!
    let bad_arch_bundle = dir.path().join("Acme-unknown-arch.msixbundle");
    write_test_msixbundle(&bad_arch_bundle, &["x64", "riscv64"]);
    let bad_err =
        inspect_msix_package(&DeployArtifact::from_path(&bad_arch_bundle).unwrap())
            .unwrap_err();
    assert!(bad_err.contains("riscv64") && bad_err.contains("fail-closed"), "{bad_err}");
}

#[test]
fn microsoft_store_scopes_replacement_by_package_identity_target_family_and_strict_metadata() {
    // Unrecognized explicit architecture token MUST return Unknown (never fall back to filename `_x64`).
    assert_eq!(
        classify_msix_arch(Some("mips64"), "Acme_1.0.0_x64.msix"),
        MsixArchKey::Unknown
    );
    assert_eq!(
        classify_msix_arch(Some("riscv64"), "Acme_1.0.0_arm64.msix"),
        MsixArchKey::Unknown
    );

    let dir = tempfile::tempdir().unwrap();
    let app_x64_desktop = dir.path().join("AcmeApp_2.0.0_x64.msix");
    let companion_arm64_desktop = dir.path().join("AcmeCompanion_2.0.0_arm64.msix");
    let app_x64_xbox = dir.path().join("AcmeApp_2.0.0_xbox_x64.msix");
    write_test_msix_with_meta(&app_x64_desktop, "Acme.App", "x64", &["Windows.Desktop"]);
    write_test_msix_with_meta(&companion_arm64_desktop, "Acme.Companion", "arm64", &["Windows.Desktop"]);
    write_test_msix_with_meta(&app_x64_xbox, "Acme.App", "x64", &["Windows.Xbox"]);

    let art_app_x64 = DeployArtifact::from_path(&app_x64_desktop).unwrap();
    let art_comp_arm64 = DeployArtifact::from_path(&companion_arm64_desktop).unwrap();
    let art_app_xbox = DeployArtifact::from_path(&app_x64_xbox).unwrap();

    let mut sub = json!({
        "id": "sub-p0-11",
        "applicationPackages": [
            {"fileName": "OldApp_x64_desktop.msix", "packageFullName": "Acme.App_1.0.0.0_x64__8wekyb3d8bbwe", "targetDeviceFamilies": [{"name": "Windows.Desktop", "minVersion": "10.0.17763.0"}], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "OldCompanion_x64_desktop.msix", "packageIdentityName": "Acme.Companion", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "OldApp_dual.msixbundle", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architectures": ["x64", "arm64"], "fileStatus": "Uploaded"},
            {"fileName": "OldApp_x64_universal.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Universal"], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "OldApp_x64_desktop_and_xbox.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop", "Windows.Xbox"], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "OldApp_bad_arch_x64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "mips64", "fileStatus": "Uploaded"},
            {"fileName": "OldApp_no_tdf_x64.msix", "packageIdentityName": "Acme.App", "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "OldApp_no_id_x64.msix", "targetDeviceFamilies": ["Windows.Desktop"], "architecture": "x64", "fileStatus": "Uploaded"},
            {"fileName": "OldApp_no_arch_x64.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop"], "fileStatus": "Uploaded"}
        ]
    });

    let diff = update_submission_packages(
        &mut sub,
        false,
        &[&art_app_x64, &art_comp_arm64, &art_app_xbox],
        None,
    )
    .unwrap();
    assert_eq!(
        diff.replaced,
        vec![
            "OldApp_x64_desktop.msix (x64)",
            "OldApp_x64_desktop_and_xbox.msix (x64)",
        ]
    );
    assert_eq!(diff.kept.len(), 7, "expected 7 incompatible/incomplete packages kept: {diff:?}");
    let pkgs = sub["applicationPackages"].as_array().unwrap();
    assert_eq!(pkgs[0]["fileStatus"], json!("PendingDelete"));
    assert_eq!(pkgs[1]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[2]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[3]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[4]["fileStatus"], json!("PendingDelete"));
    assert_eq!(pkgs[5]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[6]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[7]["fileStatus"], json!("Uploaded"));
    assert_eq!(pkgs[8]["fileStatus"], json!("Uploaded"));

    // Without incoming Xbox package, existing [Desktop+Xbox] MUST be kept!
    let mut sub_partial_tdf = json!({
        "id": "sub-partial-tdf",
        "applicationPackages": [
            {"fileName": "OldApp_x64_desktop_and_xbox.msix", "packageIdentityName": "Acme.App", "targetDeviceFamilies": ["Windows.Desktop", "Windows.Xbox"], "architecture": "x64", "fileStatus": "Uploaded"}
        ]
    });
    let diff_partial =
        update_submission_packages(&mut sub_partial_tdf, false, &[&art_app_x64], None).unwrap();
    assert!(diff_partial.replaced.is_empty());
    assert_eq!(sub_partial_tdf["applicationPackages"][0]["fileStatus"], json!("Uploaded"));

    // Incoming MSIX without TargetDeviceFamily MUST fail closed!
    let no_tdf_msix = dir.path().join("NoTdf_x64.msix");
    write_test_msix_with_meta(&no_tdf_msix, "Acme.App", "x64", &[]);
    let no_tdf_err =
        inspect_msix_package(&DeployArtifact::from_path(&no_tdf_msix).unwrap()).unwrap_err();
    assert!(no_tdf_err.contains("TargetDeviceFamily") && no_tdf_err.contains("fail-closed"), "{no_tdf_err}");
}
