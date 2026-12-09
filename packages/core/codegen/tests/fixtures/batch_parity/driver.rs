
use std::collections::HashMap;
use std::sync::Mutex;
use batch_services::{
    BatchKvBatch, BatchRecord, DesktopMenuBatch, MenuItemKind, MenuRect, NoteVaultBackend,
    NoteVaultBatch, default_execute_note_vault_batch,
};

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for byte in b {
        use std::fmt::Write;
        let _ = write!(&mut s, "{byte:02x}");
    }
    s
}

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);
impl NoteVaultBackend for Vault {
    fn put_note(&self, k: &str, v: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(k.to_owned(), v.to_owned());
        Ok(())
    }
    fn get_note(&self, k: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(k).cloned())
    }
    fn delete_note(&self, k: &str) -> Result<bool, String> {
        Ok(self.0.lock().unwrap().remove(k).is_some())
    }
    fn echo_record(&self, rec: BatchRecord) -> Result<BatchRecord, String> { Ok(rec) }
    fn flush_sync(&self) -> Result<(), String> { Ok(()) }
}

fn main() {
    let mut mb = DesktopMenuBatch::new();
    mb.create_submenu(0, 10, "File")
        .add_item(10, 11, MenuItemKind::Checkable, "Save ✓")
        .set_item_checked(11, true)
        .set_rect(10, MenuRect { bounds: [1.0, 2.5, 100.0, 200.0], flags: 7 });

    let rec = BatchRecord {
        label: "rec".to_owned(),
        tags: vec![10, 20, 30],
        note: Some("hi 🌍".to_owned()),
        magic: [1, 2, 3, 4],
    };
    let mut vb = NoteVaultBatch::new();
    vb.put_note("k1", "val1");
    let _ = vb.get_note("k1");
    let _ = vb.delete_note("missing");
    let _ = vb.echo_record(rec.clone());

    let mut kb = BatchKvBatch::new();
    kb.put("a", &[0xDE, 0xAD]);
    let _ = kb.get("a");
    let _ = kb.inc_counter(5);
    let _ = kb.sum_vec(vec![1, 2, 3], [10, 20, 30, 40]);
    let _ = kb.echo_record(rec);

    let vault = Vault::default();
    let mut vault_rep = Vec::new();
    default_execute_note_vault_batch(&vault, vb.batch_bytes().unwrap(), &mut |b| {
        vault_rep = b.to_vec();
    })
    .unwrap();

    println!("MENU_REQ={}", hex(mb.batch_bytes().unwrap()));
    println!("VAULT_REQ={}", hex(vb.batch_bytes().unwrap()));
    println!("KV_REQ={}", hex(kb.batch_bytes().unwrap()));
    println!("VAULT_REP={}", hex(&vault_rep));
}
