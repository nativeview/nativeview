//! Live Chrome CDP probe (`e2e-probe` feature) mounting the single-sourced 160x96 canonical
//! chart parity scenes (`stacked_bar`, `area`, `heatmap`) through `WebBackend` +
//! [`crate::ChartWebSystem`] (`var(--nv-chart-*)` CSS custom properties + CSP-safe `<svg>`) and
//! verifying Chrome's captured RGBA pixels through `nativeview_charts::parity`.

use std::cell::RefCell;

use nativeview_backend_web::WebBackend;
use nativeview_charts::parity::{
    PARITY_HEIGHT, PARITY_WIDTH, canonical_area_spec, canonical_heatmap_spec,
    canonical_parity_palette, canonical_stacked_bar_spec, verify_canonical_area,
    verify_canonical_heatmap, verify_canonical_stacked_bar,
};
use nativeview_charts::{ChartSpec, ChartValue};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use wasm_bindgen::prelude::*;

use crate::ChartWebSystem;

struct MountedChartParity {
    host: web_sys::Element,
    _backend: WebBackend,
}

thread_local! {
    static CHART_PARITY: RefCell<Option<MountedChartParity>> = const { RefCell::new(None) };
}

fn spec_for_kind(kind: &str) -> Result<ChartSpec, String> {
    match kind {
        "stacked_bar" => Ok(canonical_stacked_bar_spec()),
        "area" => Ok(canonical_area_spec()),
        "heatmap" => Ok(canonical_heatmap_spec()),
        other => Err(format!("unknown canonical chart kind: {other}")),
    }
}

fn mount_inner(kind: &str) -> Result<String, String> {
    let spec = spec_for_kind(kind)?;
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("missing document")?;
    if let Some(prev) = doc.get_element_by_id("nv-charts-parity-probe") {
        prev.remove();
    }
    let host = doc.create_element("div").map_err(|_| "create host")?;
    host.set_id("nv-charts-parity-probe");
    let _ = host.set_attribute(
        "style",
        "position:fixed;left:0;top:0;width:160px;height:96px;z-index:2147483647;background:transparent;overflow:hidden;",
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
            .width(Length::points(PARITY_WIDTH as f32))
            .height(Length::points(PARITY_HEIGHT as f32));
        let chart = tx.create();
        tx.set_children(NodeId::ROOT, &[chart]);
        tx.edit::<Layout>(chart)
            .width(Length::points(PARITY_WIDTH as f32))
            .height(Length::points(PARITY_HEIGHT as f32));
        ChartValue {
            spec: Some(spec),
            palette: Some(canonical_parity_palette()),
            ..Default::default()
        }
        .write(&mut tx, chart);
        tx.commit_into(&mut changes);
    }

    let mut backend = WebBackend::mount_into(host.clone());
    backend.register_table_system(ChartWebSystem);
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        Viewport {
            width: PARITY_WIDTH as f32,
            height: PARITY_HEIGHT as f32,
            scale_factor: 1.0,
        },
    );
    backend
        .commit(&store, &changes)
        .map_err(|e| format!("commit: {e:?}"))?;

    CHART_PARITY.with(|slot| {
        *slot.borrow_mut() = Some(MountedChartParity {
            host,
            _backend: backend,
        });
    });
    Ok(format!("mounted 160x96 canonical {kind} chart"))
}

#[wasm_bindgen]
pub fn nv_probe_charts_parity_mount(kind: &str) -> String {
    match mount_inner(kind) {
        Ok(msg) => format!("PASS: {msg}"),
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
    CHART_PARITY.with(|slot| {
        if let Some(mounted) = slot.borrow_mut().take() {
            mounted.host.remove();
        }
    });
}
