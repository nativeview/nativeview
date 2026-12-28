//! E2E-only (`issues-probes`) live probe of the native `close` / `toggle` bridges in real
//! Chrome. `close` is dispatched from a queued task, so `run.mjs` lets a task run between
//! phases:
//!
//! 1. `arm`:
//!    - Raw `WebBackend`: an open modal `<dialog>` holds a nested open NV `[popover]` and a
//!      non-NV `<div popover="manual">`; two modality flips (`close()` + `show()` / `showModal()`)
//!      queue `close` events that find the dialog reopened.
//!    - Reactive `nativeview-ui::Dialog`: an open modal `Dialog` holds an `onclose`-less nested NV
//!      `[popover="manual"]`.
//! 2. `check`: zero bridged events from the modality flips; then hide the raw non-NV popover,
//!    hide the NV popovers, and close the raw `<dialog>`.
//! 3. `finish`:
//!    - Raw `WebBackend`: both NV closes arrive target-only (`bubbles == false`,
//!      `NV_EVENT_FLAG_NO_BUBBLE`), the non-NV popover emits zero events, and the store stays
//!      open (the bridge never writes app state).
//!    - Reactive `Dialog`: the nested `onclose`-less popover's `close` is queued target-only for its
//!      own node; pumping it renders nothing and leaves the enclosing `Dialog` open and `:modal`.

use std::cell::RefCell;

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeStore;
use nativeview_tables::tables::Accessibility;
use nativeview_ui::prelude::*;
use nativeview_view::{Text, View, table_fn, view};
use nativeview_web_html::{HtmlSemantics, PopoverMode, SemanticElement};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use nativeview_backend_web_runtime::WebAppSession;
use crate::dom::{
    ProbeResult, body, check, commit, document, matches, new_store, query, report,
};

#[wasm_bindgen(inline_js = "
export function nv_probe_show_popover(el) {
  el.showPopover();
}
export function nv_probe_hide_popover(el) {
  el.hidePopover();
}
")]
extern "C" {
    fn nv_probe_show_popover(el: &web_sys::Element);
    fn nv_probe_hide_popover(el: &web_sys::Element);
}

const DIALOG: NodeId = NodeId::new(2, 0);
const POPOVER: NodeId = NodeId::new(3, 0);

struct Armed {
    host: web_sys::Element,
    web: WebBackend,
    store: NodeStore,
    nested_host: web_sys::Element,
    nested_session: WebAppSession,
}

thread_local! {
    static ARMED: RefCell<Option<Armed>> = const { RefCell::new(None) };
}

fn bare_nested_popover_dialog_app() -> impl View {
    let open = LocalSignal::new(true);
    let state_text = Text(move || if open.get() { "open" } else { "closed" }).test_id("cb-dialog-state");
    view! {
        ThemeProvider(theme: Theme::DARK) {
            Node {
                {state_text}
                Dialog(open: open, keep_mounted: true, test_id: "cb-dialog", title: "Nested Close Probe", on_open_change: move |next: bool| open.set(next)) {
                    // Nested overlay WITHOUT `onclose`: its target-only `toggle` close must never
                    // bubble into the enclosing `Dialog`'s `onclose`.
                    Node(test_id: "cb-bare-popover", with: table_fn(|tx, node| {
                        tx.edit::<HtmlSemantics>(node).popover(Some(PopoverMode::Manual)).data_nv_open(true);
                    })) { Text("bare") }
                }
            }
        }
    }
}

fn with_armed(f: impl FnOnce(&mut Armed) -> ProbeResult) -> ProbeResult {
    ARMED.with(|a| match a.borrow_mut().as_mut() {
        Some(armed) => f(armed),
        None => Err("close-bridge probe not armed".to_owned()),
    })
}

fn drain_custom_events(web: &mut WebBackend) -> Vec<(NodeId, String, bool)> {
    let mut batch = EventBatchBuf::new();
    web.drain_events(&mut batch);
    batch
        .as_validated()
        .iter()
        .filter(|ev| ev.is_custom())
        .map(|ev| (ev.node(), ev.custom_name().to_owned(), ev.bubbles()))
        .collect()
}

/// Phase 1: mount + modality flips while open + mount reactive Dialog with bare nested popover.
#[wasm_bindgen]
pub fn nv_probe_close_bridge_arm() -> String {
    report(arm())
}

fn arm() -> ProbeResult {
    let doc = document()?;
    let body_el = body()?;

    let host = doc.create_element("div").map_err(|_| "create host")?;
    body_el.append_child(&host).map_err(|_| "append host")?;
    let mut web = WebBackend::mount_into(host.clone());
    crate::register_ui_web_systems(web.table_registry_mut());
    let mut store = new_store();
    commit(&mut web, &mut store, |tx| {
        let _ = tx.create_at(NodeId::ROOT);
        let _ = tx.create_at(DIALOG);
        let _ = tx.create_at(POPOVER);
        tx.edit::<HtmlSemantics>(DIALOG)
            .element(Some(SemanticElement::Dialog))
            .open(true);
        tx.edit::<Accessibility>(DIALOG).modal(true);
        tx.edit::<HtmlSemantics>(POPOVER)
            .popover(Some(PopoverMode::Manual))
            .data_nv_open(true);
        tx.set_children(DIALOG, &[POPOVER]);
        tx.set_children(NodeId::ROOT, &[DIALOG]);
    })?;
    let dialog = query(&host, "dialog")?;
    check(matches(&dialog, ":modal"), "dialog opens modally")?;
    for modal in [false, true] {
        commit(&mut web, &mut store, |tx| {
            tx.edit::<Accessibility>(DIALOG).modal(modal);
        })?;
        check(
            dialog.has_attribute("open") && matches(&dialog, ":modal") == modal,
            &format!("modality flip to modal={modal} keeps the dialog open"),
        )?;
    }
    check(
        matches(&query(&host, "[popover]")?, ":popover-open"),
        "nested popover open",
    )?;
    // Non-NV popover inside `dialog` (no `data-nv-id`): closing it must emit zero events.
    let raw_pop = doc.create_element("div").map_err(|_| "create raw pop")?;
    let _ = raw_pop.set_attribute("popover", "manual");
    let _ = raw_pop.set_attribute("data-probe-raw-popover", "1");
    dialog.append_child(&raw_pop).map_err(|_| "append raw pop")?;
    nv_probe_show_popover(&raw_pop);
    check(matches(&raw_pop, ":popover-open"), "raw non-NV popover open")?;
    let _ = drain_custom_events(&mut web);

    // Reactive `Dialog` holding an `onclose`-less nested `[popover="manual"]`.
    let nested_host = doc.create_element("div").map_err(|_| "create nested host")?;
    body_el
        .append_child(&nested_host)
        .map_err(|_| "append nested host")?;
    let nested_backend = WebBackend::mount_into(nested_host.clone());
    let viewport = Viewport {
        width: 1280.0,
        height: 840.0,
        scale_factor: 1.0,
    };
    let mut nested_session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, bare_nested_popover_dialog_app),
        crate::register_ui_web_systems,
        nested_backend,
        viewport,
    );
    nested_session
        .render_initial()
        .map_err(|e| format!("nested render: {e:?}"))?;
    check(
        matches(&query(&nested_host, "dialog")?, ":modal")
            && matches(
                &query(&nested_host, "[data-testid=\"cb-bare-popover\"]")?,
                ":popover-open",
            ),
        "Reactive Dialog and nested bare popover must both open in the top layer",
    )?;

    ARMED.with(|a| {
        *a.borrow_mut() = Some(Armed {
            host,
            web,
            store,
            nested_host,
            nested_session,
        })
    });
    Ok("modal dialog + nested popovers open, modality flipped twice".to_owned())
}

/// Phase 2 (after the queued `close` tasks ran): flips bridged nothing; then close natively.
#[wasm_bindgen]
pub fn nv_probe_close_bridge_check() -> String {
    report(with_armed(|armed| {
        let customs = drain_custom_events(&mut armed.web);
        check(
            customs.is_empty(),
            &format!("modality flips must bridge zero close events, got {customs:?}"),
        )?;
        nv_probe_hide_popover(&query(&armed.host, "[data-probe-raw-popover]")?);
        nv_probe_hide_popover(&query(
            &armed.host,
            &format!("[data-nv-id=\"{}\"]", POPOVER.raw()),
        )?);
        let dialog = query(&armed.host, "dialog")?;
        dialog
            .dyn_ref::<web_sys::HtmlDialogElement>()
            .ok_or("not a <dialog>")?
            .close();
        // Settle initial mount/layout (`ResizeObserver`) events on `nested_session` before hiding
        // the bare popover so Phase 3 proves the popover's target-only `close` alone renders no frame.
        let pre_nested: Vec<_> = armed.nested_session.backend_mut().with_pending_events(|q| {
            q.as_validated()
                .iter()
                .filter(|ev| ev.is_custom())
                .map(|ev| (ev.node(), ev.custom_name().to_owned(), ev.bubbles()))
                .collect()
        });
        check(
            pre_nested.is_empty(),
            &format!("initial Dialog mount must bridge zero custom events, got {pre_nested:?}"),
        )?;
        let _ = armed
            .nested_session
            .pump_events()
            .map_err(|e| format!("nested pre-close pump: {e:?}"))?;
        // Hide the bare `onclose`-less popover inside the reactive `Dialog`.
        nv_probe_hide_popover(&query(
            &armed.nested_host,
            "[data-testid=\"cb-bare-popover\"]",
        )?);
        Ok("0 bridged events after 2 modality flips".to_owned())
    }))
}

/// Phase 3 (after native close / toggle tasks ran): target-only closes + reactive Dialog stays open.
#[wasm_bindgen]
pub fn nv_probe_close_bridge_finish() -> String {
    let result = with_armed(|armed| {
        let mut customs = drain_custom_events(&mut armed.web);
        customs.sort_by_key(|(id, _, _)| id.raw());
        let expected = vec![
            (DIALOG, "close".to_owned(), false),
            (POPOVER, "close".to_owned(), false),
        ];
        check(
            customs == expected,
            &format!(
                "expected exact target-only closes for dialog & NV popover (0 for non-NV \
                 popover), got {customs:?}"
            ),
        )?;
        // The store still says open: the app decides; the bridge only reports.
        check(
            armed
                .store
                .try_row::<HtmlSemantics>(DIALOG)
                .is_some_and(|s| s.open()),
            "the bridge never writes app state",
        )?;

        // The nested `onclose`-less popover's close is bridged target-only to its own node;
        // pumping it reaches no listener, so nothing changes and no frame renders
        // (`close_bridge_session_tests` pins that `pump_events` contract natively).
        let bare = query(&armed.nested_host, "[data-testid=\"cb-bare-popover\"]")?;
        let bare_id = bare
            .get_attribute("data-nv-id")
            .and_then(|raw| nativeview_backend_web::parse_dom_node_id(&raw))
            .ok_or("bare popover has no data-nv-id")?;
        let queued: Vec<_> = armed.nested_session.backend_mut().with_pending_events(|q| {
            q.as_validated()
                .iter()
                .filter(|ev| ev.is_custom())
                .map(|ev| (ev.node(), ev.custom_name().to_owned(), ev.bubbles()))
                .collect()
        });
        check(
            queued == [(bare_id, "close".to_owned(), false)],
            &format!("nested bare popover close must be bridged target-only, got {queued:?}"),
        )?;
        let pumped = armed
            .nested_session
            .pump_events()
            .map_err(|e| format!("nested pump: {e:?}"))?;
        check(
            pumped.is_none(),
            "an onclose-less popover's close must change nothing (no frame)",
        )?;
        check(
            !matches(&bare, ":popover-open"),
            "nested bare popover must remain closed after pump_events()",
        )?;
        let state = query(&armed.nested_host, "[data-testid=\"cb-dialog-state\"]")?
            .text_content()
            .unwrap_or_default();
        check(
            state == "open" && matches(&query(&armed.nested_host, "dialog")?, ":modal"),
            &format!(
                "onclose-less nested popover toggle must not close enclosing Dialog (state={state:?})"
            ),
        )?;
        Ok("target-only closes verified; non-NV ignored; enclosing Dialog stayed open".to_owned())
    });
    if let Some(armed) = ARMED.with(|a| a.borrow_mut().take()) {
        armed.host.remove();
        armed.nested_host.remove();
    }
    report(result)
}
