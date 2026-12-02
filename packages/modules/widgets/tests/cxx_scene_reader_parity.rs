//! Cross-language C11/C++20 verification of `include/nve_widgets_scene.h`,
//! `WidgetScenePublisher`, generated `nve_widgets_tables.generated.h`, and
//! `nve_widget_batch_resource_payload` against real compiled `nve::host::SceneReader::open()`.

#![cfg(unix)]

use std::ffi::{c_char, c_int, c_void, CString};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nve_abi::{NveBufferSlice, NveSceneView};
use nve_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nve_tables::tables::{register_core_tables, Display, Layout, TextContent};
use nve_widgets::{
    nve_widget_batch_resource_payload, register_widget_tables, ImageAccentMode, NveWidgetBatch,
    WidgetAction, WidgetActionPayload, WidgetActionRow, WidgetBatchSession, WidgetEntryInput,
    WidgetError, WidgetFamily, WidgetProducer, WidgetStyleRow, WidgetTimelineMeta,
    WIDGET_ACTION_CODEC_NVE_CODEC, WIDGET_STYLE_ACCENTABLE,
};

struct CxxTestSession {
    store: NodeStore,
    action_node: NodeId,
    rendered: bool,
}

impl CxxTestSession {
    fn new() -> Self {
        register_core_tables();
        register_widget_tables();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let action_node = tx.create();
        let hidden_node = tx.create();
        tx.set_children(NodeId::ROOT, &[action_node, hidden_node]);
        tx.edit::<Layout>(action_node).display(Display::Flex);
        tx.edit::<Layout>(hidden_node).display(Display::None);
        tx.edit::<TextContent>(action_node).text("Widget C++");
        WidgetStyleRow::write(
            &mut tx,
            action_node,
            &WidgetStyleRow::new()
                .accentable(true)
                .image_accent_mode(ImageAccentMode::Accented),
        );
        assert!(WidgetActionRow::write(
            &mut tx,
            action_node,
            &WidgetActionRow {
                action_id: 0x1122_3344_5566_7788,
                schema_hash: 0x8877_6655_4433_2211,
                flags: 0,
                codec: WIDGET_ACTION_CODEC_NVE_CODEC,
                route: "/items/42".to_owned(),
                payload: vec![0xAA, 0xBB, 0xCC, 0xDD, 0xEE],
            }
        ));
        tx.commit_into(&mut ChangeSet::default());
        Self {
            store,
            action_node,
            rendered: false,
        }
    }
}

impl WidgetBatchSession for CxxTestSession {
    fn render_entry(&mut self, _input: &WidgetEntryInput) -> Result<&NodeStore, WidgetError> {
        self.rendered = true;
        Ok(&self.store)
    }

    fn current_store(&self) -> Option<&NodeStore> {
        self.rendered.then_some(&self.store)
    }
}

struct CxxTestProducer;

impl WidgetProducer for CxxTestProducer {
    fn get_timeline(
        &self,
        _kind: &str,
        _family: WidgetFamily,
        _config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        Ok(WidgetTimelineMeta::default())
    }

    fn begin_batch(
        &self,
        _kind: &str,
        _family: WidgetFamily,
        _config: &[u8],
    ) -> Result<Box<dyn WidgetBatchSession>, WidgetError> {
        Ok(Box::new(CxxTestSession::new()))
    }
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

const RTLD_NOW: c_int = 2;

type ResPayloadFn = unsafe extern "C" fn(
    *const NveWidgetBatch,
    u32,
    *mut u64,
    *mut NveBufferSlice,
) -> i32;

type VerifyFn = unsafe extern "C" fn(
    *const NveSceneView,
    *const NveWidgetBatch,
    u32,
    u64,
    ResPayloadFn,
) -> c_int;

#[test]
fn cxx_scene_reader_opens_widget_scene_and_reads_tables_and_resource_payload() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root");

    let host_cxx_inc = repo_root.join("packages/core/host-cxx/include");
    let widgets_inc = manifest_dir.join("include");
    let widgets_gen_inc = manifest_dir.join("cxx/include");

    // Generated headers must exist (run `cargo run --locked -p nve-cli -- codegen abi` first).
    let gen_runtime_h = host_cxx_inc.join("nve/generated/nve_runtime_abi.generated.h");
    let gen_widgets_tables_h = widgets_gen_inc.join("nve/widgets/nve_widgets_tables.generated.h");
    assert!(
        gen_runtime_h.is_file(),
        "missing generated header {}; run `cargo run --locked -p nve-cli -- codegen abi`",
        gen_runtime_h.display()
    );
    assert!(
        gen_widgets_tables_h.is_file(),
        "missing generated header {}; run `cargo run --locked -p nve-cli -- codegen abi`",
        gen_widgets_tables_h.display()
    );

    let tmp_dir = std::env::temp_dir().join(format!("nve_widgets_cxx_probe_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");

    // 1. Verify strict C11 header cleanliness of `include/nve_widgets_scene.h`.
    let c11_probe = tmp_dir.join("c11_probe.c");
    fs::write(
        &c11_probe,
        "#include \"nve_widgets_scene.h\"\nint nve_c11_header_ok(void) { return 0; }\n",
    )
    .expect("write c11 probe");
    let c11_status = Command::new("clang")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-fsyntax-only"])
        .arg("-I")
        .arg(&host_cxx_inc)
        .arg("-I")
        .arg(&widgets_inc)
        .arg(&c11_probe)
        .output()
        .expect("invoke clang for C11 check");
    assert!(
        c11_status.status.success(),
        "C11 header check failed:\n{}",
        String::from_utf8_lossy(&c11_status.stderr)
    );

    // 2. Compile C++20 verification shared library exercising `nve::host::SceneReader::open()`.
    let cpp_src = tmp_dir.join("verify_widget_scene.cpp");
    let dylib_ext = if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    let dylib_path = tmp_dir.join(format!("libverify_widget_scene.{dylib_ext}"));

    let cpp_code = r#"
#include <cstdint>
#include <cstring>
#include "nve_widgets_scene.h"
#include "nve/host/scene_reader.hpp"
#include "nve/widgets/nve_widgets_tables.generated.h"

using ResPayloadFn = int32_t (*)(const NveWidgetBatch*, uint32_t, uint64_t*, NveBufferSlice*);

extern "C" int verify_widget_scene_cpp(
    const NveSceneView* view,
    const NveWidgetBatch* batch,
    uint32_t expected_res_id,
    uint64_t expected_res_kind,
    ResPayloadFn res_fn) {
  nve::host::SceneError err = nve::host::SceneError::None;
  auto reader_opt = nve::host::SceneReader::open(view, nve::host::Key64{NVE_RUNTIME_SCHEMA_HASH}, &err);
  if (!reader_opt.has_value() || err != nve::host::SceneError::None) {
    return 100 + static_cast<int>(err);
  }
  const auto& reader = *reader_opt;
  if (reader.scene_epoch() < 1u || reader.frame_id() < 1u) {
    return 10;
  }

  // Verify WidgetStyle table via generated table descriptor.
  auto style_opt = reader.find_table(nve::host::Key64{NVE_TABLE_WIDGET_STYLE_KEY});
  if (!style_opt.has_value() || style_opt->row_count() != 1u || style_opt->words() != 1u) {
    return 11;
  }

  // Verify WidgetAction table via generated table descriptor.
  auto action_opt = reader.find_table(nve::host::Key64{NVE_TABLE_WIDGET_ACTION_KEY});
  if (!action_opt.has_value() || action_opt->row_count() != 1u || action_opt->words() != 8u) {
    return 12;
  }

  // Verify borrowed `nve_widget_batch_resource_payload` round-trip.
  uint64_t kind = 0u;
  NveBufferSlice payload{nullptr, 0u};
  int32_t rc = res_fn(batch, expected_res_id, &kind, &payload);
  if (rc != 0) {
    return 20 + static_cast<int>(rc);
  }
  if (kind != expected_res_kind) {
    return 30;
  }
  if (payload.ptr == nullptr || payload.len != 12u) {
    return 31;
  }
  uint32_t byte_len = 0u;
  std::memcpy(&byte_len, payload.ptr, sizeof(uint32_t));
  if (byte_len != 5u) {
    return 32;
  }
  const uint8_t expected[5] = {0xAA, 0xBB, 0xCC, 0xDD, 0xEE};
  if (std::memcmp(payload.ptr + 4u, expected, 5u) != 0) {
    return 33;
  }
  // Trailing 3 padding bytes in the last 32-bit word must be strictly 0.
  if (payload.ptr[9] != 0u || payload.ptr[10] != 0u || payload.ptr[11] != 0u) {
    return 34;
  }
  return 0;
}
"#;
    fs::write(&cpp_src, cpp_code).expect("write cpp probe");

    let cxx_out = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-shared", "-fPIC"])
        .arg("-I")
        .arg(&host_cxx_inc)
        .arg("-I")
        .arg(&widgets_inc)
        .arg("-I")
        .arg(&widgets_gen_inc)
        .arg(&cpp_src)
        .arg("-o")
        .arg(&dylib_path)
        .output()
        .expect("invoke clang++");
    assert!(
        cxx_out.status.success(),
        "clang++ build failed:\n{}",
        String::from_utf8_lossy(&cxx_out.stderr)
    );

    // 3. Produce a live `NveSceneView` from `NveWidgetBatch` and pass it into C++ `SceneReader::open()`.
    let producer = CxxTestProducer;
    let mut batch = NveWidgetBatch::begin_with(&producer, "cxx", WidgetFamily::SystemMedium, &[])
        .expect("begin_with");
    let view_ptr: *const NveSceneView = batch
        .render_entry_view(1_700_000_000, &[])
        .expect("render_entry_view");

    let expected_res_id = {
        let s = CxxTestSession::new();
        s.store
            .try_row::<WidgetAction>(s.action_node)
            .expect("action row")
            .payload()
            .raw()
    };

    let c_path = CString::new(dylib_path.to_str().unwrap()).unwrap();
    let c_sym = CString::new("verify_widget_scene_cpp").unwrap();

    // SAFETY: `dylib_path` was just compiled with `extern "C" verify_widget_scene_cpp` matching `VerifyFn`.
    let rc = unsafe {
        let handle = dlopen(c_path.as_ptr(), RTLD_NOW);
        assert!(!handle.is_null(), "dlopen failed");
        let sym = dlsym(handle, c_sym.as_ptr());
        assert!(!sym.is_null(), "dlsym failed");
        let verify: VerifyFn = core::mem::transmute(sym);
        let code = verify(
            view_ptr,
            &*batch as *const NveWidgetBatch,
            expected_res_id,
            WidgetActionPayload::KIND.0,
            nve_widget_batch_resource_payload,
        );
        let _ = dlclose(handle);
        code
    };
    assert_eq!(
        rc, 0,
        "C++ nve::host::SceneReader::open() verification failed with code {rc}"
    );

    let _ = WIDGET_STYLE_ACCENTABLE;
    let _ = fs::remove_dir_all(&tmp_dir);
}
