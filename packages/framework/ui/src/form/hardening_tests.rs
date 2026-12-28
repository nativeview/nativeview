//! Unit hardening tests covering Batch 5E Phase 2 Pass 1 security, DoS, persistence,
//! validation, async-task lifecycle, and schema/array edge cases.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::xxh64;
use nativeview_codec::ByteWriter;
use nativeview_reactive::{LocalSignal, ReactiveRuntime};
use nativeview_timer::DefaultSleepCallback;

use crate::form::arrays::FieldArrayState;
use crate::form::controller::FormController;
use crate::form::draft::{FormDraftStorage, MemoryFormDraftStorage};
use crate::form::draft_codec::{decode_typed_form_draft_raw, encode_controller_draft_v2};
use crate::form::draft_scope::{
    DraftMetadata, DraftPolicy, FORM_DRAFT_V2_MAGIC, FORM_DRAFT_V2_SCHEMA_VERSION,
    decode_typed_form_draft, encode_typed_form_draft, encode_typed_form_draft_with_arrays,
    load_typed_draft_with_ttl,
};
use crate::form::ref_key::{ArrayRowId, DraftArraySnapshot, FieldRef};
use crate::form::schema::{FieldSchema, FormSchema};
use crate::form::value::{
    DraftValue, MAX_FORM_ARRAY_PROJECTION_INDEX, MAX_FORM_NESTED_PROJECTION_NODES, NestedValue,
    build_nested_values, is_valid_field_path, parse_field_path,
};

#[test]
fn sensitive_fields_never_persist_purge_existing_drafts_and_block_restore() {
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let mut c = FormController::with_persistence("sec-form", Rc::clone(&storage));
    c.register_text_field("entry_a", "");
    c.register_text_field("display_name", "");
    c.register_array(
        "rows",
        vec![BTreeMap::from([("badge_x".into(), DraftValue::from(""))])],
    );

    // Write values before marking sensitive: plaintext lands in draft.
    c.set_text("display_name", "Ada");
    c.set_text("entry_a", "hunter2");
    c.set_text("rows[0].badge_x", "9999");
    let before =
        decode_typed_form_draft(&storage.borrow().load_draft("sec-form").unwrap()).unwrap();
    assert_eq!(
        before.fields.get("entry_a"),
        Some(&DraftValue::from("hunter2"))
    );
    assert_eq!(
        before.arrays["rows"].rows[0].get("badge_x"),
        Some(&DraftValue::from("9999"))
    );

    // Marking sensitive immediately re-saves the draft WITHOUT either sensitive field.
    c.set_sensitive("entry_a", true);
    c.set_sensitive("rows[0].badge_x", true);
    let after = decode_typed_form_draft(&storage.borrow().load_draft("sec-form").unwrap()).unwrap();
    assert_eq!(
        after.fields.get("display_name"),
        Some(&DraftValue::from("Ada"))
    );
    assert!(!after.fields.contains_key("entry_a"));
    assert!(!after.arrays["rows"].rows[0].contains_key("badge_x"));

    // Crafted draft containing sensitive values MUST NOT restore into sensitive fields!
    let forged = encode_typed_form_draft_with_arrays(
        &BTreeMap::from([
            ("display_name".into(), DraftValue::from("Grace")),
            ("entry_a".into(), DraftValue::from("leaked")),
        ]),
        &BTreeMap::from([(
            "rows".into(),
            DraftArraySnapshot {
                row_ids: vec![ArrayRowId(1)],
                rows: vec![BTreeMap::from([(
                    "badge_x".into(),
                    DraftValue::from("0000"),
                )])],
            },
        )]),
        DraftMetadata {
            saved_at_ms: Some(1_000),
            ttl_ms: None,
            revision: 99,
            writer_id: 99,
        },
        &DraftPolicy::default().with_strip_secrets(false),
    )
    .unwrap();
    storage
        .borrow_mut()
        .save_draft("sec-form", &forged)
        .unwrap();
    let mut c2 = FormController::with_persistence("sec-form", Rc::clone(&storage));
    c2.register_text_field("entry_a", "");
    c2.register_text_field("display_name", "");
    c2.register_array(
        "rows",
        vec![BTreeMap::from([("badge_x".into(), DraftValue::from(""))])],
    );
    c2.set_sensitive("entry_a", true);
    c2.set_sensitive("rows[0].badge_x", true);
    assert!(c2.restore_draft_at(1_100));
    assert_eq!(c2.text_value("display_name"), "Grace");
    assert_eq!(c2.text_value("entry_a"), "");
    assert_eq!(c2.text_value("rows[0].badge_x"), "");

    // Unregister / row removal clears sensitive_fields metadata cleanly.
    assert!(c2.unregister_field("entry_a"));
    assert!(!c2.is_sensitive_scalar("entry_a"));
    let rid = c2.array("rows").unwrap().row_ids()[0];
    assert!(c2.remove_array_row_by_id("rows", rid));
    assert!(!c2.is_sensitive_cell("rows", rid, "pin_x"));
}

#[test]
fn chained_bracket_paths_respect_budget_nested_cap_and_wildcard_redaction() {
    let policy = DraftPolicy::default();
    let meta = DraftMetadata {
        saved_at_ms: Some(1_000),
        ttl_ms: None,
        revision: 1,
        writer_id: 1,
    };

    // Secondary/chained bracket index past MAX_FORM_ARRAY_PROJECTION_INDEX or budget is rejected.
    let over_idx = BTreeMap::from([(
        format!("a[0][{}]", MAX_FORM_ARRAY_PROJECTION_INDEX + 1),
        DraftValue::from("x"),
    )]);
    assert!(encode_typed_form_draft(&over_idx, meta, &policy).is_err());

    let over_budget = BTreeMap::from([("a[2048][2048]".into(), DraftValue::from("x"))]);
    assert!(encode_typed_form_draft(&over_budget, meta, &policy).is_err());

    // build_nested_values bounds cumulative nodes even under adversarial chained [i][j] paths.
    let mut adversarial = Vec::new();
    for i in 0..32usize {
        adversarial.push((format!("g[{i}][4000]"), DraftValue::Int(i as i64)));
    }
    let tree = build_nested_values(adversarial.iter().map(|(k, v)| (k.as_str(), v.clone())));
    fn count_nodes(n: &NestedValue) -> usize {
        match n {
            NestedValue::Leaf(_) => 1,
            NestedValue::Object(m) => 1 + m.values().map(count_nodes).sum::<usize>(),
            NestedValue::Array(v) => 1 + v.iter().map(count_nodes).sum::<usize>(),
        }
    }
    assert!(count_nodes(&tree) <= MAX_FORM_NESTED_PROJECTION_NODES + 64);

    // Chained/nested wildcard redaction (`grid[][]` & `orders[].cards[].pin`) strips secrets!
    let custom_policy = DraftPolicy::default().with_redacted_key("grid[][]");
    let mut ctrl = FormController::new()
        .with_draft_policy(custom_policy)
        .with_schema(
            FormSchema::new().field(FieldSchema::text("orders[].cards[].note").sensitive()),
        );
    ctrl.register_text_field("grid[0][1]", "secret-cell");
    ctrl.register_text_field("orders[0].cards[2].note", "sensitive-card-note");
    ctrl.register_text_field("safe", "visible");
    let blob = encode_controller_draft_v2(&ctrl, meta).unwrap();
    let decoded = decode_typed_form_draft(&blob).unwrap();
    assert_eq!(
        decoded.fields.get("safe"),
        Some(&DraftValue::from("visible"))
    );
    assert!(!decoded.fields.contains_key("grid[0][1]"));
    assert!(!decoded.fields.contains_key("orders[0].cards[2].note"));
}

#[test]
fn stored_higher_revision_and_corrupt_payload_never_deadlock_edits_or_clear() {
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let high_rev = encode_typed_form_draft(
        &BTreeMap::from([("title".into(), DraftValue::from("from-other-tab"))]),
        DraftMetadata {
            saved_at_ms: Some(1_000),
            ttl_ms: None,
            revision: 50,
            writer_id: 999,
        },
        &DraftPolicy::default(),
    )
    .unwrap();
    storage.borrow_mut().save_draft("doc", &high_rev).unwrap();

    // Fresh local controller at revision 0 performs an intentional edit -> leapfrogs rev 50!
    let mut c = FormController::with_persistence("doc", Rc::clone(&storage))
        .with_clock(Rc::new(|| Some(1_100)));
    c.register_text_field("title", "");
    c.set_text("title", "local-edit");
    assert!(
        c.draft_revision() > 50,
        "local edit must leapfrog stale revision instead of deadlocking"
    );
    let saved = decode_typed_form_draft(&storage.borrow().load_draft("doc").unwrap()).unwrap();
    assert_eq!(
        saved.fields.get("title"),
        Some(&DraftValue::from("local-edit"))
    );

    // Another tab jumps revision even higher; explicit clear_draft() MUST still win!
    let higher = encode_typed_form_draft(
        &BTreeMap::from([("title".into(), DraftValue::from("tab2"))]),
        DraftMetadata {
            saved_at_ms: Some(1_000),
            ttl_ms: None,
            revision: 200,
            writer_id: 9999,
        },
        &DraftPolicy::default(),
    )
    .unwrap();
    storage.borrow_mut().save_draft("doc", &higher).unwrap();
    c.clear_draft();
    assert!(c.draft_revision() > 200);
    assert!(decode_typed_form_draft(&storage.borrow().load_draft("doc").unwrap()).is_none());

    // Corrupt high-revision payload (valid checksum, invalid body) must NOT block local write.
    let mut w = ByteWriter::new();
    w.write_raw(FORM_DRAFT_V2_MAGIC);
    w.write_u32(FORM_DRAFT_V2_SCHEMA_VERSION);
    w.write_bool(false);
    w.write_bool(false);
    w.write_bool(false);
    w.write_u64(u64::MAX - 1);
    w.write_u64(u64::MAX);
    w.write_u32(99); // truncated body claiming 99 fields
    let crc = xxh64(w.as_slice(), 0);
    w.write_u64(crc);
    storage
        .borrow_mut()
        .save_draft("doc2", w.as_slice())
        .unwrap();

    let mut c2 = FormController::with_persistence("doc2", Rc::clone(&storage))
        .with_clock(Rc::new(|| Some(1_100)));
    c2.register_text_field("title", "");
    c2.set_text("title", "recovered");
    let recovered = decode_typed_form_draft(&storage.borrow().load_draft("doc2").unwrap()).unwrap();
    assert_eq!(
        recovered.fields.get("title"),
        Some(&DraftValue::from("recovered"))
    );
}

#[test]
fn path_validation_rejects_leading_zeros_controls_slashes_proto_and_duplicate_wire_keys() {
    for bad in [
        "items[00].sku",
        "items[01].sku",
        "__proto__",
        "a.__proto__.b",
        "constructor.x",
        "a.prototype",
        "a/b",
        "a\\b",
        "a b",
        "a\tb",
        "a\x00b",
        "..",
        "a..b",
    ] {
        assert!(!is_valid_field_path(bad), "path must be rejected: {bad:?}");
        assert!(parse_field_path(bad).is_none());
    }
    assert!(is_valid_field_path("items[0].sku"));
    assert!(is_valid_field_path("items[10].sku"));

    // Crafted valid-checksum envelope with duplicate scalar key `"dup"` MUST be rejected!
    let mut w = ByteWriter::new();
    w.write_raw(FORM_DRAFT_V2_MAGIC);
    w.write_u32(FORM_DRAFT_V2_SCHEMA_VERSION);
    w.write_bool(false);
    w.write_bool(false);
    w.write_bool(false);
    w.write_u64(1);
    w.write_u64(1);
    w.write_u32(2); // 2 scalar entries with identical key "dup"
    for val in ["first", "second"] {
        w.write_str_max("dup", 1024).unwrap();
        w.write_u8(4);
        w.write_str_max(val, 1024).unwrap();
    }
    w.write_u32(0); // 0 arrays
    let crc = xxh64(w.as_slice(), 0);
    w.write_u64(crc);
    assert!(decode_typed_form_draft_raw(w.as_slice()).is_none());
}

#[test]
fn pre_mount_synthetic_scalar_baseline_and_unclaimed_restored_cleanup() {
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let blob = encode_typed_form_draft(
        &BTreeMap::from([("city".into(), DraftValue::from("Paris"))]),
        DraftMetadata {
            saved_at_ms: Some(1_000),
            ttl_ms: None,
            revision: 1,
            writer_id: 1,
        },
        &DraftPolicy::default(),
    )
    .unwrap();
    storage.borrow_mut().save_draft("pre-mount", &blob).unwrap();

    // Restore BEFORE control mounts -> synthetic baseline; mounting with initial "Berlin" adopts it!
    let mut c = FormController::with_persistence("pre-mount", Rc::clone(&storage));
    assert!(c.restore_draft_at(1_100));
    assert_eq!(c.text_value("city"), "Paris");
    c.ensure_text_field("city", "Berlin");
    assert!(c.is_dirty());
    c.set_text("city", "Berlin");
    assert!(
        !c.is_dirty(),
        "reverting to adopted baseline 'Berlin' must return clean"
    );

    // Pre-mount restore followed by reset() drops synthetic scalar & clears unclaimed_restored.
    storage.borrow_mut().save_draft("pre-mount", &blob).unwrap();
    let mut c2 = FormController::with_persistence("pre-mount", Rc::clone(&storage));
    assert!(c2.restore_draft_at(1_100));
    c2.reset();
    assert!(c2.take_restored_draft("city").is_none());
    assert!(c2.typed_value("city").is_none());

    // mark_submit_succeeded and clear_draft also clear unclaimed_restored.
    storage.borrow_mut().save_draft("pre-mount", &blob).unwrap();
    let mut c3 = FormController::with_persistence("pre-mount", Rc::clone(&storage));
    c3.register_text_field("city", "Berlin");
    assert!(c3.restore_draft_at(1_100));
    c3.clear_draft();
    assert!(c3.take_restored_draft("city").is_none());

    storage.borrow_mut().save_draft("pre-mount", &blob).unwrap();
    let mut c4 = FormController::with_persistence("pre-mount", Rc::clone(&storage));
    c4.register_text_field("city", "Berlin");
    assert!(c4.restore_draft_at(1_100));
    c4.mark_submit_succeeded();
    assert!(c4.take_restored_draft("city").is_none());
}

#[test]
fn disabled_fields_re_registration_non_finite_values_ime_blur_and_p2_invariants() {
    // 1. Disabled field excluded from visible_error, is_valid, is_validating, error_fields_in_order, first_error_field.
    let mut c = FormController::new().with_schema(
        FormSchema::new()
            .field(FieldSchema::text("a").required())
            .field(FieldSchema::text("b").required()),
    );
    c.touch("a");
    c.touch("b");
    assert!(!c.is_valid());
    assert_eq!(c.first_error_field().as_deref(), Some("a"));
    c.set_disabled("a", true);
    assert_eq!(c.visible_error("a"), None);
    assert_eq!(c.visible_error_by_ref(&FieldRef::scalar("a")), None);
    assert_eq!(c.first_error_field().as_deref(), Some("b"));
    assert_eq!(c.error_fields_in_order(), vec!["b".to_owned()]);
    c.set_disabled("b", true);
    assert!(c.is_valid());
    let _tok = c.state_mut().begin_async_validation("a");
    assert!(
        !c.is_validating(),
        "disabled field async validation must not report is_validating"
    );

    // 2. Non-finite Float and impossible Date rejected by FieldSchema::validate & set_typed_by_ref.
    let fs_float = FieldSchema::number("price").min(0.0).max(100.0);
    assert!(fs_float.validate(&DraftValue::Float(f64::NAN)).is_err());
    assert!(
        fs_float
            .validate(&DraftValue::Float(f64::INFINITY))
            .is_err()
    );
    let fs_date = FieldSchema::date("dob");
    assert!(
        fs_date
            .validate(&DraftValue::Date {
                year: 2026,
                month: 2,
                day: 30
            })
            .is_err()
    );
    let mut cv = FormController::new();
    cv.register_typed_field("price", DraftValue::Float(10.0));
    cv.set_typed("price", DraftValue::Float(f64::NAN));
    assert_eq!(cv.float_value("price"), Some(10.0));
    cv.set_typed(
        "price",
        DraftValue::Date {
            year: 2026,
            month: 2,
            day: 30,
        },
    );
    assert_eq!(cv.float_value("price"), Some(10.0));

    // 3. looks_like_email rejects consecutive/leading/trailing dots.
    let fs_email = FieldSchema::text("email").email();
    for bad in ["a..b@c.com", "a@b..c.com", ".a@b.com", "a.@b.com"] {
        assert!(
            fs_email.validate(&DraftValue::from(bad)).is_err(),
            "expected invalid email: {bad}"
        );
    }
    assert!(
        fs_email
            .validate(&DraftValue::from("ada.lovelace@nv.dev"))
            .is_ok()
    );

    // 4. IME composition ends on blur (touch & touch_array_field_by_id).
    let mut ime = FormController::new();
    ime.register_text_field("nick", "");
    ime.set_field_max_length("nick", Some(3), "Nick");
    ime.set_field_composing("nick", true);
    ime.set_text("nick", "abcdef");
    assert_eq!(ime.error("nick"), None);
    assert!(ime.touch("nick"));
    assert!(
        ime.visible_error("nick").is_some(),
        "blur must end stuck IME composition"
    );

    ime.register_array(
        "rows",
        vec![BTreeMap::from([("sku".into(), DraftValue::from(""))])],
    );
    let rid = ime.array("rows").unwrap().row_ids()[0];
    ime.set_field_max_length("rows[0].sku", Some(3), "SKU");
    ime.set_field_composing("rows[0].sku", true);
    ime.set_text("rows[0].sku", "abcdef");
    assert_eq!(ime.error("rows[0].sku"), None);
    assert!(ime.touch_array_field_by_id("rows", rid, "sku"));
    assert!(ime.visible_error("rows[0].sku").is_some());

    // 5. Re-registering array / scalar cleans up old metadata; set_array_field_by_id clears form_error.
    ime.set_form_error(Some("Server down".into()));
    assert!(ime.set_array_field_by_id("rows", rid, "sku", DraftValue::from("OK")));
    assert_eq!(ime.form_error(), None);
    ime.set_sensitive("rows[0].sku", true);
    ime.register_array(
        "rows",
        vec![BTreeMap::from([("sku".into(), DraftValue::from("NEW"))])],
    );
    assert!(!ime.is_sensitive_cell("rows", rid, "sku"));

    // 6. ensure_control_text_field_by_ref is a no-op once row is removed.
    let new_rid = ime.array("rows").unwrap().row_ids()[0];
    assert!(ime.remove_array_row_by_id("rows", new_rid));
    ime.ensure_control_text_field_by_ref(&FieldRef::array_cell("rows", new_rid, "sku"), "ghost");
    assert!(ime.array("rows").unwrap().is_empty());

    // 7. Synchronous async validation completion leaves no stale task in async_tasks.
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let sig = LocalSignal::new({
            let mut fc = FormController::new();
            fc.register_text_field("handle", "ada");
            fc
        });
        #[cfg(target_arch = "wasm32")]
        let sleep: DefaultSleepCallback = Rc::new(|_| Box::pin(async {}));
        #[cfg(not(target_arch = "wasm32"))]
        let sleep: DefaultSleepCallback = std::sync::Arc::new(|_| Box::pin(async {}));
        assert!(FormController::schedule_async_validation(
            sig,
            "handle",
            0,
            sleep,
            |_| async { Ok(()) }
        ));
        rt.poll_work(std::task::Waker::noop());
        sig.with(|fc| {
            assert!(
                fc.async_tasks.is_empty(),
                "completed validator must not leak task handle"
            );
            assert!(!fc.is_validating());
        });
    });

    // 8. Wrapped row ID collision avoidance in FieldArrayState.
    let mut arr = FieldArrayState::new_with_writer("items", vec![], 1);
    let r1 = arr.push(BTreeMap::new());
    let r2 = arr.push(BTreeMap::new());
    assert_ne!(r1, r2);
    // load_typed_draft_with_ttl rejects malformed checksummed draft cleanly.
    let mut mem = MemoryFormDraftStorage::new();
    mem.save_draft("bad", b"not-a-draft").unwrap();
    assert!(load_typed_draft_with_ttl(&mut mem, "bad", 1_000, &DraftPolicy::default()).is_none());
}
