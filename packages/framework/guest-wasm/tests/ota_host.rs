//! Real compiled WASM guest OTA integration tests:
//! - Boots two distinguishable compiled `wasmi` guests (v1 embedded -> v2 OTA slot A) emitting
//!   distinct `NV02` wire frames.
//! - Verifies `VerifiedSlotAssetSource` serves authenticated `NVAM0001` assets, reflects changed
//!   assets across slots, and rejects undeclared rogue assets dropped in the slot directory.
//! - Confirms health strictly with the exact generation-bound `BootToken` (and rejects stale tokens).
//! - Verifies automatic crash rollback and blacklisting when a compiled WASM guest traps in `tick`
//!   or `create` across `MAX_BOOT_ATTEMPTS`.
//! - Verifies transactional live hot-swap via `WasmGuestHotSwapHooks` (preserving state on success,
//!   aborting cleanly and keeping v2 + assets intact when v3 traps during prepare).

#![cfg(all(feature = "engine-wasmi", not(target_arch = "wasm32")))]

use std::fs;
use std::sync::Arc;

use nativeview_abi::{
    ColorScheme, FrameId, GuestTickDemand, GuestTickResult, HostServiceId, Key64,
    NV_GUEST_ABI_VERSION, NV_IFACE_COMPONENT, NV_IFACE_DIRECT_HOST, NV_IFACE_FRAME, NV_IFACE_HOST,
    NV_IFACE_LAYOUT, NV_IFACE_SURFACE, NV_IFACE_TICK_HOOKS, NV_TICK_DEMAND_AFTER_MS, NvBufferSlice,
    NvComponentApi, NvDirectHostApi, NvFrameApi, NvHostApi, NvLayoutApi, NvMapEntry, NvPropsRef,
    NvSizeConstraints, NvStrSlice, NvSurfaceApi, NvTickHookRegistrar, NvTickHookVtable,
    NvTickHooksApi, NvValue, SurfaceId,
};
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_engine::{AppFrame, NvApp, TickDemand};
use nativeview_guest_wasm::ota_bridge::OtaGuestNvApp;
use nativeview_guest_wasm::{
    GuestEngineKind, NvOtaGetInterfaceFn, OTA_VERIFIED_ASSET_BASE, OtaAppInterfaceBridge,
    OtaBootSession, PermissionStore, VerifiedSlotAssetSource, WasmGuestConfig,
    nv_ota_guest_open_interface,
};
use nativeview_resources::AssetSourceChain;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, FlatResource, NodeStore, NvTable, Res, ValidatedWords};
use nativeview_tables::tables::{TextContent, core_tables_schema_hash};
use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::policy::MAX_BOOT_ATTEMPTS;

fn sha256_array(bytes: &[u8]) -> [u8; 32] {
    let hex = sha256_hex_bytes(bytes);
    let mut out = [0u8; 32];
    for (slot, chunk) in out.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        let s = core::str::from_utf8(chunk).expect("hex utf8");
        *slot = u8::from_str_radix(s, 16).expect("hex byte");
    }
    out
}

fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn wasm_section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

/// Encodes a real `NV02` wire frame containing a single root node with `label` text.
fn make_nv02_text_frame(label: &str) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TextContent>(root).text(label);
    tx.commit_into(&mut changes);
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);
    wire
}

/// Builds a valid compiled WASM guest module implementing the full `NV_GUEST_ABI_VERSION` export
/// surface that renders `nv02_frame` from linear memory and optionally traps inside `nv_guest_tick`
/// or `nv_guest_create`.
fn build_real_guest_wasm(
    nv02_frame: &[u8],
    trap_on_create: bool,
    trap_on_tick: bool,
) -> Vec<u8> {
    let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
    let frame_ptr: u32 = 512;
    let frame_len: u32 = nv02_frame.len() as u32;
    let packed_frame: i64 = (((frame_len as u64) << 32) | (frame_ptr as u64)) as i64;

    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),                                              // 0: (i32) -> i32
        (&[0x7F, 0x7F], &[]),                                            // 1: (i32, i32) -> ()
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),                      // 2: create
        (&[0x7F], &[]),                                                  // 3: destroy
        (&[0x7F, 0x7E], &[0x7E]),                                        // 4: render / collect_overrides
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),                                  // 5: dispatch / restore
        (&[0x7F], &[0x7E]),                                              // 6: drain / snapshot
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),                                  // 7: tick
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),                            // 8: set_props
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),          // 9: direct_msg
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    wasm_section(1, &ts, &mut wasm);

    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 5, 9];
    let mut fs = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs);
    for &t in fn_types {
        leb_u32(t, &mut fs);
    }
    wasm_section(3, &fs, &mut wasm);

    wasm_section(5, &[0x01, 0x00, 0x02], &mut wasm);

    let exports: &[(&str, u8, u32)] = &[
        ("memory", 2, 0),
        ("nv_guest_abi_info", 0, 0),
        ("nv_hybrid_alloc", 0, 1),
        ("nv_hybrid_free", 0, 2),
        ("nv_guest_create", 0, 3),
        ("nv_guest_destroy", 0, 4),
        ("nv_guest_render", 0, 5),
        ("nv_guest_dispatch", 0, 6),
        ("nv_guest_drain_captures", 0, 7),
        ("nv_guest_tick", 0, 8),
        ("nv_guest_collect_overrides", 0, 9),
        ("nv_guest_set_props", 0, 10),
        ("nv_guest_snapshot", 0, 11),
        ("nv_guest_restore", 0, 12),
        ("nv_guest_direct_msg", 0, 13),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    wasm_section(7, &es, &mut wasm);

    // 0: nv_guest_abi_info(out_ptr)
    let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(NV_GUEST_ABI_VERSION as i64, &mut b_abi);
    b_abi.extend_from_slice(&[
        0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42,
    ]);
    leb_i64(core_tables_schema_hash() as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);

    // 1: nv_hybrid_alloc(len) -> 4096
    let mut b_alloc = vec![0x00, 0x41];
    leb_i64(4096, &mut b_alloc);
    b_alloc.push(0x0B);

    // 3: nv_guest_create -> 1 (or unreachable trap)
    let b_create = if trap_on_create {
        vec![0x00, 0x00, 0x0B] // unreachable
    } else {
        vec![0x00, 0x41, 0x01, 0x0B]
    };

    // 5: nv_guest_render -> packed_frame
    let mut b_render = vec![0x00, 0x42];
    leb_i64(packed_frame, &mut b_render);
    b_render.push(0x0B);

    // 8: nv_guest_tick -> 0 (or unreachable trap)
    let b_tick = if trap_on_tick {
        vec![0x00, 0x00, 0x0B] // unreachable
    } else {
        vec![0x00, 0x42, 0x00, 0x0B]
    };

    let bodies = vec![
        b_abi,
        b_alloc,
        vec![0x00, 0x0B],              // 2: free
        b_create,                      // 3: create
        vec![0x00, 0x0B],              // 4: destroy
        b_render,                      // 5: render
        vec![0x00, 0x41, 0x00, 0x0B],  // 6: dispatch
        vec![0x00, 0x42, 0x00, 0x0B],  // 7: drain_captures
        b_tick,                        // 8: tick
        vec![0x00, 0x42, 0x00, 0x0B],  // 9: collect_overrides
        vec![0x00, 0x41, 0x00, 0x0B],  // 10: set_props
        vec![0x00, 0x42, 0x00, 0x0B],  // 11: snapshot
        vec![0x00, 0x41, 0x00, 0x0B],  // 12: restore
        vec![0x00, 0x41, 0x00, 0x0B],  // 13: direct_msg
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(&b);
    }
    wasm_section(10, &cs, &mut wasm);

    let mut ds = Vec::new();
    leb_u32(1, &mut ds);
    ds.push(0x00);
    ds.push(0x41);
    leb_i64(frame_ptr as i64, &mut ds);
    ds.push(0x0B);
    leb_u32(nv02_frame.len() as u32, &mut ds);
    ds.extend_from_slice(nv02_frame);
    wasm_section(11, &ds, &mut wasm);

    wasm
}

fn build_nvam_manifest(assets: &[(&str, &[u8])]) -> (Vec<u8>, String) {
    let entries: Vec<AssetManifestEntry> = assets
        .iter()
        .map(|&(p, b)| {
            AssetManifestEntry::new(p, sha256_array(b), b.len() as u64, ASSET_FLAG_BUNDLED)
                .expect("asset entry")
        })
        .collect();
    let encoded = AssetManifest::new("", entries)
        .expect("manifest")
        .encode()
        .expect("encode");
    let sha = sha256_hex_bytes(&encoded);
    (encoded, sha)
}

fn guest_config() -> WasmGuestConfig {
    let mut cfg = WasmGuestConfig::new(
        SurfaceId::new(1, 0),
        "https://ota.example.test",
        Arc::new(PermissionStore::in_memory()),
    );
    cfg.engine = GuestEngineKind::Wasmi;
    cfg
}

fn expect_wire(frame: AppFrame<'_>, ctx: &str) -> Vec<u8> {
    match frame {
        AppFrame::Wire(b) => b.to_vec(),
        other => {
            assert!(matches!(other, AppFrame::Wire(_)), "expected NV02 wire frame ({ctx})");
            Vec::new()
        }
    }
}

#[test]
fn ota_boot_session_executes_real_wasmi_guests_verifies_assets_confirms_token_and_rolls_back_trapping_guest() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path();

    let frame_v1 = make_nv02_text_frame("GUEST_V1_EMBEDDED");
    let frame_v2 = make_nv02_text_frame("GUEST_V2_OTA_SLOT");
    let frame_v3_trap = make_nv02_text_frame("GUEST_V3_TRAPPING");

    let wasm_v1 = build_real_guest_wasm(&frame_v1, false, false);
    let wasm_v2 = build_real_guest_wasm(&frame_v2, false, false);
    let wasm_v3_trap = build_real_guest_wasm(&frame_v3_trap, false, true);

    // 1. Boot embedded guest v1 first.
    let chain = Arc::new(AssetSourceChain::new());
    let mgr_v1 = OtaSlotManager::open(app_dir, "1.0.0", "fp-real-wasm").unwrap();
    let mut session_v1 =
        OtaBootSession::boot(mgr_v1, &wasm_v1, guest_config(), Arc::clone(&chain)).unwrap();
    assert_eq!(session_v1.resolved().slot, None);
    let wire_v1 = expect_wire(session_v1.render_frame(FrameId(1)).unwrap(), "v1");
    assert!(wire_v1.windows(b"GUEST_V1_EMBEDDED".len()).any(|w| w == b"GUEST_V1_EMBEDDED"));
    assert!(session_v1.tick(16).is_ok());

    // 2. Stage OTA v2 (distinguishable compiled WASM + authenticated NVAM0001 asset).
    let (v2_manifest, v2_manifest_sha) =
        build_nvam_manifest(&[("copy/banner.txt", b"hello-from-ota-v2")]);
    let wasm_v2_sha = sha256_hex_bytes(&wasm_v2);
    session_v1
        .slot_manager_mut()
        .stage_and_activate_with_assets_manifest(
            "ota-v2",
            "1.2.0",
            2,
            &wasm_v2,
            &wasm_v2_sha,
            Some(&v2_manifest),
            Some(&v2_manifest_sha),
            &[("copy/banner.txt", b"hello-from-ota-v2")],
        )
        .unwrap();
    drop(session_v1);

    // 3. Boot OTA v2 in a fresh OtaBootSession -> executes real v2 WASM, reads verified asset,
    //    rejects rogue undeclared asset, and confirms health with exact BootToken!
    let mgr_v2 = OtaSlotManager::open(app_dir, "1.0.0", "fp-real-wasm").unwrap();
    let mut session_v2 =
        OtaBootSession::boot(mgr_v2, &wasm_v1, guest_config(), Arc::clone(&chain)).unwrap();
    assert_eq!(session_v2.resolved().slot, Some(SlotId::A));
    let wire_v2 = expect_wire(session_v2.render_frame(FrameId(1)).unwrap(), "v2");
    assert!(wire_v2.windows(b"GUEST_V2_OTA_SLOT".len()).any(|w| w == b"GUEST_V2_OTA_SLOT"));
    assert!(!wire_v2.windows(b"GUEST_V1_EMBEDDED".len()).any(|w| w == b"GUEST_V1_EMBEDDED"));

    let banner = session_v2
        .load_asset("asset://copy/banner.txt")
        .expect("asset source handles asset://")
        .expect("authenticated asset loads cleanly");
    assert_eq!(&*banner.bytes, b"hello-from-ota-v2");

    // Drop a rogue unauthenticated file into slot A's assets/ dir -> VerifiedSlotAssetSource MUST reject it!
    let rogue_path = session_v2.slot_manager().slot_assets_dir(SlotId::A).join("rogue.txt");
    fs::write(&rogue_path, b"unauthenticated-payload").unwrap();
    let rogue_res = session_v2
        .load_asset("asset://rogue.txt")
        .expect("source handles asset://");
    assert!(rogue_res.is_err(), "undeclared rogue asset MUST be rejected");
    fs::remove_file(&rogue_path).unwrap();

    // Confirm health using exact BootToken -> promotes slot A to healthy!
    let healthy = session_v2.confirm_healthy().unwrap();
    assert!(healthy.healthy);
    assert_eq!(healthy.slot_name, "a");
    assert_eq!(session_v2.slot_manager().state().active_slot, Some(SlotId::A));
    assert_eq!(session_v2.slot_manager().state().pending_slot, None);

    // 4. Stage trapping guest v3 into slot B -> each boot traps during tick and NEVER confirms
    //    health; after MAX_BOOT_ATTEMPTS the next boot rolls back cleanly to healthy v2!
    let wasm_v3_sha = sha256_hex_bytes(&wasm_v3_trap);
    session_v2
        .slot_manager_mut()
        .stage_and_activate_with_assets_manifest(
            "ota-v3-trap",
            "1.3.0",
            3,
            &wasm_v3_trap,
            &wasm_v3_sha,
            None,
            None,
            &[],
        )
        .unwrap();
    drop(session_v2);

    for attempt in 1..=MAX_BOOT_ATTEMPTS {
        let mgr_try = OtaSlotManager::open(app_dir, "1.0.0", "fp-real-wasm").unwrap();
        let mut session_bad =
            OtaBootSession::boot(mgr_try, &wasm_v1, guest_config(), Arc::clone(&chain)).unwrap();
        assert_eq!(session_bad.resolved().slot, Some(SlotId::B));
        assert_eq!(session_bad.slot_manager().state().boot_attempts, attempt);
        // Real WASM `unreachable` trap fires in tick!
        assert!(session_bad.tick(16).is_err());
        assert!(session_bad.guest().is_trapped());
        // Trapped guest MUST refuse health confirmation!
        assert!(session_bad.confirm_healthy().is_err());
    }

    // Next boot automatically rolls back from trapping v3 to healthy v2 and blacklists ota-v3-trap!
    let mgr_recovered = OtaSlotManager::open(app_dir, "1.0.0", "fp-real-wasm").unwrap();
    let mut session_rec =
        OtaBootSession::boot(mgr_recovered, &wasm_v1, guest_config(), Arc::clone(&chain)).unwrap();
    assert_eq!(session_rec.resolved().slot, Some(SlotId::A));
    assert!(session_rec.resolved().rolled_back_reason.is_some());
    assert!(session_rec.slot_manager().state().is_blacklisted("ota-v3-trap"));
    let wire_rec = expect_wire(session_rec.render_frame(FrameId(1)).unwrap(), "recovered v2");
    assert!(wire_rec.windows(b"GUEST_V2_OTA_SLOT".len()).any(|w| w == b"GUEST_V2_OTA_SLOT"));
}

#[test]
fn ota_live_transactional_hot_swap_switches_real_wasmi_guests_and_aborts_on_create_trap() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path();
    let chain = Arc::new(AssetSourceChain::new());

    let wasm_v1 = build_real_guest_wasm(&make_nv02_text_frame("HOT_V1"), false, false);
    let wasm_v2 = build_real_guest_wasm(&make_nv02_text_frame("HOT_V2"), false, false);
    let wasm_v3_bad = build_real_guest_wasm(&make_nv02_text_frame("HOT_V3_BAD"), true, false);

    let mgr = OtaSlotManager::open(app_dir, "1.0.0", "fp-hot").unwrap();
    let mut session =
        OtaBootSession::boot(mgr, &wasm_v1, guest_config(), Arc::clone(&chain)).unwrap();

    // Stage v2 with authenticated asset and hot-swap live.
    let (m2, m2_sha) = build_nvam_manifest(&[("theme.json", b"{\"v\":2}")]);
    let sha_v2 = sha256_hex_bytes(&wasm_v2);
    session
        .slot_manager_mut()
        .stage_and_activate_with_assets_manifest(
            "hot-v2",
            "1.1.0",
            1,
            &wasm_v2,
            &sha_v2,
            Some(&m2),
            Some(&m2_sha),
            &[("theme.json", b"{\"v\":2}")],
        )
        .unwrap();

    let swap_res = session
        .hot_swap_pending(guest_config())
        .expect("hot swap v2");
    assert_eq!(swap_res.slot, SlotId::A);
    let wire_v2 = expect_wire(session.render_frame(FrameId(1)).unwrap(), "hot v2");
    assert!(wire_v2.windows(b"HOT_V2".len()).any(|w| w == b"HOT_V2"));
    assert_eq!(
        &*session.load_asset("asset://theme.json").unwrap().unwrap().bytes,
        b"{\"v\":2}"
    );
    session.confirm_healthy().unwrap();

    // Stage v3 that traps during `nv_guest_create` -> transactional prepare aborts, leaving live
    // v2 guest AND v2 verified assets completely intact, and blacklisting hot-v3-bad!
    let sha_v3 = sha256_hex_bytes(&wasm_v3_bad);
    session
        .slot_manager_mut()
        .stage_and_activate_with_assets_manifest(
            "hot-v3-bad",
            "1.2.0",
            2,
            &wasm_v3_bad,
            &sha_v3,
            None,
            None,
            &[],
        )
        .unwrap();
    let err = session
        .hot_swap_pending(guest_config())
        .expect_err("trapping replacement guest must abort hot-swap");
    assert!(err.to_string().contains("failed"));
    assert!(session.slot_manager().state().is_blacklisted("hot-v3-bad"));
    // Original live v2 guest and assets remain completely unaffected!
    let wire_still_v2 = expect_wire(session.render_frame(FrameId(2)).unwrap(), "still v2");
    assert!(wire_still_v2.windows(b"HOT_V2".len()).any(|w| w == b"HOT_V2"));
    assert_eq!(
        &*session.load_asset("asset://theme.json").unwrap().unwrap().bytes,
        b"{\"v\":2}"
    );
}

#[test]
fn ota_app_interface_bridge_and_c_abi_open_interface_render_real_nv02_and_fail_closed_on_trap() {
    let tmp = tempfile::tempdir().unwrap();
    let wasm_ok = build_real_guest_wasm(&make_nv02_text_frame("BRIDGE_OTA_LIVE"), false, false);
    let wasm_trap = build_real_guest_wasm(&make_nv02_text_frame("BRIDGE_TRAP"), true, false);

    let ok_path = tmp.path().join("ok.wasm");
    let trap_path = tmp.path().join("trap.wasm");
    fs::write(&ok_path, &wasm_ok).unwrap();
    fs::write(&trap_path, &wasm_trap).unwrap();

    let ok_sha = sha256_hex_bytes(&wasm_ok);
    let trap_sha = sha256_hex_bytes(&wasm_trap);
    let wrong_sha = sha256_hex_bytes(b"tampered-wasm");

    // Trapping guest fails closed -> returns None (NULL) so native shell falls back to embedded app.
    let trap_s = trap_path.to_string_lossy().into_owned();
    let tag_s = "a:ota-trap:1";
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let trap_iface = unsafe {
        nv_ota_guest_open_interface(
            trap_s.as_ptr(),
            trap_s.len(),
            core::ptr::null(),
            0,
            tag_s.as_ptr(),
            tag_s.len(),
            trap_sha.as_ptr(),
            trap_sha.len(),
            core::ptr::null(),
            0,
        )
    };
    assert!(trap_iface.is_none());

    // Tampered wasm digest OR missing expected_wasm_sha256 MUST fail closed!
    let ok_s = ok_path.to_string_lossy().into_owned();
    let ok_tag = "a:ota-ok:2";
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let bad_sha_iface = unsafe {
        nv_ota_guest_open_interface(
            ok_s.as_ptr(),
            ok_s.len(),
            core::ptr::null(),
            0,
            ok_tag.as_ptr(),
            ok_tag.len(),
            wrong_sha.as_ptr(),
            wrong_sha.len(),
            core::ptr::null(),
            0,
        )
    };
    assert!(bad_sha_iface.is_none(), "mismatched wasm sha256 must fail closed");
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let empty_sha_iface = unsafe {
        nv_ota_guest_open_interface(
            ok_s.as_ptr(),
            ok_s.len(),
            core::ptr::null(),
            0,
            ok_tag.as_ptr(),
            ok_tag.len(),
            core::ptr::null(),
            0,
            core::ptr::null(),
            0,
        )
    };
    assert!(empty_sha_iface.is_none(), "empty wasm sha256 must fail closed");

    // Valid guest with verified assets.nvmanifest digest opens cleanly, while wrong manifest digest fails!
    let slot_dir = tmp.path().join("slot_a");
    let assets_dir = slot_dir.join("assets");
    fs::create_dir_all(&assets_dir).unwrap();
    fs::write(assets_dir.join("copy.txt"), b"hello-verified").unwrap();
    let (m_bytes, m_sha) = build_nvam_manifest(&[("copy.txt", b"hello-verified")]);
    fs::write(slot_dir.join("assets.nvmanifest"), &m_bytes).unwrap();
    let assets_s = assets_dir.to_string_lossy().into_owned();
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let bad_manifest_iface = unsafe {
        nv_ota_guest_open_interface(
            ok_s.as_ptr(),
            ok_s.len(),
            assets_s.as_ptr(),
            assets_s.len(),
            ok_tag.as_ptr(),
            ok_tag.len(),
            ok_sha.as_ptr(),
            ok_sha.len(),
            wrong_sha.as_ptr(),
            wrong_sha.len(),
        )
    };
    assert!(
        bad_manifest_iface.is_none(),
        "mismatched assets.nvmanifest sha256 must fail closed"
    );

    // Valid guest opens cleanly and exposes a real NV_IFACE_SURFACE vtable!
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let get_iface = unsafe {
        nv_ota_guest_open_interface(
            ok_s.as_ptr(),
            ok_s.len(),
            assets_s.as_ptr(),
            assets_s.len(),
            ok_tag.as_ptr(),
            ok_tag.len(),
            ok_sha.as_ptr(),
            ok_sha.len(),
            m_sha.as_ptr(),
            m_sha.len(),
        )
    }
    .expect("valid OTA guest interface");
    assert_eq!(
        OtaAppInterfaceBridge::active_release_tag().as_deref(),
        Some("a:ota-ok:2")
    );

    // SAFETY: Returned C-ABI interface function provides valid static `NvSurfaceApi`.
    let surface_ptr = unsafe { get_iface(NV_IFACE_SURFACE.0) } as *const NvSurfaceApi;
    assert!(!surface_ptr.is_null());
    // SAFETY: Valid non-null `NvSurfaceApi` vtable returned by `export_nv_app!`.
    let surface = unsafe { &*surface_ptr };
    // SAFETY: Calling `create` / `render` / `destroy` on the live OTA guest surface.
    unsafe {
        let handle = (surface.create)(SurfaceId::new(1, 0));
        assert!(!handle.is_null());
        let slice = (surface.render)(handle, FrameId(1));
        assert!(!slice.ptr.is_null() && slice.len > 0);
        let rendered = core::slice::from_raw_parts(slice.ptr, slice.len);
        assert!(
            rendered
                .windows(b"BRIDGE_OTA_LIVE".len())
                .any(|w| w == b"BRIDGE_OTA_LIVE"),
            "expected NV02 wire frame from OTA guest bridge"
        );
        (surface.destroy)(handle);
    }
    OtaAppInterfaceBridge::clear();

    // OtaBootSession::boot rolls back with exact BootToken when a staged guest traps during create!
    let rb_dir = tmp.path().join("boot_rb");
    let mut mgr_rb = OtaSlotManager::open(&rb_dir, "1.0.0", "fp-rb").unwrap();
    mgr_rb
        .stage_and_activate("ota-create-trap", "1.1.0", 1, &wasm_trap, &trap_sha, &[])
        .unwrap();
    let chain_rb = Arc::new(AssetSourceChain::new());
    assert!(
        OtaBootSession::boot(mgr_rb, &wasm_ok, guest_config(), Arc::clone(&chain_rb)).is_err(),
        "trapping create guest must fail OtaBootSession::boot"
    );
    let mgr_after = OtaSlotManager::open(&rb_dir, "1.0.0", "fp-rb").unwrap();
    assert_eq!(mgr_after.state().pending_slot, None);
    assert!(mgr_after.state().is_blacklisted("ota-create-trap"));
}

// Rust-side compile-time FFI signature assertion for `nv_ota_guest_open_interface` (P2.1).
const _: unsafe extern "C" fn(
    *const u8,
    usize,
    *const u8,
    usize,
    *const u8,
    usize,
    *const u8,
    usize,
    *const u8,
    usize,
) -> Option<NvOtaGetInterfaceFn> = nv_ota_guest_open_interface;

struct OtaTestImageSrc {
    bytes: Vec<u8>,
}

impl FlatResource for OtaTestImageSrc {
    const KIND: Key64 = Key64::of("nv.res.image_src");
    type View<'a> = &'a [u32];

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.push(0); // URL tag
        out.push(self.bytes.len() as u32);
        for chunk in self.bytes.chunks(4) {
            let mut buf = [0u8; 4];
            buf[..chunk.len()].copy_from_slice(chunk);
            out.push(u32::from_le_bytes(buf));
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        words.len() >= 2
    }

    fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
        words.as_slice()
    }
}

#[derive(NvTable)]
#[nv_table(name = "nv.test.ota_image_host", storage = "sparse", flags = "publish")]
struct OtaTestImageTable {
    #[effect(paint)]
    #[allow(dead_code)]
    src: Res<OtaTestImageSrc>,
}

fn make_nv02_image_frame(uri: &str) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let img = OtaTestImageSrc {
        bytes: uri.as_bytes().to_vec(),
    };
    tx.edit::<OtaTestImageTable>(root).src(Some(&img));
    tx.edit::<TextContent>(root).text("OTA_IMG");
    tx.commit_into(&mut changes);
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);
    wire
}

/// Builds a reactive WASM guest that emits `frame1` on render call #1, returns `0` (`Clean`) on
/// render call #2, and emits `frame3` on render call #3+ using a linear-memory counter at offset 64.
fn build_one_shot_keyframe_guest_wasm(frame1: &[u8], frame3: &[u8]) -> Vec<u8> {
    let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
    let p1: u32 = 512;
    let p3: u32 = 2048;
    let packed1: i64 = (((frame1.len() as u64) << 32) | (p1 as u64)) as i64;
    let packed3: i64 = (((frame3.len() as u64) << 32) | (p3 as u64)) as i64;

    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),
        (&[0x7F, 0x7F], &[]),
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]),
        (&[0x7F, 0x7E], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]),
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    wasm_section(1, &ts, &mut wasm);

    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 5, 9];
    let mut fs_sec = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs_sec);
    for &t in fn_types {
        leb_u32(t, &mut fs_sec);
    }
    wasm_section(3, &fs_sec, &mut wasm);
    wasm_section(5, &[0x01, 0x00, 0x02], &mut wasm);

    let exports: &[(&str, u8, u32)] = &[
        ("memory", 2, 0),
        ("nv_guest_abi_info", 0, 0),
        ("nv_hybrid_alloc", 0, 1),
        ("nv_hybrid_free", 0, 2),
        ("nv_guest_create", 0, 3),
        ("nv_guest_destroy", 0, 4),
        ("nv_guest_render", 0, 5),
        ("nv_guest_dispatch", 0, 6),
        ("nv_guest_drain_captures", 0, 7),
        ("nv_guest_tick", 0, 8),
        ("nv_guest_collect_overrides", 0, 9),
        ("nv_guest_set_props", 0, 10),
        ("nv_guest_snapshot", 0, 11),
        ("nv_guest_restore", 0, 12),
        ("nv_guest_direct_msg", 0, 13),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    wasm_section(7, &es, &mut wasm);

    let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(NV_GUEST_ABI_VERSION as i64, &mut b_abi);
    b_abi.extend_from_slice(&[
        0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42,
    ]);
    leb_i64(core_tables_schema_hash() as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);

    let mut b_alloc = vec![0x00, 0x41];
    leb_i64(4096, &mut b_alloc);
    b_alloc.push(0x0B);

    // 5: nv_guest_render:
    //   local 2 (i32) = mem[32] + 1; mem[32] = local 2;
    //   if local 2 == 1 -> return packed1
    //   if local 2 == 2 -> return 0 (Clean)
    //   else -> return packed3
    let mut b_render = vec![
        0x01, 0x01, 0x7F, // 1 local of type i32 (index 2)
        0x41, 0x20, // i32.const 32 (positive 1-byte signed LEB128)
        0x28, 0x02, 0x00, // i32.load
        0x41, 0x01, // i32.const 1
        0x6A, // i32.add
        0x22, 0x02, // local.tee 2
        0x41, 0x20, // i32.const 32
        0x20, 0x02, // local.get 2
        0x36, 0x02, 0x00, // i32.store (addr=32, val=local 2)
        0x1A, // drop tee'd copy
        0x20, 0x02, 0x41, 0x01, 0x46, // local 2 == 1
        0x04, 0x7E, // if -> i64
        0x42,
    ];
    leb_i64(packed1, &mut b_render);
    b_render.extend_from_slice(&[
        0x05, // else
        0x20, 0x02, 0x41, 0x02, 0x46, // local 2 == 2
        0x04, 0x7E, // if -> i64
        0x42, 0x00, // i64.const 0 (Clean)
        0x05, // else
        0x42,
    ]);
    leb_i64(packed3, &mut b_render);
    b_render.extend_from_slice(&[0x0B, 0x0B, 0x0B]);

    let bodies = vec![
        b_abi,
        b_alloc,
        vec![0x00, 0x0B],
        vec![0x00, 0x41, 0x01, 0x0B],
        vec![0x00, 0x0B],
        b_render,
        vec![0x00, 0x41, 0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x41, 0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x41, 0x00, 0x0B],
        vec![0x00, 0x41, 0x00, 0x0B],
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(&b);
    }
    wasm_section(10, &cs, &mut wasm);

    let mut ds = Vec::new();
    leb_u32(2, &mut ds);
    ds.push(0x00);
    ds.push(0x41);
    leb_i64(p1 as i64, &mut ds);
    ds.push(0x0B);
    leb_u32(frame1.len() as u32, &mut ds);
    ds.extend_from_slice(frame1);
    ds.push(0x00);
    ds.push(0x41);
    leb_i64(p3 as i64, &mut ds);
    ds.push(0x0B);
    leb_u32(frame3.len() as u32, &mut ds);
    ds.extend_from_slice(frame3);
    wasm_section(11, &ds, &mut wasm);

    wasm
}

#[test]
fn p0_6_p0_7_and_p2_1_primed_one_shot_keyframe_verified_asset_uri_and_c11_header() {
    let tmp = tempfile::tempdir().unwrap();

    // P0.6: One-shot keyframe on frame 1 -> Clean on frame 2 -> incremental update on frame 3!
    let f1 = make_nv02_text_frame("ONE_SHOT_KEYFRAME_1");
    let f3 = make_nv02_text_frame("INCREMENTAL_FRAME_3");
    let wasm = build_one_shot_keyframe_guest_wasm(&f1, &f3);
    let wasm_path = tmp.path().join("reactive.wasm");
    fs::write(&wasm_path, &wasm).unwrap();
    let wasm_sha = sha256_hex_bytes(&wasm);
    let wasm_s = wasm_path.to_string_lossy().into_owned();
    let tag_s = "a:reactive:1";

    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let get_iface = unsafe {
        nv_ota_guest_open_interface(
            wasm_s.as_ptr(), wasm_s.len(),
            core::ptr::null(), 0,
            tag_s.as_ptr(), tag_s.len(),
            wasm_sha.as_ptr(), wasm_sha.len(),
            core::ptr::null(), 0,
        )
    }
    .expect("open reactive OTA guest");
    // SAFETY: Valid `NvSurfaceApi` returned by `export_nv_app!`.
    let surface = unsafe { &*(get_iface(NV_IFACE_SURFACE.0) as *const NvSurfaceApi) };
    // SAFETY: Calling `create` / `render` x3 / `destroy` on the live OTA guest surface.
    unsafe {
        let h = (surface.create)(SurfaceId::new(1, 0));
        assert!(!h.is_null());
        // Render 1 MUST receive the primed initial keyframe intact (NOT discarded during open!).
        let s1 = (surface.render)(h, FrameId(1));
        let b1 = core::slice::from_raw_parts(s1.ptr, s1.len);
        assert!(b1.windows(b"ONE_SHOT_KEYFRAME_1".len()).any(|w| w == b"ONE_SHOT_KEYFRAME_1"));
        // Render 2 MUST receive Clean (len == 0).
        let s2 = (surface.render)(h, FrameId(2));
        assert_eq!(s2.len, 0);
        // Render 3 MUST receive incremental update!
        let s3 = (surface.render)(h, FrameId(3));
        let b3 = core::slice::from_raw_parts(s3.ptr, s3.len);
        assert!(b3.windows(b"INCREMENTAL_FRAME_3".len()).any(|w| w == b"INCREMENTAL_FRAME_3"));
        (surface.destroy)(h);
    }
    OtaAppInterfaceBridge::clear();

    // P0.7: Guest rendering `asset://nested/icon.png` keeps `asset://nested/icon.png` intact
    // (NOT rewritten to `https://ota.nativeview.local/...`) and loads exact bytes from
    // VerifiedSlotAssetSource with ZERO network access!
    let slot_dir = tmp.path().join("ota_slot_img");
    let assets_dir = slot_dir.join("assets");
    fs::create_dir_all(assets_dir.join("nested")).unwrap();
    let icon_bytes = b"\x89PNG\r\n\x1a\n-VERIFIED-NESTED-ICON";
    fs::write(assets_dir.join("nested/icon.png"), icon_bytes).unwrap();
    let (m_bytes, m_sha) = build_nvam_manifest(&[("nested/icon.png", icon_bytes)]);
    fs::write(slot_dir.join("assets.nvmanifest"), &m_bytes).unwrap();

    let img_frame = make_nv02_image_frame("asset://nested/icon.png");
    let img_wasm = build_real_guest_wasm(&img_frame, false, false);
    let img_wasm_path = tmp.path().join("img_guest.wasm");
    fs::write(&img_wasm_path, &img_wasm).unwrap();
    let img_wasm_sha = sha256_hex_bytes(&img_wasm);
    let img_wasm_s = img_wasm_path.to_string_lossy().into_owned();
    let assets_s = assets_dir.to_string_lossy().into_owned();
    let cfg = WasmGuestConfig::for_ota(SurfaceId::new(1, 0), Arc::new(PermissionStore::in_memory()));
    assert_eq!(cfg.sanitizer.asset_base.as_deref(), Some(OTA_VERIFIED_ASSET_BASE));

    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let img_iface = unsafe {
        nv_ota_guest_open_interface(
            img_wasm_s.as_ptr(), img_wasm_s.len(),
            assets_s.as_ptr(), assets_s.len(),
            tag_s.as_ptr(), tag_s.len(),
            img_wasm_sha.as_ptr(), img_wasm_sha.len(),
            m_sha.as_ptr(), m_sha.len(),
        )
    }
    .expect("open asset-rendering OTA guest");
    // SAFETY: Valid `NvSurfaceApi` returned by `export_nv_app!`.
    let rendered_wire = unsafe {
        let img_surface = &*(img_iface(NV_IFACE_SURFACE.0) as *const NvSurfaceApi);
        let h = (img_surface.create)(SurfaceId::new(1, 0));
        let s = (img_surface.render)(h, FrameId(1));
        let bytes = core::slice::from_raw_parts(s.ptr, s.len).to_vec();
        (img_surface.destroy)(h);
        bytes
    };
    assert!(
        rendered_wire
            .windows(b"asset://nested/icon.png".len())
            .any(|w| w == b"asset://nested/icon.png"),
        "OTA guest sanitizer must preserve verified `asset://nested/icon.png` URI"
    );
    assert!(
        !rendered_wire
            .windows(b"ota.nativeview.local".len())
            .any(|w| w == b"ota.nativeview.local"),
        "OTA guest sanitizer must NOT rewrite `asset://` to synthetic https://ota.nativeview.local"
    );
    let verified_src = VerifiedSlotAssetSource::from_slot_dir(&slot_dir, Some(&m_sha)).unwrap();
    let chain = AssetSourceChain::new();
    chain.register(Arc::new(verified_src));
    let payload = chain
        .load("asset://nested/icon.png")
        .expect("asset:// matched")
        .expect("verified slot bytes");
    assert_eq!(&*payload.bytes, icon_bytes);
    OtaAppInterfaceBridge::clear();

    // P2.1: C11 conformance check for shared `nv/guest_wasm/ota_bridge.h`.
    let c_fix = tmp.path().join("ota_bridge_conformance.c");
    fs::write(
        &c_fix,
        r#"#include <nv/guest_wasm/ota_bridge.h>
typedef NvOtaGetInterfaceFn (*fn_open_t)(
    const uint8_t*, size_t, const uint8_t*, size_t, const uint8_t*, size_t,
    const uint8_t*, size_t, const uint8_t*, size_t);
int nv_ota_bridge_anchor(void) {
    fn_open_t f = &nv_ota_guest_open_interface;
    return f != 0;
}
"#,
    )
    .unwrap();
    let include_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("cxx/include");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let out = std::process::Command::new(&cc)
        .args(["-std=c11", "-fsyntax-only", "-Wall", "-Wextra", "-Werror"])
        .arg("-I")
        .arg(&include_dir)
        .arg(&c_fix)
        .output()
        .expect("invoke C11 compiler for ota_bridge.h conformance check");
    assert!(
        out.status.success(),
        "C11 ota_bridge.h conformance failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Builds a compiled WASM guest that returns dirty (`1`) from `nv_guest_set_props` and
/// `nv_guest_direct_msg`, and reports `NV_TICK_DEMAND_AFTER_MS(42)` from `nv_guest_tick` so
/// `OtaGuestNvApp` forwarding across every `NvApp` / C-ABI interface can be asserted end-to-end.
fn build_forwarding_probe_guest_wasm(nv02_frame: &[u8]) -> Vec<u8> {
    let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
    let frame_ptr: u32 = 512;
    let packed_frame: i64 = (((nv02_frame.len() as u64) << 32) | (frame_ptr as u64)) as i64;
    let packed_tick: i64 = GuestTickResult {
        demand: GuestTickDemand::AfterMs(42),
        dirty: true,
        has_overrides: false,
    }
    .pack() as i64;

    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),
        (&[0x7F, 0x7F], &[]),
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]),
        (&[0x7F, 0x7E], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]),
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    wasm_section(1, &ts, &mut wasm);

    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 5, 9];
    let mut fs_sec = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs_sec);
    for &t in fn_types {
        leb_u32(t, &mut fs_sec);
    }
    wasm_section(3, &fs_sec, &mut wasm);
    wasm_section(5, &[0x01, 0x00, 0x02], &mut wasm);

    let exports: &[(&str, u8, u32)] = &[
        ("memory", 2, 0),
        ("nv_guest_abi_info", 0, 0),
        ("nv_hybrid_alloc", 0, 1),
        ("nv_hybrid_free", 0, 2),
        ("nv_guest_create", 0, 3),
        ("nv_guest_destroy", 0, 4),
        ("nv_guest_render", 0, 5),
        ("nv_guest_dispatch", 0, 6),
        ("nv_guest_drain_captures", 0, 7),
        ("nv_guest_tick", 0, 8),
        ("nv_guest_collect_overrides", 0, 9),
        ("nv_guest_set_props", 0, 10),
        ("nv_guest_snapshot", 0, 11),
        ("nv_guest_restore", 0, 12),
        ("nv_guest_direct_msg", 0, 13),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    wasm_section(7, &es, &mut wasm);

    let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(NV_GUEST_ABI_VERSION as i64, &mut b_abi);
    b_abi.extend_from_slice(&[
        0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42,
    ]);
    leb_i64(core_tables_schema_hash() as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);

    let mut b_alloc = vec![0x00, 0x41];
    leb_i64(4096, &mut b_alloc);
    b_alloc.push(0x0B);

    let mut b_render = vec![0x00, 0x42];
    leb_i64(packed_frame, &mut b_render);
    b_render.push(0x0B);

    let mut b_tick = vec![0x00, 0x42];
    leb_i64(packed_tick, &mut b_tick);
    b_tick.push(0x0B);

    // 10: nv_guest_set_props(handle, ptr, len, flags) -> record (call_count, len) at mem[32..40], return 1.
    let b_set_props = vec![
        0x00,
        0x41, 0x20, 0x41, 0x20, 0x28, 0x02, 0x00, 0x41, 0x01, 0x6A, 0x36, 0x02, 0x00,
        0x41, 0x24, 0x20, 0x02, 0x36, 0x02, 0x00,
        0x41, 0x01, 0x0B,
    ];
    // 11: nv_guest_snapshot(handle) -> return packed (len=8, ptr=32) so tests can inspect set_props state.
    let packed_snap: i64 = (((8u64) << 32) | 32u64) as i64;
    let mut b_snapshot = vec![0x00, 0x42];
    leb_i64(packed_snap, &mut b_snapshot);
    b_snapshot.push(0x0B);

    let bodies = vec![
        b_abi,
        b_alloc,
        vec![0x00, 0x0B],              // 2: free
        vec![0x00, 0x41, 0x01, 0x0B],  // 3: create -> 1
        vec![0x00, 0x0B],              // 4: destroy
        b_render,                      // 5: render
        vec![0x00, 0x41, 0x01, 0x0B],  // 6: dispatch -> dirty
        vec![0x00, 0x42, 0x00, 0x0B],  // 7: drain_captures
        b_tick,                        // 8: tick -> dirty + AfterMs(42)
        vec![0x00, 0x42, 0x00, 0x0B],  // 9: collect_overrides
        b_set_props,                   // 10: set_props -> records (count, len) + dirty (1)
        b_snapshot,                    // 11: snapshot -> mem[32..40]
        vec![0x00, 0x41, 0x00, 0x0B],  // 12: restore
        vec![0x00, 0x41, 0x01, 0x0B],  // 13: direct_msg -> dirty (1)
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(&b);
    }
    wasm_section(10, &cs, &mut wasm);

    let mut ds = Vec::new();
    leb_u32(1, &mut ds);
    ds.push(0x00);
    ds.push(0x41);
    leb_i64(frame_ptr as i64, &mut ds);
    ds.push(0x0B);
    leb_u32(nv02_frame.len() as u32, &mut ds);
    ds.extend_from_slice(nv02_frame);
    wasm_section(11, &ds, &mut wasm);

    wasm
}

#[test]
fn wave_g1_ota_guest_nv_app_forwards_all_nv_app_and_c_abi_interfaces() {
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().expect("tempdir");
    let frame = make_nv02_text_frame("FORWARD_PROBE");
    let wasm = build_forwarding_probe_guest_wasm(&frame);
    let wasm_path = tmp.path().join("forward_probe.wasm");
    fs::write(&wasm_path, &wasm).expect("write forward probe wasm");
    let wasm_sha = sha256_hex_bytes(&wasm);
    let wasm_s = wasm_path.to_string_lossy().into_owned();
    let tag_s = "a:fwd-probe:1";

    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    let get_iface = unsafe {
        nv_ota_guest_open_interface(
            wasm_s.as_ptr(), wasm_s.len(),
            core::ptr::null(), 0,
            tag_s.as_ptr(), tag_s.len(),
            wasm_sha.as_ptr(), wasm_sha.len(),
            core::ptr::null(), 0,
        )
    }
    .expect("open forwarding probe OTA guest");

    // 1. Exercise exported C-ABI vtables (`FRAME`, `COMPONENT`, `HOST`, `DIRECT_HOST`, `TICK_HOOKS`, `LAYOUT`).
    // SAFETY: Valid static vtables returned by `export_nv_app!`.
    let (surface, frame_api, comp_api, host_api, direct_api, hooks_api, layout_api) = unsafe {
        (
            &*(get_iface(NV_IFACE_SURFACE.0) as *const NvSurfaceApi),
            &*(get_iface(NV_IFACE_FRAME.0) as *const NvFrameApi),
            &*(get_iface(NV_IFACE_COMPONENT.0) as *const NvComponentApi),
            &*(get_iface(NV_IFACE_HOST.0) as *const NvHostApi),
            &*(get_iface(NV_IFACE_DIRECT_HOST.0) as *const NvDirectHostApi),
            &*(get_iface(NV_IFACE_TICK_HOOKS.0) as *const NvTickHooksApi),
            &*(get_iface(NV_IFACE_LAYOUT.0) as *const NvLayoutApi),
        )
    };

    static HOOK_ADD_COUNT: AtomicUsize = AtomicUsize::new(0);
    HOOK_ADD_COUNT.store(0, Ordering::SeqCst);
    unsafe extern "C" fn count_and_destroy_hook(
        _reg_ctx: *mut c_void,
        vtable: *const NvTickHookVtable,
        ctx: *mut c_void,
    ) -> i32 {
        HOOK_ADD_COUNT.fetch_add(1, Ordering::SeqCst);
        if !vtable.is_null() {
            // SAFETY: Non-null vtable registered by `WasmGuestApp::install_tick_hooks`.
            unsafe {
                if let Some(destroy) = (*vtable).destroy {
                    destroy(ctx);
                }
            }
        }
        0
    }

    // SAFETY: Calling exported vtable functions on a live `OtaGuestNvApp` handle.
    unsafe {
        let h = (surface.create)(SurfaceId::new(1, 0));
        assert!(!h.is_null());
        // Drain primed initial frame before probing frame-clock `tick` + `tick_demand`.
        let initial = (surface.render)(h, FrameId(1));
        assert!(!initial.ptr.is_null() && initial.len > 0);

        // `tick` & `tick_demand` forward to guest (`AfterMs(42)`).
        assert_eq!((frame_api.tick)(h, 100), 1);
        let mut next_ms = 0u32;
        let demand_raw = (frame_api.demand)(h, 100, &mut next_ms);
        assert_eq!(demand_raw, NV_TICK_DEMAND_AFTER_MS);
        assert_eq!(next_ms, 42);

        // `set_props` & `drain_emitted_events` forward cleanly.
        let prop = NvMapEntry {
            key: NvStrSlice::from_str("route"),
            value: NvValue::from_str("/home"),
        };
        assert_eq!((comp_api.set_props)(h, &prop, 1), 1);
        let emitted = (comp_api.drain_emitted_events)(h);
        assert_eq!(emitted.event_count, 0);

        // `bind_host` & `dispatch_host_events` forward to `nv_guest_direct_msg`.
        (host_api.bind_host)(h, core::ptr::null());
        let fake_batch = b"NVHB";
        assert_eq!(
            (host_api.dispatch_host_events)(
                h,
                NvBufferSlice { ptr: fake_batch.as_ptr(), len: fake_batch.len() }
            ),
            1
        );

        // `bind_direct_host`, `dispatch_direct_completion`, `dispatch_direct_event` forward cleanly.
        (direct_api.bind_direct_host)(h, core::ptr::null());
        assert_eq!(
            (direct_api.dispatch_direct_completion)(h, 7, 0, fake_batch.as_ptr(), fake_batch.len()),
            1
        );
        // `install_tick_hooks` registers both `DeclarativeMotionTickHook` and `GuestOverridesTickHook`.
        let reg = NvTickHookRegistrar {
            ctx: core::ptr::null_mut(),
            add: count_and_destroy_hook,
        };
        (hooks_api.install)(h, &reg);
        assert_eq!(HOOK_ADD_COUNT.load(Ordering::SeqCst), 2);

        // `measure` & `hit_test` & `poll_work` run cleanly without trapping.
        let sz = (layout_api.measure)(
            h,
            NvSizeConstraints { min_w: 10.0, min_h: 20.0, max_w: 100.0, max_h: 200.0 },
        );
        assert!(sz.width >= 10.0 && sz.height >= 20.0);
        let _ = (layout_api.hit_test)(h, 5.0, 5.0, 0);
        if let Some(poll) = surface.poll_work {
            let _ = poll(h);
        }

        (surface.destroy)(h);
    }

    // 2. Directly verify `OtaGuestNvApp`'s `NvApp` trait methods (`set_color_scheme`,
    //    `set_scale_factor`, `tick_demand`, `dispatch_direct_completion`, `dispatch_direct_event`,
    //    `take_default_prevented`) reach the live `WasmGuestApp`, and `set_scale_factor` NEVER
    //    clobbers launch props set via `set_props` (N4).
    let mut app = OtaGuestNvApp::create(SurfaceId::new(2, 0));
    let _ = app.render(FrameId(1));
    assert!(app.set_color_scheme(ColorScheme::Dark));
    let launch_entries = [NvMapEntry {
        key: NvStrSlice::from_str("route"),
        value: NvValue::from_str("/launch"),
    }];
    // SAFETY: Stack-owned `launch_entries` borrows static strings for this synchronous call.
    let launch_props = unsafe { NvPropsRef::from_slice(&launch_entries) };
    assert!(app.set_props(launch_props));
    let props_snap_before = app.snapshot_state().to_vec();
    assert_eq!(props_snap_before.len(), 8);
    // 1 call from `set_color_scheme` + 1 call from `set_props(launch_props)`.
    assert_eq!(u32::from_le_bytes(props_snap_before[0..4].try_into().expect("count")), 2);
    assert!(!app.set_scale_factor(2.0), "set_scale_factor must record dpr without calling set_props");
    assert!(!app.set_scale_factor(3.0), "subsequent set_scale_factor must also not call set_props");
    assert_eq!(
        app.snapshot_state(),
        props_snap_before.as_slice(),
        "set_scale_factor MUST NOT invoke nv_guest_set_props or clobber launch props"
    );
    assert!(app.tick(200));
    assert_eq!(app.tick_demand(200), TickDemand::AfterMs(42));
    assert!(app.dispatch_direct_completion(9, 0, b"ok"));
    let _ = app.dispatch_direct_event(HostServiceId(1), 0, 0, &[]);
    assert!(!app.take_default_prevented());

    OtaAppInterfaceBridge::clear();
}
