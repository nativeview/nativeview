
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use batch_services::{
    BatchKvBatch, BatchKvHybrid, BatchRecord, DesktopMenuBackend, DesktopMenuBatch,
    DirectDesktopMenuClient, DirectNoteVaultClient, MenuError, MenuItemKind, MenuRect,
    NoteVaultAsyncBackend, NoteVaultBackend, NoteVaultBatch, NvModDesktopMenuHostOps,
    NvModNoteVaultHostOps, box_desktop_menu_host_ops, box_note_vault_host_ops,
    wire::{
        WireDesktopMenuClient, WireNoteVaultClient, dispatch_desktop_menu_wire,
        dispatch_note_vault_wire,
    },
    wire_to_direct_desktop_menu, wire_to_direct_note_vault,
};
use nativeview_abi::codec::{ByteTransport, ByteWriter, TransportDoneFn, TransportError};
use nativeview_abi::{
    BatchError, BatchReadError, BatchReplyTable, NvBytesSink, NvModStatus, SurfaceId,
    SurfaceToken, NV_DIRECT_ABI_VERSION, NV_DIRECT_BATCH_NO_OP_INDEX,
    NV_DIRECT_METHOD_SUBMIT_BATCH,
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
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        self.map.insert(key.to_owned(), value.to_vec());
        Ok(())
    }
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        Ok(self.map.get(key).cloned())
    }
    fn inc_counter(&mut self, delta: u64) -> u64 {
        self.counter = self.counter.wrapping_add(delta);
        self.counter
    }
    fn sum_vec(&mut self, xs: Vec<u32>, fixed: [u16; 4]) -> u64 {
        xs.iter().map(|&v| v as u64).sum::<u64>() + fixed.iter().map(|&v| v as u64).sum::<u64>()
    }
    fn echo_record(&mut self, rec: BatchRecord) -> Result<BatchRecord, NvModStatus> {
        Ok(rec)
    }
    fn non_batch_ping(&mut self) -> u32 { 42 }
}

struct BridgeTransport {
    menu_ops: *const NvModDesktopMenuHostOps,
    vault_ops: *const NvModNoteVaultHostOps,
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
            if status == NvModStatus::Ok.as_i32() {
                let slice = unsafe { nativeview_abi::sink_bytes(ptr, len) }.unwrap_or(&[]);
                (cap.0)(slice);
                cap.1 = true;
            }
        }
        let mut cap = Cap(on_reply, false);
        let rc = if service_id == batch_services::NV_MOD_DESKTOP_MENU_SERVICE_ID.0 {
            unsafe {
                wire_to_direct_desktop_menu(
                    self.menu_ops.cast(),
                    self.surface,
                    1u64,
                    method_id,
                    nativeview_abi::slab_ptr(req),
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
                    nativeview_abi::slab_ptr(req),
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
    assert_eq!(panic_err, BatchError::protocol_at(1, NvModStatus::InternalError));
    assert!(!menu.ids.lock().unwrap().contains(&32));

    // Null submit_batch slot -> Protocol { op_index: None, status: Unsupported }
    let mut null_ops: NvModDesktopMenuHostOps = unsafe { *owned_menu.as_ptr() };
    null_ops.submit_batch = None;
    let null_client = unsafe { DirectDesktopMenuClient::from_static_ops(&null_ops, surface) }.unwrap();
    assert_eq!(
        null_client.batch(|b| { b.create_submenu(0, 99, "X"); }),
        Err(BatchError::protocol(NvModStatus::Unsupported))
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
            out_fop: *mut u32, _: Option<NvBytesSink>, _: *mut core::ffi::c_void,
            _: Option<NvBytesSink>, _: *mut core::ffi::c_void,
        ) -> i32 {
            if !out_fop.is_null() { unsafe { out_fop.write(NV_DIRECT_BATCH_NO_OP_INDEX); } }
            0
        }
        unsafe extern "C" fn hostile_dup_on_ok(
            _: *mut core::ffi::c_void, _: SurfaceToken, _: *const u8, _: usize,
            out_fop: *mut u32, on_ok: Option<NvBytesSink>, ok_ctx: *mut core::ffi::c_void,
            _: Option<NvBytesSink>, _: *mut core::ffi::c_void,
        ) -> i32 {
            if !out_fop.is_null() { unsafe { out_fop.write(NV_DIRECT_BATCH_NO_OP_INDEX); } }
            unsafe {
                nativeview_abi::invoke_bytes_sink(on_ok, ok_ctx, &[]);
                nativeview_abi::invoke_bytes_sink(on_ok, ok_ctx, &[]);
            }
            0
        }
        unsafe extern "C" fn hostile_on_ok_then_err(
            _: *mut core::ffi::c_void, _: SurfaceToken, _: *const u8, _: usize,
            out_fop: *mut u32, on_ok: Option<NvBytesSink>, ok_ctx: *mut core::ffi::c_void,
            _: Option<NvBytesSink>, _: *mut core::ffi::c_void,
        ) -> i32 {
            if !out_fop.is_null() { unsafe { out_fop.write(0); } }
            unsafe { nativeview_abi::invoke_bytes_sink(on_ok, ok_ctx, &[]); }
            NvModStatus::InvalidArg.as_i32()
        }
        for bad_fn in [hostile_missing_on_ok, hostile_dup_on_ok, hostile_on_ok_then_err] {
            let mut ops: NvModNoteVaultHostOps = unsafe { *owned_vault.as_ptr() };
            ops.submit_batch = Some(bad_fn);
            let hc = unsafe { DirectNoteVaultClient::from_static_ops(&ops, surface) }.unwrap();
            let err = hc.batch_with(|b| b.get_note("a"), |t, tok| Ok(t.read(tok)?)).unwrap_err();
            assert_eq!(err, BatchError::protocol(NvModStatus::Codec));
            // Also prove `DirectNoteVaultClient::execute_batch` never delivers premature `on_replies`.
            let mut hb = NoteVaultBatch::new();
            let _ = hb.get_note("a");
            let mut reply_calls = 0usize;
            let exec_err = hc
                .execute_batch(hb.batch_bytes().unwrap(), &mut |_| { reply_calls += 1; })
                .unwrap_err();
            assert_eq!(exec_err, BatchError::protocol(NvModStatus::Codec));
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
        NvModStatus::InvalidArg.as_i32()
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
        NvModStatus::InvalidArg.as_i32()
    );
    assert_eq!(fop, NV_DIRECT_BATCH_NO_OP_INDEX);
    assert!(!vault.map.lock().unwrap().contains_key("must_not_run"));

    // (c) (NULL, 0) -> Ok; (NULL, 16) -> InvalidArg
    assert_eq!(
        unsafe { raw_submit_menu(menu_ctx, surface, core::ptr::null(), 0, &mut fop) },
        NvModStatus::Ok.as_i32()
    );
    assert_eq!(
        unsafe { raw_submit_menu(menu_ctx, surface, core::ptr::null(), 16, &mut fop) },
        NvModStatus::InvalidArg.as_i32()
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
        assert!(matches!(err, BatchError::Protocol { status: NvModStatus::Codec, .. }), "cut={cut}: {err:?}");
    }
    // Trailing bytes -> Codec with op_index == None
    let mut with_trail = valid_menu_bytes.clone();
    with_trail.push(0xAA);
    assert_eq!(
        MemMenu::default().execute_batch(&with_trail),
        Err(BatchError::protocol(NvModStatus::Codec))
    );
    // Bad version / flags / reserved -> Codec, 0 ops executed
    for (idx, val) in [(0usize, 0u8), (0, 2), (0, 255), (1, 1), (2, 1), (3, 1)] {
        let mut m = valid_menu_bytes.clone();
        m[idx] = val;
        let fresh = MemMenu::default();
        assert_eq!(fresh.execute_batch(&m), Err(BatchError::protocol(NvModStatus::Codec)));
        assert!(fresh.ops.lock().unwrap().is_empty());
    }
    // Flipped schema_hash bit in low & high 32-bit halves -> SchemaMismatch, 0 ops executed
    for bit_byte in [8usize, 12usize] {
        let mut m = valid_menu_bytes.clone();
        m[bit_byte] ^= 1;
        let fresh = MemMenu::default();
        assert_eq!(fresh.execute_batch(&m), Err(BatchError::protocol(NvModStatus::SchemaMismatch)));
        assert!(fresh.ops.lock().unwrap().is_empty());
    }
    // Lying op_count -> Codec, 0 ops executed
    for lying_cnt in [65_537u32, u32::MAX, 100u32] {
        let mut m = valid_menu_bytes[..20].to_vec();
        m[4..8].copy_from_slice(&lying_cnt.to_le_bytes());
        let fresh = MemMenu::default();
        assert_eq!(fresh.execute_batch(&m), Err(BatchError::protocol(NvModStatus::Codec)));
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
        nativeview_abi::write_batch_header(&mut w, 2, batch_services::NV_MOD_BATCH_KV_SCHEMA_HASH).unwrap();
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
            Err(BatchError::protocol_at(1, NvModStatus::Codec))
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
            Err(BatchError::protocol_at(1, NvModStatus::Codec))
        );
    }
    // Oversized Vec len > 65_536 at op 1 (sum_vec = opcode 4)
    {
        let mut op1 = ByteWriter::new();
        op1.write_u16(4);
        op1.write_u32(65_537);
        assert_eq!(
            kv.execute_batch(&build_two_op(op1.as_slice()), &mut |_| {}),
            Err(BatchError::protocol_at(1, NvModStatus::Codec))
        );
    }
    // Oversized String len > 16 MiB at op 1 (put = opcode 1)
    {
        let mut op1 = ByteWriter::new();
        op1.write_u16(1);
        op1.write_u32(16 * 1024 * 1024 + 1);
        assert_eq!(
            kv.execute_batch(&build_two_op(op1.as_slice()), &mut |_| {}),
            Err(BatchError::protocol_at(1, NvModStatus::Codec))
        );
    }
    // Invalid bool byte (2, 255) on DesktopMenu::set_item_checked (opcode 3) at op 1
    for bad_bool in [2u8, 255u8] {
        let mut w = ByteWriter::new();
        nativeview_abi::write_batch_header(&mut w, 2, batch_services::NV_MOD_DESKTOP_MENU_SCHEMA_HASH).unwrap();
        w.write_u16(1); w.write_u32(0); w.write_u32(1); w.write_str("ok").unwrap();
        w.write_u16(3); w.write_u32(1); w.write_u8(bad_bool);
        assert_eq!(
            MemMenu::default().execute_batch(w.as_slice()),
            Err(BatchError::protocol_at(1, NvModStatus::Codec))
        );
    }
    // Invalid enum discriminant (0, 99) on DesktopMenu::add_item (opcode 2) at op 1
    for bad_enum in [0u8, 99u8] {
        let mut w = ByteWriter::new();
        nativeview_abi::write_batch_header(&mut w, 2, batch_services::NV_MOD_DESKTOP_MENU_SCHEMA_HASH).unwrap();
        w.write_u16(1); w.write_u32(0); w.write_u32(1); w.write_str("ok").unwrap();
        w.write_u16(2); w.write_u32(1); w.write_u32(2); w.write_u8(bad_enum); w.write_str("x").unwrap();
        assert_eq!(
            MemMenu::default().execute_batch(w.as_slice()),
            Err(BatchError::protocol_at(1, NvModStatus::Codec))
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
        let _ = dispatch_desktop_menu_wire(&*menu, NV_DIRECT_METHOD_SUBMIT_BATCH, &buf, |_| {});
        let _ = dispatch_note_vault_wire(&*vault, NV_DIRECT_METHOD_SUBMIT_BATCH, &buf, |_| {});
        let _ = kv.execute_batch(&buf, &mut |_| {});
    }

    let _ = NV_DIRECT_ABI_VERSION;
    println!("RUST_BATCH_ADVERSARIAL_OK");
}
