//! Live Chrome CDP E2E parity probes (`dev-probes`) for `nativeview-canvas-web` (96x96 Canvas2D)
//! and `nativeview-charts-web` (160x96 Web SVG) sharing one generic host-mount helper.

use std::cell::RefCell;

use nativeview_backend_web::WebBackend;
use nativeview_canvas::parity::{
    PARITY_96X96_HEIGHT, PARITY_96X96_OP_COUNT, PARITY_96X96_WIDTH, PARITY_96X96_WORD_LEN,
    canonical_parity_96x96_draw_list, verify_canonical_parity_96x96,
};
use nativeview_canvas::Canvas;
use nativeview_canvas_web::CanvasWebSystem;
use nativeview_charts::parity::{
    PARITY_HEIGHT as CHART_H, PARITY_WIDTH as CHART_W, canonical_area_spec,
    canonical_heatmap_spec, canonical_parity_palette, canonical_stacked_bar_spec,
    verify_canonical_area, verify_canonical_heatmap, verify_canonical_stacked_bar,
};
use nativeview_charts::{ChartSpec, ChartValue};
use nativeview_charts_web::ChartWebSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::Layout;
use wasm_bindgen::prelude::*;

struct MountedParity {
    host: web_sys::Element,
    _backend: WebBackend,
}

thread_local! {
    static CANVAS_PARITY: RefCell<Option<MountedParity>> = const { RefCell::new(None) };
    static CHARTS_PARITY: RefCell<Option<MountedParity>> = const { RefCell::new(None) };
}

fn mount_parity_host(
    slot: &'static std::thread::LocalKey<RefCell<Option<MountedParity>>>,
    elem_id: &str,
    w: u32,
    h: u32,
    populate: impl FnOnce(&mut Transaction<'_>, NodeId),
    register: impl FnOnce(&mut WebBackend),
) -> Result<(), String> {
    let doc = web_sys::window()
        .and_then(|win| win.document())
        .ok_or("missing document")?;
    if let Some(prev) = doc.get_element_by_id(elem_id) {
        prev.remove();
    }
    let host = doc.create_element("div").map_err(|_| "create host")?;
    host.set_id(elem_id);
    let _ = host.set_attribute(
        "style",
        &format!(
            "position:fixed;left:0;top:0;width:{w}px;height:{h}px;z-index:2147483647;background:transparent;overflow:hidden;"
        ),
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
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        populate(&mut tx, node);
        tx.commit_into(&mut changes);
    }

    let mut backend = WebBackend::mount_into(host.clone());
    register(&mut backend);
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    backend
        .commit(&store, &changes)
        .map_err(|e| format!("commit: {e:?}"))?;

    slot.with(|cell| {
        *cell.borrow_mut() = Some(MountedParity {
            host,
            _backend: backend,
        });
    });
    Ok(())
}

fn unmount_parity_host(slot: &'static std::thread::LocalKey<RefCell<Option<MountedParity>>>) {
    slot.with(|cell| {
        if let Some(mounted) = cell.borrow_mut().take() {
            mounted.host.remove();
        }
    });
}

#[wasm_bindgen]
pub fn nv_probe_canvas_parity_mount() -> String {
    let dl = canonical_parity_96x96_draw_list();
    if dl.len() != PARITY_96X96_OP_COUNT {
        return format!("FAIL: expected {PARITY_96X96_OP_COUNT} ops, got {}", dl.len());
    }
    let mut words = Vec::new();
    if !dl.write_words(&mut words) || words.len() != PARITY_96X96_WORD_LEN {
        return format!("FAIL: expected {PARITY_96X96_WORD_LEN} words, got {}", words.len());
    }
    match mount_parity_host(
        &CANVAS_PARITY,
        "nv-canvas-parity-probe",
        PARITY_96X96_WIDTH,
        PARITY_96X96_HEIGHT,
        |tx, node| {
            tx.edit::<Canvas>(node).draw_list(Some(&dl)).generation(1);
        },
        |backend| {
            backend.register_table_system(CanvasWebSystem::new());
        },
    ) {
        Ok(()) => "PASS: mounted 96x96 canonical canvas".to_owned(),
        Err(err) => format!("FAIL: {err}"),
    }
}

#[wasm_bindgen]
pub fn nv_probe_canvas_parity_verify(rgba: &[u8]) -> String {
    let expected_len = (PARITY_96X96_WIDTH * PARITY_96X96_HEIGHT * 4) as usize;
    if rgba.len() != expected_len {
        return format!("FAIL: expected {expected_len} RGBA bytes, got {}", rgba.len());
    }
    let sample = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * PARITY_96X96_WIDTH + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    match verify_canonical_parity_96x96(sample, 2) {
        Ok(()) => "PASS: all 12 canonical 96x96 probes matched Web Canvas2D".to_owned(),
        Err(err) => format!("FAIL: {err}"),
    }
}

#[wasm_bindgen]
pub fn nv_probe_canvas_parity_unmount() {
    unmount_parity_host(&CANVAS_PARITY);
}

fn chart_spec_for_kind(kind: &str) -> Result<ChartSpec, String> {
    match kind {
        "stacked_bar" => Ok(canonical_stacked_bar_spec()),
        "area" => Ok(canonical_area_spec()),
        "heatmap" => Ok(canonical_heatmap_spec()),
        other => Err(format!("unknown canonical chart kind: {other}")),
    }
}

#[wasm_bindgen]
pub fn nv_probe_charts_parity_mount(kind: &str) -> String {
    let spec = match chart_spec_for_kind(kind) {
        Ok(s) => s,
        Err(err) => return format!("FAIL: {err}"),
    };
    match mount_parity_host(
        &CHARTS_PARITY,
        "nv-charts-parity-probe",
        CHART_W,
        CHART_H,
        |tx, node| {
            ChartValue {
                spec: Some(spec),
                palette: Some(canonical_parity_palette()),
                ..Default::default()
            }
            .write(tx, node);
        },
        |backend| {
            backend.register_table_system(ChartWebSystem);
        },
    ) {
        Ok(()) => format!("PASS: mounted 160x96 canonical {kind} chart"),
        Err(err) => format!("FAIL: {err}"),
    }
}

#[wasm_bindgen]
pub fn nv_probe_charts_parity_verify(kind: &str, rgba: &[u8]) -> String {
    let res = match kind {
        "stacked_bar" => verify_canonical_stacked_bar(rgba, 4),
        "area" => verify_canonical_area(rgba, 4),
        "heatmap" => verify_canonical_heatmap(rgba, 4),
        other => Err(format!("unknown canonical chart kind: {other}")),
    };
    match res {
        Ok(()) => format!("PASS: all canonical 160x96 {kind} probes matched Web SVG"),
        Err(err) => format!("FAIL: {err}"),
    }
}

#[wasm_bindgen]
pub fn nv_probe_charts_parity_unmount() {
    unmount_parity_host(&CHARTS_PARITY);
}
