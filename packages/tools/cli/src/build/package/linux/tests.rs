use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::*;
use crate::build::package::archive::read_tar_zst_entries;
use crate::build::package::delta::read_unix_ar;
use crate::build::signing::linux::ResolvedLinuxSigning;

fn sample_linux_manifest() -> NvManifest {
    NvManifest::parse_toml(
        r#"
[app]
name = "Acme Studio"
id = "com.acme.studio"
executable = "acme-studio"
url_schemes = ["acme"]

[linux]
comment = "Creative workspace for NativeView"
categories = ["Graphics", "Utility"]

[package.linux]
formats = ["appimage", "deb", "rpm", "tar.zst"]
maintainer = "Acme Release Team <release@example.com>"
license = "MIT"
homepage = "https://example.com/acme-studio"
summary = "NativeView creative desktop studio"
depends_deb = ["libgtk-4-1", "libc6 (>= 2.34)"]
depends_rpm = ["gtk4 >= 4.10", "glibc >= 2.34"]
section = "graphics"
"#,
    )
    .expect("parse linux manifest")
}

#[test]
fn md5_matches_rfc1321_reference_vectors() {
    assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(md5_hex(b"a"), "0cc175b9c0f1b6a831c399e269772661");
    assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(md5_hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
    assert_eq!(
        md5_hex(b"abcdefghijklmnopqrstuvwxyz"),
        "c3fcd3d76192e4007dfb496cca67e13b"
    );
}

#[test]
fn pure_rust_deb_round_trips_ar_control_md5sums_and_data_tar_zst_deterministically() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app_dir = tmp.path().join("app");
    let out1 = tmp.path().join("out1");
    let out2 = tmp.path().join("out2");
    fs::create_dir_all(&app_dir).unwrap();

    let fake_bin = tmp.path().join("nv_gtk_shell");
    let fake_lib = tmp.path().join("libacme_studio.so");
    fs::write(&fake_bin, b"\x7fELFfake-linux-binary").unwrap();
    fs::write(&fake_lib, b"\x7fELFfake-app-cdylib").unwrap();

    let manifest = sample_linux_manifest();
    let info = ManifestAppInfo::new("acme-studio", "2.1.0-rc.1", "acme_studio");

    let spec1 = LinuxPackageSpec {
        out_dir: &out1,
        manifest_dir: &app_dir,
        manifest: &manifest,
        info: &info,
        shell_binary: &fake_bin,
        app_dylib: Some(&fake_lib),
        runtime_libs: &[],
        host_modules: &[],
        extra_files: &[],
        arch: "x86_64",
        formats: &[PackageFormat::Deb],
        signing: &ResolvedLinuxSigning::Disabled,
        include_assets: false,
    };
    let (art1, sig1) = package_linux_deb(&spec1).expect("package deb 1");
    assert!(sig1.is_none());
    assert_eq!(art1.format, PackageFormat::Deb);
    assert_eq!(art1.arch, "amd64");
    assert_eq!(art1.filename, "acme-studio-v2.1.0-rc.1-amd64.deb");

    let spec2 = LinuxPackageSpec { out_dir: &out2, ..spec1 };
    let (art2, _) = package_linux_deb(&spec2).expect("package deb 2");
    let bytes1 = fs::read(&art1.path).expect("read deb 1");
    let bytes2 = fs::read(&art2.path).expect("read deb 2");
    assert_eq!(bytes1, bytes2, ".deb archive must be byte-for-byte deterministic");

    let members = read_unix_ar(&bytes1).expect("parse ar");
    assert_eq!(members.len(), 3);
    assert_eq!(members[0].0, "debian-binary");
    assert_eq!(members[0].2, b"2.0\n");
    assert_eq!(members[1].0, "control.tar.gz");
    assert_eq!(members[2].0, "data.tar.zst");

    let gz = GzDecoder::new(members[1].2.as_slice());
    let mut ctrl_tar = tar::Archive::new(gz);
    let mut ctrl_files: BTreeMap<String, String> = BTreeMap::new();
    for entry_res in ctrl_tar.entries().expect("control entries") {
        let mut entry = entry_res.expect("control entry");
        let path = entry.path().unwrap().to_string_lossy().into_owned();
        let mut content = String::new();
        entry.read_to_string(&mut content).expect("read control file");
        ctrl_files.insert(path, content);
    }
    let control = ctrl_files
        .get("./control")
        .or_else(|| ctrl_files.get("control"))
        .expect("missing control file");
    assert!(control.contains("Package: acme-studio\n"), "{control}");
    assert!(control.contains("Version: 2.1.0~rc.1\n"), "{control}");
    assert!(control.contains("Section: graphics\n"), "{control}");
    assert!(control.contains("Architecture: amd64\n"), "{control}");
    assert!(control.contains("Maintainer: Acme Release Team <release@example.com>\n"), "{control}");
    assert!(control.contains("Depends: libgtk-4-1, libc6 (>= 2.34)\n"), "{control}");
    assert!(control.contains("Homepage: https://example.com/acme-studio\n"), "{control}");
    assert!(control.contains("Description: NativeView creative desktop studio\n"), "{control}");

    let md5sums = ctrl_files
        .get("./md5sums")
        .or_else(|| ctrl_files.get("md5sums"))
        .expect("missing md5sums");

    let zstd_dec = zstd::stream::read::Decoder::new(members[2].2.as_slice()).expect("zstd dec");
    let mut data_tar = tar::Archive::new(zstd_dec);
    let mut data_files: BTreeMap<String, (u32, Vec<u8>)> = BTreeMap::new();
    for entry_res in data_tar.entries().expect("data entries") {
        let mut entry = entry_res.expect("data entry");
        let raw_path = entry.path().unwrap().to_string_lossy().into_owned();
        let norm = raw_path.trim_start_matches("./").to_owned();
        let mode = entry.header().mode().unwrap() & 0o777;
        if entry.header().entry_type().is_file() {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).expect("read data entry");
            data_files.insert(norm, (mode, buf));
        }
    }
    assert_eq!(data_files.get("usr/bin/acme-studio").map(|(m, _)| *m), Some(0o755));
    // With `app_dylib`, `/usr/bin/<exe>` is a thin POSIX wrapper setting LD_LIBRARY_PATH and
    // exec'ing `/usr/lib/<pkg>/<exe>`.
    let wrapper_text =
        String::from_utf8(data_files.get("usr/bin/acme-studio").unwrap().1.clone()).unwrap();
    assert!(wrapper_text.starts_with("#!/bin/sh\n"), "{wrapper_text}");
    assert!(
        wrapper_text.contains("LD_LIBRARY_PATH=\"/usr/lib/acme-studio${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}\""),
        "{wrapper_text}"
    );
    assert!(wrapper_text.contains("exec '/usr/lib/acme-studio/acme-studio' \"$@\""), "{wrapper_text}");
    assert_eq!(
        data_files.get("usr/lib/acme-studio/acme-studio"),
        Some(&(0o755, b"\x7fELFfake-linux-binary".to_vec()))
    );
    assert_eq!(
        data_files.get("usr/lib/acme-studio/libacme_studio.so").map(|(m, _)| *m),
        Some(0o644)
    );
    assert_eq!(
        data_files
            .get("usr/share/applications/com.acme.studio.desktop")
            .map(|(m, _)| *m),
        Some(0o644)
    );
    assert_eq!(
        data_files
            .get("usr/share/icons/hicolor/256x256/apps/com.acme.studio.png")
            .map(|(m, _)| *m),
        Some(0o644)
    );

    let mut md5_lines = BTreeMap::new();
    for line in md5sums.lines() {
        let (hash, rel) = line.split_once("  ").expect("md5sums format");
        md5_lines.insert(rel.to_owned(), hash.to_owned());
    }
    assert_eq!(md5_lines.len(), data_files.len());
    for (rel, (_, bytes)) in &data_files {
        assert_eq!(
            md5_lines.get(rel).map(String::as_str),
            Some(md5_hex(bytes).as_str()),
            "md5 mismatch for {rel}"
        );
    }
}

#[test]
fn rpm_spec_rendering_tar_zst_and_dry_run_plan() {
    let manifest = sample_linux_manifest();
    let info = ManifestAppInfo::new("acme-studio", "2.1.0-beta.1", "acme_studio");

    let spec = render_linux_rpm_spec(
        &manifest,
        &info,
        Path::new("/tmp/rpm/STAGE"),
        &["libacme_studio.so".to_owned()],
        &["assets/logo.png".to_owned()],
        true,
    )
    .expect("render rpm spec");
    assert!(spec.contains("Name: acme-studio\n"));
    assert!(spec.contains("Version: 2.1.0~beta.1\n"));
    assert!(spec.contains("License: MIT\n"));
    assert!(spec.contains("URL: https://example.com/acme-studio\n"));
    assert!(spec.contains("Packager: Acme Release Team <release@example.com>\n"));
    assert!(spec.contains("Requires: gtk4 >= 4.10\n"));
    assert!(spec.contains("Requires: glibc >= 2.34\n"));
    assert!(spec.contains("install -m 0755 '/tmp/rpm/STAGE/usr/bin/acme-studio' '%{buildroot}/usr/bin/acme-studio'\n"));
    assert!(spec.contains("install -m 0755 '/tmp/rpm/STAGE/usr/lib/acme-studio/acme-studio' '%{buildroot}/usr/lib/acme-studio/acme-studio'\n"));
    assert!(spec.contains("mkdir -p '%{buildroot}/usr/lib/acme-studio/assets'\n"));
    assert!(spec.contains("install -m 0644 '/tmp/rpm/STAGE/usr/lib/acme-studio/assets/logo.png' '%{buildroot}/usr/lib/acme-studio/assets/logo.png'\n"));
    assert!(spec.contains("%attr(0755, root, root) /usr/bin/acme-studio\n"));
    assert!(spec.contains("%attr(0755, root, root) /usr/lib/acme-studio/acme-studio\n"));
    assert!(spec.contains("%attr(0644, root, root) /usr/lib/acme-studio/libacme_studio.so\n"));
    assert!(spec.contains("%attr(0644, root, root) /usr/lib/acme-studio/assets/logo.png\n"));
    assert!(spec.contains("%attr(0644, root, root) /usr/share/applications/com.acme.studio.desktop\n"));

    // RPM macro escaping (`%` -> `%%`) across all metadata/description fields & metachar rejection.
    let mut macro_manifest = sample_linux_manifest();
    macro_manifest.package.linux.summary = Some("100% native %{expand:pwn}".to_owned());
    macro_manifest.package.linux.license = Some("MIT %macro".to_owned());
    macro_manifest.package.linux.homepage = Some("https://example.com/%20studio".to_owned());
    macro_manifest.package.linux.maintainer = Some("Team 100% <a@b.invalid>".to_owned());
    macro_manifest.package.linux.depends_rpm = vec!["gtk4 >= 4.10 %evil".to_owned()];
    let escaped_spec = render_linux_rpm_spec(
        &macro_manifest,
        &info,
        Path::new("/tmp/rpm/STAGE"),
        &[],
        &[],
        false,
    )
    .expect("escaped rpm spec");
    assert!(escaped_spec.contains("Summary: 100%% native %%{expand:pwn}\n"), "{escaped_spec}");
    assert!(escaped_spec.contains("License: MIT %%macro\n"), "{escaped_spec}");
    assert!(escaped_spec.contains("URL: https://example.com/%%20studio\n"), "{escaped_spec}");
    assert!(escaped_spec.contains("Packager: Team 100%% <a@b.invalid>\n"), "{escaped_spec}");
    assert!(escaped_spec.contains("Requires: gtk4 >= 4.10 %%evil\n"), "{escaped_spec}");
    assert!(escaped_spec.contains("%description\n100%% native %%{expand:pwn}\n"), "{escaped_spec}");

    // Metacharacters / shell injection in filenames must be rejected.
    assert!(render_linux_rpm_spec(
        &manifest,
        &info,
        Path::new("/tmp/rpm/STAGE"),
        &["libfoo.so;rm -rf /".to_owned()],
        &[],
        false,
    )
    .is_err());
    assert!(render_linux_rpm_spec(
        &manifest,
        &info,
        Path::new("/tmp/rpm/STAGE"),
        &[],
        &["assets/$(id).png".to_owned()],
        false,
    )
    .is_err());

    let rpm_cmd = build_rpmbuild_command(
        Path::new("/tmp/out/.rpmbuild"),
        Path::new("/tmp/out/.rpmbuild/SPECS/acme-studio.spec"),
        "x86_64",
    );
    assert_eq!(
        rpm_cmd.format_redacted(),
        "rpmbuild -bb --define _topdir /tmp/out/.rpmbuild --target x86_64 /tmp/out/.rpmbuild/SPECS/acme-studio.spec"
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let fake_bin = tmp.path().join("nv_gtk_shell");
    fs::write(&fake_bin, b"#!/bin/sh\nexit 0\n").unwrap();
    let out_dir = tmp.path().join("out");
    let (tar_art, sig) = package_linux_tar_zst(&LinuxPackageSpec {
        out_dir: &out_dir,
        manifest_dir: tmp.path(),
        manifest: &manifest,
        info: &info,
        shell_binary: &fake_bin,
        app_dylib: None,
        runtime_libs: &[],
        host_modules: &[],
        extra_files: &[],
        arch: "aarch64",
        formats: &[PackageFormat::TarZst],
        signing: &ResolvedLinuxSigning::Disabled,
        include_assets: false,
    })
    .expect("package linux tar.zst");
    assert!(sig.is_none());
    assert_eq!(tar_art.filename, "acme-studio-v2.1.0-beta.1-linux-aarch64.tar.zst");
    let entries = read_tar_zst_entries(&tar_art.path).expect("read tar.zst");
    let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"acme-studio"), "paths: {paths:?}");
    assert!(paths.contains(&".nv-install-root"), "paths: {paths:?}");
    assert!(paths.contains(&"com.acme.studio.desktop"), "paths: {paths:?}");
    assert!(paths.contains(&"com.acme.studio.png"), "paths: {paths:?}");

    let plan = format_linux_package_plan(
        Path::new("/tmp/linux-out"),
        &manifest,
        &info,
        "x86_64",
        &[
            PackageFormat::AppImage,
            PackageFormat::Deb,
            PackageFormat::Rpm,
            PackageFormat::TarZst,
        ],
        &ResolvedLinuxSigning::Disabled,
    )
    .expect("linux plan");
    assert!(plan.contains("appimagetool"));
    assert!(plan.contains("pure-Rust ar + control.tar.gz + data.tar.zst"));
    assert!(plan.contains("rpmbuild -bb"));
    assert!(plan.contains("acme-studio-v2.1.0-beta.1-linux-x86_64.tar.zst"));
}
