//! Cross-language C11/C++20 verification of `include/nv/widgets/scene.h`,
//! `WidgetScenePublisher`, generated `nv_widgets_tables.generated.h`, and
//! `nv_widget_batch_resource_payload` against real compiled `nv::host::SceneReader::open()`.

#![cfg(unix)]

use std::ffi::{c_char, c_int, c_void, CString};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_abi::{NvBufferSlice, NvSceneView};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Display, Layout, TextContent};
use nativeview_widgets::{
    nv_widget_batch_resource_payload, register_widget_tables, ImageAccentMode, NvWidgetBatch,
    WidgetActionCodec, WidgetActionId, WidgetActionRow, WidgetBatchSession, WidgetEntryInput,
    WidgetError,
    WidgetFamily, WidgetProducer, WidgetStyleValue, WidgetTimelineMeta, WIDGET_ACTION_OPENS_APP,
    WIDGET_ACTION_TAKES_TOGGLE_BOOL,
};

struct CxxTestSession {
    store: NodeStore,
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
        WidgetStyleValue::default()
            .accentable(true)
            .monospaced_digit(true)
            .image_accent_mode(ImageAccentMode::Accented)
            .content_transition(nativeview_widgets::WidgetContentTransition::NumericText)
            .presence_transition(nativeview_widgets::WidgetPresenceTransition::BlurReplace)
            .anim_duration_ms(450)
            .anim_curve(nativeview_widgets::WidgetAnimCurve::SpringSnappy)
            .node_key(0xFEED_FACE_1234_5678)
            .write(&mut tx, action_node);
        assert!(WidgetActionRow::write(
            &mut tx,
            action_node,
            &WidgetActionRow {
                action_id: WidgetActionId(0x1122_3344_5566_7788),
                schema_hash: 0x8877_6655_4433_2211,
                flags: WIDGET_ACTION_TAKES_TOGGLE_BOOL | WIDGET_ACTION_OPENS_APP,
                codec: WidgetActionCodec::NvCodec,
                route: "/items/42".to_owned(),
                payload: vec![0xAA, 0xBB, 0xCC, 0xDD, 0xEE],
            }
        ));
        tx.commit_into(&mut ChangeSet::default());
        Self {
            store,
            rendered: false,
        }
    }
}

impl WidgetBatchSession for CxxTestSession {
    fn render_entry(&mut self, _input: &WidgetEntryInput<'_>) -> Result<&NodeStore, WidgetError> {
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
    *const NvWidgetBatch,
    u32,
    *mut u64,
    *mut NvBufferSlice,
) -> i32;

type VerifyFn = unsafe extern "C" fn(
    *const NvSceneView,
    *const NvWidgetBatch,
    u32,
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

    let gen_runtime_h = host_cxx_inc.join("nv/generated/nv_runtime_abi.generated.h");
    let gen_widgets_tables_h = widgets_gen_inc.join("nv/widgets/nv_widgets_tables.generated.h");
    assert!(
        gen_runtime_h.is_file(),
        "missing generated header {}; run `cargo run --locked -p nativeview-cli -- codegen abi`",
        gen_runtime_h.display()
    );
    assert!(
        gen_widgets_tables_h.is_file(),
        "missing generated header {}; run `cargo run --locked -p nativeview-cli -- codegen abi`",
        gen_widgets_tables_h.display()
    );

    let tmp_dir = std::env::temp_dir().join(format!("nv_widgets_cxx_probe_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");

    // 1. Verify strict C11 header cleanliness of `include/nv/widgets/scene.h`.
    let c11_probe = tmp_dir.join("c11_probe.c");
    fs::write(
        &c11_probe,
        "#include \"nv/widgets/scene.h\"\nint nv_c11_header_ok(void) { return 0; }\n",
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

    // 2. Compile C++20 verification shared library exercising `nv::host::SceneReader::open()`.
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
#include <string_view>
#include "nv/widgets/scene.h"
#include "nv/generated/nv_tables.generated.h"
#include "nv/host/scene_reader.hpp"
#include "nv/widgets/nv_widgets_tables.generated.h"

using ResPayloadFn = int32_t (*)(const NvWidgetBatch*, uint32_t, uint64_t*, NvBufferSlice*);

extern "C" int verify_widget_scene_cpp(
    const NvSceneView* view,
    const NvWidgetBatch* batch,
    uint32_t root_index,
    ResPayloadFn res_fn) {
  nv::host::SceneError err = nv::host::SceneError::None;
  auto reader_opt = nv::host::SceneReader::open(view, nv::host::Key64{NV_RUNTIME_SCHEMA_HASH}, &err);
  if (!reader_opt.has_value() || err != nv::host::SceneError::None) {
    return 100 + static_cast<int>(err);
  }
  const auto& reader = *reader_opt;
  if (reader.scene_epoch() < 1u || reader.frame_id() < 1u) {
    return 10;
  }

  // Verify root's two children `[action_node, hidden_node]` and their `box_kind(...)`.
  auto root_kids = reader.node_children(root_index);
  if (!root_kids.has_value() || root_kids->size() != 2u) {
    return 11;
  }
  const uint32_t action_node_id = (*root_kids)[0];
  const uint32_t hidden_node_id = (*root_kids)[1];
  const uint32_t action_idx = nv::host::node_index(action_node_id);
  const uint32_t hidden_idx = nv::host::node_index(hidden_node_id);
  if (reader.box_kind(action_idx) != NV_BOX_KIND_BOX) {
    return 12;
  }
  if (reader.box_kind(hidden_idx) != NV_BOX_KIND_NONE) {
    return 13;
  }

  // Verify `nv.text` text content via `reader.text(...)`.
  auto text_tbl = reader.find_table(nv::host::Key64{NV_TABLE_TEXT_KEY});
  if (!text_tbl.has_value()) {
    return 14;
  }
  auto text_row = text_tbl->row_of(action_node_id);
  if (!text_row.has_value()) {
    return 15;
  }
  auto text_span = text_tbl->str(*text_row, NV_TABLE_TEXT_TEXT);
  if (!text_span.has_value()) {
    return 16;
  }
  auto text_sv = reader.text(text_span->offset, text_span->len);
  if (!text_sv.has_value() || *text_sv != std::string_view("Widget C++")) {
    return 17;
  }

  // Verify WidgetStyle table & actual field values via generated `NV_TABLE_WIDGET_STYLE_*`.
  auto style_opt = reader.find_table(nv::host::Key64{NV_TABLE_WIDGET_STYLE_KEY});
  if (!style_opt.has_value() || style_opt->row_count() != 1u || style_opt->words() != 4u) {
    return 20;
  }
  auto style_row = style_opt->row_of(action_node_id);
  if (!style_row.has_value()) {
    return 21;
  }
  auto style_flags = style_opt->u32(*style_row, NV_TABLE_WIDGET_STYLE_STYLE_FLAGS);
  auto accent_mode = style_opt->enum_value(*style_row, NV_TABLE_WIDGET_STYLE_IMAGE_ACCENT_MODE);
  auto content_trans = style_opt->enum_value(*style_row, NV_TABLE_WIDGET_STYLE_CONTENT_TRANSITION);
  auto presence_trans = style_opt->enum_value(*style_row, NV_TABLE_WIDGET_STYLE_PRESENCE_TRANSITION);
  auto anim_ms = style_opt->u32(*style_row, NV_TABLE_WIDGET_STYLE_ANIM_DURATION_MS);
  auto anim_curve = style_opt->enum_value(*style_row, NV_TABLE_WIDGET_STYLE_ANIM_CURVE);
  auto node_key = style_opt->u64(*style_row, NV_TABLE_WIDGET_STYLE_NODE_KEY);
  if (!style_flags.has_value() || *style_flags != 9u) {
    return 22;
  }
  if (!accent_mode.has_value() || *accent_mode != NV_IMAGE_ACCENT_MODE_ACCENTED) {
    return 23;
  }
  if (!node_key.has_value() || *node_key != 0xFEEDFACE12345678ULL) {
    return 24;
  }
  if (!content_trans.has_value() || *content_trans != NV_WIDGET_CONTENT_TRANSITION_NUMERIC_TEXT) {
    return 25;
  }
  if (!presence_trans.has_value() || *presence_trans != NV_WIDGET_PRESENCE_TRANSITION_BLUR_REPLACE) {
    return 26;
  }
  if (!anim_ms.has_value() || *anim_ms != 450u) {
    return 27;
  }
  if (!anim_curve.has_value() || *anim_curve != NV_WIDGET_ANIM_CURVE_SPRING_SNAPPY) {
    return 28;
  }

  // Verify WidgetAction table & every field value via generated `NV_TABLE_WIDGET_ACTION_*`.
  auto action_opt = reader.find_table(nv::host::Key64{NV_TABLE_WIDGET_ACTION_KEY});
  if (!action_opt.has_value() || action_opt->row_count() != 1u || action_opt->words() != 8u) {
    return 30;
  }
  auto action_row = action_opt->row_of(action_node_id);
  if (!action_row.has_value()) {
    return 31;
  }
  auto act_id = action_opt->u64(*action_row, NV_TABLE_WIDGET_ACTION_ACTION_ID);
  auto act_hash = action_opt->u64(*action_row, NV_TABLE_WIDGET_ACTION_ACTION_SCHEMA_HASH);
  auto act_flags = action_opt->u32(*action_row, NV_TABLE_WIDGET_ACTION_ACTION_FLAGS);
  auto act_codec = action_opt->enum_value(*action_row, NV_TABLE_WIDGET_ACTION_CODEC);
  auto act_route = action_opt->str(*action_row, NV_TABLE_WIDGET_ACTION_ROUTE);
  auto act_payload_res = action_opt->resource(*action_row, NV_TABLE_WIDGET_ACTION_PAYLOAD);

  if (!act_id.has_value() || *act_id != 0x1122334455667788ULL) {
    return 32;
  }
  if (!act_hash.has_value() || *act_hash != 0x8877665544332211ULL) {
    return 33;
  }
  if (!act_flags.has_value() || *act_flags != 3u) {
    return 34;
  }
  if (!act_codec.has_value() || *act_codec != NV_WIDGET_ACTION_CODEC_NV_CODEC) {
    return 35;
  }
  if (!act_route.has_value()) {
    return 36;
  }
  auto route_sv = reader.text(act_route->offset, act_route->len);
  if (!route_sv.has_value() || *route_sv != std::string_view("/items/42")) {
    return 37;
  }
  if (!act_payload_res.has_value() || *act_payload_res == 0u) {
    return 38;
  }

  // Fetch payload using the resource ID read directly from `NV_TABLE_WIDGET_ACTION_PAYLOAD`.
  uint64_t kind = 0u;
  NvBufferSlice payload{nullptr, 0u};
  int32_t rc = res_fn(batch, *act_payload_res, &kind, &payload);
  if (rc != 0) {
    return 40 + static_cast<int>(rc);
  }
  if (kind != NV_TABLE_WIDGET_ACTION_PAYLOAD_RESOURCE_KIND) {
    return 50;
  }
  if (payload.ptr == nullptr || payload.len != 12u) {
    return 51;
  }
  uint32_t byte_len = 0u;
  std::memcpy(&byte_len, payload.ptr, sizeof(uint32_t));
  if (byte_len != 5u) {
    return 52;
  }
  const uint8_t expected[5] = {0xAA, 0xBB, 0xCC, 0xDD, 0xEE};
  if (std::memcmp(payload.ptr + 4u, expected, 5u) != 0) {
    return 53;
  }
  if (payload.ptr[9] != 0u || payload.ptr[10] != 0u || payload.ptr[11] != 0u) {
    return 54;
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

    let producer = CxxTestProducer;
    let mut batch = NvWidgetBatch::begin_with(&producer, "cxx", WidgetFamily::SystemMedium, &[])
        .expect("begin_with");
    let view_ptr: *const NvSceneView = batch
        .render_entry_view(1_700_000_000, &[])
        .expect("render_entry_view");

    let c_path = CString::new(dylib_path.to_str().unwrap()).unwrap();
    let c_sym = CString::new("verify_widget_scene_cpp").unwrap();

    // SAFETY: `dylib_path` was compiled with `extern "C" verify_widget_scene_cpp` matching `VerifyFn`.
    let rc = unsafe {
        let handle = dlopen(c_path.as_ptr(), RTLD_NOW);
        assert!(!handle.is_null(), "dlopen failed");
        let sym = dlsym(handle, c_sym.as_ptr());
        assert!(!sym.is_null(), "dlsym failed");
        let verify: VerifyFn = core::mem::transmute(sym);
        let code = verify(
            view_ptr,
            &*batch as *const NvWidgetBatch,
            NodeId::ROOT.node_index().raw(),
            nv_widget_batch_resource_payload,
        );
        let _ = dlclose(handle);
        code
    };
    assert_eq!(
        rc, 0,
        "C++ nv::host::SceneReader::open() verification failed with code {rc}"
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}
