//! What somebody saves or tries out reaches the running app without a build.

use std::sync::{Arc, Mutex};
use std::{net::TcpStream, path::PathBuf, thread::JoinHandle, time::Duration};

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use nativeview_codec::NvDecode;
use nativeview_engine::HotPatchMsg;
use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, SourceAnswer, SourceChange, SourceEdit, SourcePlace,
    SourceRequest,
};
use nativeview_style_live::{Code, Edit, Expr, call_program, class_program};
use tungstenite::{Message, WebSocket, client::IntoClientRequest, stream::MaybeTlsStream};

use super::super::control::{ControlRequest, DevCoordinator, WatchTrigger};
use super::super::watch_loop::{BuildOutcome, BuildRemap, WatchLoopState, run_watch_loop};
use super::super::{
    live::Live,
    session::DevSessionFiles,
    tty::DevLogSink,
    ws::{DevWsHub, WsHubEvent},
};
use crate::source::{SharedSources, Show};

const PAGE: &str = r#"fn page() -> impl View {
    view! {
        Node(class: "p-4") {
            Text("Plans", style: TypedStyle::new().padding(2.0))
        }
    }
}
"#;

/// An app of two files that was built from what is in them.
struct App {
    dir: PathBuf,
    live: Live,
}

impl App {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nv-dev-styles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("app/src")).unwrap();
        let mut app = Self {
            live: Live::new(&dir, SharedSources::new(&[dir.join("app/src")])),
            dir,
        };
        app.write("page.rs", PAGE);
        app.write("other.rs", "const CARD: StyleSpec = tw!(\"p-1\");\n");
        app.build();
        app
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.join("app/src").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.path(file), text).unwrap();
    }

    fn build(&mut self) {
        let roots = [self.dir.join("app/src")];
        self.live
            .adopt_snapshot(Live::snapshot(&roots, &[], &[], &[]));
    }

    /// What the hosts are told after `text` is saved in `file`: nothing, all edits since the build, or
    /// that they need one.
    fn save(&mut self, file: &str, text: &str) -> Result<Option<Vec<Edit>>, String> {
        self.write(file, text);
        let changed = self.live.save(&[self.path(file)])?;
        Ok((!changed.is_empty()).then(|| self.shown()))
    }

    fn shown(&self) -> Vec<Edit> {
        edits_of(&self.live.message(5).unwrap())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[track_caller]
fn edits_of(message: &HotPatchMsg) -> Vec<Edit> {
    let HotPatchMsg::SourceEdits { edits, .. } = message else {
        panic!("expected edits: {message:?}")
    };
    NvDecode::decode_exact(edits).unwrap()
}

fn edit(file: &str, line: u32, column: u32, code: Expr) -> Edit {
    Edit {
        file: format!("app/src/{file}"),
        line,
        column,
        code: Code::Style(code),
    }
}

fn class(classes: &str) -> Expr {
    class_program(classes).unwrap()
}

#[test]
fn a_saved_style_is_sent_with_its_place_in_the_build() {
    let mut app = App::new("save");
    let page = PAGE.replace("p-4", "p-6");
    assert_eq!(
        app.save("page.rs", &page),
        Ok(Some(vec![edit("page.rs", 3, 21, class("p-6"))]))
    );
    // Lines above move the text, not the place that the app knows.
    let page = format!(
        "// A note.\n\n{}",
        page.replace("padding(2.0)", "padding(3.0)")
    );
    let padding = edit("page.rs", 4, 52, call_program("padding(3.0)").unwrap());
    let of_page = [edit("page.rs", 3, 21, class("p-6")), padding];
    assert_eq!(app.save("page.rs", &page), Ok(Some(of_page.to_vec())));
    // Nothing is sent when nothing on screen is different.
    assert_eq!(
        app.save("page.rs", &format!("{page}// The end.\n")),
        Ok(None)
    );
    // A second file: the app gets all edits, because each message replaces the last one.
    let mut of_both = vec![edit("other.rs", 1, 29, class("p-2"))];
    of_both.extend(of_page);
    assert_eq!(
        app.save("other.rs", "const CARD: StyleSpec = tw!(\"p-2\");\n"),
        Ok(Some(of_both.clone()))
    );
    // Undone in the text editor.
    assert_eq!(app.save("page.rs", PAGE), Ok(Some(of_both[..1].to_vec())));
    assert_eq!(
        app.save("other.rs", "const CARD: StyleSpec = tw!(\"p-1\");\n"),
        Ok(Some(Vec::new()))
    );
}

#[test]
fn after_a_build_the_places_are_those_of_the_new_source() {
    let mut app = App::new("build");
    let page = format!("// A note.\n{}", PAGE.replace("p-4", "p-6"));
    app.save("page.rs", &page).unwrap();
    app.build();
    assert_eq!(app.shown(), []);
    assert_eq!(app.save("page.rs", &format!("{page}\n")), Ok(None));
    let sent = app.save("page.rs", &page.replace("p-6", "p-8"));
    assert_eq!(sent, Ok(Some(vec![edit("page.rs", 4, 21, class("p-8"))])));
}

#[test]
fn texts_and_values_go_the_same_way() {
    let mut app = App::new("text");
    let sent = app
        .save(
            "page.rs",
            &PAGE.replace("Plans", "Prices").replace("p-4", "p-6"),
        )
        .unwrap();
    let text = Edit {
        code: Code::Value(Expr::Str("Prices".into())),
        ..edit("page.rs", 4, 13, class(""))
    };
    assert_eq!(sent, Some(vec![edit("page.rs", 3, 21, class("p-6")), text]));
}

#[test]
fn what_is_tried_out_takes_the_place_of_its_file() {
    let mut app = App::new("preview");
    app.save("other.rs", "const CARD: StyleSpec = tw!(\"p-2\");\n")
        .unwrap();
    app.save("page.rs", &PAGE.replace("p-4", "p-6")).unwrap();
    let other = edit("other.rs", 1, 29, class("p-2"));
    let page = app.path("page.rs").canonicalize().unwrap();
    app.live
        .preview(page.clone(), &PAGE.replace("p-4", "p-9"))
        .unwrap();
    assert_eq!(
        app.shown(),
        [other.clone(), edit("page.rs", 3, 21, class("p-9"))]
    );
    // Half a class changes nothing.
    assert!(app.live.preview(page, &PAGE.replace("p-4", "p-")).is_err());
    assert_eq!(
        app.shown(),
        [other.clone(), edit("page.rs", 3, 21, class("p-9"))]
    );
    assert!(app.live.end_preview() && !app.live.end_preview());
    assert_eq!(app.shown(), [other, edit("page.rs", 3, 21, class("p-6"))]);
}

/// Whoever saves while a build runs, or while one fails, is not forgotten.
#[test]
fn a_file_is_new_until_it_was_looked_at() {
    let mut app = App::new("new");
    let page = app.path("page.rs");
    assert!(!app.live.is_new(&page));
    app.write("page.rs", &PAGE.replace("p-4", "p-6"));
    assert!(app.live.is_new(&page));
    app.save("page.rs", &PAGE.replace("p-4", "p-6")).unwrap();
    assert!(!app.live.is_new(&page), "the system reports it again");

    let roots = [app.dir.join("app/src")];
    app.write("page.rs", "fn broken(");
    let snapshot = Live::snapshot(&roots, &[], &[], std::slice::from_ref(&page));
    app.write("page.rs", "fn fixed() {}");
    app.live.record_failed(snapshot);
    assert!(
        app.live.has_failed() && app.live.is_new(&page),
        "saved while the build ran"
    );
    app.write("page.rs", "fn broken(");
    assert!(!app.live.is_new(&page), "it failed already");
    let icon = app.dir.join("icon.svg");
    std::fs::write(&icon, "<svg/>").unwrap();
    assert!(app.live.is_new(&icon));
    app.live
        .record_failed(Live::snapshot(&roots, &[], &[], std::slice::from_ref(&icon)));
    assert!(!app.live.is_new(&icon));
    std::fs::remove_file(&icon).unwrap();
    assert!(app.live.is_new(&icon));
}

/// The compiler read the file before or after that. Its places can be those of either text.
#[test]
fn a_file_that_was_saved_during_a_build_is_built_again() {
    let mut app = App::new("during");
    let moved = format!("// Moved.\n{PAGE}");
    let snapshot = Live::snapshot(&[app.dir.join("app/src")], &[], &[], &[]);
    app.write("page.rs", &moved);
    app.live.adopt_snapshot(snapshot);
    assert!(app.live.is_new(&app.path("page.rs")));
    let why = app.save("page.rs", &moved).unwrap_err();
    assert!(
        why.ends_with("page.rs was saved while the app was built"),
        "{why}"
    );
    app.build();
    assert_eq!(
        app.save("page.rs", &moved.replace("p-4", "p-6"))
            .unwrap()
            .unwrap()
            .len(),
        1
    );
    assert!(!app.live.has_failed());

    // A same-length edit within the same coarse filesystem timestamp tick is still detected.
    let same_len = moved.replace("p-4", "p-8");
    assert_eq!(same_len.len(), moved.len());
    app.write("page.rs", &moved);
    let mtime = std::fs::metadata(app.path("page.rs")).unwrap().modified().unwrap();
    let snapshot = Live::snapshot(&[app.dir.join("app/src")], &[], &[], &[]);
    app.write("page.rs", &same_len);
    std::fs::File::options()
        .write(true)
        .open(app.path("page.rs"))
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    app.live.adopt_snapshot(snapshot);
    let why = app.save("page.rs", &same_len).unwrap_err();
    assert!(
        why.ends_with("page.rs was saved while the app was built"),
        "{why}"
    );
}

#[test]
fn a_change_that_needs_a_build_sends_nothing() {
    let mut app = App::new("refuse");
    for (from, to) in [
        ("p-4", "p-four"),
        ("class: \"p-4\"", "class: dyn_class"),
        ("padding(2.0)", "padding(self.gap)"),
        ("Text(\"Plans\"", "Card(\"Plans\""),
    ] {
        // Even though another style could be shown.
        let page = PAGE.replace("fn page()", "const A: StyleSpec = tw!(\"p-1\"); fn page()");
        app.write("page.rs", &page);
        app.build();
        let now = page.replace("p-1", "p-2").replace(from, to);
        assert!(app.save("page.rs", &now).is_err(), "{to}");
        // The next save is compared with the build and not with the text that was refused.
        let sent = app.save("page.rs", &page.replace("p-1", "p-3")).unwrap();
        assert_eq!(sent, Some(vec![edit("page.rs", 1, 26, class("p-3"))]));
    }
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn connect(hub: &DevWsHub) -> Socket {
    let mut socket = connect_silently(hub);
    say_hello(&mut socket, "skia");
    socket
}

fn connect_silently(hub: &DevWsHub) -> Socket {
    let stream = MaybeTlsStream::Plain(TcpStream::connect(hub.local_addr()).unwrap());
    let (mut socket, _) =
        tungstenite::client(format!("ws://{}", hub.local_addr()), stream).unwrap();
    assert!(matches!(next(&mut socket), HotPatchMsg::DevStatus { .. }));
    socket
}

fn say_hello(socket: &mut Socket, kind: &str) {
    let hello = HotPatchMsg::ClientHello {
        client_kind: kind.into(),
        bundle_hash: String::new(),
        reloaded_generation: 0,
    };
    send(socket, &hello);
}

fn send(socket: &mut Socket, msg: &HotPatchMsg) {
    socket
        .send(Message::Binary(msg.to_bytes().unwrap().into()))
        .unwrap();
}

fn next(socket: &mut Socket) -> HotPatchMsg {
    let MaybeTlsStream::Plain(stream) = socket.get_mut() else {
        unreachable!("no TLS here")
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    HotPatchMsg::from_bytes(&socket.read().unwrap().into_data()).unwrap()
}

/// The first event that `wanted` takes.
fn wait<T>(events: &Receiver<WsHubEvent>, wanted: impl Fn(&WsHubEvent) -> Option<T>) -> T {
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(5))
            .expect("the event comes");
        if let Some(found) = wanted(&event) {
            return found;
        }
    }
}

fn is_hello(event: &WsHubEvent) -> Option<()> {
    matches!(event, WsHubEvent::Hello { .. }).then_some(())
}

fn source_edits(generation: u64) -> HotPatchMsg {
    HotPatchMsg::SourceEdits {
        generation,
        edits: vec![1, 2],
    }
}

fn status(text: &str) -> HotPatchMsg {
    HotPatchMsg::DevStatus {
        message: text.into(),
        latency_ms: 0,
    }
}

#[test]
fn a_host_that_connects_later_gets_the_edits_since_the_build() {
    let (events_tx, events) = unbounded();
    let hub = DevWsHub::bind("127.0.0.1:0", events_tx).unwrap();
    hub.broadcast(&source_edits(2));
    hub.broadcast(&source_edits(3));
    let mut late = connect(&hub);
    assert_eq!(
        next(&mut late),
        source_edits(3),
        "only the last list counts"
    );

    let reload = HotPatchMsg::DylibReload {
        generation: 4,
        base_generation: 1,
        dylib_path: "app".into(),
        build_ms: 1,
        place_remap: Vec::new(),
    };
    hub.broadcast(&reload);
    let mut after_build = connect(&hub);
    wait(&events, is_hello);
    wait(&events, is_hello);
    hub.broadcast(&status("next"));
    assert_eq!(
        next(&mut after_build),
        status("next"),
        "the build has the edits in it"
    );
}

/// The app was built for the desktop, and not for the browser. A page must not load it, also when it
/// connects just now and has not said what it is.
#[test]
fn a_build_without_the_web_reaches_native_hosts_only() {
    let (events_tx, events) = unbounded();
    let hub = DevWsHub::bind("127.0.0.1:0", events_tx).unwrap();
    let (mut native, mut page) = (connect_silently(&hub), connect_silently(&hub));
    let reload = HotPatchMsg::DylibReload {
        generation: 2,
        base_generation: 1,
        dylib_path: "app".into(),
        build_ms: 1,
        place_remap: Vec::new(),
    };
    hub.broadcast_filtered(&reload, true);
    say_hello(&mut native, "skia");
    say_hello(&mut page, "web");
    wait(&events, is_hello);
    wait(&events, is_hello);
    hub.broadcast(&status("next"));
    assert_eq!(next(&mut native), reload);
    assert_eq!(next(&mut page), status("next"));
}

#[test]
fn edits_that_an_app_refuses_are_built_once() {
    let (events_tx, events) = unbounded();
    let hub = DevWsHub::bind("127.0.0.1:0", events_tx).unwrap();
    let (mut a, mut b) = (connect(&hub), connect(&hub));
    wait(&events, is_hello);
    wait(&events, is_hello);
    hub.broadcast(&source_edits(7));
    let refuse = |generation| HotPatchMsg::ReloadAck {
        generation,
        ok: false,
        applied: false,
        applied_ms: 1,
        detail: "unknown name".into(),
    };
    for socket in [&mut a, &mut b] {
        assert_eq!(next(socket), source_edits(7));
    }
    // An answer to something older says nothing about these edits.
    send(&mut a, &refuse(6));
    let kind = |event: &WsHubEvent| match event {
        WsHubEvent::NeedsBuild { refused: 7, why } => Some(Err(why.clone())),
        WsHubEvent::ReloadAck { generation, ok, .. } => Some(Ok((*generation, *ok))),
        _ => None,
    };
    assert_eq!(wait(&events, kind), Ok((6, false)));
    send(&mut a, &refuse(7));
    assert_eq!(wait(&events, kind), Err("unknown name".to_owned()));
    send(&mut b, &refuse(7));
    send(&mut b, &refuse(5));
    assert_eq!(wait(&events, kind), Ok((5, false)), "one build is enough");
}

/// `nv dev` without a compiler: a build is a message in `builds`.
struct Daemon {
    app: App,
    coord: Arc<DevCoordinator>,
    hub: Arc<DevWsHub>,
    triggers: Sender<WatchTrigger>,
    builds: Receiver<String>,
    watch_loop: Option<JoinHandle<()>>,
}

impl Daemon {
    fn start(name: &str) -> Self {
        let app = App::new(name);
        std::fs::write(app.dir.join("Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(
            app.dir.join("app/Cargo.toml"),
            "[package]\nname = \"app\"\n",
        )
        .unwrap();
        let src = app.dir.join("app/src");
        let files =
            Arc::new(DevSessionFiles::create(&app.dir.join("target"), &app.dir, "app").unwrap());
        let (triggers, trigger_rx) = unbounded();
        let coord = DevCoordinator::new("app".into(), vec![src.clone()], files, triggers.clone());
        let (events_tx, events) = unbounded();
        let hub = Arc::new(DevWsHub::bind("127.0.0.1:0", events_tx).unwrap());
        coord.attach_ws_hub(Arc::clone(&hub));
        let pump = Arc::clone(&coord);
        std::thread::spawn(move || events.iter().for_each(|event| pump.on_ws_event(event)));
        let state = WatchLoopState {
            workspace_root: app.dir.clone(),
            watch_roots: vec![src.clone()],
            web_asset_paths: Vec::new(),
            excluded_dirs: vec![app.dir.join("target")],
            force_tier2_for_web: false,
            sync_standalone_web_on_tier1: false,
            initial_outcome: BuildOutcome::ok(true, None),
            initial_snapshot: Live::snapshot(&[src], &[], &[], &[]),
            ws_hub: Arc::clone(&hub),
            pair_tx_slot: Arc::new(Mutex::new(None)),
            coord: Arc::clone(&coord),
            trigger_rx,
            skia_ready_tx: bounded(1).0,
            dev_log: DevLogSink::console(),
        };
        let (built, builds) = unbounded();
        let build = move |_: u64, _: &[PathBuf], _: &str, why: Option<&str>, _: &BuildRemap| {
            let ok = built.send(why.unwrap_or_default().to_owned()).is_ok();
            BuildOutcome::ok(ok, None)
        };
        let prepared = state.prepare();
        let watch_loop = std::thread::spawn(move || run_watch_loop(prepared, build, || {}, || None));
        // Wait until the watcher is armed and the select loop is draining triggers.
        let (ready_tx, ready_rx) = bounded(1);
        triggers
            .send(WatchTrigger::Show(Show::EndPreview { reply: ready_tx }))
            .unwrap();
        let _ = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("watch loop ready")
            .unwrap();
        Self {
            app,
            coord,
            hub,
            triggers,
            builds,
            watch_loop: Some(watch_loop),
        }
    }

    fn ask(&self, request: SourceRequest) -> SourceAnswer {
        let request = DevToolsRequest::Source(request);
        let request = ControlRequest::Debug {
            host_id: None,
            request,
            timeout_ms: 1_000,
        };
        match self.coord.handle_request(request).debug_response {
            Some(DevToolsResponse::Source(answer)) => answer,
            other => panic!("{other:?}"),
        }
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.app.path("page.rs")).unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.triggers.send(WatchTrigger::Shutdown);
        let _ = self.watch_loop.take().map(JoinHandle::join);
    }
}

/// `p-4` in the built page becomes `class`.
fn page_edit(class: &str) -> SourceEdit {
    SourceEdit {
        place: SourcePlace {
            file: "app/src/page.rs".into(),
            line: 3,
            col: 21,
            ..SourcePlace::default()
        },
        change: SourceChange::Text(class.into()),
        component: None,
    }
}

/// The next edits of styles, past the texts about them.
fn next_edits(socket: &mut Socket) -> Vec<Edit> {
    loop {
        match next(socket) {
            HotPatchMsg::DevStatus { .. } => {}
            msg => return edits_of(&msg),
        }
    }
}

#[test]
fn a_dragged_value_is_on_screen_before_it_is_saved() {
    let daemon = Daemon::start("drag");
    let mut host = connect(&daemon.hub);
    for n in [5, 6, 7] {
        let answer = daemon.ask(SourceRequest::preview(page_edit(&format!("p-{n}"))));
        assert_eq!(answer, SourceAnswer::default());
        assert_eq!(
            next_edits(&mut host),
            [edit("page.rs", 3, 21, class(&format!("p-{n}")))]
        );
    }
    assert_eq!(daemon.text(), PAGE);
    // Something that no class is does not take away what is shown.
    assert!(
        daemon
            .ask(SourceRequest::preview(page_edit("p-")))
            .needs_build
            .is_some()
    );

    let answer = daemon.ask(SourceRequest::edit(page_edit("p-7")));
    assert!(!answer.saved.is_empty() && answer.needs_build.is_none() && answer.can_undo);
    assert_eq!(daemon.text(), PAGE.replace("p-4", "p-7"));

    assert_eq!(
        next_edits(&mut host),
        [edit("page.rs", 3, 21, class("p-7"))],
        "and never what was there before"
    );

    daemon.ask(SourceRequest::Undo);
    assert_eq!(next_edits(&mut host), []);
    assert_eq!(daemon.text(), PAGE);
    assert!(
        daemon.builds.is_empty(),
        "nothing of this needed a build: {:?}",
        daemon.builds.try_recv()
    );
}

#[test]
fn a_preview_that_ends_shows_what_is_saved() {
    let daemon = Daemon::start("end-preview");
    let mut host = connect(&daemon.hub);
    daemon.ask(SourceRequest::edit(page_edit("p-5")));
    assert_eq!(
        next_edits(&mut host),
        [edit("page.rs", 3, 21, class("p-5"))]
    );
    daemon.ask(SourceRequest::preview(page_edit("p-9")));
    assert_eq!(
        next_edits(&mut host),
        [edit("page.rs", 3, 21, class("p-9"))]
    );
    daemon.ask(SourceRequest::EndPreview);
    assert_eq!(
        next_edits(&mut host),
        [edit("page.rs", 3, 21, class("p-5"))]
    );

    // Somebody else saves the same file, with nothing in it that is on screen.
    daemon.ask(SourceRequest::preview(page_edit("p-9")));
    assert_eq!(
        next_edits(&mut host),
        [edit("page.rs", 3, 21, class("p-9"))]
    );
    std::fs::write(
        daemon.app.path("page.rs"),
        format!("{}// The end.\n", daemon.text()),
    )
    .unwrap();
    assert_eq!(
        next_edits(&mut host),
        [edit("page.rs", 3, 21, class("p-5"))]
    );
}

#[test]
fn an_edit_that_needs_a_build_is_built() {
    let daemon = Daemon::start("needs-build");
    let gap = SourceEdit {
        place: SourcePlace {
            line: 4,
            col: 52,
            ..page_edit("").place
        },
        change: SourceChange::Argument {
            index: 0,
            value: "GAP".into(),
        },
        component: None,
    };
    // `nv` takes the name for a constant, and only the app knows that it has none of this name.
    let mut host = connect(&daemon.hub);
    assert_eq!(daemon.ask(SourceRequest::edit(gap)).needs_build, None);
    let HotPatchMsg::SourceEdits { generation, .. } = next(&mut host) else {
        panic!("the edit is sent")
    };
    let refuse = HotPatchMsg::ReloadAck {
        generation,
        ok: false,
        applied: false,
        applied_ms: 1,
        detail: "`GAP` needs a build".into(),
    };
    send(&mut host, &refuse);
    let wait = Duration::from_secs(5);
    assert_eq!(
        daemon.builds.recv_timeout(wait).as_deref(),
        Ok("`GAP` needs a build")
    );

    let calculated = SourceEdit {
        change: SourceChange::Argument {
            index: 0,
            value: "sizes[0]".into(),
        },
        place: SourcePlace {
            line: 4,
            col: 52,
            ..page_edit("").place
        },
        component: None,
    };
    let why = daemon
        .ask(SourceRequest::edit(calculated))
        .needs_build
        .unwrap();
    assert!(why.contains("sizes[0]"), "{why}");
    assert!(
        daemon
            .builds
            .recv_timeout(wait)
            .unwrap()
            .contains("sizes[0]")
    );
}

#[test]
fn the_devtools_inside_of_an_app_reach_the_source() {
    let daemon = Daemon::start("inside");
    let mut host = connect(&daemon.hub);
    let ask = |host: &mut Socket, req_id, request: DevToolsRequest| {
        send(
            host,
            &HotPatchMsg::DebugRequest {
                req_id,
                payload: request.to_bytes().unwrap(),
            },
        );
        loop {
            if let HotPatchMsg::DebugResponse {
                req_id: answered,
                payload,
            } = next(host)
            {
                assert_eq!(answered, req_id);
                return DevToolsResponse::from_bytes(&payload).unwrap();
            }
        }
    };
    let edit = DevToolsRequest::Source(SourceRequest::edit(page_edit("p-6")));
    assert!(
        matches!(ask(&mut host, 5, edit), DevToolsResponse::Source(answer) if !answer.saved.is_empty())
    );
    assert_eq!(daemon.text(), PAGE.replace("p-4", "p-6"));
    // What the app knows itself is not asked here.
    assert!(matches!(
        ask(&mut host, 6, DevToolsRequest::GetWarnings),
        DevToolsResponse::Error { code: 501, .. }
    ));
}

#[test]
fn a_host_that_leaves_takes_what_it_tried_out_along() {
    let daemon = Daemon::start("leave");
    let mut stays = connect(&daemon.hub);
    let mut leaves = connect(&daemon.hub);
    let preview = DevToolsRequest::Source(SourceRequest::preview(page_edit("p-9")));
    send(
        &mut leaves,
        &HotPatchMsg::DebugRequest {
            req_id: 1,
            payload: preview.to_bytes().unwrap(),
        },
    );
    assert_eq!(
        next_edits(&mut stays),
        [edit("page.rs", 3, 21, class("p-9"))]
    );
    drop(leaves);
    assert_eq!(next_edits(&mut stays), []);
}

/// Somebody types fast and presses Enter. What is saved is what is shown last.
#[test]
fn requests_are_carried_out_in_their_order() {
    let daemon = Daemon::start("order");
    let mut host = connect(&daemon.hub);
    let ask = |host: &mut Socket, req_id, request| {
        let payload = DevToolsRequest::Source(request).to_bytes().unwrap();
        send(host, &HotPatchMsg::DebugRequest { req_id, payload });
    };
    for round in 0..10u64 {
        for n in 1..=8 {
            ask(
                &mut host,
                round * 10 + n,
                SourceRequest::preview(page_edit(&format!("p-{n}"))),
            );
        }
        let saved = format!("m-{}", round + 1);
        ask(
            &mut host,
            round * 10 + 9,
            SourceRequest::edit(page_edit(&saved)),
        );
        let expected = [edit("page.rs", 3, 21, class(&saved))];
        let (mut answers, mut shown) = (0, Vec::new());
        while answers < 9 || shown != expected {
            match next(&mut host) {
                HotPatchMsg::DebugResponse { .. } => answers += 1,
                msg @ HotPatchMsg::SourceEdits { .. } => shown = edits_of(&msg),
                _ => {}
            }
        }
        // Nothing comes behind it.
        std::thread::sleep(Duration::from_millis(30));
        daemon.hub.broadcast(&status("that was all"));
        loop {
            match next(&mut host) {
                msg if msg == status("that was all") => break,
                HotPatchMsg::DevStatus { .. } => {}
                msg => panic!("{msg:?}"),
            }
        }
        assert_eq!(daemon.text(), PAGE.replace("p-4", &saved));
    }
}

/// Only what is saved is worth a build, and only one.
#[test]
fn what_hosts_refuse_is_built_once_and_only_when_it_is_saved() {
    let daemon = Daemon::start("refuse");
    let mut hosts = [connect(&daemon.hub), connect(&daemon.hub)];
    let mut refuse = |request| {
        daemon.ask(request);
        for host in &mut hosts {
            let generation = loop {
                if let HotPatchMsg::SourceEdits { generation, .. } = next(host) {
                    break generation;
                }
            };
            let detail = format!("refused {generation}");
            send(
                host,
                &HotPatchMsg::ReloadAck {
                    generation,
                    ok: false,
                    applied: false,
                    applied_ms: 1,
                    detail,
                },
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    refuse(SourceRequest::preview(page_edit("p-9")));
    refuse(SourceRequest::EndPreview);
    assert!(daemon.builds.is_empty(), "{:?}", daemon.builds.try_recv());
    refuse(SourceRequest::edit(page_edit("p-5")));
    assert!(
        daemon
            .builds
            .try_recv()
            .is_ok_and(|why| why.starts_with("refused"))
    );
    assert!(daemon.builds.is_empty(), "{:?}", daemon.builds.try_recv());
}

/// A tool saves a file, and a moment later the system reports the same file.
#[test]
fn a_change_of_a_tool_counts_once() {
    let daemon = Daemon::start("once");
    let mut host = connect(&daemon.hub);
    daemon.ask(SourceRequest::edit(page_edit("p-6")));
    let HotPatchMsg::SourceEdits { generation, .. } = next(&mut host) else {
        panic!("the edit is sent")
    };
    // The host has not answered yet, so whoever waits goes on waiting.
    std::thread::sleep(Duration::from_millis(300));
    let cycle = || daemon.coord.last_cycle().expect("something was shown");
    assert_eq!(
        (cycle().tier.as_str(), cycle().generation),
        ("tier1", generation)
    );
    // Neither does a save that changes nothing on screen end that.
    std::fs::write(
        daemon.app.path("page.rs"),
        format!("{}// The end.\n", daemon.text()),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(cycle().tier, "tier1");
    let ack = HotPatchMsg::ReloadAck {
        generation,
        ok: true,
        applied: true,
        applied_ms: 1,
        detail: String::new(),
    };
    send(&mut host, &ack);
    std::thread::sleep(Duration::from_millis(100));
    std::fs::write(daemon.app.path("page.rs"), format!("{}\n", daemon.text())).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while cycle().tier != "noop" && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(cycle().tier, "noop");
}

/// The network next to this computer may show the app, and not write its source.
#[test]
fn a_page_of_somebody_else_cannot_connect() {
    let (events_tx, _events) = unbounded();
    let hub = DevWsHub::bind("127.0.0.1:0", events_tx).unwrap();
    let connect_from = |origin: &str| {
        let stream = TcpStream::connect(hub.local_addr()).unwrap();
        let mut request = format!("ws://{}", hub.local_addr())
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        tungstenite::client(request, stream).is_ok()
    };
    assert!(connect_from("http://localhost:8080"));
    assert!(!connect_from("https://evil.example"));
}

#[test]
fn compute_place_remap_populates_place_moves_for_reordered_components() {
    use nativeview_abi::{PlaceRemap, RemappedPlace};

    let built = r#"fn page() -> impl View {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "a")
            Counter(test_id: "b")
        }
    }
}
"#;
    let swapped = r#"fn page() -> impl View {
    view! {
        Node(test_id: "col") {
            Counter(test_id: "b")
            Node(class: "p-4") {
                Counter(test_id: "a")
            }
        }
    }
}
"#;

    let mut app = App::new("place-moves");
    app.write("page.rs", built);
    app.build();

    app.write("page.rs", swapped);
    let _ = app.live.save(&[app.path("page.rs")]);
    let roots = [app.dir.join("app/src")];
    let next = Live::snapshot(&roots, &[], &[], &[]);
    let (gen_id, bytes) = app.live.compute_place_remap(&next);
    assert_eq!(gen_id, 1);
    assert!(!bytes.is_empty());

    let remap: PlaceRemap = NvDecode::decode_exact(&bytes).expect("decode PlaceRemap");
    let page = remap
        .files
        .iter()
        .find(|f| f.file == "app/src/page.rs")
        .expect("page.rs remap entry");
    assert!(
        !page.moves.is_empty(),
        "reordered/wrapped components must populate FilePlaceRemap.moves"
    );
    // `Counter(test_id: "a")` moved from line 4 col 13 -> line 6 col 17!
    assert_eq!(
        remap.map_to_old("app/src/page.rs", 6, 17),
        RemappedPlace::Moved(4, 13)
    );
    // `Counter(test_id: "b")` moved from line 5 col 13 -> line 4 col 13!
    assert_eq!(
        remap.map_to_old("app/src/page.rs", 4, 13),
        RemappedPlace::Moved(5, 13)
    );
}
