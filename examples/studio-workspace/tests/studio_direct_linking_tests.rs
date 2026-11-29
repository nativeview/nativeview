//! Studio Slice 1 Direct-FFI `nve-linking`: launch `initial_url()`, live URL events, and the external URL guard.

#![cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]

mod common;
mod direct_services;

use direct_services::*;

#[test]
fn linking_pending_queue_is_loss_free_across_unbound_and_unmounted_windows_without_duplicates() {
    register_studio_tables();
    let default_env = nve_studio_workspace::StudioSystemEnv::default();
    let host = FullMockDirectEnv::new(default_env.theme, default_env.locale);
    let view = |m: &StudioWorkspaceModule| m.state_snapshot().current.active_view;
    let queue_empty = |h: &FullMockDirectEnv| h.linking.take_pending_url().unwrap().is_none();

    // Cold start: launch URL plus a second URL arrive before any binding; bind drains both FIFO.
    host.linking.set_initial_url(Some("nve-studio://doc/2".into()));
    host.linking.enqueue_pending_url("nve-studio://channel/engineering").expect("enqueue");
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));
    assert_eq!(view(&module), ActiveView::ChannelEngineering, "both URLs applied in order");
    assert!(queue_empty(&host), "bind must drain the whole queue");

    let mut rep = make_replica(1280.0, 800.0);
    render_module_frame(&mut module, &mut rep, 1);

    // Two URLs coalesce into one drain; the second wake-up finds nothing (no duplicate routing).
    let design = encode_url_received_payload("nve-studio://channel/design").expect("url");
    let docs = encode_url_received_payload("nve-studio://doc/2").expect("url");
    host.linking.enqueue_pending_url("nve-studio://channel/design").expect("enqueue");
    host.linking.enqueue_pending_url("nve-studio://doc/2").expect("enqueue");
    assert!(module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &design));
    assert_eq!(view(&module), ActiveView::Docs);
    assert!(!module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &docs));
    assert!(!module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &design));
    assert_eq!(view(&module), ActiveView::Docs, "stale payloads must never re-route");

    // URLs queued while unbound survive and are applied exactly once on rebind.
    module.bind_direct_host(None);
    host.linking.enqueue_pending_url("nve-studio://channel/design").expect("enqueue");
    module.bind_direct_host(Some(host.direct_env()));
    assert_eq!(view(&module), ActiveView::ChannelDesign);
    assert!(queue_empty(&host));

    // Overflowing burst: the host keeps the newest MAX_PENDING_URLS; one bounded drain empties it.
    for _ in 0..MAX_PENDING_URLS {
        host.linking.enqueue_pending_url("nve-studio://doc/2").expect("enqueue");
    }
    host.linking.enqueue_pending_url("nve-studio://channel/engineering").expect("enqueue");
    assert!(module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &docs));
    assert_eq!(view(&module), ActiveView::ChannelEngineering, "newest URL wins after overflow");
    assert!(queue_empty(&host));
}

#[test]
fn linking_initial_url_silent_ignore_live_events_and_external_url_scheme_guard() {
    register_studio_tables();
    let default_env = nve_studio_workspace::StudioSystemEnv::default();
    let host = FullMockDirectEnv::new(default_env.theme, default_env.locale);
    // Cold-start with non-Studio web shell URL must be ignored silently!
    host.linking
        .set_initial_url(Some("http://127.0.0.1:8080/?app=studio".into()));
    let mut module = headless_module(SurfaceId::ROOT);
    let initial_frames = module.state_snapshot().frame_count;
    module.bind_direct_host(Some(host.direct_env()));
    let snap0 = module.state_snapshot();
    assert_eq!(snap0.current.active_view, ActiveView::Board);
    assert_eq!(snap0.frame_count, initial_frames);
    assert_eq!(snap0.last_clipboard_notice, None);

    let mut rep = make_replica(1280.0, 800.0);
    render_module_frame(&mut module, &mut rep, 1);

    // Live `EVENT_URL_RECEIVED` routes once, sets notice, and rejects duplicates & non-Studio URLs.
    let eng_url = encode_url_received_payload("nve-studio://channel/engineering").expect("url");
    host.linking.enqueue_pending_url("nve-studio://channel/engineering").expect("enqueue");
    assert!(module.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &eng_url,
    ));
    let snap1 = module.state_snapshot();
    assert_eq!(snap1.current.active_view, ActiveView::ChannelEngineering);
    assert_eq!(
        snap1.last_clipboard_notice.as_deref(),
        Some("Link -> /channels")
    );
    assert!(!module.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &eng_url,
    ));
    let bogus = encode_url_received_payload("javascript:alert(1)").expect("js url");
    host.linking.enqueue_pending_url("javascript:alert(1)").expect("enqueue");
    assert!(!module.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &bogus,
    ));

    // `open_external_url` scheme validation blocks unsafe schemes BEFORE hitting host FFI.
    let dh = Some(module.surface().direct_host());
    let slots = Some(module.host_services().slots());
    assert!(direct_host::open_external_url(dh, slots, STUDIO_EXTERNAL_DOCS_URL).is_ok());
    assert!(
        direct_host::open_external_url(dh, slots, &format!("  {STUDIO_EXTERNAL_DOCS_URL}  "))
            .is_ok()
    );
    assert!(direct_host::open_external_url(dh, slots, "mailto:team@example.com").is_ok());
    assert!(direct_host::open_external_url(dh, slots, "http:foo").is_err());
    assert!(direct_host::open_external_url(dh, slots, "https:foo").is_err());
    assert!(direct_host::open_external_url(dh, slots, "https://").is_err());
    assert!(direct_host::open_external_url(dh, slots, "mailto:").is_err());
    assert!(direct_host::open_external_url(dh, slots, "javascript:alert(1)").is_err());
    assert!(direct_host::open_external_url(dh, slots, "data:text/html,hi").is_err());
    assert!(direct_host::open_external_url(dh, slots, "file:///etc/passwd").is_err());
    // Empty or malformed authority: path/query/fragment right after `//`, or whitespace inside.
    for bad in [
        "https:///x",
        "https:///",
        "http://?q=1",
        "https://#frag",
        "https:// x",
        "https://exa mple.com/",
        "https://\texample.com",
        "HTTPS://",
        "ftp://example.com",
        "",
        "   ",
    ] {
        assert!(direct_host::open_external_url(dh, slots, bad).is_err(), "must reject {bad:?}");
    }
    // Valid authorities, including userinfo/port, case-insensitive schemes, and a bare host
    // followed directly by a query.
    for good in ["HTTPS://example.com:8443/a%20b", "http://u@h?x", "MAILTO:a@b"] {
        assert!(direct_host::open_external_url(dh, slots, good).is_ok(), "must accept {good:?}");
    }
    assert_eq!(
        host.linking.opened_urls(),
        vec![
            STUDIO_EXTERNAL_DOCS_URL.to_owned(),
            STUDIO_EXTERNAL_DOCS_URL.to_owned(),
            "mailto:team@example.com".to_owned(),
            "HTTPS://example.com:8443/a%20b".to_owned(),
            "http://u@h?x".to_owned(),
            "MAILTO:a@b".to_owned(),
        ]
    );

    module.bind_direct_host(None);
}

