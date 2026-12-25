//! `nv pair` hands its app the window state of the paired hosts (`NvWireKind::HostEvents`):
//! the host environment a live `SurfaceRuntime` thin client reports reaches the app, the app's
//! frame follows it back to the client, the latest report from any peer wins, and a reloaded app
//! gets the current state again before its first frame.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::unbounded;
use nativeview_abi::{
    encode_host_environment, DispatchResult, FrameId, HostEnvironmentRef, HostServiceId,
    NvHostEventBatchBuilder, NvHostEventBatchRef, ValidatedEvents, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
    NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA, SERVICE_WINDOW,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_wire::{parse_wire_uri, NvWireClient, NvWireClientConfig, NvWireFrame, NvWireKind};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

use super::{PairControlMsg, PairSession, PairedApp};

/// Renders the toolkit of the last host environment it received as its only text.
struct ToolkitLabelApp {
    store: NodeStore,
    label: NodeId,
    enc: WireEncoder,
    changes: ChangeSet,
    dirty: bool,
    buf: Vec<u8>,
    received: Arc<Mutex<Vec<u32>>>,
}

impl ToolkitLabelApp {
    fn new() -> (Self, Arc<Mutex<Vec<u32>>>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let label = {
            let mut tx = store.tx();
            let label = tx.create();
            tx.edit::<TextContent>(label).text("toolkit:none");
            tx.set_children(NodeId::ROOT, &[label]);
            tx.commit_into(&mut changes);
            label
        };
        let received = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            store,
            label,
            enc: WireEncoder::default(),
            changes,
            dirty: true,
            buf: Vec::new(),
            received: Arc::clone(&received),
        };
        (app, received)
    }
}

impl PairedApp for ToolkitLabelApp {
    fn render(&mut self, _frame_id: FrameId) -> Cow<'_, [u8]> {
        if !std::mem::take(&mut self.dirty) {
            return Cow::Borrowed(&[]);
        }
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        Cow::Borrowed(&self.buf)
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> DispatchResult {
        DispatchResult::default()
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        let parsed = NvHostEventBatchRef::parse(batch).expect("window state batch");
        let mut changed = false;
        for rec in parsed.iter() {
            assert_eq!(rec.service_id, HostServiceId(SERVICE_WINDOW));
            if rec.method_or_event_or_channel != NV_EVENT_WINDOW_HOST_ENVIRONMENT {
                continue;
            }
            let toolkit = HostEnvironmentRef::parse(rec.payload).expect("valid environment").host_toolkit;
            self.received.lock().unwrap().push(toolkit);
            self.changes = ChangeSet::default();
            let mut tx = self.store.tx();
            tx.edit::<TextContent>(self.label).text(&format!("toolkit:{toolkit}"));
            tx.commit_into(&mut self.changes);
            self.dirty = true;
            changed = true;
        }
        changed
    }

    fn reload(&mut self, _dylib_path: &std::path::Path, _generation: u64, _base_generation: u64, _place_remap: &[u8]) -> Result<u64, String> {
        Ok(2)
    }
}

fn environment(toolkit: u32) -> Vec<u8> {
    let mut out = Vec::new();
    encode_host_environment(toolkit, &[nativeview_abi::Key64::of("nv.toggle").0], &mut out);
    out
}

fn scene_text(rt: &SurfaceRuntime) -> String {
    let Ok(guard) = rt.acquire_scene() else {
        return String::new();
    };
    let view = guard.view();
    if view.text_slab.is_null() || view.text_slab_len == 0 {
        return String::new();
    }
    // SAFETY: `guard` holds the scene read lock for `text_slab_len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn pump_until(
    session: &mut PairSession<ToolkitLabelApp>,
    rt: &mut SurfaceRuntime,
    control: Option<&crossbeam_channel::Receiver<PairControlMsg>>,
    mut pred: impl FnMut(&mut SurfaceRuntime) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        let _ = session.poll_once(control);
        let _ = rt.tick(0.016);
        if pred(rt) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn pair_session_hands_its_app_the_paired_hosts_environment_latest_wins_and_replays_on_reload() {
    let (app, received) = ToolkitLabelApp::new();
    let token = "cli-pair-host-events".to_owned();
    let mut session = PairSession::start(app, "127.0.0.1", 0, 0, token.clone(), 400.0, 300.0).expect("start");
    let ws_addr = session.ws_addr();

    let mut rt = RuntimeBuilder::new().viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 2.0 }).build();
    rt.push_host_event(HostServiceId(SERVICE_WINDOW), NV_EVENT_WINDOW_HOST_ENVIRONMENT, &environment(NV_HOST_TOOLKIT_APPKIT))
        .expect("push environment");
    rt.pair_connect(&format!("ws://{ws_addr}/nativeview-wire"), &token).expect("pair_connect");

    assert!(
        pump_until(&mut session, &mut rt, None, |rt| scene_text(rt).contains(&format!("toolkit:{NV_HOST_TOOLKIT_APPKIT}"))),
        "the app renders for the paired host's toolkit and the client shows it: {:?}",
        scene_text(&rt)
    );
    assert_eq!(*received.lock().unwrap(), vec![NV_HOST_TOOLKIT_APPKIT]);

    // A second paired host reports a different environment: the latest report wins.
    let peer = NvWireClient::connect_uri_sync(
        &parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).expect("peer uri"),
        &NvWireClientConfig::new(token.clone(), "second-host"),
    )
    .expect("connect second host");
    let mut batch = NvHostEventBatchBuilder::new();
    batch.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &environment(NV_HOST_TOOLKIT_SKIA)).unwrap();
    peer.send_frame(&NvWireFrame::new(NvWireKind::HostEvents, 1, batch.as_bytes().to_vec())).expect("send HostEvents");
    assert!(pump_until(&mut session, &mut rt, None, |rt| scene_text(rt).contains(&format!("toolkit:{NV_HOST_TOOLKIT_SKIA}"))));

    // The same report again changes nothing.
    peer.send_frame(&NvWireFrame::new(NvWireKind::HostEvents, 2, batch.as_bytes().to_vec())).expect("resend");
    let deadline = Instant::now() + Duration::from_millis(150);
    while Instant::now() < deadline {
        let _ = session.poll_once(None);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*received.lock().unwrap(), vec![NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA]);

    // A reloaded app starts without the environment: the session replays the latest one to it.
    let (tx, rx) = unbounded();
    tx.send(PairControlMsg::DylibReload {
        generation: 2,
        base_generation: 1,
        path: PathBuf::from("reloaded.dylib"),
        place_remap: Vec::new(),
    })
    .unwrap();
    let _ = session.poll_once(Some(&rx));
    assert_eq!(
        *received.lock().unwrap(),
        vec![NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA, NV_HOST_TOOLKIT_SKIA],
        "the reload replays the current environment before the first frame"
    );

    peer.close();
    rt.pair_disconnect().expect("disconnect");
}
