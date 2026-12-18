//! E2E-only (`issues-probes`) live probe of a real `nativeview-ui` [`Dialog`] mounted through `ReactiveWebApp`:
//! a TRUSTED backdrop click (CDP `Input.dispatchMouseEvent`, driven by `run.mjs`) closes the
//! native modal `<dialog>`, the bridged `close` event drives `on_open_change(false)` into app
//! state, and reopening re-enters `:modal`. The emulated `closedby="any"` light dismiss is proven
//! with SYNTHETIC primary `pointerdown`s (never a native light dismiss) on a Dialog mounted after
//! `run.mjs` deletes `HTMLDialogElement.prototype.closedBy` (support is read when an overlay
//! opens), observed through the emulation's close counter.

use std::cell::RefCell;

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use nativeview_reactive::LocalSignal;
use nativeview_ui::prelude::*;
use nativeview_view::{Text, View, view};
use wasm_bindgen::prelude::*;

use nativeview_backend_web_runtime::WebAppSession;
use crate::dom::{check, query, report};

#[wasm_bindgen(inline_js = "
export function nv_probe_overlay_click(el, x, y) {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, clientX: x, clientY: y }));
}
export function nv_probe_overlay_press(el, x, y) {
  el.dispatchEvent(new PointerEvent('pointerdown', {
    bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y,
    button: 0, buttons: 1, isPrimary: true, pointerType: 'mouse',
  }));
}
export function nv_probe_supports_closedby() {
  return 'closedBy' in HTMLDialogElement.prototype;
}
")]
extern "C" {
    fn nv_probe_overlay_click(el: &web_sys::Element, x: f64, y: f64);
    fn nv_probe_overlay_press(el: &web_sys::Element, x: f64, y: f64);
    fn nv_probe_supports_closedby() -> bool;
}

struct MountedProbe {
    host: web_sys::Element,
    session: WebAppSession,
}

thread_local! {
    static PROBE: RefCell<Option<MountedProbe>> = const { RefCell::new(None) };
}

fn probe_dialog_app() -> impl View {
    let open = LocalSignal::new(true);
    let state_text = Text(move || if open.get() { "open" } else { "closed" }).test_id("probe-dialog-state");
    view! {
        ThemeProvider(theme: Theme::DARK) {
            Node {
                Node(test_id: "probe-dialog-reopen", on_press: move |_| open.set(true)) { Text("Reopen") }
                {state_text}
                Dialog(open: open, test_id: "probe-dialog", title: "Probe", on_open_change: move |next: bool| open.set(next)) {
                    Text("Dialog body")
                }
            }
        }
    }
}

fn with_probe<T>(f: impl FnOnce(&mut MountedProbe) -> Result<T, String>) -> Result<T, String> {
    PROBE.with(|p| match p.borrow_mut().as_mut() {
        Some(probe) => f(probe),
        None => Err("probe dialog not mounted".to_owned()),
    })
}

/// Whether a `:modal` dialog is shown + app state text of the mounted probe (a closed
/// non-`keep_mounted` `Dialog` unmounts its `<dialog>`).
fn dialog_state(host: &web_sys::Element) -> Result<(bool, String), String> {
    let modal = host
        .query_selector("dialog")
        .ok()
        .flatten()
        .is_some_and(|d| d.matches(":modal").unwrap_or(false));
    let state = query(host, "[data-testid=\"probe-dialog-state\"]")?;
    Ok((modal, state.text_content().unwrap_or_default()))
}

/// Mounts `ProbeDialogApp` (modal `Dialog` open) into a fresh `<div>` under `<body>`.
#[wasm_bindgen]
pub fn nv_probe_dialog_mount() -> String {
    report(mount())
}

fn mount() -> Result<String, String> {
    nativeview_backend_web::reset_web_caps_cache();
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("missing document")?;
    let host = doc.create_element("div").map_err(|_| "create host")?;
    doc.body()
        .ok_or("missing body")?
        .append_child(&host)
        .map_err(|_| "append host")?;
    let backend = WebBackend::mount_into(host.clone());
    let viewport = Viewport {
        width: 1280.0,
        height: 840.0,
        scale_factor: 1.0,
    };
    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, probe_dialog_app),
        crate::register_ui_web_systems,
        backend,
        viewport,
    );
    session
        .render_initial()
        .map_err(|e| format!("render: {e:?}"))?;
    let (modal, state) = dialog_state(&host)?;
    check(
        modal && state == "open",
        "mounted Dialog must open in the top layer (:modal)",
    )?;
    PROBE.with(|p| *p.borrow_mut() = Some(MountedProbe { host, session }));
    Ok("Dialog mounted :modal".to_owned())
}

/// After the trusted backdrop click (and the queued `close` task) ran: the app state reads
/// closed, then the in-app reopen button re-enters `:modal`.
#[wasm_bindgen]
pub fn nv_probe_dialog_after_backdrop_click() -> String {
    report(with_probe(|probe| {
        probe
            .session
            .pump_events()
            .map_err(|e| format!("pump: {e:?}"))?;
        let (modal, state) = dialog_state(&probe.host)?;
        let still_open = probe
            .host
            .query_selector("dialog[open]")
            .ok()
            .flatten()
            .is_some();
        check(!modal && !still_open, "backdrop click must close the native dialog")?;
        check(
            state == "closed",
            &format!("app state must follow the native close, got {state:?}"),
        )?;

        nv_probe_overlay_click(
            &query(&probe.host, "[data-testid=\"probe-dialog-reopen\"]")?,
            0.0,
            0.0,
        );
        probe
            .session
            .pump_events()
            .map_err(|e| format!("pump: {e:?}"))?;
        let (modal, state) = dialog_state(&probe.host)?;
        check(
            modal && state == "open",
            "reopened Dialog must match :modal",
        )?;
        Ok("backdrop close -> app closed -> reopen :modal".to_owned())
    }))
}

/// Synthetic (untrusted) primary `pointerdown`s on the open `<dialog>`: an in-box press never
/// closes it; a backdrop-corner press closes it through the emulated light dismiss exactly when
/// native `closedBy` is unsupported (counter +1), else the emulation stays passive.
#[wasm_bindgen]
pub fn nv_probe_dialog_synthetic_backdrop() -> String {
    report(with_probe(|probe| {
        let dialog = query(&probe.host, "dialog")?;
        check(
            dialog.matches(":modal").unwrap_or(false),
            "Dialog must be open before the synthetic clicks",
        )?;
        check(
            dialog.get_attribute("closedby").as_deref() == Some("any"),
            "Dialog renders closedby=\"any\"",
        )?;
        let native = nv_probe_supports_closedby();
        let before = nativeview_web_html_web::emulated_light_dismiss_count();
        let r = dialog.get_bounding_client_rect();
        let (cx, cy) = (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
        nv_probe_overlay_press(&dialog, cx, cy);
        check(
            dialog.has_attribute("open")
                && nativeview_web_html_web::emulated_light_dismiss_count() == before,
            "an in-box press must keep the dialog open",
        )?;
        check(
            dialog.has_attribute("data-nv-light-dismiss") != native,
            "the dialog is marked for emulation exactly when native closedBy is missing",
        )?;
        nv_probe_overlay_press(&dialog, 4.0, 4.0);
        let closes = nativeview_web_html_web::emulated_light_dismiss_count() - before;
        if native {
            check(
                dialog.has_attribute("open") && closes == 0,
                "native closedBy: the emulation must stay passive",
            )?;
        } else {
            check(
                !dialog.has_attribute("open") && closes == 1,
                &format!("no native closedBy: the emulation must close once (closes={closes})"),
            )?;
        }
        Ok(format!(
            "synthetic backdrop: native={native}, emulated closes={closes}"
        ))
    }))
}

/// Unmounts the probe app and removes its host element.
#[wasm_bindgen]
pub fn nv_probe_dialog_unmount() {
    if let Some(probe) = PROBE.with(|p| p.borrow_mut().take()) {
        probe.host.remove();
    }
    nativeview_backend_web::reset_web_caps_cache();
}
