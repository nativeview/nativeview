use super::*;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_mod_catalog_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_mod(root: &Path, cap: &str, toml_body: &str) {
    let dir = root.join(MODULES_DIR).join(cap);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Cargo.toml"), toml_body).unwrap();
}

#[test]
fn discovers_two_part_catalog_and_emits_cmake() {
    let root = temp_dir("two_part");
    write_mod(
        &root,
        "secure-store",
        "[package]\nname = \"nativeview-secure-store\"\n\n\
         [package.metadata.nativeview.direct_host]\n\
         os_spec = true\ndefault_os_link = true\napple_os_target = true\nrouting = \"pure_os\"\n",
    );
    write_mod(
        &root,
        "camera",
        "[package]\nname = \"nativeview-camera\"\n\n\
         [package.metadata.nativeview.direct_host]\n\
         optional = true\ncore_accessor_name = \"camera_core\"\n\
         [package.metadata.nativeview.direct_host.apple]\n\
         subdir = \"camera\"\nguard_target = \"nv_camera_cxx\"\ntarget = \"nv::camera_apple_core\"\n\
         raw_targets = [\"nv_camera_apple_core\"]\ninclude = \"<nv/camera/apple/host.hpp>\"\n\
         core_accessor_type = \"NativeViewCameraAppleCore*\"\ncore_accessor_expr = \"camera_reg_.core()\"\n\n\
         [package.metadata.nativeview.component]\noptional = true\n\
         [package.metadata.nativeview.component.apple]\n\
         subdir = \"camera/apple\"\ntarget = \"nv::camera_apple\"\nraw_targets = [\"nv_camera_apple\"]\n\
         header = \"<nv/camera/apple/plugin.h>\"\nobjc = true\n\
         factory = \"nv::apple::make_camera_table_plugin\"\ndirect_host_arg = \"camera_core\"\n",
    );
    let catalog = discover_module_catalog_in(&[root.as_path()]).expect("discover");
    assert_eq!(catalog.direct_hosts.len(), 2);
    assert_eq!(catalog.component_plugins.len(), 1);
    let file = generate_cmake_module_catalog(&catalog).expect("emit");
    assert_eq!(file.relative_path, CMAKE_CATALOG_PATH);
    assert!(file.content.contains("Section 1: direct_host"));
    assert!(file.content.contains("Section 2: component_plugin"));
    assert!(file.content.contains("NV_CATALOG_ROUTING_PURE_OS secure_store"));
    assert!(file.content.contains("NV_CATALOG_COMPONENT_CAMERA_APPLE_DIRECT_HOST_ARG \"camera_core\""));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rejects_unknown_keys_os_and_backends() {
    let cases = [
        (
            "unknown_dh_key",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\ntypo_key = true\n",
            "unknown key `typo_key`",
        ),
        (
            "unknown_dh_os",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\noptional = true\n\
             [package.metadata.nativeview.direct_host.macos]\nsubdir = \"bad\"\nguard_target = \"g\"\ntarget = \"t\"\ninclude = \"\\\"a.h\\\"\"\n",
            "unknown key `macos`",
        ),
        (
            "unknown_dh_os_field",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\noptional = true\n\
             [package.metadata.nativeview.direct_host.apple]\nsubdir = \"bad\"\nguard_target = \"g\"\ntarget = \"t\"\ninclude = \"\\\"a.h\\\"\"\nextra = 1\n",
            "unknown key `extra`",
        ),
        (
            "unknown_comp_key",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\nbogus = 1\n",
            "unknown key `bogus`",
        ),
        (
            "unknown_comp_backend",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.cocoa]\nsubdir = \"bad\"\ntarget = \"t\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "unknown key `cocoa`",
        ),
        (
            "unknown_comp_backend_field",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.apple]\nsubdir = \"bad\"\ntarget = \"t\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\nnope = true\n",
            "unknown key `nope`",
        ),
    ];
    for (tag, body, needle) in cases {
        let root = temp_dir(tag);
        write_mod(&root, "bad", body);
        let err = discover_module_catalog_in(&[root.as_path()]).unwrap_err().to_string();
        assert!(err.contains(needle), "{tag}: expected `{needle}` in `{err}`");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn rejects_wrong_toml_types_and_optional_false() {
    let cases = [
        (
            "nv_not_table",
            "[package]\nname = \"nv-bad\"\n[package.metadata]
nativeview = true\n",
            "must be a table",
        ),
        (
            "dh_not_table",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview]\ndirect_host = true\n",
            "must be a TOML table",
        ),
        (
            "comp_not_table",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview]\ncomponent = []\n",
            "must be a TOML table",
        ),
        (
            "bool_coercion",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\nos_spec = \"true\"\n",
            "must be a boolean",
        ),
        (
            "str_coercion",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\nsnake = 42\n",
            "must be a string",
        ),
        (
            "objc_coercion",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.apple]\nsubdir = \"bad\"\ntarget = \"t\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\nobjc = \"yes\"\n",
            "must be a boolean",
        ),
        (
            "os_subtable_not_table",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\napple = \"bad\"\n",
            "must be a TOML table",
        ),
        (
            "comp_optional_false",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = false\n",
            "`optional = false` is unsupported",
        ),
        (
            "dh_bindings_optional_false",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.direct_host]\noptional = false\n\
             [package.metadata.nativeview.direct_host.apple]\nsubdir = \"bad\"\nguard_target = \"g\"\ntarget = \"t\"\ninclude = \"\\\"a.h\\\"\"\n",
            "require `optional = true`",
        ),
    ];
    for (tag, body, needle) in cases {
        let root = temp_dir(tag);
        write_mod(&root, "bad", body);
        let err = discover_module_catalog_in(&[root.as_path()]).unwrap_err().to_string();
        assert!(err.contains(needle), "{tag}: expected `{needle}` in `{err}`");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn rejects_unsafe_cmake_tokens_and_paths() {
    let cases = [
        (
            "bad_snake",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\nsnake = \"bad) evil(\"\n",
            "valid ASCII identifier",
        ),
        (
            "bad_target",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.apple]\nsubdir = \"bad/apple\"\ntarget = \"nv::ok;evil\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "unsafe for CMake target tokens",
        ),
        (
            "bad_raw_target",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.apple]\nsubdir = \"bad/apple\"\ntarget = \"nv::ok\"\nraw_targets = [\"ok $ENV{X}\"]\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "unsafe for CMake target tokens",
        ),
        (
            "bad_subdir_traversal",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.apple]\nsubdir = \"../escape\"\ntarget = \"nv::ok\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "safe relative path",
        ),
        (
            "bad_direct_host_arg",
            "[package]\nname = \"nv-bad\"\n[package.metadata.nativeview.component]\noptional = true\n\
             [package.metadata.nativeview.component.apple]\nsubdir = \"bad/apple\"\ntarget = \"nv::ok\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\ndirect_host_arg = \"a(); b\"\n",
            "valid ASCII identifier",
        ),
    ];
    for (tag, body, needle) in cases {
        let root = temp_dir(tag);
        write_mod(&root, "bad", body);
        let err = discover_module_catalog_in(&[root.as_path()]).unwrap_err().to_string();
        assert!(err.contains(needle), "{tag}: expected `{needle}` in `{err}`");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn overlay_discovers_scaffolded_component_module() {
    let base = temp_dir("overlay_base");
    let overlay = temp_dir("overlay_top");
    write_mod(
        &base,
        "blur",
        "[package]\nname = \"nativeview-blur\"\n[package.metadata.nativeview.component]\noptional = true\n",
    );
    write_mod(
        &overlay,
        "sparkline-card",
        "[package]\nname = \"nv-sparkline-card\"\n\
         [package.metadata.nativeview]\ntables = [\"SparklineCard\"]\n\
         [package.metadata.nativeview.component]\noptional = true\n",
    );
    let catalog = discover_module_catalog_in(&[overlay.as_path(), base.as_path()]).expect("discover overlay");
    let snakes: Vec<&str> = catalog.component_plugins.iter().map(|c| c.snake.as_str()).collect();
    assert_eq!(snakes, vec!["blur", "sparkline_card"]);
    let file = generate_cmake_module_catalog(&catalog).expect("emit");
    assert!(file.content.contains("set(NV_CATALOG_COMPONENT_PLUGINS blur sparkline_card)"));
    assert!(file.content.contains("set(NV_CATALOG_OPTIONAL_MODULES blur sparkline_card)"));
    assert!(file.content.contains("set(NV_CATALOG_COMPONENT_SPARKLINE_CARD_BACKENDS \"\")"));
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(&overlay);
}

#[test]
fn supports_toolkit_direct_hosts_and_portable_windows_flag() {
    let root = temp_dir("toolkit_dh");
    write_mod(
        &root,
        "webview",
        "[package]\nname = \"nativeview-webview\"\n\n\
         [package.metadata.nativeview.direct_host]\noptional = true\n\
         [package.metadata.nativeview.direct_host.gtk]\n\
         subdir = \"webview/gtk\"\nguard_target = \"nv::webview_gtk\"\ntarget = \"nv::webview_gtk\"\n\
         include = \"<nv/webview/gtk/host.hpp>\"\n\
         [package.metadata.nativeview.direct_host.qt]\n\
         subdir = \"webview/qt\"\nguard_target = \"nv::webview_qt\"\ntarget = \"nv::webview_qt\"\n\
         include = \"<nv/webview/qt/host.hpp>\"\n\
         [package.metadata.nativeview.direct_host.windows]\n\
         subdir = \"webview/windows\"\nguard_target = \"nv::webview_windows\"\ntarget = \"nv::webview_windows\"\n\
         include = \"<nv/webview/windows/host.hpp>\"\nportable = true\n",
    );
    let catalog = discover_module_catalog_in(&[root.as_path()]).expect("discover toolkit direct hosts");
    let file = generate_cmake_module_catalog(&catalog).expect("emit");
    assert!(file.content.contains("NV_CATALOG_DIRECT_HOST_WEBVIEW_OS_LIST gtk qt windows"));
    assert!(file.content.contains("NV_CATALOG_DIRECT_HOST_WEBVIEW_WINDOWS_PORTABLE 1"));
    assert!(file.content.contains("NV_CATALOG_DIRECT_HOST_WEBVIEW_GTK_PORTABLE 0"));
    let _ = std::fs::remove_dir_all(&root);
}
