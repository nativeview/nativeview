//! Browser benchmark and edge-case probe for the web backend's live DOM sync
//! (`WebBackend::commit` -> `commit_live_dom`), driven over CDP by `run.mjs`.
//!
//! The benchmark keeps one mounted [`WebBackend`] with `n` rows and exposes a two-step frame:
//! [`nv_dom_bench_prepare`] builds the scenario's transaction (pure Rust, untimed) and
//! [`nv_dom_bench_commit`] commits it, so the driver times and counts the JS<->wasm string
//! crossings of the DOM sync alone. [`nv_dom_bench_verify`] checks the DOM against the store
//! after every scenario; [`edge::nv_dom_sync_edge_cases`] covers the sync contract's edge cases.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#![cfg(target_arch = "wasm32")]

mod edge;
mod fixture;
mod oracle;

use std::cell::RefCell;
use std::fmt::Write as _;

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_web::SvgWebSystem;
use nativeview_tables::CursorKind;
use nativeview_tables::tables::{Accessibility, DebugId, FlexDirection, FlexWrap, Interaction, Layout, TextContent, Typography, Visual};
use nativeview_web_element::{WebElement, WebElementAttrs};
use nativeview_web_element_web::WebElementWebSystem;
use wasm_bindgen::prelude::*;

pub use edge::nv_dom_sync_edge_cases;

/// Every fourth row is a container whose own text is a leading text node before a child element.
const CONTAINER_EVERY: usize = 4;
const BG_A: Rgba = Rgba::rgb(15, 23, 42);
const BG_B: Rgba = Rgba::rgb(30, 64, 175);

/// The benchmark scenarios, in the order `run.mjs` runs them (index = scenario id).
const SCENARIOS: &[&str] = &["idle", "text-one", "text-all", "class-all", "aria-all", "text-empty-toggle", "custom-classes"];

struct Bench {
    host: web_sys::Element,
    web: WebBackend,
    store: NodeStore,
    rows: Vec<NodeId>,
    pending: Option<ChangeSet>,
}

thread_local! {
    static BENCH: RefCell<Option<Bench>> = const { RefCell::new(None) };
}

fn with_bench<R>(f: impl FnOnce(&mut Bench) -> R) -> R {
    BENCH.with_borrow_mut(|b| f(b.as_mut().expect("nv_dom_bench_setup must run first")))
}

/// Comma-separated scenario names; the scenario id is the position.
#[wasm_bindgen]
pub fn nv_dom_bench_scenarios() -> String {
    SCENARIOS.join(",")
}

/// Mounts a fresh backend into a new `<div>` and prepares the initial mount of `n` rows (commit
/// it with [`nv_dom_bench_commit`] to time the mount).
#[wasm_bindgen]
pub fn nv_dom_bench_setup(n: u32, icons: bool, styled: bool) {
    nv_dom_bench_teardown();
    let host = fixture::append_host().expect("bench host");
    let mut web = WebBackend::mount_into(host.clone());
    if icons {
        web.register_table_system(SvgWebSystem);
    } else {
        web.register_table_system(WebElementWebSystem);
    }
    let mut store = fixture::new_store();
    let mut rows = Vec::with_capacity(n as usize);
    let pending = fixture::transact(&mut store, |tx| {
        let _ = tx.create_at(NodeId::ROOT);
        if icons {
            let picture = SvgPicture::from_stroked_paths(24., 24., 1.75, &[
                "M3 5 L21 5 L21 19 L3 19 Z", "M3 9 L21 9", "M7 12 L9 14 L7 16", "M12 16 L16 16",
            ]);
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row).flex_wrap(FlexWrap::Wrap);
            for i in 0..n {
                let id = tx.create();
                tx.edit::<Layout>(id).width(Length::points(32.)).height(Length::points(32.));
                tx.edit::<Svg>(id).picture(Some(&picture)).tint(Some(if i % 2 == 0 { BG_A } else { BG_B }));
                rows.push(id);
            }
            tx.set_children(NodeId::ROOT, &rows);
            return;
        }
        let attrs = WebElementAttrs([("data-kind".to_owned(), "project".to_owned())].into());
        for i in 0..n as usize {
            let row = tx.create();
            tx.edit::<TextContent>(row).text(&format!("row {i}"));
            tx.edit::<Visual>(row).background(BG_A);
            if styled {
                tx.edit::<Layout>(row).height(Length::points(32.)).padding_left(Length::points(12.));
                tx.edit::<Typography>(row).color(Rgba::WHITE).font_size(16.);
                tx.edit::<Interaction>(row).cursor(CursorKind::Pointer);
                tx.edit::<WebElement>(row).tag("section").attrs(Some(&attrs));
                rows.push(row);
                continue;
            }
            tx.edit::<Accessibility>(row).label(&format!("label {i}"));
            tx.edit::<DebugId>(row).test_id(&format!("r{i}"));
            if i.is_multiple_of(CONTAINER_EVERY) {
                let child = tx.create();
                tx.edit::<TextContent>(child).text(&format!("child {i}"));
                tx.set_children(row, &[child]);
            }
            rows.push(row);
        }
        tx.set_children(NodeId::ROOT, &rows);
    });
    BENCH.with_borrow_mut(|b| {
        *b = Some(Bench { host, web, store, rows, pending: Some(pending) });
    });
}

/// Builds scenario `scenario`'s transaction for frame `frame` (untimed); `false` for an unknown id.
#[wasm_bindgen]
pub fn nv_dom_bench_prepare(scenario: u32, frame: u32) -> bool {
    let Some(&name) = SCENARIOS.get(scenario as usize) else {
        return false;
    };
    with_bench(|b| {
        let rows = &b.rows;
        let changes = fixture::transact(&mut b.store, |tx| edit_frame(tx, name, frame, rows));
        b.pending = Some(changes);
    });
    true
}

fn edit_frame(tx: &mut Transaction<'_>, scenario: &str, frame: u32, rows: &[NodeId]) {
    let mut text = String::new();
    for (i, &row) in rows.iter().enumerate() {
        text.clear();
        match scenario {
            "idle" => return,
            "text-one" => {
                if i == frame as usize % rows.len() {
                    let _ = write!(text, "row {i} f{frame}");
                    tx.edit::<TextContent>(row).text(&text);
                }
            }
            "text-all" => {
                let _ = write!(text, "row {i} f{frame}");
                tx.edit::<TextContent>(row).text(&text);
            }
            "class-all" => {
                tx.edit::<Visual>(row).background(if frame.is_multiple_of(2) { BG_A } else { BG_B });
            }
            "aria-all" => {
                let _ = write!(text, "label {i} f{frame}");
                tx.edit::<Accessibility>(row).label(&text);
            }
            "custom-classes" => {
                // A long utility list on one component. Replace half the tokens and
                // keep half on each frame. Transaction and string building are untimed.
                for k in 0..256 {
                    let _ = write!(text, "item-{} ", k + (frame % 2) * 128);
                }
                tx.edit::<WebElement>(row).tag("x-row").classes(&text);
                return;
            }
            "text-empty-toggle" => {
                if frame.is_multiple_of(2) {
                    let _ = write!(text, "x{i}");
                }
                tx.edit::<TextContent>(row).text(&text);
            }
            _ => unreachable!("unknown scenario {scenario}"),
        }
    }
}

/// Commits the prepared transaction (the timed and counted step).
#[wasm_bindgen]
pub fn nv_dom_bench_commit() {
    with_bench(|b| {
        let changes = b.pending.take().unwrap_or_default();
        b.web.commit(&b.store, &changes).expect("bench commit");
    });
}

/// `"OK"` when the mounted tree equals the SSR rendering of the store, else the first mismatch.
#[wasm_bindgen]
pub fn nv_dom_bench_verify() -> String {
    with_bench(|b| match oracle::check_against_ssr(&b.host, &b.web, &b.store) {
        Ok(()) => "OK".to_owned(),
        Err(e) => format!("FAIL: {e}"),
    })
}

/// Drops the mounted backend and removes its host element.
#[wasm_bindgen]
pub fn nv_dom_bench_teardown() {
    if let Some(b) = BENCH.with_borrow_mut(Option::take) {
        b.host.remove();
    }
}
