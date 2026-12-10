//! Live Chrome CDP probe (`dev-probes`) for `nativeview-gestures-web`: a real `WebBackend`
//! mounted into `#nv-gesture-probe` with `install_gestures_web`, so trusted CDP pointer, touch
//! and ctrl+wheel input runs through the real DOM listeners, the shared `GestureEngineState` and
//! the coalesced timer. `hosts/web-shell/e2e/platform/gestures.mjs` drives it.
//!
//! ```text
//! #nv-gesture-probe 400×300 (fixed at 0,0)
//! ├─ card   (0,0)     240×240  simultaneous(pinch, rotate, free pan)
//! │  └─ button (20,20) 80×40   exclusive(double tap, tap)
//! ├─ row    (260,160) 140×140  horizontal pan
//! └─ plain  (260,0)   140×140  no gestures
//! ```

use std::cell::RefCell;
use std::fmt::Write as _;

use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_gestures::{
    GestureEvent, GestureSpec, GestureTable, NodeGestures, PanConfig, PinchConfig, RotateConfig,
    TapConfig,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{DebugId, Layout, Position};
use wasm_bindgen::prelude::*;

const HOST_ID: &str = "nv-gesture-probe";

struct Mounted {
    host: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
    changes: ChangeSet,
    /// `(name, node)` of the four fixture nodes.
    nodes: [(&'static str, NodeId); 4],
}

thread_local! {
    static MOUNTED: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn boxed(tx: &mut Transaction<'_>, name: &str, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    tx.set_str(id, DebugId::TEST_ID, name);
    id
}

fn write_rows(tx: &mut Transaction<'_>, nodes: &[(&'static str, NodeId); 4]) {
    let photo = NodeGestures::new().gesture(GestureSpec::simultaneous([
        PinchConfig::new().into(),
        RotateConfig::new().into(),
        PanConfig::free().into(),
    ]));
    let taps = NodeGestures::new().gesture(GestureSpec::exclusive([
        TapConfig::new().count(2).into(),
        TapConfig::new().into(),
    ]));
    let row = NodeGestures::new().gesture(PanConfig::horizontal());
    for ((_, node), g) in nodes.iter().zip([photo, taps, row]) {
        // Removed nodes (`nv_probe_gestures_remove_card`) stay removed.
        if tx.store().is_live(*node)
            && let Ok(value) = g.compile()
        {
            value.write(tx, *node);
        }
    }
}

fn report(res: Result<String, String>) -> String {
    match res {
        Ok(msg) => format!("PASS: {msg}"),
        Err(err) => format!("FAIL: {err}"),
    }
}

fn mount() -> Result<String, String> {
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("missing document")?;
    if let Some(prev) = doc.get_element_by_id(HOST_ID) {
        prev.remove();
    }
    MOUNTED.with(|m| m.borrow_mut().take());
    let host = doc.create_element("div").map_err(|_| "create host")?;
    host.set_id(HOST_ID);
    let _ = host.set_attribute(
        "style",
        "position:fixed;left:0;top:0;width:400px;height:300px;z-index:2147483647;background:#eee;",
    );
    doc.body()
        .ok_or("missing body")?
        .append_child(&host)
        .map_err(|_| "append host")?;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(400.0))
        .height(Length::points(300.0));
    let card = boxed(&mut tx, "gp-card", 0.0, 0.0, 240.0, 240.0);
    let button = boxed(&mut tx, "gp-button", 20.0, 20.0, 80.0, 40.0);
    let row = boxed(&mut tx, "gp-row", 260.0, 160.0, 140.0, 140.0);
    let plain = boxed(&mut tx, "gp-plain", 260.0, 0.0, 140.0, 140.0);
    tx.set_children(card, &[button]);
    tx.set_children(NodeId::ROOT, &[card, row, plain]);
    let nodes = [
        ("card", card),
        ("button", button),
        ("row", row),
        ("plain", plain),
    ];
    write_rows(&mut tx, &nodes);
    tx.commit_into(&mut changes);

    let mut backend = WebBackend::mount_into(host.clone());
    let _commands = nativeview_gestures_web::install_gestures_web(&mut backend);
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    backend.set_viewport(SurfaceId::ROOT, vp);
    backend
        .commit(&store, &changes)
        .map_err(|e| format!("commit: {e:?}"))?;
    MOUNTED.with(|m| {
        *m.borrow_mut() = Some(Mounted {
            host,
            backend,
            store,
            changes,
            nodes,
        })
    });
    Ok("mounted card, button, row, plain".to_owned())
}

/// Mounts the fixture (replacing a previous one).
#[wasm_bindgen]
pub fn nv_probe_gestures_mount() -> String {
    report(mount())
}

/// Drains the recognized gestures since the last call, `;`-separated
/// `kind:node:slot:phase:value` (`value`: pinch scale, rotation radians, pan x translation,
/// tap count).
#[wasm_bindgen]
pub fn nv_probe_gestures_drain() -> String {
    MOUNTED.with(|m| {
        let mut m = m.borrow_mut();
        let Some(m) = m.as_mut() else {
            return "FAIL: not mounted".to_owned();
        };
        let mut buf = EventBatchBuf::new();
        m.backend.drain_events(&mut buf);
        let mut out = String::new();
        for ev in buf.as_validated().iter() {
            let Some(g) = GestureEvent::decode(&ev) else {
                continue;
            };
            let name = m
                .nodes
                .iter()
                .find(|(_, n)| *n == ev.node())
                .map_or("?", |(s, _)| s);
            let (kind, value) = match g {
                GestureEvent::Tap(t) => ("tap", t.tap_count as f32),
                GestureEvent::LongPress(_) => ("long_press", 0.0),
                GestureEvent::Pan(p) => ("pan", p.translation_x),
                GestureEvent::Swipe(_) => ("swipe", 0.0),
                GestureEvent::Pinch(p) => ("pinch", p.scale),
                GestureEvent::Rotate(r) => ("rotate", r.rotation_rad),
                GestureEvent::StateChange(_) => ("state", 0.0),
                GestureEvent::Custom(_) => ("custom", 0.0),
            };
            let slot = ev.gesture_slot().unwrap_or(u16::MAX);
            let phase = g.common().phase;
            let _ = write!(out, "{kind}:{name}:{slot}:{phase:?}:{value:.4};");
        }
        out
    })
}

/// Detaches (`false`) or re-attaches (`true`) every `nv.gesture` row, keeping the nodes.
#[wasm_bindgen]
pub fn nv_probe_gestures_set_rows(on: bool) -> String {
    MOUNTED.with(|m| {
        let mut m = m.borrow_mut();
        let Some(m) = m.as_mut() else {
            return "FAIL: not mounted".to_owned();
        };
        let mut tx = m.store.tx();
        if on {
            write_rows(&mut tx, &m.nodes);
        } else {
            for (_, n) in &m.nodes {
                if tx.store().is_live(*n) {
                    tx.detach::<GestureTable>(*n);
                }
            }
        }
        tx.commit_into(&mut m.changes);
        report(
            m.backend
                .commit(&m.store, &m.changes)
                .map(|_| format!("rows {on}"))
                .map_err(|e| format!("{e:?}")),
        )
    })
}

/// Removes the card subtree (a running card gesture must end `Cancelled`).
#[wasm_bindgen]
pub fn nv_probe_gestures_remove_card() -> String {
    MOUNTED.with(|m| {
        let mut m = m.borrow_mut();
        let Some(m) = m.as_mut() else {
            return "FAIL: not mounted".to_owned();
        };
        let mut tx = m.store.tx();
        tx.remove(m.nodes[0].1);
        tx.commit_into(&mut m.changes);
        report(
            m.backend
                .commit(&m.store, &m.changes)
                .map(|_| "card removed".to_owned())
                .map_err(|e| format!("{e:?}")),
        )
    })
}

/// Unmounts the fixture (dropping the backend detaches every listener).
#[wasm_bindgen]
pub fn nv_probe_gestures_unmount() {
    MOUNTED.with(|m| {
        if let Some(m) = m.borrow_mut().take() {
            m.host.remove();
        }
    });
}
