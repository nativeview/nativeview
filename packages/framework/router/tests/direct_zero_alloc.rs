//! Zero-allocation steady-state wire dispatch guard and end-to-end EXT-3/EXT-4/EXT-6 tests
//! for `nativeview-router`'s `impl = "rust"` Direct-FFI dispatcher.

use core::ffi::c_void;
use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode, SliceWriter, TransportError};
use nativeview_abi::{
    set_rust_module_event_sink, HostServiceId, NvDirectEventSink, SurfaceToken,
};
use nativeview_router::spec::wire::dispatch_router_wire;
use nativeview_router::spec::{
    DeepLinkConfig, DeepLinkOriginKind, ExtractedDeepLink, GuardRule, GuardRuleAction, NavPacket,
    NavigationAction, NavigationCheckResult, RoutePattern, RouteSnapshot, RouterHandle,
    NV_MOD_ROUTER_EVENT_ROUTE_CHANGED, NV_MOD_ROUTER_METHOD_APPLY_DEEP_LINK,
    NV_MOD_ROUTER_METHOD_CAN_GO_BACK, NV_MOD_ROUTER_METHOD_CAN_GO_FORWARD,
    NV_MOD_ROUTER_METHOD_CHECK_NAVIGATION, NV_MOD_ROUTER_METHOD_CREATE_ROUTER,
    NV_MOD_ROUTER_METHOD_CURRENT, NV_MOD_ROUTER_METHOD_DECODE_NAV_PACKET,
    NV_MOD_ROUTER_METHOD_DESTROY_ROUTER, NV_MOD_ROUTER_METHOD_DISMISS_MODAL,
    NV_MOD_ROUTER_METHOD_ENCODE_NAV_PACKET, NV_MOD_ROUTER_METHOD_EXTRACT_DEEP_LINK,
    NV_MOD_ROUTER_METHOD_GO, NV_MOD_ROUTER_METHOD_LIVE_ROUTER_COUNT,
    NV_MOD_ROUTER_METHOD_OPEN_MODAL, NV_MOD_ROUTER_METHOD_POP,
    NV_MOD_ROUTER_METHOD_POP_TO_ROOT, NV_MOD_ROUTER_METHOD_PUSH, NV_MOD_ROUTER_METHOD_REPLACE,
    NV_MOD_ROUTER_METHOD_SET_GUARD_RULES, NV_MOD_ROUTER_METHOD_STACK_DEPTH,
    NV_MOD_ROUTER_SERVICE_ID,
};
use nativeview_router::DirectRouterEngine;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static TEST_LOCK: Mutex<()> = Mutex::new(());
static ROUTE_EVENTS: Mutex<Vec<(u64, NavigationAction, RouteSnapshot, u32)>> =
    Mutex::new(Vec::new());

unsafe extern "C" fn capture_route_event_sink(
    _ctx: *mut c_void,
    _surface: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    payload_ptr: *const u8,
    payload_len: usize,
) -> i32 {
    if service_id != NV_MOD_ROUTER_SERVICE_ID || event_id != NV_MOD_ROUTER_EVENT_ROUTE_CHANGED {
        return 0;
    }
    let slice = if payload_ptr.is_null() || payload_len == 0 {
        &[]
    } else {
        // SAFETY: Valid payload slice passed synchronously by generated `emit_router_route_changed`.
        unsafe { core::slice::from_raw_parts(payload_ptr, payload_len) }
    };
    let mut r = ByteReader::new(slice);
    if let (Ok(rid), Ok(act), Ok(snap)) = (
        u64::decode(&mut r),
        NavigationAction::decode(&mut r),
        RouteSnapshot::decode(&mut r),
    ) {
        ROUTE_EVENTS
            .lock()
            .expect("lock route events")
            .push((rid, act, snap, flags));
    }
    0
}

fn call_wire<T: NvDecode>(
    engine: &mut DirectRouterEngine,
    method_id: u32,
    req: &[u8],
) -> Result<T, TransportError> {
    let mut decoded: Option<T> = None;
    dispatch_router_wire(engine, method_id, req, |reply| {
        let mut r = ByteReader::new(reply);
        decoded = Some(T::decode(&mut r).expect("decode reply"));
        r.finish().expect("trailing reply bytes");
    })?;
    Ok(decoded.expect("reply delivered"))
}

fn call_wire_bytes(
    engine: &mut DirectRouterEngine,
    method_id: u32,
    req: &[u8],
) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    dispatch_router_wire(engine, method_id, req, |reply| {
        out = reply.to_vec();
    })?;
    Ok(out)
}

#[test]
fn direct_router_wire_zero_alloc_and_full_navigation_lifecycle() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    ROUTE_EVENTS.lock().unwrap().clear();

    // Positive probe: verify CountingAlloc detects an intentional heap allocation.
    let (_, probe_allocs) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        black_box(v.capacity())
    });
    assert!(probe_allocs > 0);

    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(capture_route_event_sink),
    });

    let mut engine = DirectRouterEngine::new();

    // 1. Create router with static, :param, and *wildcard patterns.
    let patterns = vec![
        RoutePattern {
            name: "home".to_owned(),
            pattern: "/".to_owned(),
            title: "Home".to_owned(),
        },
        RoutePattern {
            name: "login".to_owned(),
            pattern: "/login".to_owned(),
            title: "Sign In".to_owned(),
        },
        RoutePattern {
            name: "admin".to_owned(),
            pattern: "/admin/*section".to_owned(),
            title: "Admin".to_owned(),
        },
        RoutePattern {
            name: "issue".to_owned(),
            pattern: "/issues/:id".to_owned(),
            title: "Issue".to_owned(),
        },
        RoutePattern {
            name: "settings".to_owned(),
            pattern: "/settings".to_owned(),
            title: "Settings".to_owned(),
        },
    ];
    let mut w = ByteWriter::new();
    patterns.encode(&mut w).unwrap();
    "/".encode(&mut w).unwrap();
    let router: RouterHandle =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_CREATE_ROUTER, w.as_slice()).unwrap();
    let live: u32 = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_LIVE_ROUTER_COUNT, &[]).unwrap();
    assert_eq!(live, 1);

    // Retained snapshot event emitted on creation (flag bit 0 = retained).
    {
        let evs = ROUTE_EVENTS.lock().unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].1, NavigationAction::Snapshot);
        assert_eq!(evs[0].3 & 1, 1, "route_changed must carry retained flag");
    }

    // 2. Push / params / query / fragment / modal / go / pop_to_root.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/issues/42?tab=comments#top".encode(&mut w).unwrap();
    let snap: RouteSnapshot = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_PUSH, w.as_slice()).unwrap();
    assert_eq!(snap.pattern_name, "issue");
    assert_eq!(snap.params.len(), 1);
    assert_eq!(snap.params[0].key, "id");
    assert_eq!(snap.params[0].value, "42");
    assert_eq!(snap.query[0].key, "tab");
    assert_eq!(snap.query[0].value, "comments");
    assert_eq!(snap.fragment.as_deref(), Some("top"));
    assert!(snap.can_go_back);
    assert_eq!(snap.depth, 2);

    // Replace + modal open/dismiss.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/settings".encode(&mut w).unwrap();
    let m_open: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_OPEN_MODAL, w.as_slice()).unwrap();
    assert_eq!(m_open.active_modal_uri.as_deref(), Some("/settings"));

    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    let m_closed: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_DISMISS_MODAL, w.as_slice()).unwrap();
    assert!(m_closed.active_modal_uri.is_none());

    // 3. EXT-6 declarative guard rules (redirect + block + non-mutating pre-check).
    let rules = vec![
        GuardRule {
            match_pattern: "admin".to_owned(),
            match_path_prefix: String::new(),
            action: GuardRuleAction::Redirect,
            redirect_uri: "/login".to_owned(),
        },
        GuardRule {
            match_pattern: "settings".to_owned(),
            match_path_prefix: String::new(),
            action: GuardRuleAction::Block,
            redirect_uri: String::new(),
        },
    ];
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    rules.encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_SET_GUARD_RULES, w.as_slice()).unwrap();

    // Pre-check `/admin/users` -> Redirect to `/login` without mutating stack.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/admin/users".encode(&mut w).unwrap();
    let check: NavigationCheckResult =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_CHECK_NAVIGATION, w.as_slice()).unwrap();
    assert_eq!(check.decision, GuardRuleAction::Redirect);
    assert_eq!(check.resolved_uri, "/login");
    assert_eq!(check.redirect_hops, 1);

    // Pre-check `/settings` -> Block.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/settings".encode(&mut w).unwrap();
    let blocked: NavigationCheckResult =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_CHECK_NAVIGATION, w.as_slice()).unwrap();
    assert_eq!(blocked.decision, GuardRuleAction::Block);

    // Actual push `/admin/users` redirects to `/login`; push `/settings` fails with PermissionDenied.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/admin/users".encode(&mut w).unwrap();
    let redirected: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_PUSH, w.as_slice()).unwrap();
    assert_eq!(redirected.uri, "/login");
    assert_eq!(redirected.pattern_name, "login");

    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/settings".encode(&mut w).unwrap();
    assert!(call_wire::<RouteSnapshot>(&mut engine, NV_MOD_ROUTER_METHOD_PUSH, w.as_slice()).is_err());

    // History navigation: go(-1), go(1), replace, pop, pop_to_root.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    (-1i32).encode(&mut w).unwrap();
    let back: RouteSnapshot = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_GO, w.as_slice()).unwrap();
    assert!(back.can_go_forward);

    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    1i32.encode(&mut w).unwrap();
    let fwd: RouteSnapshot = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_GO, w.as_slice()).unwrap();
    assert_eq!(fwd.uri, "/login");

    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    "/issues/99".encode(&mut w).unwrap();
    let rep: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_REPLACE, w.as_slice()).unwrap();
    assert_eq!(rep.uri, "/issues/99");

    // 4. Deep-link extraction + apply_deep_link.
    let dl_cfg = DeepLinkConfig {
        schemes: vec!["nv".to_owned()],
        scheme_hosts: vec!["app".to_owned()],
        universal_hosts: vec!["app.example.com".to_owned()],
        allow_http: false,
        allow_web_paths: true,
        base_prefix: Some("/v1".to_owned()),
        require_base_prefix: false,
    };
    let mut w = ByteWriter::new();
    dl_cfg.encode(&mut w).unwrap();
    "https://app.example.com/v1/issues/77?sort=asc".encode(&mut w).unwrap();
    let extracted: ExtractedDeepLink =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_EXTRACT_DEEP_LINK, w.as_slice()).unwrap();
    assert_eq!(extracted.path, "/issues/77");
    assert_eq!(extracted.origin, DeepLinkOriginKind::UniversalLink);
    assert_eq!(extracted.host.as_deref(), Some("app.example.com"));

    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    dl_cfg.encode(&mut w).unwrap();
    "nv://app/issues/88".encode(&mut w).unwrap();
    let dl_snap: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_APPLY_DEEP_LINK, w.as_slice()).unwrap();
    assert_eq!(dl_snap.uri, "/issues/88");

    // 5. NavPacket binary codec round-trip.
    let pkt = NavPacket {
        action: NavigationAction::Push,
        can_go_back: true,
        can_go_forward: false,
        is_modal: false,
        stack_depth: 3,
        active_tab_index: 0,
        uri: "/issues/88".to_owned(),
        tab_id: "main".to_owned(),
    };
    let mut w = ByteWriter::new();
    pkt.encode(&mut w).unwrap();
    let encoded_pkt =
        call_wire_bytes(&mut engine, NV_MOD_ROUTER_METHOD_ENCODE_NAV_PACKET, w.as_slice()).unwrap();
    let decoded_pkt: NavPacket =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_DECODE_NAV_PACKET, encoded_pkt.as_slice())
            .unwrap();
    assert_eq!(decoded_pkt, pkt);

    // 6. ZERO-ALLOC STEADY-STATE GUARD under CountingAlloc:
    //    `can_go_back`, `can_go_forward`, `stack_depth` must perform 0 heap allocations.
    let mut req_buf = [0u8; 32];
    let req_len = {
        let mut sw = SliceWriter::new(&mut req_buf);
        router.encode(&mut sw).unwrap();
        sw.written().len()
    };

    let mut got_back = false;
    let (_, allocs_back) = count_allocs(|| {
        dispatch_router_wire(
            &mut engine,
            NV_MOD_ROUTER_METHOD_CAN_GO_BACK,
            &req_buf[..req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_back = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_back, 0, "can_go_back must allocate 0 times");
    assert!(got_back);

    let mut got_fwd = true;
    let (_, allocs_fwd) = count_allocs(|| {
        dispatch_router_wire(
            &mut engine,
            NV_MOD_ROUTER_METHOD_CAN_GO_FORWARD,
            &req_buf[..req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_fwd = bool::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_fwd, 0, "can_go_forward must allocate 0 times");
    assert!(!got_fwd);

    let mut got_depth = 0u32;
    let (_, allocs_depth) = count_allocs(|| {
        dispatch_router_wire(
            &mut engine,
            NV_MOD_ROUTER_METHOD_STACK_DEPTH,
            &req_buf[..req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_depth = u32::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_depth, 0, "stack_depth must allocate 0 times");
    assert!(got_depth >= 2);

    // Pop & pop_to_root & current.
    let mut w = ByteWriter::new();
    router.encode(&mut w).unwrap();
    let _: RouteSnapshot = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_POP, w.as_slice()).unwrap();
    let root: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_POP_TO_ROOT, w.as_slice()).unwrap();
    assert_eq!(root.uri, "/");
    let cur: RouteSnapshot =
        call_wire(&mut engine, NV_MOD_ROUTER_METHOD_CURRENT, w.as_slice()).unwrap();
    assert_eq!(cur.uri, "/");

    // 7. Destroy router + double-close / use-after-close rejection.
    let (): () = call_wire(&mut engine, NV_MOD_ROUTER_METHOD_DESTROY_ROUTER, w.as_slice()).unwrap();
    assert!(call_wire::<()>(&mut engine, NV_MOD_ROUTER_METHOD_DESTROY_ROUTER, w.as_slice()).is_err());
    assert!(
        call_wire::<RouteSnapshot>(&mut engine, NV_MOD_ROUTER_METHOD_CURRENT, w.as_slice()).is_err()
    );

    set_rust_module_event_sink(NvDirectEventSink::EMPTY);
}
