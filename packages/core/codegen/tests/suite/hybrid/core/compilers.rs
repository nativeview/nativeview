use super::*;

#[test]
fn real_compiler_verifies_c11_and_cpp20_headers() {
    if !common::require_tool("clang") || !common::require_tool("clang++") {
        return;
    }

    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).unwrap();
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).unwrap();
    let dir = temp_test_dir("cpp");
    common::write_generated_c_abi_headers(&dir);
    cpp_out.write_to_dir(&dir).unwrap();

    let abi_h = dir.join("CryptoHybridAbi.generated.h");

    // 1. Verify pure C11 header directly (`-x c-header`) AND included from a C11 translation unit
    let c_driver = dir.join("driver.c");
    std::fs::write(
        &c_driver,
        r#"
#include "CryptoHybridAbi.generated.h"
int _check_c11(const NvHybridCryptoVTable* vt) {
  return vt && vt->abi_version == NV_HYBRID_ABI_VERSION
      && vt->interface_id == NV_HYBRID_CRYPTO_INTERFACE_ID
      && vt->schema_hash == NV_HYBRID_CRYPTO_SCHEMA_HASH;
}
"#,
    )
    .unwrap();

    let c_header_check = Command::new("clang")
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-x",
            "c-header",
            "-fsyntax-only",
        ])
        .arg(format!("-I{}", dir.display()))
        .arg(&abi_h)
        .output()
        .expect("run clang on generated C11 header");
    assert!(
        c_header_check.status.success(),
        "C11 header failed clang -std=c11 -Werror:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&c_header_check.stdout),
        String::from_utf8_lossy(&c_header_check.stderr)
    );

    let c_tu_check = Command::new("clang")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(format!("-I{}", dir.display()))
        .arg(&c_driver)
        .output()
        .expect("run clang on C11 driver");
    assert!(
        c_tu_check.status.success(),
        "C11 driver failed clang -std=c11 -Werror:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&c_tu_check.stdout),
        String::from_utf8_lossy(&c_tu_check.stderr)
    );

    // 2. Verify C++20 spec & client header with `-std=c++20 -Wall -Wextra -Werror -fsyntax-only`
    let cpp_driver = dir.join("driver.cpp");
    std::fs::write(
        &cpp_driver,
        r#"
#include "CryptoHybridSpec.generated.hpp"
void _check_instantiation(const NvHybridCryptoVTable* cvt, const NvHybridVideoSurfaceVTable* vvt) {
  nv::hybrid::CryptoClient crypto(cvt);
  (void)crypto.add(1, 2);
  nv::hybrid::VideoSurfaceClient video(vvt);
  nv::hybrid::VideoSurfaceProps props;
  props.sourceUrl = "https://example.com/video.mp4";
  props.muted = true;
  video.setProps(props);
  video.seek(4200);
}
"#,
    )
    .unwrap();

    let cpp_check = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(format!("-I{}", dir.display()))
        .arg(&cpp_driver)
        .output()
        .expect("run clang++ on generated C++20 header");
    assert!(
        cpp_check.status.success(),
        "C++20 header failed clang++ -std=c++20 -Werror:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&cpp_check.stdout),
        String::from_utf8_lossy(&cpp_check.stderr)
    );

    // 3. Also compile-check generated C++20 JNI glue (`CryptoHybridJni.cpp`) against a standard JNI stub header
    let kt_out = generate_hybrid_target(&spec, HybridTarget::Kotlin).unwrap();
    kt_out.write_to_dir(&dir).unwrap();
    std::fs::write(dir.join("jni.h"), FAKE_JNI_H).unwrap();

    let jni_check = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(format!("-I{}", dir.display()))
        .arg(dir.join("CryptoHybridJni.generated.cpp"))
        .output()
        .expect("run clang++ on generated JNI C++20 glue");
    assert!(
        jni_check.status.success(),
        "C++20 JNI glue failed clang++ -std=c++20 -Werror:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&jni_check.stdout),
        String::from_utf8_lossy(&jni_check.stderr)
    );

    // 4. Also compile-check shadowing names (`raw` in POD `to_abi()`, and client member names
    //    `vtable_`/`handle_`/`own`/`take_string`/`take_bytes` as method parameters).
    let shadow_spec = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    #[nv_hybrid_struct]
    pub struct RawPod {
        pub raw: u32,
    }

    #[nv_hybrid_module(name = "Shadow", binding = "vtable")]
    pub trait ShadowSpec {
        fn collide(
            &self,
            vtable: RawPod,
            handle: String,
            own: Vec<u8>,
            take_string: Vec<i32>,
            take_bytes: NvValue,
        ) -> Result<String, String>;
        fn echo_val(&self, own: Vec<u8>) -> NvValue;
    }
}
"#,
    )
    .unwrap();
    generate_hybrid_target(&shadow_spec, HybridTarget::Cpp)
        .unwrap()
        .write_to_dir(&dir)
        .unwrap();
    let shadow_driver = dir.join("shadow.cpp");
    std::fs::write(
        &shadow_driver,
        r#"
#include "ShadowHybridSpec.generated.hpp"
std::string _check_shadow(const NvHybridShadowVTable* vt) {
  nv::hybrid::ShadowClient c(vt);
  (void)c.echoVal({});
  return c.collide(nv::hybrid::RawPod{1u}, "a", {}, {1}, nv::hybrid::DynamicValue{});
}
"#,
    )
    .unwrap();
    let shadow_check = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(format!("-I{}", dir.display()))
        .arg(&shadow_driver)
        .output()
        .expect("run clang++ on shadowing C++20 header");
    assert!(
        shadow_check.status.success(),
        "Shadowing C++20 header failed clang++:\n{}",
        String::from_utf8_lossy(&shadow_check.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

pub(super) fn write_offline_dart_package_config(dir: &Path, pkg_name: &str) {
    let host_root = common::prepare_offline_nv_host_pkg(dir);
    let canonical_host = std::fs::canonicalize(&host_root).unwrap_or(host_root);
    let canonical_dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let to_file_uri = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        if s.starts_with('/') {
            format!("file://{s}")
        } else {
            format!("file:///{s}")
        }
    };
    let dart_tool = dir.join(".dart_tool");
    std::fs::create_dir_all(&dart_tool).expect("create temp .dart_tool dir");
    let config = format!(
        r#"{{
  "configVersion": 2,
  "packages": [
    {{
      "name": "{pkg_name}",
      "rootUri": "{}",
      "packageUri": "lib/",
      "languageVersion": "3.4"
    }},
    {{
      "name": "nativeview_host",
      "rootUri": "{}",
      "packageUri": "lib/",
      "languageVersion": "3.4"
    }}
  ]
}}
"#,
        to_file_uri(&canonical_dir),
        to_file_uri(&canonical_host),
    );
    std::fs::write(dart_tool.join("package_config.json"), config)
        .expect("write temp package_config.json");
}

#[test]
fn real_analyzer_verifies_generated_dart_ffi_bindings() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).unwrap();
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).unwrap();
    let dart_src = &dart_out.files[0].content;

    // Verify generated Dart reuses the static `package:nativeview_host` runtime instead of duplicating codecs/structs.
    assert!(dart_src.contains("import 'package:nativeview_host/nativeview_host.dart';"));
    assert!(dart_src.contains("import 'package:nativeview_host/ffi.dart';"));
    assert!(
        !dart_src.contains("package:nativeview_flutter"),
        "generated Dart hybrid client must depend on package:nativeview_host, not package:nativeview_flutter"
    );
    assert!(dart_src.contains("implements HybridPropsEncodable"));
    assert!(dart_src.contains("HybridPropsWriter.withEncodedProps"));
    assert!(dart_src.contains("NvValueTree.fromDynamic"));
    assert!(dart_src.contains("writeDynamicValue('metadata', metadata)"));
    assert!(
        !dart_src.contains("class NvBinWriter"),
        "generated Dart must not duplicate NvBinWriter"
    );
    assert!(
        !dart_src.contains("class NvBinReader"),
        "generated Dart must not duplicate NvBinReader"
    );
    assert!(
        !dart_src.contains("final class NvMapEntry"),
        "generated Dart must not duplicate core ABI FFI structs"
    );
    assert!(
        !dart_src.contains("_NvGetInterfaceNative"),
        "generated Dart must reuse static FFI typedefs from package:nativeview_host"
    );

    if !common::require_tool("dart") {
        return;
    }

    let dir = temp_test_dir("dart");
    let lib_dir = dir.join("lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    dart_out.write_to_dir(&lib_dir).unwrap();

    // Minimal pubspec + offline package_config.json resolving `package:nativeview_host/` to disk.
    std::fs::write(
        dir.join("pubspec.yaml"),
        "name: nv_hybrid_check\nenvironment:\n  sdk: '>=3.4.0 <4.0.0'\n",
    )
    .unwrap();
    write_offline_dart_package_config(&dir, "nv_hybrid_check");

    let dart_check = Command::new("dart")
        .args(["analyze", "--fatal-infos"])
        .arg(&dir)
        .output()
        .expect("run dart analyze on generated Dart FFI file");

    assert!(
        dart_check.status.success(),
        "Generated Dart FFI file failed dart analyze:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&dart_check.stdout),
        String::from_utf8_lossy(&dart_check.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_offset_of_matches_c_offsetof_in_nv_abi_header() {
    use core::mem::{align_of, offset_of, size_of};
    use nativeview_abi::{
        NvBufferSlice, NvEvent, NvEventBatch, NvMapEntry, NvStrSlice, NvValue, NvValueArray,
        NvValueData, NvValueMap, RawEventBytes,
    };

    if !common::require_tool("clang") {
        return;
    }

    let mut c_src = String::from(
        "#include <stddef.h>\n#include <stdalign.h>\n#include <nv/generated/nv_abi.generated.h>\n\n",
    );

    let mut check_layout = |c_ty: &str, sz: usize, al: usize, fields: &[(&str, usize)]| {
        c_src.push_str(&format!(
            "_Static_assert(sizeof({c_ty}) == {sz}u, \"sizeof({c_ty}) mismatch vs Rust\");\n"
        ));
        c_src.push_str(&format!(
            "_Static_assert(alignof({c_ty}) == {al}u, \"alignof({c_ty}) mismatch vs Rust\");\n"
        ));
        for &(field, off) in fields {
            c_src.push_str(&format!(
                "_Static_assert(offsetof({c_ty}, {field}) == {off}u, \"offsetof({c_ty}, {field}) mismatch vs Rust\");\n"
            ));
        }
    };

    check_layout(
        "NvBufferSlice",
        size_of::<NvBufferSlice>(),
        align_of::<NvBufferSlice>(),
        &[
            ("ptr", offset_of!(NvBufferSlice, ptr)),
            ("len", offset_of!(NvBufferSlice, len)),
        ],
    );
    check_layout(
        "NvStrSlice",
        size_of::<NvStrSlice>(),
        align_of::<NvStrSlice>(),
        &[
            ("ptr", offset_of!(NvStrSlice, ptr)),
            ("len", offset_of!(NvStrSlice, len)),
        ],
    );
    check_layout(
        "NvValueArray",
        size_of::<NvValueArray>(),
        align_of::<NvValueArray>(),
        &[
            ("ptr", offset_of!(NvValueArray, ptr)),
            ("len", offset_of!(NvValueArray, len)),
        ],
    );
    check_layout(
        "NvValueMap",
        size_of::<NvValueMap>(),
        align_of::<NvValueMap>(),
        &[
            ("ptr", offset_of!(NvValueMap, ptr)),
            ("len", offset_of!(NvValueMap, len)),
        ],
    );
    check_layout(
        "NvValueData",
        size_of::<NvValueData>(),
        align_of::<NvValueData>(),
        &[
            ("bool_val", offset_of!(NvValueData, bool_val)),
            ("i64_val", offset_of!(NvValueData, i64_val)),
            ("f64_val", offset_of!(NvValueData, f64_val)),
            ("str_val", offset_of!(NvValueData, str_val)),
            ("bytes_val", offset_of!(NvValueData, bytes_val)),
            ("array_val", offset_of!(NvValueData, array_val)),
            ("map_val", offset_of!(NvValueData, map_val)),
        ],
    );
    check_layout(
        "NvValue",
        size_of::<NvValue>(),
        align_of::<NvValue>(),
        &[
            ("tag", offset_of!(NvValue, tag)),
            ("data", offset_of!(NvValue, data)),
        ],
    );
    check_layout(
        "NvMapEntry",
        size_of::<NvMapEntry>(),
        align_of::<NvMapEntry>(),
        &[
            ("key", offset_of!(NvMapEntry, key)),
            ("value", offset_of!(NvMapEntry, value)),
        ],
    );
    check_layout(
        "RawEventBytes",
        size_of::<RawEventBytes>(),
        align_of::<RawEventBytes>(),
        &[
            ("offset", offset_of!(RawEventBytes, offset)),
            ("len", offset_of!(RawEventBytes, len)),
        ],
    );
    // C keeps `NvEvent` naturally aligned (`alignof(uint64_t)`) for Swift ClangImporter
    // compatibility while Rust slabs are 64-byte cache-line aligned; size and every field offset match.
    check_layout(
        "NvEvent",
        size_of::<NvEvent>(),
        align_of::<u64>(),
        &[
            ("timestamp", offset_of!(NvEvent, timestamp)),
            ("table", offset_of!(NvEvent, table)),
            ("surface", offset_of!(NvEvent, surface)),
            ("node", offset_of!(NvEvent, node)),
            ("event", offset_of!(NvEvent, event)),
            ("flags", offset_of!(NvEvent, flags)),
            ("payload", offset_of!(NvEvent, payload)),
            ("bytes", offset_of!(NvEvent, bytes)),
        ],
    );
    check_layout(
        "NvEventBatch",
        size_of::<NvEventBatch>(),
        align_of::<NvEventBatch>(),
        &[
            ("events", offset_of!(NvEventBatch, events)),
            ("bytes", offset_of!(NvEventBatch, bytes)),
            ("event_count", offset_of!(NvEventBatch, event_count)),
            ("bytes_len", offset_of!(NvEventBatch, bytes_len)),
        ],
    );

    let dir = temp_test_dir("abi_offsetof_parity");
    common::write_generated_c_abi_headers(&dir);
    let c_file = dir.join("check_offsets.c");
    std::fs::write(&c_file, &c_src).unwrap();

    let check = Command::new("clang")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(format!("-I{}", dir.display()))
        .arg(&c_file)
        .output()
        .expect("run clang to verify Rust offset_of! matches C offsetof in nv_abi.generated.h");
    assert!(
        check.status.success(),
        "Rust offset_of! vs C nv_abi.generated.h offsetof mismatch:\nstdout:\n{}\nstderr:\n{}\nC source:\n{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr),
        c_src
    );

    let _ = std::fs::remove_dir_all(&dir);
}

