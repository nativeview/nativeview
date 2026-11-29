//! Real bidirectional Rust + C11 + C++20 (`-std=c++20 -Werror -fsanitize=address,undefined` +
//! Qt macros) compile-and-run tests and §9.3 adversarial fuzz matrix for Direct-First Phase 5
//! (`#[batchable]` command-buffer codegen).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::rustc::Rustc;
use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("fixtures/batch_services.nve.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_hybrid_batch_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn find_cpp_compiler() -> Option<String> {
    for cc in ["clang++", "g++", "c++"] {
        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return Some(cc.to_owned());
        }
    }
    None
}

fn find_c_compiler() -> Option<String> {
    for cc in ["clang", "gcc", "cc"] {
        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return Some(cc.to_owned());
        }
    }
    None
}

const RUST_ADVERSARIAL_MAIN_RS: &str = r#"
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use batch_services::{
    BatchKvBatch, BatchKvHybrid, BatchRecord, DesktopMenuBackend, DesktopMenuBatch,
    DirectDesktopMenuClient, DirectNoteVaultClient, MenuError, MenuItemKind, MenuRect,
    NoteVaultAsyncBackend, NoteVaultBackend, NoteVaultBatch, NveModDesktopMenuHostOps,
    NveModNoteVaultHostOps, box_desktop_menu_host_ops, box_note_vault_host_ops,
    wire::{
        WireDesktopMenuClient, WireNoteVaultClient, dispatch_desktop_menu_wire,
        dispatch_note_vault_wire,
    },
    wire_to_direct_desktop_menu, wire_to_direct_note_vault,
};
use nve_abi::codec::{ByteTransport, ByteWriter, TransportDoneFn, TransportError};
use nve_abi::{
    BatchError, BatchReadError, BatchReplyTable, NveBytesSink, NveModStatus, SurfaceId,
    SurfaceToken, NVE_DIRECT_ABI_VERSION, NVE_DIRECT_BATCH_NO_OP_INDEX,
    NVE_DIRECT_METHOD_SUBMIT_BATCH,
};

#[derive(Default)]
struct MemMenu {
    ids: Mutex<HashSet<u32>>,
    ops: Mutex<Vec<String>>,
}

impl DesktopMenuBackend for MemMenu {
    fn create_submenu(&self, parent: u32, id: u32, title: &str) -> Result<(), MenuError> {
        if title == "PANIC_NOW" {
            panic!("menu panic");
        }
        let mut ids = self.ids.lock().unwrap();
        if !ids.insert(id) {
            return Err(MenuError::DuplicateId);
        }
        self.ops.lock().unwrap().push(format!("sub:{parent}->{id}:{title}"));
        Ok(())
    }
    fn add_item(&self, menu_id: u32, item_id: u32, kind: MenuItemKind, label: &str) -> Result<(), MenuError> {
        let mut ids = self.ids.lock().unwrap();
        if !ids.insert(item_id) {
            return Err(MenuError::DuplicateId);
        }
        self.ops.lock().unwrap().push(format!("item:{menu_id}:{item_id}:{kind:?}:{label}"));
        Ok(())
    }
    fn set_item_checked(&self, item_id: u32, checked: bool) -> Result<(), MenuError> {
        if !self.ids.lock().unwrap().contains(&item_id) {
            return Err(MenuError::NotFound);
        }
        self.ops.lock().unwrap().push(format!("chk:{item_id}:{checked}"));
        Ok(())
    }
    fn set_rect(&self, menu_id: u32, rect: MenuRect) -> Result<(), MenuError> {
        self.ops.lock().unwrap().push(format!("rect:{menu_id}:{:?}:{}", rect.bounds, rect.flags));
        Ok(())
    }
}

#[derive(Default)]
struct MemVault {
    map: Mutex<HashMap<String, String>>,
}

impl NoteVaultBackend for MemVault {
    fn put_note(&self, key: &str, body: &str) -> Result<(), String> {
        if key == "ERR" {
            return Err(format!("rejected:{body}"));
        }
        if key == "PANIC" {
            panic!("vault panic");
        }
        self.map.lock().unwrap().insert(key.to_owned(), body.to_owned());
        Ok(())
    }
    fn get_note(&self, key: &str) -> Result<Option<String>, String> {
        if key == "ERR" {
            return Err("get-failed".to_owned());
        }
        Ok(self.map.lock().unwrap().get(key).cloned())
    }
    fn delete_note(&self, key: &str) -> Result<bool, String> {
        Ok(self.map.lock().unwrap().remove(key).is_some())
    }
    fn echo_record(&self, rec: BatchRecord) -> Result<BatchRecord, String> {
        Ok(rec)
    }
    fn flush_sync(&self) -> Result<(), String> {
        Ok(())
    }
}

impl NoteVaultAsyncBackend for MemVault {
    fn sync_remote(
        &self,
        _token: &str,
        on_done: Box<dyn FnOnce(Result<u32, String>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(7));
        None
    }
}

#[derive(Default)]
struct KvImpl {
    map: HashMap<String, Vec<u8>>,
    counter: u64,
}
impl BatchKvHybrid for KvImpl {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NveModStatus> {
        if key.is_empty() {
            return Err(NveModStatus::InvalidArg);
        }
        self.map.insert(key.to_owned(), value.to_vec());
        Ok(())
    }
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        Ok(self.map.get(key).cloned())
    }
    fn inc_counter(&mut self, delta: u64) -> u64 {
        self.counter = self.counter.wrapping_add(delta);
        self.counter
    }
    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        xs.iter().map(|&v| v as u64).sum::<u64>() + fixed.iter().map(|&v| v as u64).sum::<u64>()
    }
    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NveModStatus> {
        Ok(rec)
    }
    fn non_batch_ping(&mut self) -> u32 { 42 }
}

struct BridgeTransport {
    menu_ops: *const NveModDesktopMenuHostOps,
    vault_ops: *const NveModNoteVaultHostOps,
    surface: SurfaceToken,
}
unsafe impl Send for BridgeTransport {}
unsafe impl Sync for BridgeTransport {}

impl ByteTransport for BridgeTransport {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        struct Cap<'a>(&'a mut dyn FnMut(&[u8]), bool);
        unsafe extern "C" fn done(
            ctx: *mut core::ffi::c_void,
            _req_id: u64,
            status: i32,
            ptr: *const u8,
            len: usize,
        ) {
            let cap = unsafe { &mut *ctx.cast::<Cap<'_>>() };
            if status == NveModStatus::Ok.as_i32() {
                let slice = unsafe { nve_abi::sink_bytes(ptr, len) }.unwrap_or(&[]);
                (cap.0)(slice);
                cap.1 = true;
            }
        }
        let mut cap = Cap(on_reply, false);
        let rc = if service_id == batch_services::NVE_MOD_DESKTOP_MENU_SERVICE_ID.0 {
            unsafe {
                wire_to_direct_desktop_menu(
                    self.menu_ops.cast(),
                    self.surface,
                    1u64,
                    method_id,
                    nve_abi::slab_ptr(req),
                    req.len(),
                    done,
                    (&mut cap as *mut Cap<'_>).cast(),
                )
            }
        } else {
            unsafe {
                wire_to_direct_note_vault(
                    self.vault_ops.cast(),
                    self.surface,
                    2u64,
                    method_id,
                    nve_abi::slab_ptr(req),
                    req.len(),
                    done,
                    (&mut cap as *mut Cap<'_>).cast(),
                )
            }
        };
        if rc == 0 && cap.1 {
            Ok(())
        } else {
            Err(TransportError::Status(rc))
        }
    }
    fn call_async(&self, _: u32, _: u32, _: &[u8], d: TransportDoneFn) {
        d(Err(TransportError::Unsupported));
    }
}

fn main() {
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);

    // 1. Void-only DesktopMenu with CustomEnum MenuError
    let menu = Arc::new(MemMenu::default());
    let owned_menu = box_desktop_menu_host_ops(menu.clone());
    let menu_client = DirectDesktopMenuClient::from_owned_ops(&owned_menu, surface).unwrap();

    menu_client
        .batch(|b| {
            b.create_submenu(0, 10, "File")
                .add_item(10, 11, MenuItemKind::Checkable, "Save")
                .set_item_checked(11, true)
                .set_rect(10, MenuRect { bounds: [1.0, 2.0, 3.0, 4.0], flags: 7 });
        })
        .expect("menu batch");
    assert_eq!(menu.ops.lock().unwrap().len(), 4);

    // CustomEnum error at op 1 -> lossless BatchError::Op { index: 1, error: DuplicateId }
    let dup_err = menu_client
        .batch(|b| {
            b.create_submenu(0, 20, "Edit")
                .create_submenu(0, 20, "Duplicate")
                .create_submenu(0, 21, "NeverRuns");
        })
        .expect_err("duplicate id must fail at op 1");
    assert_eq!(dup_err, BatchError::op(1, MenuError::DuplicateId));
    assert!(menu.ids.lock().unwrap().contains(&20));
    assert!(!menu.ids.lock().unwrap().contains(&21));

    // Mid-batch panic at op 1 -> Protocol { op_index: Some(1), status: InternalError }
    let panic_err = menu_client
        .batch(|b| {
            b.create_submenu(0, 30, "Ok")
                .create_submenu(0, 31, "PANIC_NOW")
                .create_submenu(0, 32, "AfterPanic");
        })
        .expect_err("panic at op 1");
    assert_eq!(panic_err, BatchError::protocol_at(1, NveModStatus::InternalError));
    assert!(!menu.ids.lock().unwrap().contains(&32));

    // Null submit_batch slot -> Protocol { op_index: None, status: Unsupported }
    let mut null_ops: NveModDesktopMenuHostOps = unsafe { *owned_menu.as_ptr() };
    null_ops.submit_batch = None;
    let null_client = unsafe { DirectDesktopMenuClient::from_static_ops(&null_ops, surface) }.unwrap();
    assert_eq!(
        null_client.batch(|b| { b.create_submenu(0, 99, "X"); }),
        Err(BatchError::protocol(NveModStatus::Unsupported))
    );

    // 2. Mixed value-returning NoteVault with String error + wire_to_direct bridge!
    let vault = Arc::new(MemVault::default());
    let owned_vault = box_note_vault_host_ops(vault.clone());
    let vault_client = DirectNoteVaultClient::from_owned_ops(&owned_vault, surface).unwrap();

    let rec = BatchRecord {
        label: "doc".to_owned(),
        tags: vec![1, 2, 3],
        note: Some("hello".to_owned()),
        magic: [9, 8, 7, 6],
    };
    let (got_a, got_rec, deleted) = vault_client
        .batch_with(
            |b| {
                b.put_note("a", "alpha");
                let t1 = b.get_note("a");
                let t2 = b.echo_record(rec.clone());
                let t3 = b.delete_note("a");
                (t1, t2, t3)
            },
            |tbl, (t1, t2, t3)| Ok((tbl.read(t1)?, tbl.read(t2)?, tbl.read(t3)?)),
        )
        .expect("vault batch_with");
    assert_eq!(got_a, Some("alpha".to_owned()));
    assert_eq!(got_rec, rec);
    assert!(deleted);

    // String error at op 1 -> BatchError::Op { index: 1, error: "rejected:bad" }
    let str_err = vault_client
        .batch_with(
            |b| {
                b.put_note("ok1", "yes");
                b.put_note("ERR", "bad");
                b.get_note("ok1")
            },
            |tbl, t| Ok(tbl.read(t)?),
        )
        .expect_err("string error at op 1");
    assert_eq!(str_err, BatchError::op(1, "rejected:bad".to_owned()));

    // WrongBatch on cross-batch and post-reset_batch token
    let mut b1 = NoteVaultBatch::new();
    let tok_before_reset = b1.get_note("ok1");
    let replies1 = vault_client.submit_batch(&b1).unwrap();
    assert_eq!(replies1.read(tok_before_reset), Ok(Some("yes".to_owned())));
    b1.reset_batch();
    let tok_after_reset = b1.get_note("ok1");
    let replies2 = vault_client.submit_batch(&b1).unwrap();
    assert_eq!(replies2.read(tok_before_reset), Err(BatchReadError::WrongBatch));
    assert_eq!(replies1.read(tok_after_reset), Err(BatchReadError::WrongBatch));

    // Wire + wire_to_direct bridge round-trip for BOTH void-only & reply-bearing!
    let bridge = BridgeTransport {
        menu_ops: owned_menu.as_ptr(),
        vault_ops: owned_vault.as_ptr(),
        surface,
    };
    let w_menu = WireDesktopMenuClient::new(&bridge);
    w_menu.batch(|b| { b.create_submenu(0, 400, "Bridged"); }).expect("wire menu batch");
    assert_eq!(
        w_menu.batch(|b| { b.create_submenu(0, 400, "Dup"); }),
        Err(BatchError::op(0, MenuError::DuplicateId))
    );

    let w_vault = WireNoteVaultClient::new(&bridge);
    let bridged_note = w_vault
        .batch_with(
            |b| { b.put_note("wk", "wv"); b.get_note("wk") },
            |tbl, t| Ok(tbl.read(t)?),
        )
        .expect("wire vault batch");
    assert_eq!(bridged_note, Some("wv".to_owned()));
    assert_eq!(
        w_vault.batch_with(|b| { b.put_note("ERR", "wire-boom"); b.get_note("wk") }, |_, _| Ok(())),
        Err(BatchError::op(0, "rejected:wire-boom".to_owned()))
    );

    // 3. Adversarial Hostile-Host Reply Tests (missing on_ok, duplicate on_ok, wrong count, corrupt trailer)
    {
        unsafe extern "C" fn hostile_missing_on_ok(
            _: *mut core::ffi::c_void, _: SurfaceToken, _: *const u8, _: usize,
            out_fop: *mut u32, _: Option<NveBytesSink>, _: *mut core::ffi::c_void,
            _: Option<NveBytesSink>, _: *mut core::ffi::c_void,
        ) -> i32 {
            if !out_fop.is_null() { unsafe { out_fop.write(NVE_DIRECT_BATCH_NO_OP_INDEX); } }
            0
        }
        unsafe extern "C" fn hostile_dup_on_ok(
            _: *mut core::ffi::c_void, _: SurfaceToken, _: *const u8, _: usize,
            out_fop: *mut u32, on_ok: Option<NveBytesSink>, ok_ctx: *mut core::ffi::c_void,
            _: Option<NveBytesSink>, _: *mut core::ffi::c_void,
        ) -> i32 {
            if !out_fop.is_null() { unsafe { out_fop.write(NVE_DIRECT_BATCH_NO_OP_INDEX); } }
            unsafe {
                nve_abi::invoke_bytes_sink(on_ok, ok_ctx, &[]);
                nve_abi::invoke_bytes_sink(on_ok, ok_ctx, &[]);
            }
            0
        }
        unsafe extern "C" fn hostile_on_ok_then_err(
            _: *mut core::ffi::c_void, _: SurfaceToken, _: *const u8, _: usize,
            out_fop: *mut u32, on_ok: Option<NveBytesSink>, ok_ctx: *mut core::ffi::c_void,
            _: Option<NveBytesSink>, _: *mut core::ffi::c_void,
        ) -> i32 {
            if !out_fop.is_null() { unsafe { out_fop.write(0); } }
            unsafe { nve_abi::invoke_bytes_sink(on_ok, ok_ctx, &[]); }
            NveModStatus::InvalidArg.as_i32()
        }
        for bad_fn in [hostile_missing_on_ok, hostile_dup_on_ok, hostile_on_ok_then_err] {
            let mut ops: NveModNoteVaultHostOps = unsafe { *owned_vault.as_ptr() };
            ops.submit_batch = Some(bad_fn);
            let hc = unsafe { DirectNoteVaultClient::from_static_ops(&ops, surface) }.unwrap();
            let err = hc.batch_with(|b| b.get_note("a"), |t, tok| Ok(t.read(tok)?)).unwrap_err();
            assert_eq!(err, BatchError::protocol(NveModStatus::Codec));
            // Also prove `DirectNoteVaultClient::execute_batch` never delivers premature `on_replies`.
            let mut hb = NoteVaultBatch::new();
            let _ = hb.get_note("a");
            let mut reply_calls = 0usize;
            let exec_err = hc
                .execute_batch(hb.batch_bytes().unwrap(), &mut |_| { reply_calls += 1; })
                .unwrap_err();
            assert_eq!(exec_err, BatchError::protocol(NveModStatus::Codec));
            assert_eq!(reply_calls, 0, "hostile host must never trigger premature on_replies");
        }
    }

    // 4. Exhaustive §9.3 Adversarial & Fuzz Decoder Matrix (DesktopMenu + NoteVault + BatchKv)
    let raw_submit_menu = unsafe { (*owned_menu.as_ptr()).submit_batch.unwrap() };
    let raw_submit_vault = unsafe { (*owned_vault.as_ptr()).submit_batch.unwrap() };
    let menu_ctx = unsafe { (*owned_menu.as_ptr()).host_ctx };
    let vault_ctx = unsafe { (*owned_vault.as_ptr()).host_ctx };

    // (a) Unaligned out_failed_op rejected without writing
    let unaligned = core::ptr::without_provenance_mut::<u32>(1);
    assert_eq!(
        unsafe { raw_submit_menu(menu_ctx, surface, core::ptr::null(), 0, unaligned) },
        NveModStatus::InvalidArg.as_i32()
    );
    // (b) Null on_ok on reply-bearing module rejected BEFORE ops execute
    let mut fop = 99u32;
    let mut vb = NoteVaultBatch::new();
    vb.put_note("must_not_run", "v");
    let vbytes = vb.batch_bytes().unwrap();
    assert_eq!(
        unsafe {
            raw_submit_vault(
                vault_ctx, surface, vbytes.as_ptr(), vbytes.len(), &mut fop,
                None, core::ptr::null_mut(), None, core::ptr::null_mut(),
            )
        },
        NveModStatus::InvalidArg.as_i32()
    );
    assert_eq!(fop, NVE_DIRECT_BATCH_NO_OP_INDEX);
    assert!(!vault.map.lock().unwrap().contains_key("must_not_run"));

    // (c) (NULL, 0) -> Ok; (NULL, 16) -> InvalidArg
    assert_eq!(
        unsafe { raw_submit_menu(menu_ctx, surface, core::ptr::null(), 0, &mut fop) },
        NveModStatus::Ok.as_i32()
    );
    assert_eq!(
        unsafe { raw_submit_menu(menu_ctx, surface, core::ptr::null(), 16, &mut fop) },
        NveModStatus::InvalidArg.as_i32()
    );

    // (d) Valid reference batch for truncation/mutation tests
    let mut mb = DesktopMenuBatch::new();
    mb.create_submenu(0, 500, "Alpha")
        .add_item(500, 501, MenuItemKind::Normal, "Open")
        .set_item_checked(501, true);
    let valid_menu_bytes = mb.batch_bytes().unwrap().to_vec();

    // Truncation at EVERY byte offset 1..valid_menu_bytes.len()
    for cut in 1..valid_menu_bytes.len() {
        let fresh = MemMenu::default();
        let err = fresh.execute_batch(&valid_menu_bytes[..cut]).unwrap_err();
        assert!(matches!(err, BatchError::Protocol { status: NveModStatus::Codec, .. }), "cut={cut}: {err:?}");
    }
    // Trailing bytes -> Codec with op_index == None
    let mut with_trail = valid_menu_bytes.clone();
    with_trail.push(0xAA);
    assert_eq!(
        MemMenu::default().execute_batch(&with_trail),
        Err(BatchError::protocol(NveModStatus::Codec))
    );
    // Bad version / flags / reserved -> Codec, 0 ops executed
    for (idx, val) in [(0usize, 0u8), (0, 2), (0, 255), (1, 1), (2, 1), (3, 1)] {
        let mut m = valid_menu_bytes.clone();
        m[idx] = val;
        let fresh = MemMenu::default();
        assert_eq!(fresh.execute_batch(&m), Err(BatchError::protocol(NveModStatus::Codec)));
        assert!(fresh.ops.lock().unwrap().is_empty());
    }
    // Flipped schema_hash bit in low & high 32-bit halves -> SchemaMismatch, 0 ops executed
    for bit_byte in [8usize, 12usize] {
        let mut m = valid_menu_bytes.clone();
        m[bit_byte] ^= 1;
        let fresh = MemMenu::default();
        assert_eq!(fresh.execute_batch(&m), Err(BatchError::protocol(NveModStatus::SchemaMismatch)));
        assert!(fresh.ops.lock().unwrap().is_empty());
    }
    // Lying op_count -> Codec, 0 ops executed
    for lying_cnt in [65_537u32, u32::MAX, 100u32] {
        let mut m = valid_menu_bytes[..20].to_vec();
        m[4..8].copy_from_slice(&lying_cnt.to_le_bytes());
        let fresh = MemMenu::default();
        assert_eq!(fresh.execute_batch(&m), Err(BatchError::protocol(NveModStatus::Codec)));
        assert!(fresh.ops.lock().unwrap().is_empty());
    }

    // Invalid opcode / bool / enum / UTF-8 / Vec len / String len at op 1
    let mut kv = KvImpl::default();
    let mut kb = BatchKvBatch::new();
    kb.put("k0", b"v0");
    let _t_sum = kb.sum_vec(vec![10, 20], [1, 2, 3, 4]);
    let _t_inc = kb.inc_counter(5);
    let mut kv_replies = Vec::new();
    kv.execute_batch(kb.batch_bytes().unwrap(), &mut |r| kv_replies.extend_from_slice(r)).unwrap();
    let ktbl = BatchReplyTable::parse(&kv_replies, kb.batch_gen(), kb.expected_replies()).unwrap();
    assert_eq!(ktbl.read(_t_sum), Ok(40));
    assert_eq!(ktbl.read(_t_inc), Ok(5));

    // Craft batch with valid op 0 + bad op 1 for each fault class
    let build_two_op = |op1_bytes: &[u8]| -> Vec<u8> {
        let mut w = ByteWriter::new();
        nve_abi::write_batch_header(&mut w, 2, batch_services::NVE_MOD_BATCH_KV_SCHEMA_HASH).unwrap();
        // op 0: inc_counter(1) -> opcode 3, u64(1)
        w.write_u16(3);
        w.write_u64(1);
        w.write_raw(op1_bytes);
        w.into_bytes()
    };
    // Invalid opcode 0, non-batchable opcode 6, 0xFFFF
    for bad_op in [0u16, 6u16, 0xFFFFu16] {
        let mut op1 = ByteWriter::new();
        op1.write_u16(bad_op);
        assert_eq!(
            kv.execute_batch(&build_two_op(op1.as_slice()), &mut |_| {}),
            Err(BatchError::protocol_at(1, NveModStatus::Codec))
        );
    }
    // Invalid UTF-8 at op 1 (put = opcode 1)
    for bad_utf8 in [&[0xC0u8, 0xAF][..], &[0xED, 0xA0, 0x80][..], &[0xE2, 0x82][..]] {
        let mut op1 = ByteWriter::new();
        op1.write_u16(1);
        op1.write_u32(bad_utf8.len() as u32);
        op1.write_raw(bad_utf8);
        op1.write_u32(0);
        assert_eq!(
            kv.execute_batch(&build_two_op(op1.as_slice()), &mut |_| {}),
            Err(BatchError::protocol_at(1, NveModStatus::Codec))
        );
    }
    // Oversized Vec len > 65_536 at op 1 (sum_vec = opcode 4)
    {
        let mut op1 = ByteWriter::new();
        op1.write_u16(4);
        op1.write_u32(65_537);
        assert_eq!(
            kv.execute_batch(&build_two_op(op1.as_slice()), &mut |_| {}),
            Err(BatchError::protocol_at(1, NveModStatus::Codec))
        );
    }
    // Oversized String len > 16 MiB at op 1 (put = opcode 1)
    {
        let mut op1 = ByteWriter::new();
        op1.write_u16(1);
        op1.write_u32(16 * 1024 * 1024 + 1);
        assert_eq!(
            kv.execute_batch(&build_two_op(op1.as_slice()), &mut |_| {}),
            Err(BatchError::protocol_at(1, NveModStatus::Codec))
        );
    }
    // Invalid bool byte (2, 255) on DesktopMenu::set_item_checked (opcode 3) at op 1
    for bad_bool in [2u8, 255u8] {
        let mut w = ByteWriter::new();
        nve_abi::write_batch_header(&mut w, 2, batch_services::NVE_MOD_DESKTOP_MENU_SCHEMA_HASH).unwrap();
        w.write_u16(1); w.write_u32(0); w.write_u32(1); w.write_str("ok").unwrap();
        w.write_u16(3); w.write_u32(1); w.write_u8(bad_bool);
        assert_eq!(
            MemMenu::default().execute_batch(w.as_slice()),
            Err(BatchError::protocol_at(1, NveModStatus::Codec))
        );
    }
    // Invalid enum discriminant (0, 99) on DesktopMenu::add_item (opcode 2) at op 1
    for bad_enum in [0u8, 99u8] {
        let mut w = ByteWriter::new();
        nve_abi::write_batch_header(&mut w, 2, batch_services::NVE_MOD_DESKTOP_MENU_SCHEMA_HASH).unwrap();
        w.write_u16(1); w.write_u32(0); w.write_u32(1); w.write_str("ok").unwrap();
        w.write_u16(2); w.write_u32(1); w.write_u32(2); w.write_u8(bad_enum); w.write_str("x").unwrap();
        assert_eq!(
            MemMenu::default().execute_batch(w.as_slice()),
            Err(BatchError::protocol_at(1, NveModStatus::Codec))
        );
    }

    // Deterministic PRNG fuzz (256 random + mutated buffers across DesktopMenu, NoteVault, BatchKv)
    let mut seed = 0x5EED_BA7C_1122_3344u64;
    let mut next_u8 = || -> u8 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..256usize {
        let len = (i * 7) % 96;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        let _ = dispatch_desktop_menu_wire(&*menu, NVE_DIRECT_METHOD_SUBMIT_BATCH, &buf, |_| {});
        let _ = dispatch_note_vault_wire(&*vault, NVE_DIRECT_METHOD_SUBMIT_BATCH, &buf, |_| {});
        let _ = kv.execute_batch(&buf, &mut |_| {});
    }

    let _ = NVE_DIRECT_ABI_VERSION;
    println!("RUST_BATCH_ADVERSARIAL_OK");
}
"#;

const RUST_CPP_BRIDGE_STATICLIB_RS: &str = r#"
use std::collections::HashMap;
use batch_services::{
    BatchKvHybrid, BatchRecord, DirectDesktopMenuClient, DirectNoteVaultClient,
    MenuError, MenuItemKind, MenuRect, NoteVaultBatch, NveModDesktopMenuHostOps,
    NveModNoteVaultHostOps,
};
use nve_abi::{BatchError, BatchReadError, NveModStatus, SurfaceId, SurfaceToken};

#[derive(Default)]
struct KvServer {
    map: HashMap<String, Vec<u8>>,
    counter: u64,
}

impl BatchKvHybrid for KvServer {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NveModStatus> {
        if key == "PANIC" {
            panic!("rust kv panic");
        }
        if key.is_empty() {
            return Err(NveModStatus::InvalidArg);
        }
        self.map.insert(key.to_owned(), value.to_vec());
        Ok(())
    }
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        Ok(self.map.get(key).cloned())
    }
    fn inc_counter(&mut self, delta: u64) -> u64 {
        self.counter = self.counter.wrapping_add(delta);
        self.counter
    }
    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        xs.iter().map(|&v| v as u64).sum::<u64>() + fixed.iter().map(|&v| v as u64).sum::<u64>()
    }
    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NveModStatus> {
        Ok(rec)
    }
    fn non_batch_ping(&mut self) -> u32 { 77 }
}

batch_services::export_batch_kv_direct!(KvServer);

/// Called from C++20 test harness to drive Rust Direct*Client against C++20 HostRegistrations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_drive_cpp_hosts(
    menu_ops: *const NveModDesktopMenuHostOps,
    vault_ops: *const NveModNoteVaultHostOps,
) -> i32 {
    let surface = SurfaceToken::new(SurfaceId::new(2, 1), 9);
    let menu = unsafe { DirectDesktopMenuClient::from_static_ops(menu_ops, surface) }
        .expect("valid cpp menu ops");
    let vault = unsafe { DirectNoteVaultClient::from_static_ops(vault_ops, surface) }
        .expect("valid cpp vault ops");

    // 1. Happy path void-only DesktopMenu batch into C++ host
    menu.batch(|b| {
        b.create_submenu(0, 1, "CppFile")
            .add_item(1, 2, MenuItemKind::Checkable, "CppSave")
            .set_item_checked(2, true)
            .set_rect(1, MenuRect { bounds: [10.0, 20.0, 30.0, 40.0], flags: 3 });
    })
    .expect("cpp menu batch");

    // 2. CustomEnum error thrown by C++ host at op 1 -> exact BatchError::Op { index: 1, DuplicateId }
    let e = menu
        .batch(|b| {
            b.create_submenu(0, 50, "OkSub")
                .create_submenu(0, 50, "DupSub")
                .create_submenu(0, 51, "Skipped");
        })
        .expect_err("cpp duplicate id");
    assert_eq!(e, BatchError::op(1, MenuError::DuplicateId));

    // 3. C++ host mixed NoteVault batch_with + String error + WrongBatch
    let rec = BatchRecord {
        label: "cpp".to_owned(),
        tags: vec![7, 8],
        note: Some("from-rust".to_owned()),
        magic: [1, 2, 3, 4],
    };
    let (v1, r1, d1) = vault
        .batch_with(
            |b| {
                b.put_note("k1", "val1");
                let t1 = b.get_note("k1");
                let t2 = b.echo_record(rec.clone());
                let t3 = b.delete_note("k1");
                (t1, t2, t3)
            },
            |tbl, (t1, t2, t3)| Ok((tbl.read(t1)?, tbl.read(t2)?, tbl.read(t3)?)),
        )
        .expect("cpp vault batch_with");
    assert_eq!(v1, Some("val1".to_owned()));
    assert_eq!(r1, rec);
    assert!(d1);

    let se = vault
        .batch_with(
            |b| {
                b.put_note("before", "x");
                b.put_note("THROW_STR", "cpp-boom");
                b.get_note("before")
            },
            |tbl, t| Ok(tbl.read(t)?),
        )
        .expect_err("cpp string err");
    assert_eq!(se, BatchError::op(1, "cpp-boom".to_owned()));

    let mut b = NoteVaultBatch::new();
    let tok = b.get_note("before");
    b.reset_batch();
    let owned = vault.submit_batch(&b).unwrap();
    assert_eq!(owned.read(tok), Err(BatchReadError::WrongBatch));

    0
}
"#;

const CPP20_BATCH_MAIN_CPP: &str = r#"
#include <cassert>
#include <cstdint>
#include <cstring>
#include <stdexcept>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include "BatchServicesHybridSpec.generated.hpp"

extern "C" int32_t rust_drive_cpp_hosts(
    const NveModDesktopMenuHostOps* menu_ops,
    const NveModNoteVaultHostOps* vault_ops);

using namespace nve::hybrid;

class TestMenuHost final : public HybridDesktopMenuHost {
 public:
  std::unordered_set<uint32_t> ids;
  std::vector<std::string> lifecycle;
  bool fail_begin = false;
  bool fail_commit = false;
  bool throw_in_abort = false;

  void beginBatch(NveSurfaceToken) override {
    lifecycle.push_back("begin");
    if (fail_begin) throw DirectError(NVE_MOD_IO_ERROR, "begin-failed");
  }
  void endBatch(NveSurfaceToken, bool committed) override {
    lifecycle.push_back(committed ? "commit" : "abort");
    if (committed && fail_commit) throw DirectError(NVE_MOD_IO_ERROR, "commit-failed");
    if (!committed && throw_in_abort) throw std::runtime_error("abort-throw-must-be-swallowed");
  }
  void createSubmenu(NveSurfaceToken, uint32_t, uint32_t id, std::string_view) override {
    if (!ids.insert(id).second) throw DirectError(NVE_HYBRID_MENU_ERROR_DUPLICATE_ID, "dup");
  }
  void addItem(NveSurfaceToken, uint32_t, uint32_t id, MenuItemKind, std::string_view) override {
    if (!ids.insert(id).second) throw DirectError(NVE_HYBRID_MENU_ERROR_DUPLICATE_ID, "dup");
  }
  void setItemChecked(NveSurfaceToken, uint32_t id, bool) override {
    if (!ids.contains(id)) throw DirectError(NVE_HYBRID_MENU_ERROR_NOT_FOUND, "missing");
  }
  void setRect(NveSurfaceToken, uint32_t, const MenuRect&) override {}
};

class TestVaultHost final : public HybridNoteVaultHost {
 public:
  std::unordered_map<std::string, std::string> map;
  std::vector<std::string> events;
  bool fail_commit = false;

  void beginBatch(NveSurfaceToken) override { events.push_back("begin"); }
  void endBatch(NveSurfaceToken, bool committed) override {
    events.push_back(committed ? "commit" : "abort");
    if (committed && fail_commit) throw DirectError(NVE_MOD_IO_ERROR, "vault-commit-fail");
  }
  void putNote(NveSurfaceToken, std::string_view key, std::string_view body) override {
    if (key == "THROW_STR") throw DirectError(NVE_MOD_ERR_MESSAGE, std::string(body));
    map[std::string(key)] = std::string(body);
  }
  std::optional<std::string> getNote(NveSurfaceToken, std::string_view key) override {
    auto it = map.find(std::string(key));
    if (it == map.end()) return std::nullopt;
    return it->second;
  }
  bool deleteNote(NveSurfaceToken, std::string_view key) override {
    return map.erase(std::string(key)) > 0u;
  }
  BatchRecord echoRecord(NveSurfaceToken, const BatchRecord& rec) override { return rec; }
  void flushSync(NveSurfaceToken) override {}
  void syncRemote(NveSurfaceToken, uint64_t, std::string_view, std::function<void(int32_t, uint32_t)> on_done) override {
    on_done(NVE_MOD_OK, 1u);
  }
};

struct OnOkOrderTracker {
  std::vector<std::string>* events;
  int calls = 0;
  static void cb(void* ctx, const uint8_t*, size_t) noexcept {
    auto* self = static_cast<OnOkOrderTracker*>(ctx);
    ++self->calls;
    if (self->events) self->events->push_back("on_ok");
  }
};

int main() {
  // 1. C++20 -> Rust (BatchKvDirectClient::submitBatch)
  BatchKvDirectClient kv;
  BatchKvBatch kb;
  const std::vector<uint8_t> val_a = {'v', 'a', 'l', 'A'};
  kb.put("alpha", val_a);
  auto t_get = kb.get("alpha");
  auto t_inc = kb.incCounter(10u);
  auto t_sum = kb.sumVec(std::vector<uint32_t>{1u, 2u, 3u}, std::array<uint16_t, 4>{4u, 5u, 6u, 7u});
  BatchRecord rec{"cpp-rec", {10u, 20u}, std::string("note"), {1u, 2u, 3u, 4u}};
  auto t_rec = kb.echoRecord(rec);
  const auto replies = kv.submitBatch(kb);
  assert(replies.read(t_get) == std::optional<std::vector<uint8_t>>(val_a));
  assert(replies.read(t_inc) == 10u);
  assert(replies.read(t_sum) == 28u);
  const auto got_rec = replies.read(t_rec);
  assert(got_rec.label == "cpp-rec" && got_rec.tags.size() == 2u && got_rec.note == "note");

  // Post-reset WrongBatch
  kb.resetBatch();
  const auto empty_r = kv.submitBatch(kb);
  bool caught_wrong = false;
  try { (void)empty_r.read(t_get); } catch (const BatchError& e) { caught_wrong = e.is_wrong_batch(); }
  assert(caught_wrong);

  // Fail-fast InvalidArg at op 1 + Rust panic at op 1
  kb.resetBatch();
  (void)kb.incCounter(1u);
  kb.put("", val_a);
  bool caught_op1 = false;
  try { (void)kv.submitBatch(kb); } catch (const BatchError& e) {
    caught_op1 = (e.code() == NVE_MOD_INVALID_ARG && e.op_index() == std::optional<uint32_t>(1u));
  }
  assert(caught_op1);

  kb.resetBatch();
  (void)kb.incCounter(1u);
  kb.put("PANIC", val_a);
  bool caught_panic = false;
  try { (void)kv.submitBatch(kb); } catch (const BatchError& e) {
    caught_panic = (e.code() == NVE_MOD_INTERNAL_ERROR && e.op_index() == std::optional<uint32_t>(1u));
  }
  assert(caught_panic);

  // 2. Rust -> C++20 bidirectional E2E
  TestMenuHost menu_host;
  DesktopMenuHostRegistration menu_reg(menu_host);
  TestVaultHost vault_host;
  NoteVaultHostRegistration vault_reg(vault_host);
  assert(rust_drive_cpp_hosts(menu_reg.ops(), vault_reg.ops()) == 0);

  // 3. Patch D.2 strict 4-step lifecycle verification on C++ host thunk
  NveSurfaceToken surf{1u, 1u};
  // (a) Bad header -> beginBatch NOT called!
  menu_host.lifecycle.clear();
  uint32_t fop = 77u;
  uint8_t bad_hdr[4] = {1, 0, 0, 0};
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, bad_hdr, 4u, &fop) == NVE_MOD_CODEC);
  assert(fop == NVE_DIRECT_BATCH_NO_OP_INDEX && menu_host.lifecycle.empty());

  // (b) Unaligned out_failed_op rejected without writing
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, nullptr, 0u, reinterpret_cast<uint32_t*>(1)) == NVE_MOD_INVALID_ARG);

  // (c) beginBatch throws -> endBatch NOT called
  DesktopMenuBatch mb;
  mb.setRect(1u, MenuRect{{0.f, 0.f, 1.f, 1.f}, 0u});
  menu_host.fail_begin = true;
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, mb.batchBytes().data(), mb.batchBytes().size(), &fop) == NVE_MOD_IO_ERROR);
  assert(fop == NVE_DIRECT_BATCH_NO_OP_INDEX);
  assert(menu_host.lifecycle.size() == 1u && menu_host.lifecycle[0] == "begin");
  menu_host.fail_begin = false;

  // (d) Original error wins even if endBatch(false) throws!
  menu_host.lifecycle.clear();
  menu_host.throw_in_abort = true;
  DesktopMenuBatch mb_err;
  mb_err.setItemChecked(999999u, true);
  assert(menu_reg.ops()->submit_batch(menu_reg.ops()->host_ctx, surf, mb_err.batchBytes().data(), mb_err.batchBytes().size(), &fop) == NVE_HYBRID_MENU_ERROR_NOT_FOUND);
  assert(fop == 0u && menu_host.lifecycle.size() == 2u && menu_host.lifecycle[1] == "abort");
  menu_host.throw_in_abort = false;

  // (e) endBatch(true) runs STRICTLY BEFORE on_ok; if endBatch(true) throws, on_ok is NEVER called!
  NoteVaultBatch vb;
  (void)vb.getNote("k1");
  vault_host.events.clear();
  OnOkOrderTracker tracker{&vault_host.events, 0};
  assert(vault_reg.ops()->submit_batch(
      vault_reg.ops()->host_ctx, surf, vb.batchBytes().data(), vb.batchBytes().size(),
      &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr) == NVE_MOD_OK);
  assert(tracker.calls == 1 && vault_host.events.size() == 3u);
  assert(vault_host.events[0] == "begin" && vault_host.events[1] == "commit" && vault_host.events[2] == "on_ok");

  vault_host.events.clear();
  vault_host.fail_commit = true;
  tracker.calls = 0;
  assert(vault_reg.ops()->submit_batch(
      vault_reg.ops()->host_ctx, surf, vb.batchBytes().data(), vb.batchBytes().size(),
      &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr) == NVE_MOD_IO_ERROR);
  assert(fop == NVE_DIRECT_BATCH_NO_OP_INDEX && tracker.calls == 0);
  vault_host.fail_commit = false;

  // (f) Truncation at every byte offset + Vec OOM DoS probe under ASan/UBSan
  NoteVaultBatch vb_rec;
  (void)vb_rec.echoRecord(rec);
  const auto valid_v = vb_rec.batchBytes();
  for (size_t cut = 1u; cut < valid_v.size(); ++cut) {
    tracker.calls = 0;
    const int32_t rc = vault_reg.ops()->submit_batch(
        vault_reg.ops()->host_ctx, surf, valid_v.data(), cut,
        &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr);
    assert(rc == NVE_MOD_CODEC && tracker.calls == 0);
  }
  // Lying Vec len = 65536 inside truncated BatchRecord (op 0) -> Codec, 0 OOM!
  WireWriter dos;
  nve::host::write_batch_header(dos, 1u, NVE_MOD_NOTE_VAULT_SCHEMA_HASH);
  dos.put_u16(4u);       // echo_record
  dos.put_str("dos");
  dos.put_u32(65536u);   // lying tags Vec length with 0 remaining bytes!
  tracker.calls = 0;
  assert(vault_reg.ops()->submit_batch(
      vault_reg.ops()->host_ctx, surf, dos.bytes().data(), dos.bytes().size(),
      &fop, &OnOkOrderTracker::cb, &tracker, nullptr, nullptr) == NVE_MOD_CODEC);
  assert(fop == 0u && tracker.calls == 0);

  // (g) C++20 wire_to_direct_note_vault with NVE_DIRECT_METHOD_SUBMIT_BATCH
  struct WireCap { std::vector<uint8_t> bytes; int32_t st = -999; uint64_t req_id = 0u; };
  WireCap wcap;
  auto wdone = [](void* ctx, uint64_t req_id, int32_t st, const uint8_t* p, size_t n) noexcept {
    auto* c = static_cast<WireCap*>(ctx);
    c->req_id = req_id;
    c->st = st;
    if (n > 0u && p != nullptr) c->bytes.assign(p, p + n);
  };
  const uint64_t kBatchWireReqId = 0xBADC0FFE12345678ULL;
  assert(NoteVaultHostRegistration::wire_to_direct_note_vault(
      vault_reg.ops(), surf, kBatchWireReqId, NVE_DIRECT_METHOD_SUBMIT_BATCH,
      vb.batchBytes().data(), vb.batchBytes().size(), wdone, &wcap) == NVE_MOD_OK);
  assert(wcap.st == NVE_MOD_OK && wcap.req_id == kBatchWireReqId && !wcap.bytes.empty() && wcap.bytes[0] == 0u);

  // Hostile C host calling on_err while returning NVE_MOD_OK must fail wire_to_direct with NVE_MOD_CODEC
  {
    NveModNoteVaultHostOps hostile_ops = *vault_reg.ops();
    hostile_ops.submit_batch = +[](void*, NveSurfaceToken, const uint8_t*, size_t, uint32_t* fop,
                                   NveBytesSink on_ok, void* ok_ctx, NveBytesSink on_err, void* err_ctx) noexcept -> int32_t {
      if (fop) *fop = NVE_DIRECT_BATCH_NO_OP_INDEX;
      nve::host::invoke_bytes_sink(on_ok, ok_ctx, {});
      nve::host::invoke_str_sink(on_err, err_ctx, "bogus-err-on-ok");
      return NVE_MOD_OK;
    };
    WireCap hostile_cap;
    assert(NoteVaultHostRegistration::wire_to_direct_note_vault(
        &hostile_ops, surf, kBatchWireReqId, NVE_DIRECT_METHOD_SUBMIT_BATCH,
        vb.batchBytes().data(), vb.batchBytes().size(), wdone, &hostile_cap) == NVE_MOD_CODEC);
    assert(hostile_cap.st == -999);
  }

  return 0;
}
"#;

#[test]
fn rust_batch_bidirectional_wire_and_adversarial_fuzz() {
    let dir = temp_test_dir("rust");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate rust");
    out.write_to_dir(&dir).expect("write rust");

    let rustc = Rustc::locate();
    let gen_rs = dir.join(&out.files[0].relative_path);
    let rlib = dir.join("libbatch_services.rlib");
    rustc.build(
        &dir,
        &["--crate-type=lib", "--crate-name=batch_services", "-C", "opt-level=2"],
        &[],
        &gen_rs,
        &rlib,
    );

    let main_rs = dir.join("batch_adv_main.rs");
    std::fs::write(&main_rs, RUST_ADVERSARIAL_MAIN_RS).unwrap();
    let exe = dir.join("batch_adv_bin");
    rustc.build(
        &dir,
        &["--crate-type=bin", "-C", "opt-level=2"],
        &[("batch_services", rlib.as_path())],
        &main_rs,
        &exe,
    );

    let run = Command::new(&exe).output().expect("run rust batch adversarial test");
    assert!(
        run.status.success()
            && String::from_utf8_lossy(&run.stdout).contains("RUST_BATCH_ADVERSARIAL_OK"),
        "rust batch adversarial test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cpp20_asan_ubsan_batch_bidirectional_lifecycle_and_fuzz() {
    let Some(cxx) = find_cpp_compiler() else {
        return;
    };
    let Some(cc) = find_c_compiler() else {
        return;
    };
    let dir = temp_test_dir("cpp");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("gen rust");
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).expect("gen cpp");
    rust_out.write_to_dir(&dir).expect("write rust");
    cpp_out.write_to_dir(&dir).expect("write cpp");

    let root = workspace_root();
    let host_cxx_inc = root.join("packages/core/host-cxx/include");

    // 1. Strict C11 + Qt keyword macro compile check on BatchServicesHybridAbi.generated.h
    let c11_src = dir.join("c11_check.c");
    std::fs::write(
        &c11_src,
        "#include \"BatchServicesHybridAbi.generated.h\"\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let c11_obj = dir.join("c11_check.o");
    let c11_out = Command::new(&cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Demit=",
            "-Dslots=",
            "-Dsignals=",
            "-Dforeach=",
            "-c",
        ])
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(&c11_src)
        .arg("-o")
        .arg(&c11_obj)
        .output()
        .expect("run c11 compile");
    assert!(
        c11_out.status.success(),
        "C11 header compile failed:\n{}",
        String::from_utf8_lossy(&c11_out.stderr)
    );

    // 2. Compile Rust rlib + staticlib exporting BatchKv + rust_drive_cpp_hosts
    let rustc = Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let rlib = dir.join("libbatch_services.rlib");
    rustc.build(
        &dir,
        &["--crate-type=lib", "--crate-name=batch_services", "-C", "opt-level=2"],
        &[],
        &gen_rs,
        &rlib,
    );
    let bridge_rs = dir.join("bridge_staticlib.rs");
    std::fs::write(&bridge_rs, RUST_CPP_BRIDGE_STATICLIB_RS).unwrap();
    let staticlib = dir.join("libbatch_bridge.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib", "--crate-name=batch_bridge", "-C", "opt-level=2"],
        &[("batch_services", rlib.as_path())],
        &bridge_rs,
        &staticlib,
    );

    // 3. Compile & link C++20 test harness with ASan + UBSan + Qt macros
    let main_cpp = dir.join("main.cpp");
    std::fs::write(&main_cpp, CPP20_BATCH_MAIN_CPP).unwrap();
    let exe = dir.join("cpp_batch_test");
    let mut cmd = Command::new(&cxx);
    cmd.args([
        "-std=c++20",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-fsanitize=address,undefined",
        "-fno-omit-frame-pointer",
        "-Demit=",
        "-Dslots=",
        "-Dsignals=",
        "-Dforeach=",
    ])
    .arg(format!("-I{}", dir.display()))
    .arg(format!("-I{}", host_cxx_inc.display()))
    .arg(&main_cpp)
    .arg(&staticlib)
    .arg("-o")
    .arg(&exe);
    #[cfg(target_os = "linux")]
    cmd.args(["-lpthread", "-ldl", "-lm"]);
    let cpp_build = cmd.output().expect("compile C++20 batch test");
    assert!(
        cpp_build.status.success(),
        "C++20 batch test compile failed:\n{}",
        String::from_utf8_lossy(&cpp_build.stderr)
    );

    let run = Command::new(&exe).output().expect("run C++20 ASan/UBSan batch test");
    assert!(
        run.status.success(),
        "C++20 ASan/UBSan batch test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
