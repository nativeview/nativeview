//! Base64 framing, string KV storage, and draft byte-cap tests for `form::draft`.

use nativeview_codec::DEFAULT_MAX_BYTES;

use super::*;

#[derive(Default)]
struct MapKv(BTreeMap<String, String>);

impl StringKeyValueDraftBackend for MapKv {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: &str) -> Result<(), FormDraftError> {
        self.0.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
}

#[test]
fn rfc4648_base64_roundtrip_and_strict_validation() {
    for &(raw, expected) in &[
        (b"".as_slice(), ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
    ] {
        let mut enc = String::new();
        encode_base64_into(raw, &mut enc);
        assert_eq!(enc, expected);
        assert_eq!(decode_base64(&enc).as_deref(), Some(raw));
    }
    assert_eq!(decode_base64("Zg="), None);
    assert_eq!(decode_base64("Zg!*"), None);
    assert_eq!(decode_base64("Zg==Zg=="), None);
    assert_eq!(decode_base64("Zh=="), None);
    assert_eq!(decode_base64("Zm9="), None);
}

#[test]
fn string_kv_draft_storage_roundtrips_v2_envelope() {
    let mut store = FormDraftStore::new(StringKeyValueFormDraftStorage::new(MapKv::default()));
    let mut fields = BTreeMap::new();
    fields.insert("email".to_owned(), "ada@nativeview.org".to_owned());
    fields.insert("bio".to_owned(), "hello \u{1F680}".to_owned());
    assert!(store.save_fields("profile", &fields).expect("save draft") > 0);
    assert_eq!(store.load_fields("profile"), Some(fields));
    store.clear("profile");
    assert_eq!(store.load_fields("profile"), None);
}

#[test]
fn encode_form_draft_enforces_decoder_byte_caps() {
    let mut oversized_val = BTreeMap::new();
    oversized_val.insert("body".to_owned(), "x".repeat(DEFAULT_MAX_BYTES + 1));
    assert_eq!(
        encode_form_draft(&oversized_val),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES
        })
    );
    let mut store = FormDraftStore::new(MemoryFormDraftStorage::new()).with_max_bytes(1024);
    assert_eq!(
        store.save_fields("k", &oversized_val),
        Err(FormDraftError::SizeLimitExceeded {
            bytes: DEFAULT_MAX_BYTES + 1,
            limit: 1024
        })
    );
}

#[test]
fn string_kv_load_rejects_oversized_base64_before_allocating() {
    let mut storage = StringKeyValueFormDraftStorage::new(MapKv::default());
    let key = StringKeyValueFormDraftStorage::<MapKv>::storage_key("huge");
    let at_cap = format!(
        "{FORM_DRAFT_TEXT_PREFIX}{}",
        "A".repeat(MAX_FORM_DRAFT_BASE64_LEN)
    );
    storage.inner_mut().0.insert(key.clone(), at_cap);
    assert_eq!(
        storage.load_draft("huge").map(|b| b.len()),
        Some(MAX_FORM_DRAFT_BASE64_LEN / 4 * 3)
    );
    let over_cap = format!(
        "{FORM_DRAFT_TEXT_PREFIX}{}",
        "A".repeat(MAX_FORM_DRAFT_BASE64_LEN + 4)
    );
    storage.inner_mut().0.insert(key.clone(), over_cap);
    assert_eq!(storage.load_draft("huge"), None);
    let giant = format!("{FORM_DRAFT_TEXT_PREFIX}{}", "A".repeat(64 * 1024 * 1024));
    storage.inner_mut().0.insert(key, giant);
    assert_eq!(storage.load_draft("huge"), None);
    assert_eq!(MAX_FORM_DRAFT_BASE64_LEN, 174_764);
}

#[test]
fn native_file_storage_keeps_sibling_drafts_across_writes() {
    let mut a = NativeFileFormDraftStorage::new_in_memory().expect("in-memory store");
    a.save_draft("tenant-a", b"alpha").expect("save a");
    a.save_draft("tenant-b", b"beta").expect("save b");
    a.clear_draft("tenant-a");
    assert_eq!(a.load_draft("tenant-a"), None);
    assert_eq!(
        a.load_draft("tenant-b").as_deref(),
        Some(b"beta".as_slice())
    );
}
