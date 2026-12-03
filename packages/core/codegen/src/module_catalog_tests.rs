use super::*;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nve_mod_catalog_{tag}_{}", std::process::id()));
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
        "[package]\nname = \"nve-secure-store\"\n\n\
         [package.metadata.nve.direct_host]\n\
         os_spec = true\ndefault_os_link = true\napple_os_target = true\nrouting = \"pure_os\"\n",
    );
    write_mod(
        &root,
        "camera",
        "[package]\nname = \"nve-camera\"\n\n\
         [package.metadata.nve.direct_host]\n\
         optional = true\ncore_accessor_name = \"camera_core\"\n\
         [package.metadata.nve.direct_host.apple]\n\
         subdir = \"camera\"\nguard_target = \"nve_camera_cxx\"\ntarget = \"nve::camera_apple_core\"\n\
         raw_targets = [\"nve_camera_apple_core\"]\ninclude = \"\\\"NveAppleCameraHost.hpp\\\"\"\n\
         core_accessor_type = \"NveCameraAppleCore*\"\ncore_accessor_expr = \"camera_reg_.core()\"\n\n\
         [package.metadata.nve.component]\noptional = true\n\
         [package.metadata.nve.component.apple]\n\
         subdir = \"camera/apple\"\ntarget = \"nve::camera_apple\"\nraw_targets = [\"nve_camera_apple\"]\n\
         header = \"\\\"NveAppleCamera.h\\\"\"\nobjc = true\n\
         factory = \"nve::apple::make_camera_table_plugin\"\ndirect_host_arg = \"camera_core\"\n",
    );
    let catalog = discover_module_catalog_in(&[root.as_path()]).expect("discover");
    assert_eq!(catalog.direct_hosts.len(), 2);
    assert_eq!(catalog.component_plugins.len(), 1);
    let file = generate_cmake_module_catalog(&catalog).expect("emit");
    assert_eq!(file.relative_path, CMAKE_CATALOG_PATH);
    assert!(file.content.contains("Section 1: direct_host"));
    assert!(file.content.contains("Section 2: component_plugin"));
    assert!(file.content.contains("NVE_CATALOG_ROUTING_PURE_OS secure_store"));
    assert!(file.content.contains("NVE_CATALOG_COMPONENT_CAMERA_APPLE_DIRECT_HOST_ARG \"camera_core\""));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rejects_unknown_keys_os_and_backends() {
    let cases = [
        (
            "unknown_dh_key",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\ntypo_key = true\n",
            "unknown key `typo_key`",
        ),
        (
            "unknown_dh_os",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\noptional = true\n\
             [package.metadata.nve.direct_host.macos]\nsubdir = \"bad\"\nguard_target = \"g\"\ntarget = \"t\"\ninclude = \"\\\"a.h\\\"\"\n",
            "unknown key `macos`",
        ),
        (
            "unknown_dh_os_field",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\noptional = true\n\
             [package.metadata.nve.direct_host.apple]\nsubdir = \"bad\"\nguard_target = \"g\"\ntarget = \"t\"\ninclude = \"\\\"a.h\\\"\"\nextra = 1\n",
            "unknown key `extra`",
        ),
        (
            "unknown_comp_key",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\nbogus = 1\n",
            "unknown key `bogus`",
        ),
        (
            "unknown_comp_backend",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.cocoa]\nsubdir = \"bad\"\ntarget = \"t\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "unknown key `cocoa`",
        ),
        (
            "unknown_comp_backend_field",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\nsubdir = \"bad\"\ntarget = \"t\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\nnope = true\n",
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
            "nve_not_table",
            "[package]\nname = \"nve-bad\"\n[package.metadata]\nnve = true\n",
            "must be a table",
        ),
        (
            "dh_not_table",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve]\ndirect_host = true\n",
            "must be a TOML table",
        ),
        (
            "comp_not_table",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve]\ncomponent = []\n",
            "must be a TOML table",
        ),
        (
            "bool_coercion",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\nos_spec = \"true\"\n",
            "must be a boolean",
        ),
        (
            "str_coercion",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\nsnake = 42\n",
            "must be a string",
        ),
        (
            "objc_coercion",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\nsubdir = \"bad\"\ntarget = \"t\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\nobjc = \"yes\"\n",
            "must be a boolean",
        ),
        (
            "os_subtable_not_table",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\napple = \"bad\"\n",
            "must be a TOML table",
        ),
        (
            "comp_optional_false",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = false\n",
            "`optional = false` is unsupported",
        ),
        (
            "dh_bindings_optional_false",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.direct_host]\noptional = false\n\
             [package.metadata.nve.direct_host.apple]\nsubdir = \"bad\"\nguard_target = \"g\"\ntarget = \"t\"\ninclude = \"\\\"a.h\\\"\"\n",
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
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\nsnake = \"bad) evil(\"\n",
            "valid ASCII identifier",
        ),
        (
            "bad_target",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\nsubdir = \"bad/apple\"\ntarget = \"nve::ok;evil\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "unsafe for CMake target tokens",
        ),
        (
            "bad_raw_target",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\nsubdir = \"bad/apple\"\ntarget = \"nve::ok\"\nraw_targets = [\"ok $ENV{X}\"]\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "unsafe for CMake target tokens",
        ),
        (
            "bad_subdir_traversal",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\nsubdir = \"../escape\"\ntarget = \"nve::ok\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\n",
            "safe relative path",
        ),
        (
            "bad_direct_host_arg",
            "[package]\nname = \"nve-bad\"\n[package.metadata.nve.component]\noptional = true\n\
             [package.metadata.nve.component.apple]\nsubdir = \"bad/apple\"\ntarget = \"nve::ok\"\nheader = \"\\\"a.h\\\"\"\nfactory = \"f\"\ndirect_host_arg = \"a(); b\"\n",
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
        "[package]\nname = \"nve-blur\"\n[package.metadata.nve.component]\noptional = true\n",
    );
    write_mod(
        &overlay,
        "sparkline-card",
        "[package]\nname = \"nve-sparkline-card\"\n\
         [package.metadata.nve]\ntables = [\"SparklineCard\"]\n\
         [package.metadata.nve.component]\noptional = true\n",
    );
    let catalog = discover_module_catalog_in(&[overlay.as_path(), base.as_path()]).expect("discover overlay");
    let snakes: Vec<&str> = catalog.component_plugins.iter().map(|c| c.snake.as_str()).collect();
    assert_eq!(snakes, vec!["blur", "sparkline_card"]);
    let file = generate_cmake_module_catalog(&catalog).expect("emit");
    assert!(file.content.contains("set(NVE_CATALOG_COMPONENT_PLUGINS blur sparkline_card)"));
    assert!(file.content.contains("set(NVE_CATALOG_OPTIONAL_MODULES blur sparkline_card)"));
    assert!(file.content.contains("set(NVE_CATALOG_COMPONENT_SPARKLINE_CARD_BACKENDS \"\")"));
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(&overlay);
}
