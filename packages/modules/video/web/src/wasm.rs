//! Browser `wasm32` `HTMLVideoElement` DOM controller and listener lifecycle for `nve-video-web`.
//!
//! All `!Send` `web_sys::HtmlVideoElement` handles and `wasm_bindgen::Closure` listeners stay
//! strictly in `thread_local!` maps keyed by `(instance_id, session_id)` and `(system_id, node_raw)`
//! for zero `unsafe impl Send` and strict multi-surface isolation (`[INV:web-multi-surface-isolation]`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, HtmlMediaElement, HtmlVideoElement};

use nve_video::VideoPlaybackState;

use crate::shared::{compute_hydration_src_action, HydrationSrcAction, WebVideoShared};

struct DomListener {
    event: &'static str,
    closure: Closure<dyn FnMut(Event)>,
}

struct DomVideoBinding {
    el: HtmlVideoElement,
    base_listeners: Vec<DomListener>,
    progress_listener: Option<DomListener>,
    last_progress_emit_ms: Rc<Cell<f64>>,
    synthesized_ready: bool,
}

impl DomVideoBinding {
    fn detach_all_listeners(&mut self) {
        let target: &web_sys::EventTarget = self.el.as_ref();
        for l in self.base_listeners.drain(..) {
            let _ = target.remove_event_listener_with_callback(
                l.event,
                l.closure.as_ref().unchecked_ref(),
            );
        }
        self.detach_progress_listener();
    }

    fn detach_progress_listener(&mut self) {
        if let Some(l) = self.progress_listener.take() {
            let target: &web_sys::EventTarget = self.el.as_ref();
            let _ = target.remove_event_listener_with_callback(
                l.event,
                l.closure.as_ref().unchecked_ref(),
            );
        }
    }

    fn attach_progress_listener(&mut self, session_id: u32, interval_ms: u32, shared: &Arc<WebVideoShared>) {
        self.detach_progress_listener();
        if interval_ms == 0 {
            return;
        }
        let min_gap = f64::from(interval_ms);
        let shared_cb = Arc::clone(shared);
        let el_cb = self.el.clone();
        let last_emit = Rc::clone(&self.last_progress_emit_ms);
        let closure = Closure::<dyn FnMut(Event)>::new(move |_ev: Event| {
            let now = js_sys::Date::now();
            if now - last_emit.get() < min_gap {
                return;
            }
            last_emit.set(now);
            let (pos_ms, dur_ms, buf_ms, _, _) = read_element_metrics(&el_cb);
            shared_cb.record_progress(session_id, pos_ms, dur_ms, buf_ms);
        });
        let target: &web_sys::EventTarget = self.el.as_ref();
        let _ = target.add_event_listener_with_callback(
            "timeupdate",
            closure.as_ref().unchecked_ref(),
        );
        self.progress_listener = Some(DomListener {
            event: "timeupdate",
            closure,
        });
    }
}

impl Drop for DomVideoBinding {
    fn drop(&mut self) {
        self.detach_all_listeners();
    }
}

thread_local! {
    /// Active `(instance_id, session_id) -> DomVideoBinding`.
    static BINDINGS: RefCell<HashMap<(u64, u32), DomVideoBinding>> = RefCell::new(HashMap::new());
    /// Active `(system_id, node_raw) -> (instance_id, session_id)`.
    static NODE_SESSIONS: RefCell<HashMap<(u64, u32), (u64, u32)>> = RefCell::new(HashMap::new());
}

#[inline]
fn seconds_to_ms(sec: f64) -> u64 {
    if !sec.is_finite() || sec <= 0.0 {
        return 0;
    }
    let ms = sec * 1000.0;
    if !ms.is_finite() || ms >= 18446744073709549568.0 {
        u64::MAX
    } else {
        ms as u64
    }
}

fn read_element_metrics(el: &HtmlVideoElement) -> (u64, u64, u64, u32, u32) {
    let media: &HtmlMediaElement = el.as_ref();
    let pos_ms = seconds_to_ms(media.current_time());
    let dur_ms = seconds_to_ms(media.duration());
    let mut buf_ms = 0u64;
    let ranges = media.buffered();
    let len = ranges.length();
    if len > 0 && let Ok(end_sec) = ranges.end(len - 1) {
        buf_ms = seconds_to_ms(end_sec);
    }
    (pos_ms, dur_ms, buf_ms, el.video_width(), el.video_height())
}

fn call_play_sync(el: &HtmlVideoElement, session_id: u32, shared: &Arc<WebVideoShared>) {
    let media: &HtmlMediaElement = el.as_ref();
    match media.play() {
        Ok(promise) => {
            // Attach a rejection handler so autoplay blocks never produce unhandled Promise rejections.
            let shared_err = Arc::clone(shared);
            let on_reject = Closure::once(move |err: wasm_bindgen::JsValue| {
                let msg = err
                    .as_string()
                    .unwrap_or_else(|| "HTMLMediaElement.play() rejected".to_owned());
                let _ = shared_err.mark_state(session_id, VideoPlaybackState::Paused);
                shared_err.record_error(session_id, -1, &msg);
            });
            let _ = promise.catch(&on_reject);
            on_reject.forget();
        }
        Err(_) => {
            let _ = shared.mark_state(session_id, VideoPlaybackState::Paused);
        }
    }
}

fn build_base_listeners(
    el: &HtmlVideoElement,
    session_id: u32,
    shared: &Arc<WebVideoShared>,
) -> Vec<DomListener> {
    let mut out = Vec::with_capacity(6);
    let target: &web_sys::EventTarget = el.as_ref();

    let mut add = |event: &'static str, closure: Closure<dyn FnMut(Event)>| {
        let _ = target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref());
        out.push(DomListener { event, closure });
    };

    {
        let s = Arc::clone(shared);
        let el_cb = el.clone();
        add(
            "loadedmetadata",
            Closure::<dyn FnMut(Event)>::new(move |_| {
                let (_, dur_ms, _, w, h) = read_element_metrics(&el_cb);
                s.record_ready(session_id, dur_ms, w, h);
            }),
        );
    }
    {
        let s = Arc::clone(shared);
        add(
            "playing",
            Closure::<dyn FnMut(Event)>::new(move |_| {
                let _ = s.mark_state(session_id, VideoPlaybackState::Playing);
            }),
        );
    }
    {
        let s = Arc::clone(shared);
        add(
            "pause",
            Closure::<dyn FnMut(Event)>::new(move |_| {
                let _ = s.mark_state(session_id, VideoPlaybackState::Paused);
            }),
        );
    }
    {
        let s = Arc::clone(shared);
        add(
            "waiting",
            Closure::<dyn FnMut(Event)>::new(move |_| {
                let _ = s.mark_state(session_id, VideoPlaybackState::Buffering);
            }),
        );
    }
    {
        let s = Arc::clone(shared);
        add(
            "ended",
            Closure::<dyn FnMut(Event)>::new(move |_| {
                s.record_ended(session_id);
            }),
        );
    }
    {
        let s = Arc::clone(shared);
        let el_cb = el.clone();
        add(
            "error",
            Closure::<dyn FnMut(Event)>::new(move |_| {
                let media: &HtmlMediaElement = el_cb.as_ref();
                let (code, msg) = match media.error() {
                    Some(err) => {
                        let code = i32::from(err.code());
                        let msg = err.message();
                        let text = if msg.is_empty() {
                            format!("HTMLMediaElement error code {code}")
                        } else {
                            msg
                        };
                        (code, text)
                    }
                    None => (-1, "Video playback error".to_owned()),
                };
                s.record_error(session_id, code, &msg);
            }),
        );
    }
    out
}

/// Synchronously invokes `HTMLMediaElement.play()` when `session_id` is mounted, preserving
/// transient browser user activation.
pub fn play_sync(instance_id: u64, session_id: u32, shared: &Arc<WebVideoShared>) {
    let el = BINDINGS.with(|map| map.borrow().get(&(instance_id, session_id)).map(|b| b.el.clone()));
    if let Some(el) = el {
        call_play_sync(&el, session_id, shared);
    }
}

pub fn pause_sync(instance_id: u64, session_id: u32) -> Option<u64> {
    BINDINGS.with(|map| {
        let borrow = map.borrow();
        let binding = borrow.get(&(instance_id, session_id))?;
        let media: &HtmlMediaElement = binding.el.as_ref();
        let _ = media.pause();
        Some(seconds_to_ms(media.current_time()))
    })
}

pub fn seek_sync(instance_id: u64, session_id: u32, position_ms: u64) {
    BINDINGS.with(|map| {
        if let Some(binding) = map.borrow().get(&(instance_id, session_id)) {
            let media: &HtmlMediaElement = binding.el.as_ref();
            media.set_current_time((position_ms as f64) / 1000.0);
        }
    });
}

pub fn set_volume_sync(instance_id: u64, session_id: u32, volume: f32) {
    BINDINGS.with(|map| {
        if let Some(binding) = map.borrow().get(&(instance_id, session_id)) {
            let media: &HtmlMediaElement = binding.el.as_ref();
            media.set_volume(f64::from(volume));
        }
    });
}

pub fn set_muted_sync(instance_id: u64, session_id: u32, muted: bool) {
    BINDINGS.with(|map| {
        if let Some(binding) = map.borrow().get(&(instance_id, session_id)) {
            let media: &HtmlMediaElement = binding.el.as_ref();
            media.set_muted(muted);
        }
    });
}

pub fn set_looping_sync(instance_id: u64, session_id: u32, looping: bool) {
    BINDINGS.with(|map| {
        if let Some(binding) = map.borrow().get(&(instance_id, session_id)) {
            let media: &HtmlMediaElement = binding.el.as_ref();
            media.set_loop(looping);
        }
    });
}

pub fn set_playback_rate_sync(instance_id: u64, session_id: u32, rate: f32) {
    BINDINGS.with(|map| {
        if let Some(binding) = map.borrow().get(&(instance_id, session_id)) {
            let media: &HtmlMediaElement = binding.el.as_ref();
            media.set_playback_rate(f64::from(rate));
        }
    });
}

pub fn set_source_sync(
    instance_id: u64,
    session_id: u32,
    uri: &str,
    autoplay: bool,
    shared: &Arc<WebVideoShared>,
) {
    let el = BINDINGS.with(|map| {
        let mut guard = map.borrow_mut();
        let binding = guard.get_mut(&(instance_id, session_id))?;
        binding.synthesized_ready = false;
        let media: &HtmlMediaElement = binding.el.as_ref();
        media.set_src(uri);
        media.load();
        Some(binding.el.clone())
    });
    if autoplay && let Some(el) = el {
        call_play_sync(&el, session_id, shared);
    }
}

pub fn sync_progress_listener(
    instance_id: u64,
    session_id: u32,
    interval_ms: u32,
    shared: &Arc<WebVideoShared>,
) {
    BINDINGS.with(|map| {
        if let Some(binding) = map.borrow_mut().get_mut(&(instance_id, session_id)) {
            binding.attach_progress_listener(session_id, interval_ms, shared);
        }
    });
}

pub fn read_live_metrics(instance_id: u64, session_id: u32) -> Option<(u64, u64, u64, u32, u32)> {
    BINDINGS.with(|map| {
        let borrow = map.borrow();
        let binding = borrow.get(&(instance_id, session_id))?;
        Some(read_element_metrics(&binding.el))
    })
}

pub fn sync_connected_element(
    system_id: u64,
    node_raw: u32,
    el: &Element,
    session_id: u32,
    shared: &Arc<WebVideoShared>,
) {
    let instance_id = shared.instance_id();
    let prev = NODE_SESSIONS.with(|m| m.borrow().get(&(system_id, node_raw)).copied());
    if let Some((prev_inst, prev_sid)) = prev
        && (prev_inst != instance_id || prev_sid != session_id)
    {
        detach_binding(prev_inst, prev_sid, shared);
        NODE_SESSIONS.with(|m| {
            m.borrow_mut().remove(&(system_id, node_raw));
        });
    }
    if session_id == 0 {
        return;
    }
    let Ok(video_el) = el.clone().dyn_into::<HtmlVideoElement>() else {
        return;
    };
    let Some(session) = shared.session_clone(session_id) else {
        return;
    };

    let already_same_el = BINDINGS.with(|map| {
        map.borrow()
            .get(&(instance_id, session_id))
            .is_some_and(|b| b.el == video_el)
    });
    if already_same_el {
        NODE_SESSIONS.with(|m| {
            m.borrow_mut().insert((system_id, node_raw), (instance_id, session_id));
        });
        return;
    }

    let media: &HtmlMediaElement = video_el.as_ref();
    let existing_src = el.get_attribute("src");
    let action = compute_hydration_src_action(
        existing_src.as_deref(),
        &session.source_uri,
        media.ready_state(),
    );

    let mut synthesize_ready_now = false;
    match action {
        HydrationSrcAction::AdoptExisting { synthesize_ready } => {
            synthesize_ready_now = synthesize_ready;
        }
        HydrationSrcAction::AssignDesired => {
            media.set_src(&session.source_uri);
        }
        HydrationSrcAction::LeaveEmpty => {}
    }

    media.set_muted(session.snapshot.muted);
    media.set_loop(session.snapshot.looping);
    media.set_volume(f64::from(session.snapshot.volume));
    media.set_playback_rate(f64::from(session.snapshot.playback_rate));
    if session.snapshot.position_ms > 0 {
        media.set_current_time((session.snapshot.position_ms as f64) / 1000.0);
    }

    let base_listeners = build_base_listeners(&video_el, session_id, shared);
    let mut binding = DomVideoBinding {
        el: video_el.clone(),
        base_listeners,
        progress_listener: None,
        last_progress_emit_ms: Rc::new(Cell::new(0.0)),
        synthesized_ready: synthesize_ready_now,
    };
    binding.attach_progress_listener(session_id, session.progress_interval_ms, shared);

    BINDINGS.with(|map| {
        map.borrow_mut().insert((instance_id, session_id), binding);
    });
    NODE_SESSIONS.with(|m| {
        m.borrow_mut()
            .insert((system_id, node_raw), (instance_id, session_id));
    });

    if synthesize_ready_now {
        let (_, dur_ms, _, w, h) = read_element_metrics(&video_el);
        shared.record_ready(session_id, dur_ms, w, h);
    }
    if session.snapshot.state == VideoPlaybackState::Playing || session.autoplay {
        call_play_sync(&video_el, session_id, shared);
    }
}

fn detach_binding(instance_id: u64, session_id: u32, shared: &Arc<WebVideoShared>) {
    let removed = BINDINGS.with(|map| map.borrow_mut().remove(&(instance_id, session_id)));
    if let Some(binding) = removed {
        let media: &HtmlMediaElement = binding.el.as_ref();
        let pos_ms = seconds_to_ms(media.current_time());
        if shared.on_view_detach(session_id, Some(pos_ms)) {
            let _ = media.pause();
        }
    }
}

pub fn detach_node(system_id: u64, node_raw: u32, shared: &Arc<WebVideoShared>) {
    let removed = NODE_SESSIONS.with(|m| m.borrow_mut().remove(&(system_id, node_raw)));
    if let Some((inst, sid)) = removed {
        detach_binding(inst, sid, shared);
    }
}

pub fn detach_system(system_id: u64, shared: &Arc<WebVideoShared>) {
    let pairs: Vec<(u64, u32)> = NODE_SESSIONS.with(|m| {
        let mut guard = m.borrow_mut();
        let keys: Vec<(u64, u32)> = guard
            .keys()
            .copied()
            .filter(|&(sys, _)| sys == system_id)
            .collect();
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            if let Some(v) = guard.remove(&k) {
                out.push(v);
            }
        }
        out
    });
    for (inst, sid) in pairs {
        detach_binding(inst, sid, shared);
    }
}

pub fn close_session_dom(instance_id: u64, session_id: u32) {
    let removed = BINDINGS.with(|map| map.borrow_mut().remove(&(instance_id, session_id)));
    if let Some(binding) = removed {
        let media: &HtmlMediaElement = binding.el.as_ref();
        let _ = media.pause();
    }
    NODE_SESSIONS.with(|m| {
        m.borrow_mut()
            .retain(|_, &mut (inst, sid)| !(inst == instance_id && sid == session_id));
    });
}

pub fn close_all_dom(instance_id: u64) {
    let removed: Vec<DomVideoBinding> = BINDINGS.with(|map| {
        let mut guard = map.borrow_mut();
        let keys: Vec<(u64, u32)> = guard
            .keys()
            .copied()
            .filter(|&(inst, _)| inst == instance_id)
            .collect();
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            if let Some(b) = guard.remove(&k) {
                out.push(b);
            }
        }
        out
    });
    for b in removed {
        let media: &HtmlMediaElement = b.el.as_ref();
        let _ = media.pause();
    }
    NODE_SESSIONS.with(|m| {
        m.borrow_mut().retain(|_, &mut (inst, _)| inst != instance_id);
    });
}
