//! Lazy root-delegated `wasm32` DOM `paste` listener (`InteractionEvent::Paste`).
//!
//! Reads `ClipboardEvent.clipboardData` (`text/plain`, `text/html`, and size-bounded `files`),
//! enforces [`MAX_PASTE_FILES`] / [`MAX_PASTE_PAYLOAD_BYTES`] BEFORE reading file buffers,
//! writes `ArrayBuffer` bytes straight into `EventBatchBuf`'s arena via `try_push_paste_in_place`
//! (zero temporary `Vec<u8>`), cancels default insertion synchronously when appropriate, and
//! drops stale in-flight file reads if the target node unmounts before completion.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventFlags, InteractionEvent, PasteEventInput, MAX_PASTE_FILES, MAX_PASTE_PAYLOAD_BYTES,
    NV_PASTE_FILE_HEADER_BYTES, NV_PASTE_HEADER_BYTES,
};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use nativeview_abi::NodeId;
use crate::events::{
    collect_ancestors, root_active_element, target_to_element, DomListenerGuard, EventSinks,
};

fn is_open_modal_el(el: &web_sys::Element) -> bool {
    (el.tag_name().eq_ignore_ascii_case("DIALOG") && el.has_attribute("open"))
        || el.get_attribute("aria-modal").as_deref() == Some("true")
}

/// Resolves the paste dispatch target along `chain` while respecting disabled/inert ancestors and
/// open `<dialog>`/modal overlay boundaries (matching `view/src/events/dispatch.rs`).
fn resolve_paste_target<'c>(
    sinks: &EventSinks,
    root: &web_sys::Element,
    chain: &'c [(NodeId, web_sys::Element)],
) -> Option<&'c (NodeId, web_sys::Element)> {
    let st = sinks.state.borrow();
    let mut modal_idx: Option<usize> = None;
    for (i, (cid, cel)) in chain.iter().enumerate() {
        if st.is_disabled(*cid)
            || cel.has_attribute("disabled")
            || cel.has_attribute("inert")
            || cel.get_attribute("aria-disabled").as_deref() == Some("true")
        {
            return None;
        }
        if modal_idx.is_none() && is_open_modal_el(cel) {
            modal_idx = Some(i);
        }
    }
    if modal_idx.is_none()
        && root
            .query_selector("dialog[open], [aria-modal=\"true\"]")
            .ok()
            .flatten()
            .is_some()
    {
        return None;
    }
    let scope = match modal_idx {
        Some(m) => &chain[..=m],
        None => chain,
    };
    let has_listener = scope.iter().any(|(cid, _)| st.listens::<Interaction>(*cid, InteractionEvent::Paste));
    if !has_listener {
        return None;
    }
    // Preserve target/bubble semantics: dispatch on the focused/innermost node in `scope` when
    // present, letting core `EventRegistry::dispatch_slice` bubble up to the modal boundary.
    scope.first()
}

fn paste_data_of(ev: &web_sys::Event) -> Option<web_sys::DataTransfer> {
    js_sys::Reflect::get(ev.as_ref(), &JsValue::from_str("clipboardData"))
        .ok()?
        .dyn_into::<web_sys::DataTransfer>()
        .ok()
}

fn has_paste_mime(dt: &web_sys::DataTransfer, needle: &str) -> bool {
    let types = dt.types();
    for i in 0..types.length() {
        if types
            .get(i)
            .as_string()
            .is_some_and(|t| t.eq_ignore_ascii_case(needle))
        {
            return true;
        }
    }
    false
}

fn is_editable_element(el: &web_sys::Element) -> bool {
    let tag = el.tag_name();
    tag.eq_ignore_ascii_case("INPUT")
        || tag.eq_ignore_ascii_case("TEXTAREA")
        || el.get_attribute("contenteditable").is_some_and(|v| {
            v.is_empty()
                || v.eq_ignore_ascii_case("true")
                || v.eq_ignore_ascii_case("plaintext-only")
        })
}

/// Applies the permitted default plain-text insertion once on an editable element after an
/// async mixed text+file paste was NOT prevented by the app, only if the element is still
/// connected, focused, and writable (not `readOnly` or `disabled`).
fn apply_permitted_default_paste_text(el: &web_sys::Element, text: &str) {
    if text.is_empty() || !el.is_connected() {
        return;
    }
    if js_sys::Reflect::get(el.as_ref(), &JsValue::from_str("readOnly"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || js_sys::Reflect::get(el.as_ref(), &JsValue::from_str("disabled"))
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    {
        return;
    }
    let Some(doc) = el.owner_document() else {
        return;
    };
    if !doc.active_element().is_some_and(|ae| ae.is_same_node(Some(el))) {
        return;
    }
    let dispatch_bubbling_input = |target: &web_sys::Element| {
        let init = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("bubbles"), &JsValue::TRUE);
        if let Ok(ctor) = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("Event"))
            .and_then(|v| v.dyn_into::<js_sys::Function>())
        {
            let args = js_sys::Array::of2(&JsValue::from_str("input"), init.as_ref());
            if let Ok(input_ev) = js_sys::Reflect::construct(&ctor, &args)
                .and_then(|v| v.dyn_into::<web_sys::Event>())
            {
                let _ = target.dispatch_event(&input_ev);
                return;
            }
        }
        if let Ok(input_ev) = web_sys::Event::new("input") {
            let _ = target.dispatch_event(&input_ev);
        }
    };
    let insert_and_notify = |target: &web_sys::Element| {
        if let Ok(set_range) = js_sys::Reflect::get(target.as_ref(), &JsValue::from_str("setRangeText"))
            && let Ok(func) = set_range.dyn_into::<js_sys::Function>()
        {
            let start = js_sys::Reflect::get(target.as_ref(), &JsValue::from_str("selectionStart"))
                .ok()
                .and_then(|v| v.as_f64());
            let end = js_sys::Reflect::get(target.as_ref(), &JsValue::from_str("selectionEnd"))
                .ok()
                .and_then(|v| v.as_f64());
            if let (Some(s), Some(e)) = (start, end) {
                let args = js_sys::Array::of4(
                    &JsValue::from_str(text),
                    &JsValue::from_f64(s),
                    &JsValue::from_f64(e),
                    &JsValue::from_str("end"),
                );
                if js_sys::Reflect::apply(&func, target.as_ref(), &args).is_ok() {
                    dispatch_bubbling_input(target);
                    return;
                }
            }
        }
        if let Ok(exec) = js_sys::Reflect::get(doc.as_ref(), &JsValue::from_str("execCommand"))
            && let Ok(func) = exec.dyn_into::<js_sys::Function>()
        {
            let args = js_sys::Array::of3(
                &JsValue::from_str("insertText"),
                &JsValue::FALSE,
                &JsValue::from_str(text),
            );
            let _ = js_sys::Reflect::apply(&func, doc.as_ref(), &args);
        }
    };
    insert_and_notify(el);
}

struct SelectedFile {
    file: web_sys::File,
    name: String,
    mime: String,
}

struct PendingPasteText {
    text: Option<String>,
    html: Option<String>,
}

/// Attaches the lazy single-root `"paste"` listener onto `root`.
pub(crate) fn attach_paste(root: &web_sys::Element, sinks: EventSinks) -> DomListenerGuard {
    let r = root.clone();
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        let target_el = target_to_element(ev.target()).or_else(|| root_active_element(&r));
        let Some(el) = target_el else {
            return;
        };
        let chain = collect_ancestors(&el, &r);
        let Some(&(target_id, ref listener_el)) = resolve_paste_target(&sinks, &r, &chain) else {
            return;
        };
        let listener_el = listener_el.clone();
        let in_text_input = is_editable_element(&el);
        let flags = if in_text_input {
            EventFlags::IN_TEXT_INPUT
        } else {
            EventFlags::EMPTY
        };

        let Some(dt) = paste_data_of(&ev) else {
            return;
        };

        let has_plain = has_paste_mime(&dt, "text/plain");
        let has_html = has_paste_mime(&dt, "text/html");
        let text = if has_plain {
            dt.get_data("text/plain").ok()
        } else {
            dt.get_data("text/plain").ok().filter(|s| !s.is_empty())
        };
        let html = if has_html {
            dt.get_data("text/html").ok()
        } else {
            dt.get_data("text/html").ok().filter(|s| !s.is_empty())
        };

        let text_len = text.as_ref().map_or(0usize, String::len);
        let html_len = html.as_ref().map_or(0usize, String::len);
        let base_overhead = (NV_PASTE_HEADER_BYTES as usize)
            .saturating_add(text_len)
            .saturating_add(html_len);
        let mut remaining_budget = MAX_PASTE_PAYLOAD_BYTES.saturating_sub(base_overhead);
        let mut truncated = base_overhead > MAX_PASTE_PAYLOAD_BYTES;

        let mut selected: Vec<SelectedFile> = Vec::new();
        if let Some(files) = dt.files() {
            for i in 0..files.length() {
                let Some(file) = files.item(i) else {
                    continue;
                };
                if selected.len() >= MAX_PASTE_FILES {
                    truncated = true;
                    break;
                }
                let raw_size = file.size();
                if !raw_size.is_finite()
                    || raw_size < 0.0
                    || raw_size > MAX_PASTE_PAYLOAD_BYTES as f64
                {
                    truncated = true;
                    continue;
                }
                let size_usize = raw_size as usize;
                let name = file.name();
                let mime = file.type_();
                let record_bytes = (NV_PASTE_FILE_HEADER_BYTES as usize)
                    .saturating_add(name.len())
                    .saturating_add(mime.len())
                    .saturating_add(size_usize);
                if record_bytes > remaining_budget {
                    truncated = true;
                    continue;
                }
                remaining_budget -= record_bytes;
                selected.push(SelectedFile { file, name, mime });
            }
        }

        // Synchronous fast path when no binary files need async `ArrayBuffer` reads:
        // preserves 100% synchronous `EventCx::prevent_default()` -> `ev.prevent_default()`.
        if selected.is_empty() {
            let text_fits = (NV_PASTE_HEADER_BYTES as usize).saturating_add(text_len)
                <= MAX_PASTE_PAYLOAD_BYTES;
            let text_opt = text.as_deref().filter(|_| text_fits);
            let html_opt = html.as_deref().filter(|_| base_overhead <= MAX_PASTE_PAYLOAD_BYTES);
            sinks.state.borrow_mut().app_default_prevented = false;
            sinks.emit(|q, sid, ts| {
                let _ = q.push_paste(PasteEventInput {
                    surface: sid,
                    node: target_id,
                    timestamp: ts,
                    text: text_opt,
                    html: html_opt,
                    files: &[],
                    truncated,
                    flags,
                });
            });
            if core::mem::take(&mut sinks.state.borrow_mut().app_default_prevented) {
                ev.prevent_default();
            }
            return;
        }

        // File-bearing paste to an active `on_paste` listener: browsers cannot read `File` bytes
        // synchronously, so cancel browser default insertion/navigation immediately so default
        // text/file handling never commits before the app receives the complete paste payload.
        ev.prevent_default();

        let promises = js_sys::Array::new_with_length(selected.len() as u32);
        let mut meta: Vec<(String, String)> = Vec::with_capacity(selected.len());
        for (idx, sf) in selected.into_iter().enumerate() {
            promises.set(idx as u32, sf.file.array_buffer().into());
            meta.push((sf.name, sf.mime));
        }

        let all = js_sys::Promise::all(&promises);
        let shared_text = Rc::new(RefCell::new(Some(PendingPasteText { text, html })));
        let shared_text_err = Rc::clone(&shared_text);
        let holder: Rc<RefCell<Option<(Closure<dyn FnMut(JsValue)>, Closure<dyn FnMut(JsValue)>)>>> =
            Rc::new(RefCell::new(None));
        let holder_ok = Rc::clone(&holder);
        let holder_err = Rc::clone(&holder);
        let sinks_ok = sinks.clone();
        let sinks_err = sinks.clone();
        let el_ok = listener_el.clone();
        let el_err = listener_el;
        let edit_ok = el.clone();
        let edit_err = el;
        let root_ok = r.clone();
        let root_err = r.clone();

        let on_ok = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
            let _cleanup = holder_ok.borrow_mut().take();
            let Some(pending) = shared_text.borrow_mut().take() else {
                return;
            };
            if !el_ok.is_connected() {
                return;
            }
            let live_chain = collect_ancestors(&el_ok, &root_ok);
            if resolve_paste_target(&sinks_ok, &root_ok, &live_chain)
                .map(|(id, _)| *id)
                != Some(target_id)
            {
                return;
            }
            let arr = js_sys::Array::from(&val);
            let mut views: Vec<js_sys::Uint8Array> = Vec::with_capacity(meta.len());
            let mut file_meta = [("", "", 0usize); MAX_PASTE_FILES];
            let mut used = (NV_PASTE_HEADER_BYTES as usize)
                .saturating_add(pending.text.as_ref().map_or(0, String::len))
                .saturating_add(pending.html.as_ref().map_or(0, String::len));
            let mut trunc = truncated || used > MAX_PASTE_PAYLOAD_BYTES;
            let mut count = 0usize;
            for (i, (name, mime)) in meta.iter().enumerate() {
                let item = arr.get(i as u32);
                let u8s = js_sys::Uint8Array::new(&item);
                let byte_len = u8s.byte_length() as usize;
                let need = (NV_PASTE_FILE_HEADER_BYTES as usize)
                    .saturating_add(name.len())
                    .saturating_add(mime.len())
                    .saturating_add(byte_len);
                if count >= MAX_PASTE_FILES || used.saturating_add(need) > MAX_PASTE_PAYLOAD_BYTES {
                    trunc = true;
                    break;
                }
                used += need;
                file_meta[count] = (name.as_str(), mime.as_str(), byte_len);
                views.push(u8s);
                count += 1;
            }
            let text_fits = (NV_PASTE_HEADER_BYTES as usize)
                .saturating_add(pending.text.as_ref().map_or(0, String::len))
                <= MAX_PASTE_PAYLOAD_BYTES;
            let html_fits = (NV_PASTE_HEADER_BYTES as usize)
                .saturating_add(pending.text.as_ref().map_or(0, String::len))
                .saturating_add(pending.html.as_ref().map_or(0, String::len))
                <= MAX_PASTE_PAYLOAD_BYTES;
            sinks_ok.state.borrow_mut().app_default_prevented = false;
            sinks_ok.emit(|q, sid, ts| {
                let _ = q.try_push_paste_in_place(
                    sid,
                    target_id,
                    ts,
                    pending.text.as_deref().filter(|_| text_fits),
                    pending.html.as_deref().filter(|_| html_fits),
                    &file_meta[..count],
                    trunc,
                    flags,
                    |idx, dst| {
                        views[idx].copy_to(dst);
                    },
                );
            });
            let prevented = core::mem::take(&mut sinks_ok.state.borrow_mut().app_default_prevented);
            if !prevented && text_fits && in_text_input && let Some(ref plain) = pending.text {
                apply_permitted_default_paste_text(&edit_ok, plain);
            }
        });

        let on_err = Closure::<dyn FnMut(JsValue)>::new(move |_err: JsValue| {
            let _cleanup = holder_err.borrow_mut().take();
            let Some(pending) = shared_text_err.borrow_mut().take() else {
                return;
            };
            if !el_err.is_connected() {
                return;
            }
            let live_chain = collect_ancestors(&el_err, &root_err);
            if resolve_paste_target(&sinks_err, &root_err, &live_chain)
                .map(|(id, _)| *id)
                != Some(target_id)
            {
                return;
            }
            let t_len = pending.text.as_ref().map_or(0, String::len);
            let h_len = pending.html.as_ref().map_or(0, String::len);
            let text_fits = (NV_PASTE_HEADER_BYTES as usize).saturating_add(t_len)
                <= MAX_PASTE_PAYLOAD_BYTES;
            let html_fits = (NV_PASTE_HEADER_BYTES as usize)
                .saturating_add(t_len)
                .saturating_add(h_len)
                <= MAX_PASTE_PAYLOAD_BYTES;
            sinks_err.state.borrow_mut().app_default_prevented = false;
            sinks_err.emit(|q, sid, ts| {
                let _ = q.push_paste(PasteEventInput {
                    surface: sid,
                    node: target_id,
                    timestamp: ts,
                    text: pending.text.as_deref().filter(|_| text_fits),
                    html: pending.html.as_deref().filter(|_| html_fits),
                    files: &[],
                    truncated: true,
                    flags,
                });
            });
            let prevented = core::mem::take(&mut sinks_err.state.borrow_mut().app_default_prevented);
            if !prevented && text_fits && in_text_input && let Some(ref plain) = pending.text {
                apply_permitted_default_paste_text(&edit_err, plain);
            }
        });

        let _ = all.then2(&on_ok, &on_err);
        *holder.borrow_mut() = Some((on_ok, on_err));
    });
    DomListenerGuard::attach(root.clone().into(), "paste", false, cb)
}
