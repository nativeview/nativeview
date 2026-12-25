//! Who is behind a connection, and access that changes while people are connected: over every
//! transport, for sessions the server hosts itself, and across server nodes.

use core::pin::Pin;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use http::{Method, Request, StatusCode, Version};
use http_body_util::{BodyExt as _, Full};
use hyper::service::Service as _;
use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_rpc::CborCodec;
use nativeview_server::{AuthError, AuthResolver, CsrfPolicy, RpcRegistry, Server, ServerConfig};
use nativeview_sync::{
    CrdtRecord, OutboundPacket, PeerId, PeerPrincipal, PeerRole, People, Person, PersonId,
    RoomConfig, RoomId, RoomPolicy, RoomStatus, SessionId, SyncBody, SyncClient, SyncFrame,
    SyncKey, SyncRejectReason, SyncTextKey,
};
use nativeview_sync_server::{
    MemoryRoomBroker, PresenceSubscription, RoomRegistry, SyncLiveHttpConfig, SyncLiveHttpService,
    SyncWireServer, SyncWireServerConfig, SyncWsUpgradePolicy, UiHostAppFactory, UiHostPool,
    UiHostPoolConfig, WireSyncTransport,
};
use nativeview_sync_view::{LiveSlot, RoomHandle, RoomProvider, use_synced_state};
use nativeview_view::{Node, ReactiveSurface, Text};
use nativeview_wire::{
    NvWireClientConfig, NvWireClientSession, NvWireFrame, NvWireKind, NvWireServer,
    NvWireServerConfig, NvWireTransportKind, NvWireUri, ReconnectConfig,
};
use tokio_tungstenite::tungstenite::Message;

const ROOM: RoomId = RoomId::of("notebook");
const BODY: SyncTextKey = SyncTextKey::of("body");
const TITLE: SyncKey<String> = SyncKey::of("title");

/// Rights by person id. Nobody else gets in.
#[derive(Clone, Default)]
struct Rights(Arc<Mutex<BTreeMap<String, PeerRole>>>);

impl Rights {
    fn of(people: &[&str]) -> Self {
        let rights = Self::default();
        for id in people {
            rights.grant(id, PeerRole::CrdtPeer);
        }
        rights
    }

    fn grant(&self, id: &str, role: PeerRole) {
        self.0.lock().expect("rights").insert(id.to_owned(), role);
    }

    fn revoke(&self, id: &str) {
        self.0.lock().expect("rights").remove(id);
    }
}

impl RoomPolicy for Rights {
    fn authorize(
        &self,
        _room: RoomId,
        person: &Person,
        _peer: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        match self.0.lock().expect("rights").get(person.id().as_str()) {
            Some(PeerRole::ReadOnly) => Ok(PeerRole::ReadOnly),
            Some(_) => Ok(requested),
            None => Err(SyncRejectReason::Unauthorized),
        }
    }

    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        match record {
            CrdtRecord::LwwSet { value, .. }
                if *value == nativeview_sync::CrdtValue::Utf8("forbidden".into()) =>
            {
                Err((SyncRejectReason::ConflictRejected, "not this title"))
            }
            _ => Ok(()),
        }
    }
}

fn person(id: &str) -> Person {
    Person::new(id, &format!("Name of {id}")).expect("person")
}

fn id(id: &str) -> PersonId {
    PersonId::new(id).expect("id")
}

fn now_ms() -> u64 {
    nativeview_sync_server::current_epoch_ms()
}

/// Cookie `user=<id>` of an app's own login.
#[derive(Clone)]
struct CookieLogin;

#[derive(Clone)]
struct User(String);

impl AuthResolver<(), User> for CookieLogin {
    fn try_resolve_sync(
        &self,
        _state: &(),
        headers: &http::HeaderMap,
    ) -> Option<Result<User, AuthError>> {
        let user = nativeview_server::extract_cookie_value(headers, "user");
        Some(user.map_or_else(
            || Err(AuthError::unauthenticated("no login")),
            |id| Ok(User(id.to_owned())),
        ))
    }

    fn resolve<'a>(
        &'a self,
        state: &'a (),
        headers: &'a http::HeaderMap,
    ) -> Pin<Box<dyn Future<Output = Result<User, AuthError>> + Send + 'a>> {
        let user = self.try_resolve_sync(state, headers);
        Box::pin(async move { user.unwrap_or_else(|| Err(AuthError::unauthenticated("no login"))) })
    }
}

struct Node1 {
    wire: Arc<NvWireServer>,
    sync: SyncWireServer<Rights>,
}

/// A server whose users log in by cookie, or with a token `token-<id>` where there are none.
/// Browsers send no cookies over WebTransport.
async fn serve(
    rights: &Rights,
    has_cookies: bool,
    cfg: impl FnOnce(NvWireServerConfig) -> NvWireServerConfig,
) -> Node1 {
    let any = "127.0.0.1:0".parse().expect("addr");
    let csrf = CsrfPolicy::allow_origins(["http://localhost"]);
    let mut wire = NvWireServerConfig::new(any, any, "unused")
        .with_token_verifier(Arc::new(|token| token.starts_with("token-")));
    if has_cookies {
        let policy = SyncWsUpgradePolicy::new((), CookieLogin, csrf);
        wire = wire.with_ws_upgrade_policy(policy.into_arc());
    }
    let wire = Arc::new(NvWireServer::bind_async(cfg(wire)).await.expect("bind"));
    let registry = RoomRegistry::with_rooms();
    registry.create_room(RoomConfig::new(ROOM), rights.clone());
    let config = SyncWireServerConfig::default().with_person_resolver(Arc::new(|info| {
        let user = info.user::<User>().map(|user| user.0.as_str());
        let id = user.or_else(|| info.bearer_token.strip_prefix("token-"))?;
        Some(person(id))
    }));
    let sync = SyncWireServer::attach(Arc::clone(&wire), registry, None, config).expect("attach");
    Node1 { wire, sync }
}

fn connect(node: &Node1, kind: NvWireTransportKind, who: &str, peer: u64) -> WireSyncTransport {
    let is_ws = kind == NvWireTransportKind::Wss;
    let token = format!("token-{who}");
    let uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: (!is_ws).then(|| node.wire.quic_addr().port()),
        wss_port: is_ws.then(|| node.wire.wss_addr().port()),
        token: token.clone(),
        cert_sha256: Some(node.wire.cert_sha256()),
        transport: kind,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let mut config =
        NvWireClientConfig::new(token, "test").with_cert_sha256(node.wire.cert_sha256());
    if is_ws {
        config = config
            .with_ws_header("Origin", "http://localhost")
            .with_ws_header("Sec-Fetch-Site", "same-origin")
            .with_ws_header("Cookie", &format!("user={who}"));
    }
    let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        ROOM,
        PeerId::new(peer),
    ));
    WireSyncTransport::connect_sync(room, uri, config, ReconnectConfig::default(), None)
        .expect("connect")
}

async fn pump_until(
    transports: &mut [&mut WireSyncTransport],
    what: &str,
    mut done: impl FnMut() -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        for transport in transports.iter_mut() {
            transport.pump(now_ms()).expect("pump");
        }
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn text(room: &RoomHandle) -> String {
    room.with_doc(|d| d.read_text(BODY.state_key()).map(|t| t.as_str().to_owned()))
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_names_the_person_over_every_transport_and_can_send_them_away() {
    for kind in [
        NvWireTransportKind::Quic,
        NvWireTransportKind::WebTransport,
        NvWireTransportKind::Wss,
    ] {
        let rights = Rights::of(&["ann", "bob"]);
        let node = serve(&rights, kind == NvWireTransportKind::Wss, |c| c).await;
        // Ann always comes over QUIC, Bob over the transport in question.
        let mut ann = connect(&node, NvWireTransportKind::Quic, "ann", 1);
        let mut bob = connect(&node, kind, "bob", 2);
        assert_eq!(bob.transport_kind(), kind);
        let (a, b) = (ann.room().clone(), bob.room().clone());
        // He can say about himself what he wants.
        b.set_local_meta(&"I am Ann".to_owned()).expect("meta");
        let known =
            || a.person_of(PeerId::new(2)).is_some() && b.person_of(PeerId::new(1)).is_some();
        pump_until(&mut [&mut ann, &mut bob], "both joined", known).await;
        assert_eq!(a.person_of(PeerId::new(2)), Some(person("bob")), "{kind:?}");
        assert_eq!(b.me(), Some(person("bob")));

        b.edit_text(BODY, false, |e| e.insert(0, "by Bob"))
            .expect("edit");
        pump_until(&mut [&mut ann, &mut bob], "text", || text(&a) == "by Bob").await;

        node.sync
            .describe_person(&Person::new("bob", "Bob B.").expect("person"));
        let renamed = || {
            a.person_of(PeerId::new(2))
                .is_some_and(|p| p.name() == "Bob B.")
        };
        pump_until(&mut [&mut ann, &mut bob], "new name", renamed).await;

        rights.revoke("bob");
        assert_eq!(node.sync.recheck_access(Some(&id("bob")), None), 1);
        a.edit_text(BODY, false, |e| e.insert(0, "secret "))
            .expect("edit");
        b.edit_text(BODY, false, |e| e.insert(0, "draft "))
            .expect("edit");
        let refused = || b.status() == RoomStatus::Refused;
        pump_until(&mut [&mut ann, &mut bob], "sent away", refused).await;
        let why = b.join_refusal().expect("reason").reason;
        assert_eq!(why, SyncRejectReason::AccessRevoked);
        for _ in 0..40 {
            let stats = bob.pump(now_ms()).expect("pump");
            assert_eq!(
                (stats.sync_in, stats.presence_in, stats.sync_out),
                (0, 0, 0)
            );
            ann.pump(now_ms()).expect("pump");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            bob.is_connected(),
            "a closed connection would only be opened again"
        );
        assert_eq!(text(&b), "draft by Bob");
        assert_eq!(text(&a), "secret by Bob");
        node.wire.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backlog_on_the_way_out_is_withdrawn() {
    let rights = Rights::of(&["ann", "bob"]);
    let node = serve(&rights, true, |c| c.with_peer_outbound_cap(512)).await;
    let mut request =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(format!(
            "ws://127.0.0.1:{}/wire",
            node.wire.wss_addr().port()
        ))
        .expect("request");
    let headers = request.headers_mut();
    headers.insert("Origin", "http://localhost".parse().expect("header"));
    headers.insert("Cookie", "user=bob".parse().expect("header"));
    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("connect");
    let mut session = NvWireClientSession::new("token-bob", "stalled");
    let hello = session.build_hello().expect("hello");
    socket
        .send(Message::Binary(hello.into()))
        .await
        .expect("hello");
    let mut client = SyncClient::with_peer_id(ROOM, PeerId::new(2));
    client.connect();
    let join = client.pop_sync_outbound().expect("join");
    let join = join
        .to_wire_frame(1)
        .expect("frame")
        .encode()
        .expect("encode");
    socket
        .send(Message::Binary(join.into()))
        .await
        .expect("join");
    let deadline = Instant::now() + Duration::from_secs(5);
    while node.sync.registry().room_peer_count(ROOM) == 0 {
        assert!(Instant::now() < deadline, "joined");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    // Bob does not read. What does not fit into the network buffers waits in the server.
    let big = "x".repeat(128 * 1024);
    for round in 0..200u64 {
        let title = format!("{round} {big}");
        node.sync
            .mutate_room_doc(ROOM, |doc| {
                Ok(vec![doc.set_lww(
                    TITLE.state_key(),
                    &title,
                    1_000 + round,
                )?])
            })
            .expect("write");
    }
    // One more is already made when access ends, and handed over only afterwards.
    let mut late: Vec<(SessionId, OutboundPacket)> = Vec::new();
    node.sync
        .registry()
        .mutate_room_doc(
            ROOM,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE.state_key(),
                    &"late".to_owned(),
                    9_000,
                )?])
            },
            &mut late,
        )
        .expect("write");
    assert_eq!(late.len(), 1);
    rights.revoke("bob");
    assert_eq!(node.sync.recheck_access(None, Some(ROOM)), 1);
    node.sync.flush_outbound_packets(&mut late);

    let mut frames = Vec::new();
    while let Ok(Some(Ok(message))) =
        tokio::time::timeout(Duration::from_millis(500), socket.next()).await
    {
        let Message::Binary(bytes) = message else {
            continue;
        };
        let frame = NvWireFrame::decode(&bytes, 1 << 24).expect("frame");
        if frame.kind == NvWireKind::CrdtDelta {
            frames.push(SyncFrame::decode(&frame.payload, 1 << 24).expect("sync frame"));
        }
    }
    let deltas = frames
        .iter()
        .filter(|f| matches!(f.body, SyncBody::SyncDelta { .. }))
        .count();
    assert!(deltas < 200, "the backlog went out: {deltas}");
    let last = &frames.last().expect("a reason").body;
    let SyncBody::SyncReject { reason, .. } = last else {
        panic!("the reason comes last, got {last:?}");
    };
    assert_eq!(*reason, SyncRejectReason::AccessRevoked);
    node.wire.shutdown();
}

type Outbound = Vec<(SessionId, OutboundPacket)>;

/// A client of a registry without a network in between.
struct Desk {
    registry: RoomRegistry<Rights>,
    sid: SessionId,
    client: SyncClient,
}

impl Desk {
    fn new(registry: &RoomRegistry<Rights>, sid: u32, who: &str, peer: u64) -> Self {
        let sid = SessionId::new(sid).expect("session");
        registry.connect(sid, person(who), now_ms());
        let mut client = SyncClient::with_peer_id(ROOM, PeerId::new(peer));
        client.connect();
        let registry = registry.clone();
        let mut desk = Self {
            registry,
            sid,
            client,
        };
        desk.pump();
        desk
    }

    fn deliver(&mut self, packets: Outbound) {
        for (sid, packet) in packets {
            if sid == self.sid && packet.channel == nativeview_sync::OutboundChannel::ReliableSync {
                let _ = self
                    .client
                    .handle_sync_bytes(&packet.payload, 1 << 24, now_ms());
            }
        }
    }

    fn pump(&mut self) {
        for _ in 0..4 {
            let mut out = Outbound::new();
            while let Some(frame) = self.client.pop_sync_outbound() {
                let bytes = frame.encode().expect("encode");
                let _ = self
                    .registry
                    .handle_sync_frame_bytes(self.sid, &bytes, now_ms(), &mut out);
            }
            self.registry.drain_room_outbound(ROOM, &mut out);
            self.deliver(out);
        }
    }

    fn write(&mut self, title: &str) {
        self.client
            .set_lww(TITLE.state_key(), &title.to_owned(), now_ms())
            .expect("write");
        self.pump();
    }
}

fn title(registry: &RoomRegistry<Rights>) -> Option<String> {
    registry
        .with_room_doc(ROOM, |d| {
            d.read_lww_str(TITLE.state_key()).map(str::to_owned)
        })
        .flatten()
}

fn name(desk: &mut Desk, peer: u64) -> Option<String> {
    desk.pump();
    let person = desk.client.people().of_peer(PeerId::new(peer))?;
    Some(person.name().to_owned())
}

#[test]
fn server_nodes_share_people_and_access() {
    let rights = Rights::of(&["ann", "bob", "mal"]);
    let broker = Arc::new(MemoryRoomBroker::new());
    let nodes: Vec<RoomRegistry<Rights>> = (0..2)
        .map(|_| {
            let registry = RoomRegistry::with_rooms();
            registry.create_room(RoomConfig::new(ROOM), rights.clone());
            registry
        })
        .collect();
    let _guards: Vec<_> = nodes
        .iter()
        .map(|n| n.attach_broker(broker.clone()))
        .collect();
    let mut ann = Desk::new(&nodes[0], 1, "ann", 1);
    let mut bob = Desk::new(&nodes[1], 1, "bob", 2);
    ann.write("by Ann");
    assert_eq!(name(&mut bob, 1).as_deref(), Some("Name of ann"));
    assert_eq!(name(&mut ann, 2).as_deref(), Some("Name of bob"));

    // Ann's author id is taken on the other node as well.
    let thief = Desk::new(&nodes[1], 2, "mal", 1);
    let why = thief.client.join_refusal().expect("refused").reason;
    assert_eq!(why, SyncRejectReason::PeerIdTaken);

    let mut out = Outbound::new();
    let renamed = Person::new("bob", "Bob B.").expect("person");
    nodes[0].describe_person(&renamed, now_ms() + 1, &mut out);
    ann.deliver(out);
    assert_eq!(name(&mut ann, 2).as_deref(), Some("Bob B."));
    // His connection on the other node is older than the change.
    let mut second = Desk::new(&nodes[1], 3, "ann", 5);
    assert_eq!(name(&mut second, 2).as_deref(), Some("Bob B."));

    // Taking access away here reaches him there.
    rights.revoke("bob");
    nodes[0].recheck_access(Some(&id("bob")), None, now_ms(), &mut Outbound::new());
    assert_eq!(nodes[1].room_peer_count(ROOM), 1);
    bob.write("too late");
    assert_eq!(bob.client.status(), RoomStatus::Refused);
    assert_eq!(title(&nodes[1]).as_deref(), Some("by Ann"));

    // The nodes cannot reach each other while Ann loses access. They make up for it.
    broker.set_partitioned(true);
    rights.revoke("ann");
    nodes[1].recheck_access(Some(&id("ann")), None, now_ms(), &mut Outbound::new());
    assert_eq!(
        nodes[0].room_peer_count(ROOM),
        1,
        "the other node has not heard"
    );
    broker.set_partitioned(false);
    broker.trigger_resync_all();
    assert_eq!(nodes[0].room_peer_count(ROOM), 0);
}

#[test]
fn a_restarted_server_knows_whose_text_it_has() {
    let rights = Rights::of(&["ann", "mal"]);
    let registry = RoomRegistry::with_rooms();
    let config = RoomConfig::new(ROOM).with_storage(nativeview_sync::RoomStorage::App);
    registry.create_room(config, rights.clone());
    let empty = registry.save_room(ROOM).expect("save");
    registry.confirm_saved(ROOM, &empty.mark, &mut Vec::new());
    assert!(registry.unsaved_rooms().is_empty());
    let mut ann = Desk::new(&registry, 1, "ann", 1);
    assert_eq!(registry.unsaved_rooms(), [ROOM], "joining is worth saving");
    ann.write("by Ann");
    let saved = registry.save_room(ROOM).expect("save");

    let registry = RoomRegistry::with_rooms();
    registry
        .restore_room(config, rights, &saved.bytes, now_ms())
        .expect("restore");
    let thief = Desk::new(&registry, 1, "mal", 1);
    assert_eq!(thief.client.status(), RoomStatus::Refused);
    let mut other = Desk::new(&registry, 2, "mal", 3);
    assert_eq!(name(&mut other, 1).as_deref(), Some("Name of ann"));
    assert_eq!(title(&registry).as_deref(), Some("by Ann"));
}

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
    registry.create_room(RoomConfig::new(ROOM), rights.clone());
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
    registry.create_room(RoomConfig::new(ROOM), rights.clone());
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
