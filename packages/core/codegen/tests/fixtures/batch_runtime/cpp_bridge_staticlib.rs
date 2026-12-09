
use std::collections::HashMap;
use batch_services::{
    BatchKvHybrid, BatchRecord, DirectDesktopMenuClient, DirectNoteVaultClient,
    MenuError, MenuItemKind, MenuRect, NoteVaultBatch, NvModDesktopMenuHostOps,
    NvModNoteVaultHostOps,
};
use nativeview_abi::{BatchError, BatchReadError, NvModStatus, SurfaceId, SurfaceToken};

#[derive(Default)]
struct KvServer {
    map: HashMap<String, Vec<u8>>,
    counter: u64,
}

impl BatchKvHybrid for KvServer {
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), NvModStatus> {
        if key == "PANIC" {
            panic!("rust kv panic");
        }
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
    fn non_batch_ping(&mut self) -> u32 { 77 }
}

batch_services::export_batch_kv_direct!(KvServer);

/// Called from C++20 test harness to drive Rust Direct*Client against C++20 HostRegistrations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_drive_cpp_hosts(
    menu_ops: *const NvModDesktopMenuHostOps,
    vault_ops: *const NvModNoteVaultHostOps,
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
