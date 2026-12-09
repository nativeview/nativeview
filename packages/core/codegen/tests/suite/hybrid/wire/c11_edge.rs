//! Multi-module (`desktop_menu`, `clipboard`, `secure_store`, `filesystem`, `system_env`) and
//! synthetic edge-case live C11 <-> Rust runtime parity tests under ASan/UBSan.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_codegen::{
    HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec, parse_hybrid_rust_spec_file,
};

fn scratch_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_c11_edge_{label}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn compile_and_run_c11_with_rust(dir: &Path, inc: &Path, mod_inc: &Path, c_src: &str, rust_lib: &Path) {
    let c_driver = dir.join("driver.c");
    std::fs::write(&c_driver, c_src).expect("write C11 driver");
    let exe = dir.join(if cfg!(windows) { "driver.exe" } else { "driver" });

    let mut cmd = Command::new("clang");
    cmd.args([
        "-std=c11",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-pedantic",
        "-Wstrict-prototypes",
        "-Wconversion",
        "-Wsign-conversion",
        "-Wshadow",
    ]);
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        cmd.args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]);
    }
    cmd.arg(format!("-I{}", inc.display()))
        .arg(format!("-I{}", mod_inc.display()))
        .arg(&c_driver)
        .arg(rust_lib)
        .arg("-o")
        .arg(&exe);
    if cfg!(target_os = "linux") {
        cmd.args(["-lpthread", "-ldl", "-lm"]);
    } else if cfg!(target_os = "macos") {
        cmd.args(["-framework", "Security", "-framework", "CoreFoundation"]);
    }
    let build = cmd.output().expect("compile C11 + Rust parity driver");
    assert!(
        build.status.success(),
        "C11+Rust compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&exe).output().expect("run C11 + Rust parity driver");
    assert!(
        run.status.success(),
        "C11+Rust runtime parity failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn multi_module_c11_rust_runtime_parity() {
    if !common::require_tool("clang") {
        return;
    }
    let dir = scratch_dir("multi_mod");
    let inc = dir.join("include");
    let mod_inc = dir.join("mods");
    common::write_generated_c_abi_headers(&inc);
    let rustc = common::rustc::Rustc::locate();
    let ws = common::workspace_root();

    let modules = [
        ("desktop-menu", "desktop_menu", "desktop_menu_hybrid"),
        ("clipboard", "clipboard", "clipboard_hybrid"),
        ("secure-store", "secure_store", "secure_store_hybrid"),
        ("filesystem", "filesystem", "filesystem_hybrid"),
        ("system-env", "system_env", "system_env_hybrid"),
    ];
    let mut rlibs = Vec::new();
    for (cap_dir, stem, crate_name) in modules {
        let spec_path = ws.join(format!("packages/modules/{cap_dir}/src/spec.rs"));
        let spec = parse_hybrid_rust_spec_file(&spec_path).expect("parse module spec");
        let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("rust codegen");
        let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).expect("cpp codegen");
        let rust_dir = dir.join("rs").join(stem);
        std::fs::create_dir_all(&rust_dir).expect("mkdir rs");
        rust_out.write_to_dir(&rust_dir).expect("write rust");
        let hdr_dir = mod_inc.join("nv").join(stem);
        std::fs::create_dir_all(&hdr_dir).expect("mkdir hdr");
        cpp_out.write_to_dir(&hdr_dir).expect("write c/cpp");
        let gen_rs = rust_dir.join(format!("{crate_name}.generated.rs"));
        let entry_rs = if spec.modules.iter().any(|m| m.contract.is_some()) {
            let mut src = format!("include!(r#\"{}\"#);\n", gen_rs.display());
            for m in &spec.modules {
                if let Some(path) = m.contract.as_deref()
                    && let Some(ident) = path.strip_prefix("crate::")
                {
                    let trait_name = format!("{}Contract", m.name);
                    src.push_str(&format!("pub struct {ident};\nimpl {trait_name} for {ident} {{}}\n"));
                }
            }
            let wrapper = rust_dir.join("lib.rs");
            std::fs::write(&wrapper, src).expect("write contract wrapper");
            wrapper
        } else {
            gen_rs
        };
        let rlib = rustc.build_lib(&dir, crate_name, &entry_rs);
        rlibs.push((crate_name, rlib));
    }

    let bridge_rs = dir.join("multi_bridge.rs");
    std::fs::write(&bridge_rs, MULTI_MOD_RUST_BRIDGE).expect("write multi_bridge.rs");
    let rust_lib = dir.join("libmulti_bridge.a");
    let externs: Vec<(&str, &Path)> = rlibs.iter().map(|(n, p)| (*n, p.as_path())).collect();
    rustc.build(
        &dir,
        &["--crate-type=staticlib", "--crate-name=multi_bridge"],
        &externs,
        &bridge_rs,
        &rust_lib,
    );

    compile_and_run_c11_with_rust(&dir, &inc, &mod_inc, MULTI_MOD_C11_DRIVER, &rust_lib);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn synthetic_edge_cases_c11_rust_runtime_parity() {
    if !common::require_tool("clang") {
        return;
    }
    let dir = scratch_dir("synthetic");
    let inc = dir.join("include");
    common::write_generated_c_abi_headers(&inc);

    let spec = parse_hybrid_rust_spec(SYNTHETIC_EDGE_SPEC).expect("parse synthetic spec");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("rust codegen");
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).expect("cpp codegen");
    rust_out.write_to_dir(&dir).expect("write rust");
    cpp_out.write_to_dir(&dir).expect("write c/cpp");


    // Verify Option<[u32; 4]> event helper is cleanly omitted (no broken uint8_t / ok=false stub).
    let wire_hdr = std::fs::read_to_string(dir.join("EdgeCaseHybridWire.generated.h"))
        .expect("read EdgeCaseHybridWire.generated.h");
    assert!(
        !wire_hdr.contains("push_opt_fixed_event("),
        "Option<[u32; 4]> event push helper must be omitted cleanly"
    );
    assert!(wire_hdr.contains("nv_mod_edge_case_init_host_ops("));
    assert!(wire_hdr.contains("nv_mod_edge_case_sync_str_err_reply_err("));
    assert!(wire_hdr.contains("nv_mod_edge_case_async_str_err_complete_err_msg("));

    let rustc = common::rustc::Rustc::locate();
    let edge_rlib = rustc.build_lib(&dir, "edge_case_hybrid", &dir.join("edge_case_hybrid.generated.rs"));
    let bridge_rs = dir.join("edge_bridge.rs");
    std::fs::write(&bridge_rs, SYNTHETIC_RUST_BRIDGE).expect("write edge_bridge.rs");
    let rust_lib = dir.join("libedge_bridge.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib", "--crate-name=edge_bridge"],
        &[("edge_case_hybrid", &edge_rlib)],
        &bridge_rs,
        &rust_lib,
    );

    compile_and_run_c11_with_rust(&dir, &inc, &dir, SYNTHETIC_C11_DRIVER, &rust_lib);
    let _ = std::fs::remove_dir_all(&dir);
}

const MULTI_MOD_RUST_BRIDGE: &str = r#"
use desktop_menu_hybrid as dm;
use filesystem_hybrid as fs;
use nativeview_abi::codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode};
use system_env_hybrid as se;

fn write_out(src: &[u8], out_ptr: *mut u8, cap: usize) -> usize {
    assert!(src.len() <= cap);
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), out_ptr, src.len()) };
    src.len()
}

fn sample_menu_items() -> Vec<dm::MenuItemSpec> {
    vec![
        dm::MenuItemSpec {
            id: 1, parent_id: 0, kind: dm::MenuItemKind::Submenu, role: dm::PredefinedMenuRole::None,
            label: "File".to_owned(), accelerator: String::new(), enabled: true, checked: false, radio_group: 0,
        },
        dm::MenuItemSpec {
            id: 2, parent_id: 1, kind: dm::MenuItemKind::Action, role: dm::PredefinedMenuRole::None,
            label: "Save".to_owned(), accelerator: "CmdOrCtrl+S".to_owned(), enabled: true, checked: false, radio_group: 0,
        },
    ]
}

fn sample_tray_icon() -> dm::TrayIconSpec {
    dm::TrayIconSpec {
        tray_id: 7,
        title: "NV".to_owned(),
        tooltip: "NV Status".to_owned(),
        accessible_label: "NV Status Icon".to_owned(),
        icon_frames: vec![dm::TrayIconFrame {
            width: 1,
            height: 1,
            scale_x100: 200,
            rgba: vec![0xFF, 0x00, 0x80, 0xFF],
        }],
        is_template: true,
        visible: true,
        menu_on_left_click: false,
        menu_items: sample_menu_items(),
    }
}

fn sample_picker_opts() -> fs::FilePickerOptions {
    fs::FilePickerOptions {
        title: Some("Open Project".to_owned()),
        initial_dir: None,
        filters: vec![
            fs::FileFilter { name: "Images".to_owned(), extensions: vec!["png".to_owned(), "jpg".to_owned()] },
            fs::FileFilter { name: "Rust".to_owned(), extensions: vec!["rs".to_owned()] },
        ],
        allow_multiple: true,
        pick_directories: false,
    }
}

fn sample_theme() -> se::RawThemeSnapshot {
    se::RawThemeSnapshot {
        color_scheme: se::RawColorScheme::Dark,
        contrast: se::RawContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: false,
        accent_rgba: 0x112233FF,
        font_scale_x1000: 1250,
        scale_factor_x100: 200,
    }
}

fn sample_locale() -> se::LocaleSnapshot {
    se::LocaleSnapshot {
        tag: "de-DE".to_owned(),
        language: "de".to_owned(),
        region: "DE".to_owned(),
        text_direction: se::TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Berlin".to_owned(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_multi_encode(case_id: u32, out_ptr: *mut u8, cap: usize) -> usize {
    let mut w = ByteWriter::new();
    match case_id {
        0 => {
            let items = sample_menu_items();
            w.put_len(items.len()).unwrap();
            for it in &items { it.encode(&mut w).unwrap(); }
        }
        1 => sample_tray_icon().encode(&mut w).unwrap(),
        2 => sample_picker_opts().encode(&mut w).unwrap(),
        3 => {
            let paths = vec!["/a/one.rs".to_owned(), "/b/two.png".to_owned()];
            w.put_len(paths.len()).unwrap();
            for p in &paths { w.put_str(p).unwrap(); }
        }
        4 => sample_locale().encode(&mut w).unwrap(),
        5 | 6 => {
            let mut captured = Vec::<u8>::new();
            unsafe extern "C" fn cap_fn(
                ctx: *mut core::ffi::c_void, _t: nativeview_abi::SurfaceToken, _s: nativeview_abi::HostServiceId,
                _e: u32, _f: u32, ptr: *const u8, len: usize,
            ) -> i32 {
                let v = unsafe { &mut *(ctx as *mut Vec<u8>) };
                if len > 0 { v.extend_from_slice(unsafe { core::slice::from_raw_parts(ptr, len) }); }
                0
            }
            let sink = nativeview_abi::NvDirectEventSink { sink_ctx: (&mut captured as *mut Vec<u8>).cast(), emit_fn: Some(cap_fn) };
            let tok = nativeview_abi::SurfaceToken { surface_id: nativeview_abi::SurfaceId::from_raw_or_null(1), reload_gen: 1 };
            if case_id == 5 {
                se::emit_system_env_theme_changed(sink, tok, sample_theme());
            } else {
                se::emit_system_env_locale_changed(sink, tok, sample_locale());
            }
            return write_out(&captured, out_ptr, cap);
        }
        _ => panic!("unknown multi case_id {case_id}"),
    }
    write_out(w.as_slice(), out_ptr, cap)
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_multi_verify(case_id: u32, ptr: *const u8, len: usize) -> i32 {
    let bytes = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(ptr, len) } };
    let ok = match case_id {
        1 => {
            let mut r = ByteReader::new(bytes);
            dm::TrayIconSpec::decode(&mut r).ok().filter(|v| *v == sample_tray_icon() && r.finish().is_ok()).is_some()
        }
        2 => {
            let mut r = ByteReader::new(bytes);
            fs::FilePickerOptions::decode(&mut r).ok().filter(|v| *v == sample_picker_opts() && r.finish().is_ok()).is_some()
        }
        3 => {
            let mut r = ByteReader::new(bytes);
            r.read_vec(65536, 4, |rr| rr.read_str(nativeview_abi::codec::DEFAULT_MAX_BYTES).map(str::to_owned))
                .ok()
                .filter(|v| *v == vec!["/a/one.rs".to_owned(), "/b/two.png".to_owned()] && r.finish().is_ok())
                .is_some()
        }
        4 => {
            let mut r = ByteReader::new(bytes);
            se::LocaleSnapshot::decode(&mut r).ok().filter(|v| *v == sample_locale() && r.finish().is_ok()).is_some()
        }
        5 => se::decode_system_env_theme_changed(bytes).ok().is_some_and(|e| e.snapshot == sample_theme()),
        6 => se::decode_system_env_locale_changed(bytes).ok().is_some_and(|e| e.locale == sample_locale()),
        _ => false,
    };
    if ok { 1 } else { 0 }
}
"#;

const MULTI_MOD_C11_DRIVER: &str = r#"
#include <nv/desktop_menu/DesktopMenuHybridWire.generated.h>
#include <nv/clipboard/ClipboardHybridWire.generated.h>
#include <nv/secure_store/SecureStoreHybridWire.generated.h>
#include <nv/filesystem/FilesystemHybridWire.generated.h>
#include <nv/system_env/SystemEnvHybridWire.generated.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern size_t rust_multi_encode(uint32_t case_id, uint8_t* out_ptr, size_t cap);
extern int32_t rust_multi_verify(uint32_t case_id, const uint8_t* ptr, size_t len);

#define CHECK(expr) do { if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); abort(); } } while (0)

typedef struct Buf { uint8_t data[4096]; size_t len; int32_t status; uint64_t req_id; } Buf;

static void sink_cb(void* ctx, const uint8_t* ptr, size_t len) {
  Buf* b = (Buf*)ctx;
  CHECK(len <= sizeof(b->data));
  b->len = len;
  if (len > 0u) memcpy(b->data, ptr, len);
}

static void async_cb(void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) {
  Buf* b = (Buf*)ctx;
  b->req_id = req_id;
  b->status = status;
  CHECK(len <= sizeof(b->data));
  b->len = len;
  if (len > 0u) memcpy(b->data, ptr, len);
}

static int32_t ev_cb(void* ctx, NvSurfaceToken t, NvHostServiceId s, uint32_t e, uint32_t f, const uint8_t* ptr, size_t len) {
  (void)t; (void)s; (void)e; (void)f;
  sink_cb(ctx, ptr, len);
  return NV_MOD_OK;
}

static bool str_eq(NvC11StrView s, const char* exp) {
  const size_t n = strlen(exp);
  return s.len == n && (n == 0u || (s.ptr != NULL && memcmp(s.ptr, exp, n) == 0));
}

static void assert_parity(uint32_t case_id, const uint8_t* ptr, size_t len) {
  uint8_t rust_buf[4096];
  const size_t rust_len = rust_multi_encode(case_id, rust_buf, sizeof(rust_buf));
  CHECK(len == rust_len);
  if (len > 0u) CHECK(memcmp(ptr, rust_buf, len) == 0);
  CHECK(rust_multi_verify(case_id, ptr, len) == 1);
}

int main(void) {
  uint8_t rust_buf[4096];
  Buf cap = {0};
  NvC11WireWriter w;
  nv_c11_writer_init(&w);

  /* 1. desktop_menu: init_host_ops + Vec param decoder (_decode_items + _next) + TrayIconSpec (NvC11BytesView) */
  NvModDesktopMenuHostOps dm_ops;
  nv_mod_desktop_menu_init_host_ops(&dm_ops, &cap);
  CHECK(dm_ops.interface_id == NV_MOD_DESKTOP_MENU_SERVICE_ID && dm_ops.host_ctx == &cap);

  const size_t items_len = rust_multi_encode(0u, rust_buf, sizeof(rust_buf));
  NvC11WireReader mr;
  uint32_t mcnt = 0u;
  CHECK(nv_mod_desktop_menu_set_app_menu_decode_items(rust_buf, items_len, &mr, &mcnt) && mcnt == 2u);
  NvHybridMenuItemSpecView it0, it1;
  CHECK(nv_mod_desktop_menu_set_app_menu_decode_items_next(&mr, &it0));
  CHECK(nv_mod_desktop_menu_set_app_menu_decode_items_next(&mr, &it1));
  CHECK(nv_c11_reader_finish(&mr));
  CHECK(it0.id == 1u && str_eq(it0.label, "File") && it1.id == 2u && str_eq(it1.accelerator, "CmdOrCtrl+S"));

  const uint8_t rgba[4] = {0xFFu, 0x00u, 0x80u, 0xFFu};
  const NvHybridTrayIconFrameView frames[1] = {{1u, 1u, 200u, nv_c11_bytes_view(rgba, sizeof(rgba))}};
  const NvHybridMenuItemSpecView items[2] = {it0, it1};
  const NvHybridTrayIconSpecEncodeView tray = {
      7u,
      nv_c11_str_view("NV"),
      nv_c11_str_view("NV Status"),
      nv_c11_str_view("NV Status Icon"),
      frames,
      1u,
      true,
      true,
      false,
      items,
      2u};
  CHECK(nv_hybrid_desktop_menu_encode_tray_icon_spec(&w, &tray));
  assert_parity(1u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));
  NvHybridTrayIconSpecDecodeView tray_dec;
  CHECK(nv_hybrid_desktop_menu_decode_tray_icon_spec_exact(nv_c11_writer_data(&w), nv_c11_writer_len(&w), &tray_dec));
  CHECK(tray_dec.tray_id == 7u && str_eq(tray_dec.title, "NV") && tray_dec.visible && !tray_dec.menu_on_left_click);

  /* 2. clipboard & secure_store: OptStr / OptBytes _reply, _reply_none, _complete_ok */
  CHECK(nv_mod_clipboard_read_text_reply(&sink_cb, &cap, nv_c11_str_view("hello")) == NV_MOD_OK);
  CHECK(cap.len == 5u && memcmp(cap.data, "hello", 5u) == 0);
  CHECK(nv_mod_clipboard_read_text_reply_none() == NV_MOD_OK_NONE);
  const uint8_t bad_u8[2] = {0xC0u, 0xAFu};
  CHECK(nv_mod_clipboard_read_text_reply(&sink_cb, &cap, (NvC11StrView){bad_u8, 2u}) == NV_MOD_CODEC);
  nv_mod_clipboard_read_text_async_complete_ok(&async_cb, &cap, 11ull, nv_c11_str_view("clip"));
  CHECK(cap.status == NV_MOD_OK && cap.req_id == 11ull && cap.len == 4u);

  const uint8_t secret[3] = {0x00u, 0xFEu, 0xFFu};
  CHECK(nv_mod_secure_store_get_reply(&sink_cb, &cap, nv_c11_bytes_view(secret, sizeof(secret))) == NV_MOD_OK);
  CHECK(cap.len == 3u && memcmp(cap.data, secret, 3u) == 0);
  CHECK(nv_mod_secure_store_get_reply_none() == NV_MOD_OK_NONE);
  CHECK(nv_mod_secure_store_get_reply(&sink_cb, &cap, (NvC11BytesView){NULL, 1u}) == NV_MOD_CODEC);

  /* 3. filesystem: 2-level nested Vec<FileFilter> (each containing Vec<String>) + _complete_ok_writer */
  const NvC11StrView img_exts[2] = {nv_c11_str_view("png"), nv_c11_str_view("jpg")};
  const NvC11StrView rs_exts[1] = {nv_c11_str_view("rs")};
  const NvHybridFileFilterEncodeView filters[2] = {
      {nv_c11_str_view("Images"), img_exts, 2u},
      {nv_c11_str_view("Rust"), rs_exts, 1u},
  };
  const NvHybridFilePickerOptionsEncodeView popts = {
      true, nv_c11_str_view("Open Project"), false, {NULL, 0u}, filters, 2u, true, false};
  nv_c11_writer_reset(&w);
  CHECK(nv_hybrid_filesystem_encode_file_picker_options(&w, &popts));
  assert_parity(2u, nv_c11_writer_data(&w), nv_c11_writer_len(&w));
  NvHybridFilePickerOptionsDecodeView pdec;
  CHECK(nv_hybrid_filesystem_decode_file_picker_options_exact(nv_c11_writer_data(&w), nv_c11_writer_len(&w), &pdec));
  NvC11WireReader fr; uint32_t fc = 0u;
  CHECK(nv_hybrid_filesystem_file_picker_options_filters_iter_init(&pdec, &fr, &fc) && fc == 2u);
  NvHybridFileFilterDecodeView f0, f1;
  CHECK(nv_hybrid_filesystem_file_picker_options_filters_iter_next(&fr, &f0));
  CHECK(nv_hybrid_filesystem_file_picker_options_filters_iter_next(&fr, &f1));
  CHECK(nv_c11_reader_finish(&fr));
  NvC11WireReader er; uint32_t ec = 0u;
  CHECK(nv_hybrid_filesystem_file_filter_extensions_iter_init(&f0, &er, &ec) && ec == 2u);
  NvC11StrView e0, e1;
  CHECK(nv_hybrid_filesystem_file_filter_extensions_iter_next(&er, &e0) && str_eq(e0, "png"));
  CHECK(nv_hybrid_filesystem_file_filter_extensions_iter_next(&er, &e1) && str_eq(e1, "jpg"));
  CHECK(nv_c11_reader_finish(&er));

  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_len_max(&w, 2u, NV_C11_WIRE_MAX_ITEMS));
  CHECK(nv_c11_writer_write_str(&w, nv_c11_str_view("/a/one.rs")));
  CHECK(nv_c11_writer_write_str(&w, nv_c11_str_view("/b/two.png")));
  nv_mod_filesystem_pick_files_complete_ok_writer(&async_cb, &cap, 22ull, &w);
  CHECK(cap.status == NV_MOD_OK && cap.req_id == 22ull);
  assert_parity(3u, cap.data, cap.len);

  /* 4. system_env: get_locale_reply + POD & non-POD struct-payload events */
  const NvHybridLocaleSnapshotView loc = {
      nv_c11_str_view("de-DE"), nv_c11_str_view("de"), nv_c11_str_view("DE"),
      NV_HYBRID_TEXT_DIRECTION_LTR, true, nv_c11_str_view("Europe/Berlin")};
  CHECK(nv_mod_system_env_get_locale_reply(&sink_cb, &cap, &loc) == NV_MOD_OK);
  assert_parity(4u, cap.data, cap.len);

  const NvHybridRawThemeSnapshot theme = {
      NV_HYBRID_RAW_COLOR_SCHEME_DARK, NV_HYBRID_RAW_CONTRAST_LEVEL_HIGH, true, false, 0x112233FFu, 1250u, 200u};
  NvDirectEventSink sink = {&cap, &ev_cb};
  NvSurfaceToken tok = {1u, 1u};
  CHECK(nv_mod_system_env_push_theme_changed(sink, tok, &theme) == NV_MOD_OK);
  assert_parity(5u, cap.data, cap.len);
  CHECK(nv_mod_system_env_push_locale_changed(sink, tok, &loc) == NV_MOD_OK);
  assert_parity(6u, cap.data, cap.len);

  nv_c11_writer_free(&w);
  return 0;
}
"#;

const SYNTHETIC_EDGE_SPEC: &str = r#"
#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "edge_case")]
pub mod edge_case {
    #[nv_hybrid_struct]
    pub struct InnerItem {
        pub flag: bool,
        pub label: String,
    }

    #[nv_hybrid_struct]
    pub struct StatusBox {
        pub status: NvModStatus,
        pub opt_val: Option<InnerItem>,
        pub items: Vec<InnerItem>,
    }

    #[nv_hybrid_module(
        name = "EdgeCase",
        binding = "direct",
        impl = "host",
        interface_id = 0x0055
    )]
    pub trait EdgeCaseSpec {
        fn sync_str_err(&self, items: Vec<InnerItem>) -> Result<String, String>;
        async fn async_str_err(&self) -> Result<String, String>;

        #[event]
        fn shadowed_event(&self, w: u32, ok: bool, rc: i32, sink: String, target: u64);

        #[event]
        fn opt_fixed_event(&self, coords: Option<[u32; 4]>);
    }
}
"#;

const SYNTHETIC_RUST_BRIDGE: &str = r#"
use edge_case_hybrid::*;

#[unsafe(no_mangle)]
pub extern "C" fn rust_verify_shadowed_event(ptr: *const u8, len: usize) -> i32 {
    let bytes = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(ptr, len) } };
    let ok = decode_edge_case_shadowed_event(bytes).ok().is_some_and(|e| {
        e.w == 11 && e.ok && e.rc == -7 && e.sink == "shadow-ok" && e.target == 999
    });
    if ok { 1 } else { 0 }
}
"#;

const SYNTHETIC_C11_DRIVER: &str = r#"
#include "EdgeCaseHybridWire.generated.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int32_t rust_verify_shadowed_event(const uint8_t* ptr, size_t len);

#define CHECK(expr) do { if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); abort(); } } while (0)

typedef struct Buf { uint8_t data[256]; size_t len; int32_t status; uint64_t req_id; } Buf;

static void sink_cb(void* ctx, const uint8_t* ptr, size_t len) {
  Buf* b = (Buf*)ctx;
  CHECK(len <= sizeof(b->data));
  b->len = len;
  if (len > 0u) memcpy(b->data, ptr, len);
}

static void async_cb(void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) {
  Buf* b = (Buf*)ctx;
  b->req_id = req_id;
  b->status = status;
  CHECK(len <= sizeof(b->data));
  b->len = len;
  if (len > 0u) memcpy(b->data, ptr, len);
}

static int32_t ev_cb(void* ctx, NvSurfaceToken t, NvHostServiceId s, uint32_t e, uint32_t f, const uint8_t* ptr, size_t len) {
  (void)t; (void)s; (void)e; (void)f;
  sink_cb(ctx, ptr, len);
  return NV_MOD_OK;
}

int main(void) {
  NvC11WireWriter w;
  nv_c11_writer_init(&w);
  Buf cap = {0};

  /* 1. DoS guard on Vec<InnerItem> + reader zero_byte_budget initialization */
  const uint8_t dos_vec[4] = {0xE8u, 0x03u, 0x00u, 0x00u}; /* count = 1000 in 4 bytes */
  NvC11WireReader r;
  uint32_t cnt = 0u;
  CHECK(!nv_mod_edge_case_sync_str_err_decode_items(dos_vec, sizeof(dos_vec), &r, &cnt));
  CHECK(nv_c11_reader_init(&r, dos_vec, sizeof(dos_vec)));
  CHECK(r.zero_byte_budget == sizeof(dos_vec) + 64u);
  CHECK(nv_c11_reader_read_len(&r, NV_C11_WIRE_MAX_ITEMS, 0u, &cnt) && cnt == 1000u);
  CHECK(cnt > r.zero_byte_budget);

  /* 2. ModStatus encode rejection + balanced r->depth on Option<InnerItem> and Vec<InnerItem> decode failures */
  NvHybridStatusBoxEncodeView bad_sb = {999, false, {false, {NULL, 0u}}, NULL, 0u};
  CHECK(!nv_hybrid_edge_case_encode_status_box(&w, &bad_sb) && w.failed);
  CHECK(nv_c11_writer_data(&w) == NULL && nv_c11_writer_len(&w) == 0u);

  nv_c11_writer_reset(&w);
  CHECK(nv_c11_encode_mod_status(&w, NV_MOD_OK));
  CHECK(nv_c11_writer_write_bool(&w, true)); /* opt_val = Some(...) */
  CHECK(nv_c11_writer_write_u8(&w, 2u));     /* invalid bool inside Option<InnerItem> */
  NvHybridStatusBoxDecodeView sb_out;
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  CHECK(!nv_hybrid_edge_case_decode_status_box(&r, &sb_out));
  CHECK(r.depth == 0u);

  nv_c11_writer_reset(&w);
  CHECK(nv_c11_encode_mod_status(&w, NV_MOD_OK));
  CHECK(nv_c11_writer_write_bool(&w, false)); /* opt_val = None */
  CHECK(nv_c11_writer_write_u32(&w, 1u));     /* items.len = 1 */
  CHECK(nv_c11_writer_write_bool(&w, true));
  CHECK(nv_c11_writer_write_u32(&w, 2u));
  const uint8_t bad_u8[2] = {0xE0u, 0x80u};    /* invalid UTF-8 inside Vec<InnerItem> */
  CHECK(nv_c11_writer_write_raw(&w, bad_u8, sizeof(bad_u8)));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  CHECK(!nv_hybrid_edge_case_decode_status_box(&r, &sb_out));
  CHECK(r.depth == 0u);

  /* 3. DirectErrKind::String sync _reply_err and async _complete_err_msg */
  CHECK(nv_mod_edge_case_sync_str_err_reply_err(&sink_cb, &cap, 0, nv_c11_str_view("boom")) == NV_MOD_ERR_MESSAGE);
  CHECK(cap.len == 4u && memcmp(cap.data, "boom", 4u) == 0);
  CHECK(nv_mod_edge_case_sync_str_err_reply_err(&sink_cb, &cap, NV_MOD_PERMISSION_DENIED, nv_c11_str_view("denied")) == NV_MOD_PERMISSION_DENIED);
  CHECK(cap.len == 6u && memcmp(cap.data, "denied", 6u) == 0);
  nv_mod_edge_case_async_str_err_complete_err_msg(&async_cb, &cap, 55ull, 0, nv_c11_str_view("async boom"));
  CHECK(cap.status == NV_MOD_ERR_MESSAGE && cap.req_id == 55ull && cap.len == 10u);

  /* 4. Shadowed parameter names event (w, ok, rc, sink, target) compiles under -Wshadow -Werror & matches Rust */
  NvDirectEventSink sink = {&cap, &ev_cb};
  NvSurfaceToken tok = {1u, 1u};
  CHECK(nv_mod_edge_case_push_shadowed_event(sink, tok, 11u, true, -7, nv_c11_str_view("shadow-ok"), 999ull) == NV_MOD_OK);
  CHECK(rust_verify_shadowed_event(cap.data, cap.len) == 1);

  nv_c11_writer_free(&w);
  return 0;
}
"#;
