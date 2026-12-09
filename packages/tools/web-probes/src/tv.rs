//! E2E-only (`issues-probes`) live probe of a real `nativeview_tv_web::WebTvController` on a mounted
//! `WebBackend`: `run.mjs` sends TRUSTED CDP keys, so the backend's window `keydown`
//! listener (surface scoping, `owned_arrows`, `target_node`), the controller, and its DOM layer
//! (`dom.rs`: just-in-time rects, traps, focus, scroll, Select) all run for real.
//!
//! The fixture is plain HTML with `data-nv-id` attributes: the controller only reads the DOM.
//! The probe also checks re-entrancy (a `focusin` listener and the action handler use the
//! controller while it dispatches) and that `uninstall` releases the controller (no `Rc` cycle).

use std::cell::{Cell, RefCell};

use nativeview_abi::InteractionEvent;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::Interaction;
use nativeview_tv_web::{WeakWebTvController, WebTvConfig, WebTvController};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

fn report(res: Result<String, String>) -> String {
    match res {
        Ok(msg) => format!("PASS: {msg}"),
        Err(err) => format!("FAIL: {err}"),
    }
}

/// Rows (two focus groups, one explicit `data-nv-next-down`, a disabled and an invisible
/// button), an ARIA tablist, an in-page list-box `<select size>` beside a button, a modal
/// `<dialog>` with `tabindex=-1` (never Select-clicked), a non-modal `<dialog>` toggled with
/// `show()` / `aria-modal`, an ARIA `role="dialog" aria-modal="true"` bottom sheet, native
/// `<input type=radio>` inside `role="radiogroup"` + `<input type=range>` (testing TV-owned axes
/// without `should_prevent_default_widget_key` cancelling native arrows under an active `KeyDown`
/// listener), a single-column form, and a hidden focus trap that must not shadow the page.
const FIXTURE: &str = r#"<div data-nv-id="100" style="padding:8px">
<style>#nv-tv-probe [hidden]{display:none !important}#tv-bottom-sheet:not([hidden]){display:flex}#nv-tv-probe button,#nv-tv-probe select,#nv-tv-probe input:not([type=radio]),#nv-tv-probe [role=combobox]{box-sizing:border-box;width:90px;height:36px;margin:4px}#nv-tv-probe input[type=radio]{width:24px;height:24px;margin:6px}</style>
<div data-nv-focus-group="row1" style="display:flex">
  <button data-nv-id="101" id="tv-a">A</button>
  <button data-nv-id="102" id="tv-b" data-nv-next-down="tv-f">B</button>
  <button data-nv-id="103" id="tv-c">C</button>
  <button data-nv-id="104" id="tv-disabled" disabled>X</button>
  <button data-nv-id="105" id="tv-invisible" style="visibility:hidden">Y</button>
</div>
<div data-nv-focus-group="row2" style="display:flex">
  <button data-nv-id="111" id="tv-d">D</button>
  <button data-nv-id="112" id="tv-e">E</button>
  <button data-nv-id="113" id="tv-f">F</button>
</div>
<div role="tablist" style="display:flex">
  <button data-nv-id="121" id="tv-tab1" role="tab">T1</button>
  <button data-nv-id="122" id="tv-tab2" role="tab">T2</button>
</div>
<div style="display:flex">
  <select data-nv-id="131" id="tv-select" size="3" style="height:60px"><option>1</option><option>2</option><option>3</option></select>
  <button data-nv-id="141" id="tv-open">Open</button>
</div>
<dialog data-nv-id="150" id="tv-dialog" tabindex="-1">
  <button data-nv-id="151" id="tv-ok">OK</button>
  <button data-nv-id="152" id="tv-cancel">Cancel</button>
</dialog>
<dialog data-nv-id="155" id="tv-nonmodal-dialog" style="position:fixed;left:420px;top:40px;margin:0">
  <button data-nv-id="156" id="tv-nm-1">NM1</button>
  <button data-nv-id="157" id="tv-nm-2">NM2</button>
</dialog>
<div data-nv-id="158" id="tv-bottom-sheet" role="dialog" aria-modal="true" hidden style="position:fixed;left:40px;bottom:20px;background:#222;padding:8px">
  <button data-nv-id="159" id="tv-sheet-a">Sheet A</button>
  <button data-nv-id="161" id="tv-sheet-b">Sheet B</button>
</div>
<div style="display:flex;flex-direction:column">
  <select data-nv-id="171" id="tv-form-select"><option>1</option><option>2</option></select>
  <div data-nv-id="172" id="tv-form-combo" role="combobox" aria-expanded="false" tabindex="0">Pick</div>
  <input data-nv-id="173" id="tv-form-number" type="number" value="5">
  <button data-nv-id="174" id="tv-form-button">Save</button>
</div>
<div role="radiogroup" style="display:flex;align-items:center">
  <input data-nv-id="181" id="tv-radio-1" type="radio" name="tv-rg" value="a" checked>
  <input data-nv-id="182" id="tv-radio-2" type="radio" name="tv-rg" value="b">
</div>
<div style="display:flex;flex-direction:column;align-items:flex-start">
  <input data-nv-id="183" id="tv-range" type="range" min="0" max="10" value="5">
  <button data-nv-id="184" id="tv-after-range">After Range</button>
</div>
<div id="tv-bench-host"></div>
<div data-nv-focus-trap hidden><button data-nv-id="160">hidden trap</button></div>
</div>"#;

#[derive(Default)]
struct Reentry {
    /// `focusin` listener calls that found the controller free / busy.
    focusin_free: Cell<u32>,
    focusin_busy: Cell<u32>,
    /// Actions seen by the handler, each with whether `with_engine` was free inside it.
    actions: RefCell<Vec<(String, bool)>>,
}

struct MountedTv {
    host: web_sys::Element,
    backend: WebBackend,
    tv: WebTvController,
    on_focus: Closure<dyn FnMut(web_sys::Event)>,
}

thread_local! {
    static TV: RefCell<Option<MountedTv>> = const { RefCell::new(None) };
    static REENTRY: Reentry = Reentry::default();
}

/// Mounts the fixture under `<body>` in a fresh `WebBackend` with a `WebTvController` installed
/// and a real `NodeId::ROOT` `KeyDown` listener so widget `preventDefault()` rules execute live.
#[wasm_bindgen]
pub fn nv_probe_tv_mount() -> String {
    report(mount())
}

fn mount() -> Result<String, String> {
    REENTRY.with(|r| {
        r.focusin_free.set(0);
        r.focusin_busy.set(0);
        r.actions.borrow_mut().clear();
    });
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("missing document")?;
    let host = doc.create_element("div").map_err(|_| "create host")?;
    host.set_id("nv-tv-probe");
    doc.body()
        .ok_or("missing body")?
        .append_child(&host)
        .map_err(|_| "append host")?;
    let mut backend = WebBackend::mount_into(host.clone());
    // Commit a live `KeyDown` listener on `NodeId::ROOT` (`data-nv-id="1"`) so
    // `should_prevent_default_widget_key` runs with `has_keydown_listener == true`.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(NodeId::ROOT)
            .listen(InteractionEvent::KeyDown);
        tx.commit_into(&mut changes);
    }
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    backend
        .commit(&store, &changes)
        .map_err(|e| format!("commit root keydown listener: {e:?}"))?;
    let container = host.first_element_child().unwrap_or_else(|| host.clone());
    container.set_inner_html(FIXTURE);
    let tv = WebTvController::install(&mut backend, WebTvConfig::detect());
    let weak = tv.downgrade();
    tv.set_action_handler(move |action, _node| {
        let engine_free = weak
            .upgrade()
            .and_then(|tv| tv.with_engine(|e| e.len()))
            .is_some();
        REENTRY.with(|r| {
            r.actions
                .borrow_mut()
                .push((format!("{action:?}"), engine_free))
        });
        false
    });
    let focus_probe: WeakWebTvController = tv.downgrade();
    let on_focus = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        let free = focus_probe
            .upgrade()
            .and_then(|tv| tv.with_engine(|e| e.focused()))
            .is_some();
        REENTRY.with(|r| {
            let counter = if free {
                &r.focusin_free
            } else {
                &r.focusin_busy
            };
            counter.set(counter.get() + 1);
        });
    });
    doc.add_event_listener_with_callback("focusin", on_focus.as_ref().unchecked_ref())
        .map_err(|_| "focusin listener")?;
    TV.with(|t| {
        *t.borrow_mut() = Some(MountedTv {
            host,
            backend,
            tv,
            on_focus,
        })
    });
    Ok(format!(
        "WebTvController mounted ({:?})",
        nativeview_tv_web::platform::detect_platform()
    ))
}

/// Re-entrancy summary: `focusin` listeners fired by the controller's own `focus()` and the
/// action handler both found the controller's state free.
#[wasm_bindgen]
pub fn nv_probe_tv_reentrancy() -> String {
    report(REENTRY.with(|r| {
        let (free, busy) = (r.focusin_free.get(), r.focusin_busy.get());
        let actions = r.actions.borrow();
        if busy != 0 {
            return Err(format!(
                "{busy} focusin listener call(s) found the controller borrowed"
            ));
        }
        if free == 0 {
            return Err("no focusin observed".to_owned());
        }
        if let Some((action, _)) = actions.iter().find(|(_, free)| !free) {
            return Err(format!("handler for {action} found the engine borrowed"));
        }
        let names: Vec<&str> = actions.iter().map(|(a, _)| a.as_str()).collect();
        Ok(format!(
            "{free} re-entrant focusin calls, handler saw {names:?}"
        ))
    }))
}

/// Uninstalls the controller, removes the fixture, and checks nothing keeps it alive.
#[wasm_bindgen]
pub fn nv_probe_tv_unmount() -> String {
    report(TV.with(|t| t.borrow_mut().take()).map_or_else(
        || Err("TV probe not mounted".to_owned()),
        |mut mounted| {
            let probe = mounted.tv.downgrade();
            mounted.tv.uninstall(&mut mounted.backend);
            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                let _ = doc.remove_event_listener_with_callback(
                    "focusin",
                    mounted.on_focus.as_ref().unchecked_ref(),
                );
            }
            mounted.host.remove();
            drop(mounted);
            if probe.upgrade().is_some() {
                return Err("controller leaked after uninstall".to_owned());
            }
            Ok("uninstalled, controller freed".to_owned())
        },
    ))
}
