use std::path::PathBuf;

use super::*;

/// Mixed stream: diagnostics, a non-JSON preamble, CRLF line endings, rlib-only deps, dual
/// `cdylib` + `rlib` targets, renamed lib stems, Windows import libraries and a `bin` target.
const STREAM: &[u8] = br#"
non-json preamble
{"reason":"compiler-message","message":{"rendered":"warning"}}
{"reason":"compiler-artifact","package_id":"path+file:///dep#dep@0.1.0","target":{"kind":["lib"],"crate_types":["rlib"],"name":"dep"},"filenames":["/t/debug/libdep.rlib"],"executable":null}
{"reason":"compiler-artifact","package_id":"path+file:///repo/examples/studio-workspace/cdylib#nativeview-studio-workspace@0.1.0","target":{"kind":["cdylib","rlib"],"crate_types":["cdylib","rlib"],"name":"nativeview_studio_workspace"},"filenames":["/custom-target/release/libnativeview_studio_workspace.rlib","/custom-target/release/libnativeview_studio_workspace.dylib"],"fresh":true}
{"reason":"compiler-artifact","package_id":"path+file:///win#win-app@0.1.0","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"win_app"},"filenames":["C:\\t\\x86_64-pc-windows-msvc\\debug\\win_app.dll.lib","C:\\t\\x86_64-pc-windows-msvc\\debug\\win_app.dll","C:\\t\\x86_64-pc-windows-msvc\\debug\\win_app.pdb"],"executable":null}
{"reason":"compiler-artifact","package_id":"path+file:///repo/pkg#renamed-pkg@0.1.0","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"custom_lib_stem"},"filenames":["/t/debug/libcustom_lib_stem.so"]}
{"reason":"compiler-artifact","package_id":"path+file:///repo/dir-named#0.2.0","target":{"kind":["staticlib"],"crate_types":["staticlib"],"name":"dir_named"},"filenames":["/t/debug/libdir_named.a"]}
{"reason":"compiler-artifact","package_id":"legacy-pkg 0.1.0 (path+file:///repo/legacy)","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"legacy_stem"},"filenames":["/t/debug/liblegacy_stem.so"]}
{"reason":"compiler-artifact","package_id":"path+file:///tools#my-tool@0.1.0","target":{"kind":["bin"],"crate_types":["bin"],"name":"my-tool"},"filenames":["/t/debug/my-tool"],"executable":"/t/debug/my-tool"}
{"reason":"build-finished","success":true}
"#;

fn crlf(stream: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(stream).replace('\n', "\r\n").into_bytes()
}

#[test]
fn cdylib_matches_by_package_name_target_name_and_exact_package_id() {
    let expected = PathBuf::from("/custom-target/release/libnativeview_studio_workspace.dylib");
    for owner in [
        ArtifactOwner::Name("nativeview-studio-workspace"),
        ArtifactOwner::Name("nativeview_studio_workspace"),
        ArtifactOwner::PackageId(
            "path+file:///repo/examples/studio-workspace/cdylib#nativeview-studio-workspace@0.1.0",
        ),
    ] {
        assert_eq!(parse_cdylib_artifact(STREAM, owner, ".dylib"), Ok(expected.clone()), "{owner}");
        assert_eq!(parse_cdylib_artifact(&crlf(STREAM), owner, ".dylib"), Ok(expected.clone()));
    }
}

#[test]
fn renamed_lib_stems_resolve_through_every_package_id_form() {
    assert_eq!(
        parse_cdylib_artifact(STREAM, ArtifactOwner::Name("renamed-pkg"), ".so"),
        Ok(PathBuf::from("/t/debug/libcustom_lib_stem.so"))
    );
    assert_eq!(
        parse_cdylib_artifact(STREAM, ArtifactOwner::Name("legacy-pkg"), ".so"),
        Ok(PathBuf::from("/t/debug/liblegacy_stem.so"))
    );
    assert_eq!(
        parse_lib_artifact(STREAM, ArtifactOwner::Name("dir-named"), "staticlib", ".a").map(|a| a.path),
        Ok(PathBuf::from("/t/debug/libdir_named.a"))
    );
}

#[test]
fn windows_dll_skips_import_lib_and_pdb_but_keeps_them_as_siblings() {
    let artifact = parse_lib_artifact(STREAM, ArtifactOwner::Name("win_app"), "cdylib", ".dll")
        .expect("windows dll");
    assert_eq!(artifact.path, PathBuf::from(r"C:\t\x86_64-pc-windows-msvc\debug\win_app.dll"));
    assert_eq!(artifact.files.len(), 3);
    assert!(artifact.files.contains(&artifact.path));
}

#[test]
fn package_id_owner_never_falls_back_to_names() {
    assert!(parse_cdylib_artifact(STREAM, ArtifactOwner::PackageId("win_app"), ".dll").is_err());
    assert!(
        parse_cdylib_artifact(STREAM, ArtifactOwner::PackageId("path+file:///win#win-app@0.2.0"), ".dll")
            .is_err()
    );
}

#[test]
fn rejects_missing_packages_wrong_crate_types_and_wrong_suffixes() {
    let err = parse_cdylib_artifact(STREAM, ArtifactOwner::Name("missing"), ".dylib").unwrap_err();
    assert!(err.contains("'missing'") && err.contains("`cdylib`") && err.contains("'.dylib'"), "{err}");
    assert!(parse_cdylib_artifact(STREAM, ArtifactOwner::Name("dep"), ".rlib").is_err());
    assert!(parse_cdylib_artifact(STREAM, ArtifactOwner::Name("dir-named"), ".a").is_err());
    assert!(parse_cdylib_artifact(STREAM, ArtifactOwner::Name("win_app"), ".so").is_err());
    assert!(parse_cdylib_artifact(b"", ArtifactOwner::Name("win_app"), ".dll").is_err());
}

#[test]
fn later_messages_win_over_earlier_ones() {
    let stream = br#"{"reason":"compiler-artifact","package_id":"p#a@1","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"a"},"filenames":["/old/liba.so"]}
{"reason":"compiler-artifact","package_id":"p#a@1","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"a"},"filenames":["/new/liba.so"]}"#;
    assert_eq!(
        parse_cdylib_artifact(stream, ArtifactOwner::Name("a"), ".so"),
        Ok(PathBuf::from("/new/liba.so"))
    );
}

#[test]
fn bin_matches_exact_target_name_and_optional_package_id() {
    let exe = PathBuf::from("/t/debug/my-tool");
    assert_eq!(parse_bin_artifact(STREAM, None, "my-tool"), Ok(exe.clone()));
    assert_eq!(parse_bin_artifact(STREAM, Some("path+file:///tools#my-tool@0.1.0"), "my-tool"), Ok(exe));
    assert!(parse_bin_artifact(STREAM, None, "my_tool").is_err(), "bin names compare exactly");
    assert!(parse_bin_artifact(STREAM, Some("path+file:///win#win-app@0.1.0"), "my-tool").is_err());
    assert!(parse_bin_artifact(STREAM, None, "other-bin").is_err());
    assert!(parse_bin_artifact(STREAM, None, "win_app").is_err(), "cdylib targets are not bins");
}

#[test]
fn package_names_and_crate_name_folding() {
    assert_eq!(package_name_from_id("registry+https://github.com/rust-lang/crates.io-index#serde@1.0.0"), "serde");
    assert_eq!(package_name_from_id("path+file:///repo/my-crate#0.1.0"), "my-crate");
    assert_eq!(package_name_from_id(r"path+file:///C:\repo\my-crate#0.1.0"), "my-crate");
    assert_eq!(package_name_from_id("my-crate 0.1.0 (path+file:///repo)"), "my-crate");
    assert!(same_crate_name("a-b_c", "a_b-c"));
    assert!(!same_crate_name("a-b", "a-bc"));
    assert!(!same_crate_name("ab", "a-"));
}
