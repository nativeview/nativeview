use super::*;

fn hosted_page() -> UiHostAppFactory {
    Arc::new(|room: RoomHandle| {
        ReactiveSurface::new(SurfaceId::from_raw(1).expect("surface"), move || {
            RoomProvider::new(room, || {
                let title = use_synced_state(TITLE, || "empty".to_owned());
                Node::new().child(
                    LiveSlot::new("main").child(Text(move || format!("title={}", *title.get()))),
                )
            })
        })
    })
}

#[tokio::test]
async fn hosted_sessions_obey_the_policy_and_end_with_the_access() {
    let rights = Rights::of(&["ann", "bob"]);
    let registry = RoomRegistry::with_rooms();
    registry.create_room(RoomConfig::new(ROOM), rights.clone()).expect("create room");
    let mut ann = Desk::new(&registry, 1, "ann", 1);
    ann.write("Plan");

    let denied = registry.open_ui_subscription(ROOM, &person("eve"), PresenceSubscription::None, 1);
    assert!(denied.is_err());
    let open = |who| {
        registry
            .open_ui_subscription(ROOM, &person(who), PresenceSubscription::None, now_ms())
            .expect("open")
    };
    let mut hosted = open("bob");
    let mut commit = |hosted: &nativeview_sync_server::UiRoomSubscription<Rights>| {
        let mut records = Vec::new();
        hosted.room_handle.take_host_records(&mut records);
        let mut out = Outbound::new();
        let accepted = hosted.commit_host_records(records, now_ms(), &mut out);
        ann.deliver(out);
        accepted
    };
    let shown = |hosted: &nativeview_sync_server::UiRoomSubscription<Rights>| {
        hosted
            .room_handle
            .with_doc(|d| d.read_lww_str(TITLE.state_key()).map(str::to_owned))
    };
    hosted
        .room_handle
        .set_lww(TITLE, &"forbidden".to_owned())
        .expect("write");
    assert_eq!(commit(&hosted).expect("commit"), 0);
    assert_eq!(shown(&hosted).as_deref(), Some("Plan"), "taken back");
    hosted
        .room_handle
        .set_lww(TITLE, &"by Bob".to_owned())
        .expect("write");
    assert_eq!(commit(&hosted).expect("commit"), 1);
    assert_eq!(title(&registry).as_deref(), Some("by Bob"));

    let mut out = Outbound::new();
    rights.grant("bob", PeerRole::ReadOnly);
    registry.recheck_access(Some(&id("bob")), None, now_ms(), &mut out);
    assert_eq!(*hosted.access.borrow_and_update(), Some(PeerRole::ReadOnly));
    hosted
        .room_handle
        .set_lww(TITLE, &"again".to_owned())
        .expect("write");
    assert_eq!(commit(&hosted).expect("commit"), 0);
    rights.revoke("bob");
    registry.recheck_access(Some(&id("bob")), None, now_ms(), &mut out);
    assert_eq!(*hosted.access.borrow(), None);
    hosted
        .room_handle
        .set_lww(TITLE, &"still".to_owned())
        .expect("write");
    assert!(commit(&hosted).is_err());
    let author = hosted.host_peer.as_u64();
    assert_eq!(name(&mut ann, author).as_deref(), Some("Name of bob"));
    assert_eq!(title(&registry).as_deref(), Some("by Bob"));
}

#[tokio::test]
async fn a_live_page_ends_when_its_reader_loses_access() {
    let rights = Rights::of(&["ann", "bob"]);
    let registry = RoomRegistry::with_rooms();
    registry.create_room(RoomConfig::new(ROOM), rights.clone()).expect("create room");
    let mut ann = Desk::new(&registry, 1, "ann", 1);
    ann.write("Plan");
    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 4,
    })
    .expect("pool");
    let server = Server::new(
        (),
        RpcRegistry::<(), User, CborCodec>::builder().build(),
        CookieLogin,
        CsrfPolicy::allow_origins(["https://app.example"]),
        ServerConfig::default(),
    );
    let service = SyncLiveHttpService::new(
        server,
        registry.clone(),
        pool.clone(),
        hosted_page(),
        Arc::new(WebBackend::new),
        SyncLiveHttpConfig::new("/live", ROOM),
    )
    .with_person(|user: &User| person(&user.0));
    let get = |who: &str| {
        let request = Request::builder()
            .method(Method::GET)
            .version(Version::HTTP_2)
            .uri("/live")
            .header("cookie", format!("user={who}"))
            .body(Full::new(Bytes::new()))
            .expect("request");
        service.call(request)
    };
    let denied = get("eve").await.expect("answer");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    let page = get("bob").await.expect("answer");
    assert_eq!(page.status(), StatusCode::OK);
    rights.revoke("bob");
    registry.recheck_access(Some(&id("bob")), Some(ROOM), now_ms(), &mut Outbound::new());
    ann.write("secret");
    let all = tokio::time::timeout(Duration::from_secs(5), page.into_body().collect());
    let all = all.await.expect("the page ends").expect("body").to_bytes();
    let html = String::from_utf8_lossy(&all);
    assert!(html.contains("title=Plan"), "{html}");
    assert!(!html.contains("secret"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while pool.available_permits() != 4 {
        assert!(Instant::now() < deadline, "the session is still running");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let denied = get("bob").await.expect("answer");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
}
