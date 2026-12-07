//! Live Chrome CDP probe (`e2e-probe` feature) mounting the single-sourced 96×96 canonical
//! canvas parity scene through `WebBackend` + [`crate::CanvasWebSystem`] (`WebCanvas2dPainter`)
//! and verifying Chrome's live RGBA readback through
//! [`nativeview_canvas::parity::verify_canonical_parity_96x96`].

use std::cell::RefCell;

use nativeview_backend_web::WebBackend;
use nativeview_canvas::parity::{
    PARITY_96X96_HEIGHT, PARITY_96X96_OP_COUNT, PARITY_96X96_WIDTH, PARITY_96X96_WORD_LEN,
    canonical_parity_96x96_draw_list, verify_canonical_parity_96x96,
};
use nativeview_canvas::Canvas;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use wasm_bindgen::prelude::*;

use crate::CanvasWebSystem;

struct MountedCanvasParity {
    host: web_sys::Element,
    _backend: WebBackend,
}

thread_local! {
    static CANVAS_PARITY: RefCell<Option<MountedCanvasParity>> = const { RefCell::new(None) };
}

fn mount_inner() -> Result<String, String> {
    let dl = canonical_parity_96x96_draw_list();
    if dl.len() != PARITY_96X96_OP_COUNT {
        return Err(format!("expected {} ops, got {}", PARITY_96X96_OP_COUNT, dl.len()));
    }
    let mut words = Vec::new();
    if !dl.write_words(&mut words) || words.len() != PARITY_96X96_WORD_LEN {
        return Err(format!("expected {} words, got {}", PARITY_96X96_WORD_LEN, words.len()));
    }

    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("missing document")?;
    if let Some(prev) = doc.get_element_by_id("nv-canvas-parity-probe") {
        prev.remove();
    }
    let host = doc.create_element("div").map_err(|_| "create host")?;
    host.set_id("nv-canvas-parity-probe");
    let _ = host.set_attribute(
        "style",
        "position:fixed;left:0;top:0;width:96px;height:96px;z-index:2147483647;background:transparent;",
    );
    doc.body()
        .ok_or("missing body")?
        .append_child(&host)
        .map_err(|_| "append host")?;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(PARITY_96X96_WIDTH as f32))
            .height(Length::points(PARITY_96X96_HEIGHT as f32));
        let canvas = tx.create();
        tx.set_children(NodeId::ROOT, &[canvas]);
        tx.edit::<Layout>(canvas)
            .width(Length::points(PARITY_96X96_WIDTH as f32))
            .height(Length::points(PARITY_96X96_HEIGHT as f32));
        tx.edit::<Canvas>(canvas).draw_list(Some(&dl)).generation(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = WebBackend::mount_into(host.clone());
    backend.register_table_system(CanvasWebSystem::new());
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        Viewport {
            width: PARITY_96X96_WIDTH as f32,
            height: PARITY_96X96_HEIGHT as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).map_err(|e| format!("commit: {e:?}"))?;

    CANVAS_PARITY.with(|slot| {
        *slot.borrow_mut() = Some(MountedCanvasParity {
            host,
            _backend: backend,
        });
    });
    Ok("mounted 96x96 canonical canvas".to_owned())
}

#[wasm_bindgen]
pub fn nv_probe_canvas_parity_mount() -> String {
    match mount_inner() {
        Ok(msg) => format!("PASS: {msg}"),
        Err(err) => format!("FAIL: {err}"),
    }
}

#[wasm_bindgen]
pub fn nv_probe_canvas_parity_verify(rgba: &[u8]) -> String {
    let expected_len = (PARITY_96X96_WIDTH * PARITY_96X96_HEIGHT * 4) as usize;
    if rgba.len() != expected_len {
        return format!("FAIL: expected {expected_len} RGBA bytes, got {}", rgba.len());
    }
    match verify_canonical_parity_96x96(
        |x, y| {
            let off = ((y * PARITY_96X96_WIDTH + x) * 4) as usize;
            [rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]]
        },
        2,
    ) {
        Ok(()) => "PASS: all 12 canonical 96x96 probes matched Web Canvas2D".to_owned(),
        Err(err) => format!("FAIL: {err}"),
    }
}

#[wasm_bindgen]
pub fn nv_probe_canvas_parity_unmount() {
    CANVAS_PARITY.with(|slot| {
        if let Some(m) = slot.borrow_mut().take() {
            m.host.remove();
        }
    });
}
