//! Real Dart (`dart analyze --fatal-infos` + live Dart VM <-> Rust `cdylib`) bidirectional tests
//! and adversarial matrix for Direct-First Phase 5 (`#[batchable]` command-buffer codegen):
//! - Dart -> Rust `BatchKvDirectClient.submitBatch` (Patch F.4 sized `HybridArena`, hoisted `DirectBytesSink`,
//!   mixed void/value replies, `wrongBatch`, mid-batch error at exact `opIndex`, `resetBatch` reuse, `dispose`)
//! - Rust -> Dart `DesktopMenuHostRegistration` + `NoteVaultHostRegistration` (`NativeCallable.isolateLocal`,
//!   zero-copy `asTypedList`, Patch D.2 4-step lifecycle, `_closed` guard, unaligned `out_failed_op` guard,
//!   custom negative `MenuError` & `String` errors, truncation/DoS/codec fuzz matrix).

mod common;

use std::path::PathBuf;

use common::rustc::Rustc;
use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("fixtures/batch_services.nve.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_batch_dart_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const RUST_BATCH_DART_CDYLIB_RS: &str = r#"
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

use batch_services::{
    BatchKvHybrid, BatchRecord, DesktopMenuBatch, DirectDesktopMenuClient, DirectNoteVaultClient,
    MenuError, MenuItemKind, MenuRect, NoteVaultBatch, NveModDesktopMenuHostOps,
    NveModNoteVaultHostOps,
};
use nve_abi::{
    BatchError, BatchReadError, NveModStatus, SurfaceId, SurfaceToken,
    NVE_DIRECT_BATCH_NO_OP_INDEX,
};

#[derive(Default)]
struct KvImpl {
    map: Mutex<HashMap<String, Vec<u8>>>,
    counter: Mutex<u64>,
}

impl BatchKvHybrid for KvImpl {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NveModStatus> {
        if key == "FAIL_NOT_FOUND" {
            return Err(NveModStatus::NotFound);
        }
        self.map.lock().unwrap().insert(key.to_owned(), value.to_vec());
        Ok(())
    }

    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        Ok(self.map.lock().unwrap().get(key).cloned())
    }

    fn inc_counter(&mut self, delta: u64) -> u64 {
        let mut g = self.counter.lock().unwrap();
        *g = g.wrapping_add(delta);
        *g
    }

    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        let a: u64 = xs.into_iter().map(u64::from).sum();
        let b: u64 = fixed.into_iter().map(u64::from).sum();
        a + b
    }

    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NveModStatus> {
        if rec.label == "BAD_REC" {
            return Err(NveModStatus::InvalidArg);
        }
        Ok(rec)
    }

    fn non_batch_ping(&mut self) -> u32 {
        5150
    }
}
batch_services::export_batch_kv_direct!(KvImpl);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_run_dart_desktop_menu(
    ops: *const NveModDesktopMenuHostOps,
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let client = unsafe { DirectDesktopMenuClient::from_static_ops(ops, surface) }.unwrap();

    let mut b = DesktopMenuBatch::new();
    if client.submit_batch(&b).is_err() {
        return -1;
    }
    b.create_submenu(0, 10, "File")
        .add_item(10, 11, MenuItemKind::Checkable, "Save ✓")
        .set_item_checked(11, true)
        .set_rect(10, MenuRect { bounds: [1.0, 2.5, 100.0, 200.0], flags: 7 });
    if client.submit_batch(&b).is_err() {
        return -2;
    }

    b.reset_batch();
    b.create_submenu(0, 20, "Edit")
        .create_submenu(0, 10, "Dup");
    match client.submit_batch(&b) {
        Err(BatchError::Op { index: 1, error: MenuError::DuplicateId }) => {}
        _ => return -3,
    }

    // Raw C-ABI adversarial matrix directly against Dart's _thunkSubmitBatch.
    let raw = unsafe { &*ops };
    let sb = match raw.submit_batch {
        Some(f) => f,
        None => return -4,
    };
    b.reset_batch();
    b.set_rect(10, MenuRect { bounds: [0.0, 0.0, 50.0, 50.0], flags: 1 });
    let valid_bytes = b.batch_bytes().unwrap().to_vec();
    let mut fop = 99u32;
    for len in 1..16 {
        fop = 77;
        if unsafe { sb(raw.host_ctx, surface, valid_bytes.as_ptr(), len, &mut fop) }
            != NveModStatus::Codec.as_i32()
            || fop != NVE_DIRECT_BATCH_NO_OP_INDEX
        {
            return -5;
        }
    }
    let mut bad_hash = valid_bytes.clone();
    bad_hash[8] ^= 0xFF;
    if unsafe { sb(raw.host_ctx, surface, bad_hash.as_ptr(), bad_hash.len(), &mut fop) }
        != NveModStatus::SchemaMismatch.as_i32()
    {
        return -6;
    }
    let mut trailing = valid_bytes.clone();
    trailing.push(0xAA);
    if unsafe { sb(raw.host_ctx, surface, trailing.as_ptr(), trailing.len(), &mut fop) }
        != NveModStatus::Codec.as_i32()
    {
        return -7;
    }
    let mut bad_op = valid_bytes[..16].to_vec();
    bad_op[4..8].copy_from_slice(&1u32.to_le_bytes());
    bad_op.extend_from_slice(&999u16.to_le_bytes());
    fop = 99;
    if unsafe { sb(raw.host_ctx, surface, bad_op.as_ptr(), bad_op.len(), &mut fop) }
        != NveModStatus::Codec.as_i32()
        || fop != 0
    {
        return -8;
    }
    let mut unaligned = [0u8; 8];
    let bad_ptr = unsafe { unaligned.as_mut_ptr().add(1) as *mut u32 };
    if unsafe { sb(raw.host_ctx, surface, core::ptr::null(), 0, bad_ptr) }
        != NveModStatus::InvalidArg.as_i32()
    {
        return -9;
    }
    // P1-1a: Patch D.1 aliasing — out_failed_op points directly at bytes 0..4 of cmds_ptr!
    let mut aliased_words = vec![0u32; valid_bytes.len().div_ceil(4)];
    let aliased_bytes = unsafe {
        core::slice::from_raw_parts_mut(aliased_words.as_mut_ptr().cast::<u8>(), valid_bytes.len())
    };
    aliased_bytes.copy_from_slice(&valid_bytes);
    if unsafe {
        sb(
            raw.host_ctx,
            surface,
            aliased_words.as_ptr().cast::<u8>(),
            valid_bytes.len(),
            aliased_words.as_mut_ptr(),
        )
    } != NveModStatus::Ok.as_i32()
        || aliased_words[0] != NVE_DIRECT_BATCH_NO_OP_INDEX
    {
        return -10;
    }
    // P1-1b: null host_ctx rejected with NullHandle.
    fop = 77;
    if unsafe { sb(core::ptr::null_mut(), surface, core::ptr::null(), 0, &mut fop) }
        != NveModStatus::NullHandle.as_i32()
        || fop != NVE_DIRECT_BATCH_NO_OP_INDEX
    {
        return -11;
    }
    // P1-1c: cmds_len > 0xFFFF_FFFF rejected with Codec (not InvalidArg).
    #[cfg(target_pointer_width = "64")]
    {
        fop = 77;
        if unsafe { sb(raw.host_ctx, surface, valid_bytes.as_ptr(), 0x1_0000_0001usize, &mut fop) }
            != NveModStatus::Codec.as_i32()
            || fop != NVE_DIRECT_BATCH_NO_OP_INDEX
        {
            return -12;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_run_dart_note_vault(
    ops: *const NveModNoteVaultHostOps,
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let client = unsafe { DirectNoteVaultClient::from_static_ops(ops, surface) }.unwrap();

    let mut b = NoteVaultBatch::new();
    b.put_note("k1", "hello 🌍");
    let t_get = b.get_note("k1");
    let t_miss = b.get_note("nope");
    let t_del = b.delete_note("k1");
    let rec = BatchRecord {
        label: "dart-rec".to_owned(),
        tags: vec![3, 4],
        note: Some("note".to_owned()),
        magic: [1, 2, 3, 4],
    };
    let t_rec = b.echo_record(rec.clone());
    let replies = match client.submit_batch(&b) {
        Ok(r) => r,
        Err(_) => return -20,
    };
    if replies.read(t_get) != Ok(Some("hello 🌍".to_owned())) {
        return -21;
    }
    if replies.read(t_miss) != Ok(None) {
        return -22;
    }
    if replies.read(t_del) != Ok(true) {
        return -23;
    }
    if replies.read(t_rec) != Ok(rec) {
        return -24;
    }

    b.reset_batch();
    let t_new = b.get_note("k1");
    if replies.read(t_new) != Err(BatchReadError::WrongBatch) {
        return -25;
    }

    // Mid-batch String error at op 1.
    b.reset_batch();
    b.put_note("ok", "1");
    b.put_note("ERR", "boom");
    let _ = b.get_note("ok");
    match client.submit_batch(&b) {
        Err(BatchError::Op { index: 1, error }) if error == "rejected:boom" => {}
        _ => return -26,
    }

    // endBatch(true) failure suppresses on_ok completely!
    b.reset_batch();
    b.put_note("COMMIT_FAIL", "x");
    let _ = b.get_note("COMMIT_FAIL");
    let raw = unsafe { &*ops };
    let sb = raw.submit_batch.unwrap();
    let bytes = b.batch_bytes().unwrap();
    let mut fop = 0u32;
    let mut ok_called = false;
    unsafe extern "C" fn on_ok_trap(ctx: *mut c_void, _ptr: *const u8, _len: usize) {
        unsafe { *(ctx as *mut bool) = true; }
    }
    let rc = unsafe {
        sb(
            raw.host_ctx,
            surface,
            bytes.as_ptr(),
            bytes.len(),
            &mut fop,
            Some(on_ok_trap),
            (&mut ok_called as *mut bool).cast(),
            None,
            core::ptr::null_mut(),
        )
    };
    if rc >= 0 || ok_called || fop != NVE_DIRECT_BATCH_NO_OP_INDEX {
        return -27;
    }

    // P1-6a: empty String error Err("") preserved across Dart host -> Rust.
    b.reset_batch();
    b.put_note("EMPTY_ERR", "");
    match client.submit_batch(&b) {
        Err(BatchError::Op { index: 0, error }) if error.is_empty() => {}
        _ => return -28,
    }

    // P1-6b: plain Dart exception on uses_err_sink() module maps to ErrMessage + message.
    b.reset_batch();
    b.put_note("PLAIN_ERR", "");
    match client.submit_batch(&b) {
        Err(BatchError::Op { index: 0, error }) if error.contains("plain-dart-boom") => {}
        _ => return -29,
    }

    // P2-1: endBatch(true) throwing BatchException with non-null opIndex must strip opIndex -> NO_OP_INDEX.
    b.reset_batch();
    b.put_note("COMMIT_WITH_OP", "x");
    let _ = b.get_note("COMMIT_WITH_OP");
    let bytes2 = b.batch_bytes().unwrap();
    fop = 77;
    ok_called = false;
    let rc2 = unsafe {
        sb(
            raw.host_ctx,
            surface,
            bytes2.as_ptr(),
            bytes2.len(),
            &mut fop,
            Some(on_ok_trap),
            (&mut ok_called as *mut bool).cast(),
            None,
            core::ptr::null_mut(),
        )
    };
    if rc2 >= 0 || ok_called || fop != NVE_DIRECT_BATCH_NO_OP_INDEX {
        return -30;
    }
    0
}
"#;

const DART_BATCH_DRIVER: &str = r#"
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nve_batch_dart_e2e/batch_services_hybrid.generated.dart';
import 'package:nve_host/nve_host_ffi.dart' show NveSurfaceToken;
import 'package:nve_host/nve_host.dart';

void expect(bool cond, String msg) {
  if (!cond) throw StateError('assertion failed: $msg');
}

final class _DartMenuHost extends HybridDesktopMenuHost {
  final Set<int> _ids = <int>{};
  final List<String> log = <String>[];

  @override
  void beginBatch() => log.add('begin');

  @override
  void endBatch(bool committed) => log.add(committed ? 'commit' : 'rollback');

  @override
  void createSubmenu(NveSurfaceToken surface, int parentId, int submenuId, String title) {
    if (!_ids.add(submenuId)) throw DirectException(MenuError.duplicateId.rawValue, 'dup');
    log.add('sub:$parentId->$submenuId:$title');
  }

  @override
  void addItem(NveSurfaceToken surface, int menuId, int itemId, MenuItemKind kind, String label) {
    if (!_ids.add(itemId)) throw DirectException(MenuError.duplicateId.rawValue, 'dup');
    log.add('item:$menuId:$itemId:${kind.rawValue}:$label');
  }

  @override
  void setItemChecked(NveSurfaceToken surface, int itemId, bool checked) {
    if (!_ids.contains(itemId)) throw DirectException(MenuError.notFound.rawValue, 'missing');
    log.add('chk:$itemId:$checked');
  }

  @override
  void setRect(NveSurfaceToken surface, int menuId, MenuRect rect) => log.add('rect:$menuId:${rect.flags}');
}

final class _DartVaultHost extends HybridNoteVaultHost {
  final Map<String, String> _notes = <String, String>{};
  bool _failCommit = false;
  bool _failCommitWithOp = false;
  final List<String> lifecycle = <String>[];

  @override
  void beginBatch() {
    _failCommit = false;
    _failCommitWithOp = false;
    lifecycle.add('begin');
  }

  @override
  void endBatch(bool committed) {
    lifecycle.add(committed ? 'commit' : 'rollback');
    if (committed && _failCommitWithOp) {
      throw BatchException(ModStatus.errMessage.code, 3, 'commit-with-op');
    }
    if (committed && _failCommit) {
      throw DirectException(ModStatus.errMessage.code, 'commit failed');
    }
  }

  @override
  void putNote(NveSurfaceToken surface, String key, String body) {
    if (key == 'ERR') throw DirectException(ModStatus.errMessage.code, 'rejected:$body');
    if (key == 'EMPTY_ERR') throw DirectException(ModStatus.errMessage.code, '');
    if (key == 'PLAIN_ERR') throw StateError('plain-dart-boom');
    if (key == 'COMMIT_FAIL') _failCommit = true;
    if (key == 'COMMIT_WITH_OP') _failCommitWithOp = true;
    _notes[key] = body;
  }

  @override
  String? getNote(NveSurfaceToken surface, String key) => _notes[key];

  @override
  bool deleteNote(NveSurfaceToken surface, String key) => _notes.remove(key) != null;

  @override
  BatchRecord echoRecord(NveSurfaceToken surface, BatchRecord rec) => rec;

  @override
  Future<int> syncRemote(NveSurfaceToken surface, String token, {int requestId = 0}) async => token.length;
}

typedef _RunMenuNative = ffi.Int32 Function(ffi.Pointer<NveModDesktopMenuHostOps>);
typedef _RunMenuDart = int Function(ffi.Pointer<NveModDesktopMenuHostOps>);
typedef _RunVaultNative = ffi.Int32 Function(ffi.Pointer<NveModNoteVaultHostOps>);
typedef _RunVaultDart = int Function(ffi.Pointer<NveModNoteVaultHostOps>);

void main(List<String> args) {
  final lib = ffi.DynamicLibrary.open(args[0]);
  final runMenu = lib.lookupFunction<_RunMenuNative, _RunMenuDart>('nve_test_run_dart_desktop_menu');
  final runVault = lib.lookupFunction<_RunVaultNative, _RunVaultDart>('nve_test_run_dart_note_vault');

  // 1. Dart -> Rust BatchKvDirectClient.submitBatch
  final kv = BatchKvDirectClient.resolve(lib);
  expect(kv.nonBatchPing() == 5150, 'nonBatchPing');

  final b = BatchKvBatch();
  expect(kv.submitBatch(b).isEmpty, 'empty batch');

  b.put('k1', Uint8List.fromList(<int>[0xDE, 0xAD]));
  final tGet = b.getValue('k1');
  final tMiss = b.getValue('nope');
  final tCnt = b.incCounter(9);
  final tSum = b.sumVec(<int>[10, 20, 30], <int>[1, 2, 3, 4]);
  const sampleRec = BatchRecord(label: 'dart', tags: <int>[4, 5], note: 'ok', magic: <int>[9, 8, 7, 6]);
  final tRec = b.echoRecord(sampleRec);

  final rep = kv.submitBatch(b);
  final gotVal = rep.read(tGet);
  expect(gotVal != null && gotVal.length == 2 && gotVal[0] == 0xDE && gotVal[1] == 0xAD, 'kv get');
  expect(rep.read(tMiss) == null, 'kv get nil');
  expect(rep.get(tCnt) == 9, 'kv incCounter');
  expect(rep.read(tSum) == 70, 'kv sumVec');
  final gotRec = rep.read(tRec);
  expect(gotRec.label == 'dart' && gotRec.note == 'ok' && gotRec.tags.length == 2, 'kv echoRecord');

  // Reset batch & verify wrongBatch
  b.resetBatch();
  final tFresh = b.incCounter(1);
  var wbCaught = false;
  try {
    rep.read(tFresh);
  } on BatchException catch (e) {
    wbCaught = e.wrongBatch;
  }
  expect(wbCaught, 'wrongBatch');
  final rep2 = kv.submitBatch(b);
  expect(rep2.read(tFresh) == 10, 'reused batch counter');

  // Mid-batch failure at exact opIndex 1
  b.resetBatch();
  b.put('good', Uint8List.fromList(<int>[1]));
  b.put('FAIL_NOT_FOUND', Uint8List.fromList(<int>[2]));
  b.incCounter(99);
  var failCaught = false;
  try {
    kv.submitBatch(b);
  } on BatchException catch (e) {
    failCaught = e.statusCode == ModStatus.notFound.code && e.opIndex == 1;
  }
  expect(failCaught, 'mid-batch NotFound at opIndex 1');

  kv.dispose();
  var disposedCaught = false;
  try {
    kv.submitBatch(b);
  } on BatchException catch (e) {
    disposedCaught = e.statusCode == ModStatus.nullHandle.code && e.opIndex == null;
  }
  expect(disposedCaught, 'disposed client NullHandle');

  // 2. Rust -> Dart DesktopMenuHostRegistration + NoteVaultHostRegistration
  final menuHost = _DartMenuHost();
  final menuReg = DesktopMenuHostRegistration(menuHost);
  try {
    final rc = runMenu(menuReg.opsPointer);
    expect(rc == 0, 'nve_test_run_dart_desktop_menu failed: $rc');
    expect(menuHost.log.contains('commit') && menuHost.log.contains('rollback'), 'menu lifecycle');
  } finally {
    menuReg.close();
  }

  final vaultHost = _DartVaultHost();
  final vaultReg = NoteVaultHostRegistration(vaultHost);
  try {
    final rc = runVault(vaultReg.opsPointer);
    expect(rc == 0, 'nve_test_run_dart_note_vault failed: $rc');
    expect(vaultHost.lifecycle.contains('rollback'), 'vault rollback lifecycle');
  } finally {
    vaultReg.close();
  }

  // 3. Lying Vec count DoS check via generated BatchRecord.decodeWire
  final dosW = WireWriter()
    ..putStr('dos')
    ..putU32(50000);
  var dosCaught = false;
  try {
    BatchRecord.decodeWire(WireReader(dosW.toBytes()));
  } on WireCodecException catch (e) {
    dosCaught = e.kind == WireCodecErrorKind.truncated;
  }
  expect(dosCaught, 'lying Vec count rejected as truncated');

  print('BATCH_DART_FFI_E2E_OK');
}
"#;

#[test]
fn dart_ffi_batch_bidirectional_and_adversarial() {
    if !common::require_tool("dart") {
        return;
    }
    let dir = temp_test_dir("e2e");
    let lib_dir = dir.join("lib");
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    common::dart::setup_offline_dart_pkg(&dir, "nve_batch_dart_e2e");

    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart");
    dart_out.write_to_dir(&lib_dir).expect("write Dart");
    let driver = bin_dir.join("main.dart");
    std::fs::write(&driver, DART_BATCH_DRIVER).unwrap();
    common::dart::analyze(&dir);

    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let rustc = Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let rlib = rustc.build_lib(&dir, "batch_services", &gen_rs);
    let cdylib_src = dir.join("provider.rs");
    std::fs::write(&cdylib_src, RUST_BATCH_DART_CDYLIB_RS).unwrap();
    let cdylib = dir.join(format!(
        "{}batch_dart_provider.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    rustc.build(
        &dir,
        &["--crate-type=cdylib"],
        &[("batch_services", rlib.as_path())],
        &cdylib_src,
        &cdylib,
    );

    let stdout = common::dart::run(&dir, &driver, &[&cdylib]);
    assert!(
        stdout.contains("BATCH_DART_FFI_E2E_OK"),
        "Dart FFI batch driver failed:\n{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
