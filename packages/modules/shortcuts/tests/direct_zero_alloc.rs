//! Zero-allocation steady-state verification for `nativeview-shortcuts` Direct-FFI wire dispatch.

use nativeview_codec::{ByteReader, NvDecode, NvEncode, SliceWriter};
use nativeview_shortcuts::direct::DirectShortcutsEngine;
use nativeview_shortcuts::spec::wire::dispatch_shortcuts_wire;
use nativeview_shortcuts::spec::{
    KeyTrigger, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ShortcutControlPolicy,
    ShortcutInputPolicy, ShortcutSpec, NV_MOD_SHORTCUTS_METHOD_DETECT_PLATFORM_FROM_BROWSER,
    NV_MOD_SHORTCUTS_METHOD_PARSE_NAMED_KEY, NV_MOD_SHORTCUTS_METHOD_PARSE_PHYSICAL_CODE,
    NV_MOD_SHORTCUTS_METHOD_POP_SCOPE, NV_MOD_SHORTCUTS_METHOD_PUSH_SCOPE,
    NV_MOD_SHORTCUTS_METHOD_REGISTER, NV_MOD_SHORTCUTS_METHOD_SET_SCOPE_ACTIVE,
    NV_MOD_SHORTCUTS_METHOD_UNREGISTER, NV_MOD_SHORTCUTS_METHOD_UPDATE_BINDING,
    NV_MOD_SHORTCUTS_METHOD_UPDATE_SCOPE,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn shortcuts_steady_state_wire_dispatch_is_zero_alloc() {
    let mut engine = DirectShortcutsEngine::new();
    let mut req_buf = [0u8; 256];

    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // Warm up internal Vec capacity with one scope + binding so steady-state operations reuse slabs.
    let scope_id = {
        let mut w = SliceWriter::new(&mut req_buf);
        0i32.encode(&mut w).unwrap();
        true.encode(&mut w).unwrap();
        false.encode(&mut w).unwrap();
        let len = w.written().len();
        let mut sid = 0u32;
        dispatch_shortcuts_wire(&mut engine, NV_MOD_SHORTCUTS_METHOD_PUSH_SCOPE, &req_buf[..len], |reply| {
            let mut r = ByteReader::new(reply);
            sid = u32::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
        sid
    };
    assert!(scope_id > 0);

    let spec = ShortcutSpec {
        mods: 1, // PRIMARY
        trigger: KeyTrigger::Physical(PhysicalKeyCode::KeyK),
        input_policy: ShortcutInputPolicy::AllowInTextInput,
        control_policy: ShortcutControlPolicy::BlockOnInteractiveControl,
        prevent_default: true,
        allow_repeat: false,
    };
    let binding_id = {
        let mut w = SliceWriter::new(&mut req_buf);
        scope_id.encode(&mut w).unwrap();
        spec.encode(&mut w).unwrap();
        let len = w.written().len();
        let mut bid = 0u32;
        dispatch_shortcuts_wire(&mut engine, NV_MOD_SHORTCUTS_METHOD_REGISTER, &req_buf[..len], |reply| {
            let mut r = ByteReader::new(reply);
            bid = u32::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
        bid
    };
    assert!(binding_id > 0);

    // 1. set_scope_active: zero allocations
    let set_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        scope_id.encode(&mut w).unwrap();
        false.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut changed = false;
    let (_, allocs_active) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_SET_SCOPE_ACTIVE,
            &req_buf[..set_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                changed = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_active, 0);
    assert!(changed);

    // 2. update_scope: zero allocations
    let upd_scope_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        scope_id.encode(&mut w).unwrap();
        10i32.encode(&mut w).unwrap();
        true.encode(&mut w).unwrap();
        true.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut scope_ok = false;
    let (_, allocs_upd_scope) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_UPDATE_SCOPE,
            &req_buf[..upd_scope_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                scope_ok = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_upd_scope, 0);
    assert!(scope_ok);

    // 3. update_binding (with EXT-5 KeyTrigger::Named): zero allocations
    let updated_spec = ShortcutSpec {
        mods: 0,
        trigger: KeyTrigger::Named(NamedShortcutKey::Escape),
        input_policy: ShortcutInputPolicy::AllowInTextInput,
        control_policy: ShortcutControlPolicy::BlockOnInteractiveControl,
        prevent_default: true,
        allow_repeat: false,
    };
    let upd_bind_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        binding_id.encode(&mut w).unwrap();
        updated_spec.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut bind_changed = false;
    let (_, allocs_upd_bind) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_UPDATE_BINDING,
            &req_buf[..upd_bind_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                bind_changed = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_upd_bind, 0);
    assert!(bind_changed);

    // 4. parse_physical_code & parse_named_key (single-String wire shape = raw UTF-8): zero allocs
    let mut parsed_phys = None;
    let (_, allocs_phys) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_PARSE_PHYSICAL_CODE,
            b"KeyK",
            |reply| {
                let mut r = ByteReader::new(reply);
                parsed_phys = Option::<PhysicalKeyCode>::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_phys, 0);
    assert_eq!(parsed_phys, Some(PhysicalKeyCode::KeyK));

    let mut parsed_named = None;
    let (_, allocs_named) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_PARSE_NAMED_KEY,
            b"Esc",
            |reply| {
                let mut r = ByteReader::new(reply);
                parsed_named = Option::<NamedShortcutKey>::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_named, 0);
    assert_eq!(parsed_named, Some(NamedShortcutKey::Escape));

    // 5. detect_platform_from_browser: zero allocs (decoded &str borrows from req slice)
    let plat_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        "MacIntel".encode(&mut w).unwrap();
        "Mozilla/5.0".encode(&mut w).unwrap();
        w.written().len()
    };
    let mut plat = PlatformKeyStyle::Standard;
    let (_, allocs_plat) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_DETECT_PLATFORM_FROM_BROWSER,
            &req_buf[..plat_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                plat = PlatformKeyStyle::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_plat, 0);
    assert_eq!(plat, PlatformKeyStyle::Apple);

    // 6. unregister + pop_scope: zero allocs
    let unreg_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        binding_id.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut removed = false;
    let (_, allocs_unreg) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_UNREGISTER,
            &req_buf[..unreg_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                removed = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_unreg, 0);
    assert!(removed);

    let pop_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        scope_id.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut popped = false;
    let (_, allocs_pop) = count_allocs(|| {
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_POP_SCOPE,
            &req_buf[..pop_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                popped = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_pop, 0);
    assert!(popped);

    // 7. Malformed wire rejection (invalid KeyTrigger tag, truncated payload, unknown method)
    assert!(
        dispatch_shortcuts_wire(
            &mut engine,
            NV_MOD_SHORTCUTS_METHOD_REGISTER,
            &[1, 0, 0, 0, 0, 99],
            |_| unreachable!(),
        )
        .is_err()
    );
    assert!(
        dispatch_shortcuts_wire(&mut engine, 9999, &[], |_| unreachable!()).is_err()
    );
}
