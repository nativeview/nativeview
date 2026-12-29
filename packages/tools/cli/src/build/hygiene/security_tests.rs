//! Security and hardening regression tests for packaging hygiene validators:
//! - `CFBundleExecutable` path traversal & symlink escape containment (IPA + `.xcarchive`).
//! - Exported IPA embedded `.framework` Mach-O (`LC_ID_DYLIB` / dylib loads) & nested `.dylib` rejection.
//! - R8/ProGuard weakening modifier rejection (`allowobfuscation`, `allowshrinking`).
//! - ZIP central-directory duplicate collision & LFH/CD compression method mismatch rejection.

use std::fs;

use super::privacy::{
    render_apple_privacy_manifest_xml, validate_exported_ipa, verify_archive_dsym_uuids,
};
use super::r8_rules::{parse_keep_rules, verify_keep_rules_cover, RequiredJniKeep};
use crate::build::package::zip::{
    list_zip_entry_names, read_zip_entry_bytes, write_zip_entries, ZipCompression, ZipEntryInput,
};

fn synth_macho_uuid(uuid: [u8; 16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(56);
    out.extend_from_slice(&0xFEED_FACFu32.to_le_bytes());
    out.extend_from_slice(&0x0100_000Cu32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x1Bu32.to_le_bytes());
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&uuid);
    out
}

fn synth_macho_dylib(id_dylib: Option<&str>, load_dylibs: &[&str]) -> Vec<u8> {
    let mut cmds = Vec::new();
    let mut ncmds = 0u32;
    let push_dylib_cmd = |buf: &mut Vec<u8>, cmd: u32, name: &str| {
        let mut payload = Vec::new();
        payload.extend_from_slice(&cmd.to_le_bytes());
        let raw_len = 24 + name.len() + 1;
        let cmdsize = (raw_len + 7) & !7;
        payload.extend_from_slice(&(cmdsize as u32).to_le_bytes());
        payload.extend_from_slice(&24u32.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(name.as_bytes());
        payload.push(0);
        payload.resize(cmdsize, 0);
        buf.extend_from_slice(&payload);
    };
    if let Some(id) = id_dylib {
        push_dylib_cmd(&mut cmds, 0x0D, id); // LC_ID_DYLIB
        ncmds += 1;
    }
    for &dep in load_dylibs {
        push_dylib_cmd(&mut cmds, 0x0C, dep); // LC_LOAD_DYLIB
        ncmds += 1;
    }
    let mut out = Vec::with_capacity(32 + cmds.len());
    out.extend_from_slice(&0xFEED_FACFu32.to_le_bytes());
    out.extend_from_slice(&0x0100_000Cu32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&6u32.to_le_bytes());
    out.extend_from_slice(&ncmds.to_le_bytes());
    out.extend_from_slice(&(cmds.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&cmds);
    out
}

#[test]
fn ipa_and_xcarchive_reject_cf_bundle_executable_traversal_and_symlink_escape() {
    let tmp = tempfile::tempdir().unwrap();
    let macho = synth_macho_uuid([0x22; 16]);
    let privacy = render_apple_privacy_manifest_xml(&[]).into_bytes();

    // 1. Exported IPA with traversal or nested CFBundleExecutable must be rejected.
    for bad_exe in ["../evil", "sub/Demo", "."] {
        let ipa = tmp.path().join(format!("bad-{}.ipa", bad_exe.replace(['/', '.'], "_")));
        let plist = format!(
            "<plist><dict><key>CFBundleExecutable</key><string>{bad_exe}</string></dict></plist>"
        );
        write_zip_entries(
            &[
                ZipEntryInput {
                    path: "Payload/Demo.app/Info.plist".to_owned(),
                    data: plist.into_bytes(),
                    unix_mode: 0o100_644,
                    compression: ZipCompression::Store,
                },
                ZipEntryInput {
                    path: "Payload/Demo.app/PrivacyInfo.xcprivacy".to_owned(),
                    data: privacy.clone(),
                    unix_mode: 0o100_644,
                    compression: ZipCompression::Store,
                },
            ],
            &ipa,
        )
        .unwrap();
        let err = validate_exported_ipa(&ipa).expect_err("unsafe CFBundleExecutable must fail");
        assert!(err.contains("unsafe CFBundleExecutable"), "{err}");
    }

    // 2. `.xcarchive` traversal and symlink escape in `collect_app_macho_binaries`.
    let trav_xca = tmp.path().join("Trav.xcarchive");
    let trav_app = trav_xca.join("Products/Applications/Demo.app");
    fs::create_dir_all(&trav_app).unwrap();
    fs::write(
        trav_app.join("Info.plist"),
        "<plist><dict><key>CFBundleExecutable</key><string>../outside</string></dict></plist>",
    )
    .unwrap();
    let err = verify_archive_dsym_uuids(&trav_xca).expect_err("traversal in xcarchive must fail");
    assert!(err.contains("unsafe CFBundleExecutable"), "{err}");

    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside-bin");
        fs::write(&outside, &macho).unwrap();
        let sym_xca = tmp.path().join("Sym.xcarchive");
        let sym_app = sym_xca.join("Products/Applications/Demo.app");
        fs::create_dir_all(&sym_app).unwrap();
        fs::write(
            sym_app.join("Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>",
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, sym_app.join("Demo")).unwrap();
        let sym_err = verify_archive_dsym_uuids(&sym_xca)
            .expect_err("symlink CFBundleExecutable escaping bundle root must fail");
        assert!(sym_err.contains("resolves outside bundle root"), "{sym_err}");
    }
}

#[test]
fn validate_exported_ipa_inspects_embedded_frameworks_and_rejects_nested_dylibs() {
    let tmp = tempfile::tempdir().unwrap();
    let app_macho = synth_macho_uuid([0x33; 16]);
    let app_plist =
        b"<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>".to_vec();
    let privacy = render_apple_privacy_manifest_xml(&[]).into_bytes();
    let good_fw = synth_macho_dylib(
        Some("@rpath/NvApp.framework/NvApp"),
        &["/System/Library/Frameworks/Foundation.framework/Foundation"],
    );

    let write_ipa = |name: &str, extra: Vec<ZipEntryInput>| {
        let mut entries = vec![
            ZipEntryInput {
                path: "Payload/Demo.app/Info.plist".to_owned(),
                data: app_plist.clone(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Demo".to_owned(),
                data: app_macho.clone(),
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/PrivacyInfo.xcprivacy".to_owned(),
                data: privacy.clone(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
        ];
        entries.extend(extra);
        let p = tmp.path().join(name);
        write_zip_entries(&entries, &p).unwrap();
        p
    };

    // Valid embedded `.framework` + Apple `libswiftCore.dylib` passes.
    let valid = write_ipa(
        "valid.ipa",
        vec![
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/libswiftCore.dylib".to_owned(),
                data: b"swift".to_vec(),
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/Info.plist".to_owned(),
                data: b"<plist/>".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/NvApp".to_owned(),
                data: good_fw.clone(),
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
        ],
    );
    validate_exported_ipa(&valid).expect("valid embedded framework IPA passes");

    // Wrong LC_ID_DYLIB rejected.
    let bad_id = write_ipa(
        "bad-id.ipa",
        vec![
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/Info.plist".to_owned(),
                data: b"<plist/>".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/NvApp".to_owned(),
                data: synth_macho_dylib(Some("@rpath/Wrong.framework/Wrong"), &[]),
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
        ],
    );
    let err = validate_exported_ipa(&bad_id).expect_err("wrong LC_ID_DYLIB must fail");
    assert!(err.contains("LC_ID_DYLIB"), "{err}");

    // Framework linking standalone third-party `.dylib` rejected.
    let bad_dep = write_ipa(
        "bad-dep.ipa",
        vec![
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/Info.plist".to_owned(),
                data: b"<plist/>".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/NvApp".to_owned(),
                data: synth_macho_dylib(
                    Some("@rpath/NvApp.framework/NvApp"),
                    &["@rpath/libthirdparty.dylib"],
                ),
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
        ],
    );
    let dep_err = validate_exported_ipa(&bad_dep).expect_err("framework dylib load must fail");
    assert!(dep_err.contains("links standalone dylib"), "{dep_err}");

    // Nested standalone `.dylib` inside `.framework` rejected.
    let nested_dylib = write_ipa(
        "nested-dylib.ipa",
        vec![
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/Info.plist".to_owned(),
                data: b"<plist/>".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/NvApp".to_owned(),
                data: good_fw,
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/Frameworks/NvApp.framework/libhelper.dylib".to_owned(),
                data: b"dylib".to_vec(),
                unix_mode: 0o100_755,
                compression: ZipCompression::Store,
            },
        ],
    );
    let nested_err = validate_exported_ipa(&nested_dylib).expect_err("nested .dylib must fail");
    assert!(nested_err.contains("nested standalone dylib"), "{nested_err}");
}

#[test]
fn r8_rejects_weakening_allowobfuscation_and_allowshrinking_modifiers() {
    let req = RequiredJniKeep {
        class_name: "io.github.nativeview.host.NativeRuntime".to_owned(),
        reason: "JNI native method",
        needs_all_members: false,
    };
    for weak in [
        "-keep,allowobfuscation class io.github.nativeview.host.NativeRuntime { native <methods>; }\n",
        "-keep,allowshrinking class io.github.nativeview.host.NativeRuntime { native <methods>; }\n",
        "-keep,includedescriptorclasses,allowobfuscation class io.github.nativeview.host.NativeRuntime { *; }\n",
    ] {
        let rules = parse_keep_rules(weak);
        assert!(
            verify_keep_rules_cover(&rules, std::slice::from_ref(&req), "weak").is_err(),
            "weakening rule must not satisfy JNI keep: {weak}"
        );
    }
    let strong = parse_keep_rules(
        "-keep,includedescriptorclasses class io.github.nativeview.host.NativeRuntime { native <methods>; }\n",
    );
    verify_keep_rules_cover(&strong, &[req], "strong")
        .expect("non-weakening modifier passes JNI keep check");
}

#[test]
fn zip_reader_rejects_duplicate_entries_and_lfh_cd_method_mismatch() {
    let tmp = tempfile::tempdir().unwrap();
    let dup_zip = tmp.path().join("dup.zip");
    write_zip_entries(
        &[
            ZipEntryInput {
                path: "Payload/Demo.app/Info.plist".to_owned(),
                data: b"first".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "Payload/Demo.app/info.plist".to_owned(),
                data: b"second".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
        ],
        &dup_zip,
    )
    .unwrap();
    let dup_err = list_zip_entry_names(&dup_zip).expect_err("case-insensitive duplicate must fail");
    assert!(dup_err.contains("duplicate zip entry path"), "{dup_err}");
    let read_err = read_zip_entry_bytes(&dup_zip, "Payload/Demo.app/Info.plist", 1024)
        .expect_err("duplicate read must fail");
    assert!(read_err.contains("duplicate zip entry path"), "{read_err}");

    let mismatch_zip = tmp.path().join("mismatch.zip");
    write_zip_entries(
        &[ZipEntryInput {
            path: "entry.txt".to_owned(),
            data: b"hello".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        }],
        &mismatch_zip,
    )
    .unwrap();
    let mut raw = fs::read(&mismatch_zip).unwrap();
    assert_eq!(&raw[0..4], b"PK\x03\x04");
    raw[8..10].copy_from_slice(&8u16.to_le_bytes()); // LFH Deflate vs CD Store
    fs::write(&mismatch_zip, &raw).unwrap();
    let m_err = read_zip_entry_bytes(&mismatch_zip, "entry.txt", 1024)
        .expect_err("LFH/CD compression method mismatch must fail");
    assert!(m_err.contains("disagrees with central directory"), "{m_err}");
}
