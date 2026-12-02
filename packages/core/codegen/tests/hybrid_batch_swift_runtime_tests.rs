//! Real Swift 6 (`-swift-version 6 -warnings-as-errors -O -sanitize=address`) bidirectional
//! compile-and-run tests and adversarial matrix for Direct-First Phase 5 (`#[batchable]`):
//! - Swift 6 -> Rust `BatchKvDirectClient.submitBatch` (`impl = "rust"`, mixed void/value, `BatchRecord`,
//!   `Vec<u32>`, `[u16; 4]`, `wrongBatch`, mid-batch error + exact `opIndex`, `resetBatch` reuse)
//! - Rust -> Swift 6 `DesktopMenuHostRegistration` + `NoteVaultHostRegistration` (`submit_batch` C ABI,
//!   Patch D.2 4-step lifecycle: `beginBatch` fail, mid-batch fail -> `endBatch(false)`, `endBatch(true)`
//!   fail suppressing replies, custom negative `MenuError` & `String` errors, truncation/fuzz matrix)
//! - Swift 6 `wireToDirect` `nveDirectMethodSubmitBatch` bridge + `WireReader` depth-64 & DoS bounds.

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::rustc::Rustc;
use common::swift::{SWIFT_STRICT, build_host_swift, typecheck_generated};
use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("fixtures/batch_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_batch_swift_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const RUST_BATCH_SWIFT_PROVIDER_RS: &str = r#"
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
        if key == "FAIL_PERM" {
            return Err(NveModStatus::PermissionDenied);
        }
        self.map.lock().unwrap().insert(key.to_owned(), value.to_vec());
        Ok(())
    }

    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        if key == "FAIL_IO" {
            return Err(NveModStatus::IoError);
        }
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
        4242
    }
}
batch_services::export_batch_kv_direct!(KvImpl);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_run_swift_desktop_menu(
    ops: *const NveModDesktopMenuHostOps,
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let client = unsafe { DirectDesktopMenuClient::from_static_ops(ops, surface) }.unwrap();

    // 1. Empty batch succeeds with zero host ops.
    let mut b = DesktopMenuBatch::new();
    if client.submit_batch(&b).is_err() {
        return -1;
    }

    // 2. Valid multi-op POD-ID chain.
    b.create_submenu(0, 10, "File")
        .add_item(10, 11, MenuItemKind::Checkable, "Save ✓")
        .set_item_checked(11, true)
        .set_rect(10, MenuRect { bounds: [1.0, 2.5, 100.0, 200.0], flags: 7 });
    if client.submit_batch(&b).is_err() {
        return -2;
    }

    // 3. Mid-batch custom negative MenuError::DuplicateId at op index 1.
    b.reset_batch();
    b.create_submenu(0, 20, "Edit")
        .create_submenu(0, 10, "Dup")
        .set_item_checked(11, false);
    match client.submit_batch(&b) {
        Err(BatchError::Op { index: 1, error: MenuError::DuplicateId }) => {}
        _ => return -3,
    }

    // 4. Arm failNextBegin, then submit a batch whose beginBatch fails -> PermissionDenied, no op_index!
    b.reset_batch();
    b.create_submenu(0, 30, "TRIGGER_BEGIN_FAIL");
    if client.submit_batch(&b).is_err() {
        return -31;
    }
    b.reset_batch();
    b.set_rect(10, MenuRect { bounds: [0.0, 0.0, 10.0, 10.0], flags: 1 });
    match client.submit_batch(&b) {
        Err(BatchError::Protocol { status: NveModStatus::PermissionDenied, .. }) => {}
        _ => return -32,
    }

    // 5. Raw C-ABI adversarial probes directly on Swift's submit_batch thunk.
    let raw = unsafe { &*ops };
    let sb = match raw.submit_batch {
        Some(f) => f,
        None => return -4,
    };

    // 5a. Empty 0-byte and 16-byte op_count=0 succeed.
    let mut fop = 99u32;
    if unsafe { sb(raw.host_ctx, surface, core::ptr::null(), 0, &mut fop) } != 0 {
        return -5;
    }

    // 5b. Truncation at every header offset 1..16 -> Codec.
    b.reset_batch();
    b.set_rect(10, MenuRect { bounds: [0.0, 0.0, 50.0, 50.0], flags: 1 });
    let valid_bytes = b.batch_bytes().unwrap().to_vec();
    for len in 1..16 {
        fop = 77;
        let rc = unsafe { sb(raw.host_ctx, surface, valid_bytes.as_ptr(), len, &mut fop) };
        if rc != NveModStatus::Codec.as_i32() || fop != NVE_DIRECT_BATCH_NO_OP_INDEX {
            return -6;
        }
    }

    // 5c. Wrong schema_hash -> SchemaMismatch.
    let mut bad_hash = valid_bytes.clone();
    bad_hash[8] ^= 0xFF;
    let rc = unsafe { sb(raw.host_ctx, surface, bad_hash.as_ptr(), bad_hash.len(), &mut fop) };
    if rc != NveModStatus::SchemaMismatch.as_i32() || fop != NVE_DIRECT_BATCH_NO_OP_INDEX {
        return -7;
    }

    // 5d. Bad version / flags / reserved / trailing bytes / lying op_count -> Codec.
    for (idx, val) in [(0usize, 2u8), (1, 1), (2, 1)] {
        let mut m = valid_bytes.clone();
        m[idx] = val;
        if unsafe { sb(raw.host_ctx, surface, m.as_ptr(), m.len(), &mut fop) }
            != NveModStatus::Codec.as_i32()
        {
            return -8;
        }
    }
    let mut trailing = valid_bytes.clone();
    trailing.push(0xAB);
    if unsafe { sb(raw.host_ctx, surface, trailing.as_ptr(), trailing.len(), &mut fop) }
        != NveModStatus::Codec.as_i32()
    {
        return -9;
    }

    // 5e. Unknown opcode at op 0 -> Codec with failed_op == 0.
    let mut bad_op = valid_bytes[..16].to_vec();
    bad_op[4..8].copy_from_slice(&1u32.to_le_bytes());
    bad_op.extend_from_slice(&999u16.to_le_bytes());
    fop = 99;
    let rc = unsafe { sb(raw.host_ctx, surface, bad_op.as_ptr(), bad_op.len(), &mut fop) };
    if rc != NveModStatus::Codec.as_i32() || fop != 0 {
        return -10;
    }

    // 5f. Invalid MenuItemKind discriminant (99) at op 0 -> Codec with failed_op == 0.
    let mut bad_enum = valid_bytes[..16].to_vec();
    bad_enum[4..8].copy_from_slice(&1u32.to_le_bytes());
    bad_enum.extend_from_slice(&2u16.to_le_bytes()); // add_item
    bad_enum.extend_from_slice(&10u32.to_le_bytes());
    bad_enum.extend_from_slice(&99u32.to_le_bytes());
    bad_enum.push(99u8); // invalid enum
    bad_enum.extend_from_slice(&0u32.to_le_bytes()); // empty label
    fop = 99;
    let rc = unsafe { sb(raw.host_ctx, surface, bad_enum.as_ptr(), bad_enum.len(), &mut fop) };
    if rc != NveModStatus::Codec.as_i32() || fop != 0 {
        return -11;
    }

    // 5g. Unaligned out_failed_op -> InvalidArg.
    let mut unaligned = [0u8; 8];
    let bad_ptr = unsafe { unaligned.as_mut_ptr().add(1) as *mut u32 };
    if unsafe { sb(raw.host_ctx, surface, core::ptr::null(), 0, bad_ptr) }
        != NveModStatus::InvalidArg.as_i32()
    {
        return -12;
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_test_run_swift_note_vault(
    ops: *const NveModNoteVaultHostOps,
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let client = unsafe { DirectNoteVaultClient::from_static_ops(ops, surface) }.unwrap();

    // 1. Mixed void + value + Option + BatchRecord replies.
    let mut b = NoteVaultBatch::new();
    b.put_note("k1", "hello 🌍");
    let t_get = b.get_note("k1");
    let t_miss = b.get_note("nope");
    let t_del = b.delete_note("k1");
    let rec = BatchRecord {
        label: "rec1".to_owned(),
        tags: vec![7, 8, 9],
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

    // 2. Stale token from previous batch -> WrongBatch.
    b.reset_batch();
    let t_new = b.get_note("k1");
    if replies.read(t_new) != Err(BatchReadError::WrongBatch) {
        return -25;
    }

    // 3. Mid-batch String error at op index 1.
    b.reset_batch();
    b.put_note("ok", "v");
    b.put_note("ERR", "boom");
    let _ = b.get_note("ok");
    match client.submit_batch(&b) {
        Err(BatchError::Op { index: 1, error }) if error == "rejected:boom" => {}
        _ => return -26,
    }

    // 4. endBatch(true) failure suppresses on_ok completely!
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

    // 5. Null on_ok rejected with InvalidArg.
    if unsafe {
        sb(
            raw.host_ctx,
            surface,
            core::ptr::null(),
            0,
            &mut fop,
            None,
            core::ptr::null_mut(),
            None,
            core::ptr::null_mut(),
        )
    } != NveModStatus::InvalidArg.as_i32()
    {
        return -28;
    }

    0
}
"#;

const SWIFT_BATCH_MAIN: &str = r#"
import Foundation
import NveHost

@_silgen_name("nve_test_run_swift_desktop_menu")
func nveTestRunSwiftDesktopMenu(_ ops: UnsafePointer<NveModDesktopMenuHostOps>) -> Int32

@_silgen_name("nve_test_run_swift_note_vault")
func nveTestRunSwiftNoteVault(_ ops: UnsafePointer<NveModNoteVaultHostOps>) -> Int32

func check(_ cond: Bool, _ msg: String) {
    if !cond {
        fputs("FAILED: \(msg)\n", stderr)
        exit(1)
    }
}

final class SwiftMenuHost: HybridDesktopMenuHost, @unchecked Sendable {
    private let lock = NSLock()
    private var ids: Set<UInt32> = []
    var log: [String] = []
    var failNextBegin = false

    func beginBatch(surface: NveSurfaceToken) throws {
        lock.lock()
        defer { lock.unlock() }
        log.append("begin")
        if failNextBegin {
            failNextBegin = false
            // P2-1: even if beginBatch throws BatchError with opIndex != nil, dispatcher strips to NO_OP_INDEX!
            throw BatchError.opFailed(opIndex: 3, status: ModStatus.permissionDenied.rawValue, detail: "begin-op")
        }
    }

    func endBatch(surface: NveSurfaceToken, committed: Bool) throws {
        lock.lock()
        defer { lock.unlock() }
        log.append(committed ? "commit" : "rollback")
    }

    func createSubmenu(surface: NveSurfaceToken, parentId: UInt32, submenuId: UInt32, title: String) throws {
        lock.lock()
        defer { lock.unlock() }
        if title == "TRIGGER_BEGIN_FAIL" {
            failNextBegin = true
            return
        }
        if !ids.insert(submenuId).inserted {
            throw DirectError.status(MenuError.duplicateId.rawValue)
        }
        log.append("sub:\(parentId)->\(submenuId):\(title)")
    }

    func addItem(surface: NveSurfaceToken, menuId: UInt32, itemId: UInt32, kind: MenuItemKind, label: String) throws {
        lock.lock()
        defer { lock.unlock() }
        if !ids.insert(itemId).inserted {
            throw DirectError.status(MenuError.duplicateId.rawValue)
        }
        log.append("item:\(menuId):\(itemId):\(kind.rawValue):\(label)")
    }

    func setItemChecked(surface: NveSurfaceToken, itemId: UInt32, checked: Bool) throws {
        lock.lock()
        defer { lock.unlock() }
        if !ids.contains(itemId) {
            throw DirectError.status(MenuError.notFound.rawValue)
        }
        log.append("chk:\(itemId):\(checked)")
    }

    func setRect(surface: NveSurfaceToken, menuId: UInt32, rect: MenuRect) throws {
        lock.lock()
        defer { lock.unlock() }
        log.append("rect:\(menuId):\(rect.flags)")
    }
}

final class SwiftVaultHost: HybridNoteVaultHost, @unchecked Sendable {
    private let lock = NSLock()
    private var notes: [String: String] = [:]
    private var failCommit = false
    var lifecycle: [String] = []

    func beginBatch(surface: NveSurfaceToken) throws {
        lock.lock()
        defer { lock.unlock() }
        failCommit = false
        lifecycle.append("begin")
    }

    func endBatch(surface: NveSurfaceToken, committed: Bool) throws {
        lock.lock()
        defer { lock.unlock() }
        lifecycle.append(committed ? "commit" : "rollback")
        if committed && failCommit {
            // P2-1: endBatch(true) throwing BatchError with opIndex != nil must strip to NO_OP_INDEX!
            throw BatchError.opFailed(opIndex: 2, status: ModStatus.errMessage.rawValue, detail: "commit failed")
        }
    }

    func putNote(surface: NveSurfaceToken, key: String, body: String) throws {
        lock.lock()
        defer { lock.unlock() }
        if key == "ERR" { throw DirectError.remote("rejected:\(body)") }
        if key == "COMMIT_FAIL" { failCommit = true }
        notes[key] = body
    }

    func getNote(surface: NveSurfaceToken, key: String) throws -> String? {
        lock.lock()
        defer { lock.unlock() }
        return notes[key]
    }

    func deleteNote(surface: NveSurfaceToken, key: String) throws -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return notes.removeValue(forKey: key) != nil
    }

    func echoRecord(surface: NveSurfaceToken, rec: BatchRecord) throws -> BatchRecord {
        rec
    }

    func flushSync(surface: NveSurfaceToken) throws {}

    func syncRemote(surface: NveSurfaceToken, requestId: UInt64, token: String, completion: @escaping @Sendable (Result<UInt32, DirectError>) -> Void) {
        completion(.success(UInt32(token.count)))
    }
}

// 1. Swift 6 -> Rust BatchKvDirectClient.submitBatch
let kv = try BatchKvDirectClient()
check(try kv.nonBatchPing() == 4242, "nonBatchPing")

var kvBatch = BatchKvBatch()
let emptyRep = try kv.submitBatch(kvBatch)
check(emptyRep.isEmpty, "empty batch reply")

let tPut: Void = kvBatch.put(key: "a", value: [0xDE, 0xAD])
_ = tPut
let tGet = kvBatch.get(key: "a")
let tMiss = kvBatch.get(key: "missing")
let tCnt = kvBatch.incCounter(delta: 7)
let tSum = kvBatch.sumVec(xs: [10, 20, 30], fixed: [1, 2, 3, 4])
let sampleRec = BatchRecord(label: "swift", tags: [5, 6], note: "ok", magic: [9, 8, 7, 6])
let tRec = kvBatch.echoRecord(rec: sampleRec)

let kvReplies = try kv.submitBatch(kvBatch)
check(try kvReplies.read(tGet) == [0xDE, 0xAD], "kv get")
check(try kvReplies.read(tMiss) == nil, "kv get nil")
check(try kvReplies.get(tCnt) == 7, "kv incCounter")
check(try kvReplies.read(tSum) == 70, "kv sumVec")
check(try kvReplies.read(tRec) == sampleRec, "kv echoRecord")

// Reset batch & verify stale token -> wrongBatch
kvBatch.resetBatch()
let tFresh = kvBatch.incCounter(delta: 3)
do {
    _ = try kvReplies.read(tFresh)
    check(false, "expected wrongBatch")
} catch let err {
    check(err.isWrongBatch, "wrongBatch flag")
}
let kvReplies2 = try kv.submitBatch(kvBatch)
check(try kvReplies2.read(tFresh) == 10, "reused batch counter")

// Mid-batch failure at exact opIndex 1
kvBatch.resetBatch()
kvBatch.put(key: "good", value: [1])
kvBatch.put(key: "FAIL_NOT_FOUND", value: [2])
_ = kvBatch.incCounter(delta: 100)
do {
    _ = try kv.submitBatch(kvBatch)
    check(false, "expected mid-batch failure")
} catch let err {
    check(err.statusCode == ModStatus.notFound.rawValue, "mid-batch status NotFound, got \(err)")
    check(err.opIndex == 1, "mid-batch opIndex 1, got \(String(describing: err.opIndex))")
}
// 2. Rust -> Swift 6 DesktopMenuHostRegistration + NoteVaultHostRegistration
let menuHost = SwiftMenuHost()
let menuReg = DesktopMenuHostRegistration(menuHost)
let menuRc = nveTestRunSwiftDesktopMenu(menuReg.opsPointer)
check(menuRc == 0, "nveTestRunSwiftDesktopMenu failed: \(menuRc)")
check(menuHost.log.contains("commit") && menuHost.log.contains("rollback"), "menu lifecycle: \(menuHost.log)")

let vaultHost = SwiftVaultHost()
let vaultReg = NoteVaultHostRegistration(vaultHost)
let vaultRc = nveTestRunSwiftNoteVault(vaultReg.opsPointer)
check(vaultRc == 0, "nveTestRunSwiftNoteVault failed: \(vaultRc)")
check(vaultHost.lifecycle.contains("rollback"), "vault rollback lifecycle")

// 3. Swift 6 static C-ABI wireToDirect batch dispatch
final class WireCapture: @unchecked Sendable {
    var called = false
    var status: Int32 = 9999
    var bytes: [UInt8] = []
}
let wireDone: @convention(c) (UnsafeMutableRawPointer?, UInt64, Int32, UnsafePointer<UInt8>?, Int) -> Void = { ctx, _, st, ptr, len in
    guard let ctx else { return }
    let cap = Unmanaged<WireCapture>.fromOpaque(ctx).takeUnretainedValue()
    cap.called = true
    cap.status = st
    cap.bytes = (len > 0 && ptr != nil) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
}

var wb = NoteVaultBatch()
wb.putNote(key: "wk", body: "wv")
let wtGet = wb.getNote(key: "wk")
let wCmds = try wb.batchBytes()
let wCap1 = WireCapture()
let wRc: Int32 = wCmds.withUnsafeBufferPointer { b in
    NoteVaultHostRegistration.wireToDirect(
        UnsafeRawPointer(vaultReg.opsPointer),
        NveSurfaceToken(surface_id: 1, reload_gen: 1),
        1,
        nveDirectMethodSubmitBatch,
        b.baseAddress,
        b.count,
        wireDone,
        Unmanaged.passUnretained(wCap1).toOpaque()
    )
}
check(wRc == 0 && wCap1.called && wCap1.status == 0 && wCap1.bytes.first == 0, "wireToDirect Ok tag (rc=\(wRc), st=\(wCap1.status))")
let wTbl = try BatchReplyTable.parse(Array(wCap1.bytes.dropFirst()), batchGen: wb.batchGen, expectedReplies: wb.expectedReplies)
check(try wTbl.read(wtGet) == "wv", "wireToDirect batch reply")

// wireToDirect error frame [1, failedOp, status, errStr]
wb.resetBatch()
wb.putNote(key: "ERR", body: "wirefail")
let wErrCmds = try wb.batchBytes()
let wCap2 = WireCapture()
let wRc2: Int32 = wErrCmds.withUnsafeBufferPointer { b in
    NoteVaultHostRegistration.wireToDirect(
        UnsafeRawPointer(vaultReg.opsPointer),
        NveSurfaceToken(surface_id: 1, reload_gen: 1),
        2,
        nveDirectMethodSubmitBatch,
        b.baseAddress,
        b.count,
        wireDone,
        Unmanaged.passUnretained(wCap2).toOpaque()
    )
}
check(wRc2 == 0 && wCap2.called && wCap2.status == 0 && wCap2.bytes.first == 1, "wireToDirect Err tag (rc=\(wRc2), st=\(wCap2.status))")
var er = WireReader(Array(wCap2.bytes.dropFirst()))
check(try er.readU32() == 0, "wireToDirect failedOp == 0")
check(try er.readI32() == ModStatus.errMessage.rawValue, "wireToDirect status")
check(try er.readStr() == "rejected:wirefail", "wireToDirect errStr")
try er.requireEnd()

// P1-4a: wireToDirect rejects Ok when hostile ops also invokes on_err (Delta 2.1)
var hostileOps = vaultReg.opsPointer.pointee
hostileOps.submit_batch = { _, _, _, _, outFailed, onOk, okCtx, onErr, errCtx in
    outFailed?.pointee = nveDirectBatchNoOpIndex
    let msg: [UInt8] = [0x41]
    msg.withUnsafeBufferPointer { b in onErr?(errCtx, b.baseAddress, b.count) }
    onOk?(okCtx, nil, 0)
    return ModStatus.ok.rawValue
}
let wCapHostileOk = WireCapture()
let wRcHostileOk: Int32 = withUnsafePointer(to: hostileOps) { opsPtr in
    wCmds.withUnsafeBufferPointer { b in
        NoteVaultHostRegistration.wireToDirect(
            UnsafeRawPointer(opsPtr),
            NveSurfaceToken(surface_id: 1, reload_gen: 1),
            3,
            nveDirectMethodSubmitBatch,
            b.baseAddress,
            b.count,
            wireDone,
            Unmanaged.passUnretained(wCapHostileOk).toOpaque()
        )
    }
}
check(wRcHostileOk == ModStatus.codec.rawValue && !wCapHostileOk.called, "P1-4a: Ok+on_err rejected as Codec (got \(wRcHostileOk))")

// P1-4b: wireToDirect rejects invalid UTF-8 on on_err with Codec (never swallows with Ok)
hostileOps.submit_batch = { _, _, _, _, outFailed, _, _, onErr, errCtx in
    outFailed?.pointee = 0
    let badUtf8: [UInt8] = [0xFF, 0xFE]
    badUtf8.withUnsafeBufferPointer { b in onErr?(errCtx, b.baseAddress, b.count) }
    return ModStatus.errMessage.rawValue
}
let wCapBadUtf8 = WireCapture()
let wRcBadUtf8: Int32 = withUnsafePointer(to: hostileOps) { opsPtr in
    wCmds.withUnsafeBufferPointer { b in
        NoteVaultHostRegistration.wireToDirect(
            UnsafeRawPointer(opsPtr),
            NveSurfaceToken(surface_id: 1, reload_gen: 1),
            4,
            nveDirectMethodSubmitBatch,
            b.baseAddress,
            b.count,
            wireDone,
            Unmanaged.passUnretained(wCapBadUtf8).toOpaque()
        )
    }
}
check(wRcBadUtf8 == ModStatus.codec.rawValue && !wCapBadUtf8.called, "P1-4b: invalid UTF-8 on_err rejected as Codec (got \(wRcBadUtf8))")

// 4. WireCodec lying Vec length (DoS reserve guard) -> immediate truncated without OOM
var dosW = WireWriter()
try dosW.putStr("dos")
dosW.putU32(50_000) // claims 50,000 u32s (200 KB) with 0 bytes left
var dosR = WireReader(dosW.bytes)
do {
    _ = try BatchRecord.decodeWire(from: &dosR)
    check(false, "expected truncated DoS error")
} catch let err {
    check(err == WireCodecError.truncated, "expected truncated, got \(err)")
}

menuReg.unregister()
vaultReg.unregister()
print("BATCH_SWIFT6_E2E_OK")
"#;

#[test]
fn swift6_batch_bidirectional_adversarial_and_wire_bridge() {
    if !common::require_tool("swiftc") {
        return;
    }
    let dir = temp_test_dir("e2e");
    let flags = ["-O", "-sanitize=address"];
    let host = build_host_swift(&dir, &flags);

    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    for target in [HybridTarget::Rust, HybridTarget::Cpp, HybridTarget::Swift] {
        generate_hybrid_target(&spec, target)
            .expect("generate batch_services")
            .write_to_dir(&dir)
            .expect("write batch_services");
    }

    let abi_h = dir.join("BatchServicesHybridAbi.generated.h");
    let swift_gen = dir.join("BatchServicesHybridSpec.generated.swift");
    typecheck_generated(&host, &abi_h, &swift_gen);

    let rustc = Rustc::locate();
    let gen_rs = dir.join("batch_services_hybrid.generated.rs");
    let rlib = rustc.build_lib(&dir, "batch_services", &gen_rs);
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, RUST_BATCH_SWIFT_PROVIDER_RS).unwrap();
    let staticlib = dir.join("libbatch_swift_provider.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib"],
        &[("batch_services", rlib.as_path())],
        &provider_rs,
        &staticlib,
    );

    let main_swift = dir.join("main.swift");
    std::fs::write(&main_swift, SWIFT_BATCH_MAIN).unwrap();
    let exe = dir.join("batch_swift6_e2e");
    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT)
        .args(flags)
        .arg("-import-objc-header")
        .arg(&abi_h);
    host.search_args(&mut cmd);
    cmd.arg(&main_swift)
        .arg(&swift_gen)
        .arg(&staticlib);
    host.lib_args(&mut cmd);
    cmd.arg("-o").arg(&exe);
    let out = cmd.output().expect("compile Swift 6 batch e2e");
    assert!(
        out.status.success(),
        "Swift 6 batch compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let run = Command::new(&exe).output().expect("run Swift 6 batch e2e");
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout).contains("BATCH_SWIFT6_E2E_OK"),
        "Swift 6 batch run failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn swift6_client_protocol_status_with_detail_is_not_op_failed() {
    if !common::require_tool("swiftc") {
        return;
    }
    const STR_ERR_SPEC: &str = r#"
#[nve_hybrid_spec(namespace = "str_err_batch")]
pub mod ffi {
    #[nve_hybrid_module(name = "StrErrBatch", binding = "direct", impl = "rust", interface_id = 0x7712)]
    #[batchable]
    pub trait StrErrBatch {
        fn ping(&mut self, msg: String) -> Result<(), String>;
    }
}
"#;
    let dir = temp_test_dir("p1_4c");
    let flags = ["-O"];
    let host = build_host_swift(&dir, &flags);
    let spec = parse_hybrid_rust_spec(STR_ERR_SPEC).expect("parse str_err_batch");
    for target in [HybridTarget::Cpp, HybridTarget::Swift] {
        generate_hybrid_target(&spec, target)
            .expect("gen")
            .write_to_dir(&dir)
            .expect("write");
    }
    let stub_c = dir.join("stub.c");
    std::fs::write(
        &stub_c,
        r#"
#include <stdint.h>
#include <stddef.h>
#include "StrErrBatchHybridAbi.generated.h"
static int g_dummy = 1;
uint32_t nve_mod_str_err_batch_abi_version(void) { return NVE_DIRECT_ABI_VERSION; }
uint64_t nve_mod_str_err_batch_schema_hash(void) { return NVE_MOD_STR_ERR_BATCH_SCHEMA_HASH; }
NveAppHandle nve_mod_str_err_batch_create(void) { return &g_dummy; }
void nve_mod_str_err_batch_destroy(NveAppHandle handle) { (void)handle; }
int32_t nve_mod_str_err_batch_ping(NveAppHandle h, const uint8_t* p, size_t l, NveBytesSink e, void* ec) {
    (void)h; (void)p; (void)l; (void)e; (void)ec; return 0;
}
int32_t nve_mod_str_err_batch_submit_batch(
    NveAppHandle h, const uint8_t* cmds, size_t len, uint32_t* out_failed_op,
    NveBytesSink on_err, void* err_ctx
) {
    (void)h; (void)cmds; (void)len;
    if (out_failed_op) *out_failed_op = 0u;
    const char* msg = "codec detail";
    if (on_err) on_err(err_ctx, (const uint8_t*)msg, 12u);
    return NVE_MOD_CODEC;
}
"#,
    )
    .unwrap();
    let stub_obj = dir.join("stub.o");
    let host_cxx_inc = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include");
    let cc = Command::new("cc")
        .args(["-c", "-O2", "-I"])
        .arg(&dir)
        .arg("-I")
        .arg(&host_cxx_inc)
        .arg(&stub_c)
        .arg("-o")
        .arg(&stub_obj)
        .output()
        .expect("cc stub");
    assert!(cc.status.success(), "cc failed: {}", String::from_utf8_lossy(&cc.stderr));

    let main_swift = dir.join("main.swift");
    std::fs::write(
        &main_swift,
        r#"
import Foundation
import NveHost

let client = try StrErrBatchDirectClient()
var b = StrErrBatchBatch()
b.ping(msg: "hi")
do {
    try client.submitBatch(b)
    fputs("FAIL: expected BatchError.protocolError\n", stderr)
    exit(1)
} catch let err {
    switch err {
    case .protocolError(let oi, let st, let detail):
        guard oi == 0 && st == ModStatus.codec.rawValue && detail == "codec detail" else {
            fputs("FAIL: wrong protocolError payload: \(err)\n", stderr)
            exit(1)
        }
    default:
        fputs("FAIL: protocol status with detail misclassified as \(err)\n", stderr)
        exit(1)
    }
}
print("SWIFT6_P1_4C_OK")
"#,
    )
    .unwrap();
    let exe = dir.join("p1_4c_bin");
    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT)
        .args(flags)
        .arg("-import-objc-header")
        .arg(dir.join("StrErrBatchHybridAbi.generated.h"));
    host.search_args(&mut cmd);
    cmd.arg(&main_swift)
        .arg(dir.join("StrErrBatchHybridSpec.generated.swift"))
        .arg(&stub_obj);
    host.lib_args(&mut cmd);
    cmd.arg("-o").arg(&exe);
    let build = cmd.output().expect("swiftc p1_4c");
    assert!(
        build.status.success(),
        "swiftc p1_4c failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run p1_4c");
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout).contains("SWIFT6_P1_4C_OK"),
        "p1_4c run failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
