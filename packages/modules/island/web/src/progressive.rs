//! Browser `wasm32` controller driving progressive `[data-nve-island]` hydration triggers
//! (`load`, `visible` via `IntersectionObserver`, `interaction` with capture+replay, `idle`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nve_abi::hash::HashMap;
use nve_abi::NodeId;
use nve_island::{CapturedInteraction, IslandHydrationScheduler, IslandTrigger};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen(inline_js = "
export function nve_intersecting_targets(entries) {
  const out = [];
  if (!entries) return out;
  for (let i = 0; i < entries.length; i++) {
    const e = entries[i];
    if (e && e.isIntersecting && e.target) out.push(e.target);
  }
  return out;
}

export function nve_schedule_idle(cb) {
  if (typeof requestIdleCallback === 'function') {
    return requestIdleCallback(() => cb());
  }
  return -setTimeout(() => cb(), 1);
}

export function nve_cancel_idle(handle) {
  if (!handle) return;
  if (handle > 0 && typeof cancelIdleCallback === 'function') {
    cancelIdleCallback(handle);
  } else if (handle < 0) {
    clearTimeout(-handle);
  }
}

export function nve_dispatch_hydrated_event(el, islandId, trigger) {
  if (!el) return;
  el.setAttribute('data-nve-hydrated', 'true');
  el.dispatchEvent(new CustomEvent('nve:island-hydrated', {
    bubbles: true,
    detail: { islandId, trigger },
  }));
}

export function nve_replay_interaction(target, eventType, clientX, clientY, key) {
  if (!target) return false;
  try {
    if (eventType === 'click') {
      target.dispatchEvent(new MouseEvent('click', {
        bubbles: true,
        cancelable: true,
        clientX,
        clientY,
      }));
      return true;
    }
    if (eventType === 'keydown') {
      target.dispatchEvent(new KeyboardEvent('keydown', {
        bubbles: true,
        cancelable: true,
        key: key || '',
      }));
      return true;
    }
    if (eventType === 'focusin') {
      if (typeof target.focus === 'function') target.focus();
      return true;
    }
    target.dispatchEvent(new Event(eventType, { bubbles: true, cancelable: true }));
    return true;
  } catch (_) {
    return false;
  }
}
")]
extern "C" {
    fn nve_intersecting_targets(entries: &JsValue) -> Vec<web_sys::Element>;
    fn nve_schedule_idle(cb: &JsValue) -> i32;
    fn nve_cancel_idle(handle: i32);
    fn nve_dispatch_hydrated_event(el: &web_sys::Element, island_id: &str, trigger: &str);
    fn nve_replay_interaction(
        target: &web_sys::Element,
        event_type: &str,
        client_x: i32,
        client_y: i32,
        key: &str,
    ) -> bool;
}

struct InteractionCaptureHandle {
    el: web_sys::Element,
    on_click: Closure<dyn Fn(web_sys::MouseEvent)>,
    on_keydown: Closure<dyn Fn(web_sys::KeyboardEvent)>,
    on_focusin: Closure<dyn Fn(web_sys::FocusEvent)>,
}

impl Drop for InteractionCaptureHandle {
    fn drop(&mut self) {
        let _ = self.el.remove_event_listener_with_callback_and_bool(
            "click",
            self.on_click.as_ref().unchecked_ref(),
            true,
        );
        let _ = self.el.remove_event_listener_with_callback_and_bool(
            "keydown",
            self.on_keydown.as_ref().unchecked_ref(),
            true,
        );
        let _ = self.el.remove_event_listener_with_callback_and_bool(
            "focusin",
            self.on_focusin.as_ref().unchecked_ref(),
            true,
        );
    }
}

/// Browser `wasm32` controller driving progressive `[data-nve-island]` hydration triggers
/// (`load`, `visible` via `IntersectionObserver`, `interaction` with capture+replay, `idle`).
#[wasm_bindgen]
pub struct ProgressiveIslandHost {
    scheduler: Rc<RefCell<IslandHydrationScheduler>>,
    replayed_count: Rc<Cell<usize>>,
    observer: Option<web_sys::IntersectionObserver>,
    _on_intersect: Option<Closure<dyn FnMut(JsValue)>>,
    idle_handle: i32,
    _idle_cb: Option<Closure<dyn FnMut()>>,
    _interaction_handles: Vec<InteractionCaptureHandle>,
}

impl Drop for ProgressiveIslandHost {
    fn drop(&mut self) {
        if self.idle_handle != 0 {
            nve_cancel_idle(self.idle_handle);
            self.idle_handle = 0;
        }
        if let Some(obs) = self.observer.take() {
            obs.disconnect();
        }
    }
}

fn attach_interaction_trap(
    island_id: String,
    el: web_sys::Element,
    scheduler: Rc<RefCell<IslandHydrationScheduler>>,
    replayed_count: Rc<Cell<usize>>,
) -> InteractionCaptureHandle {
    let fire = |ev_type: &'static str,
                island_id: String,
                island_el: web_sys::Element,
                sched: Rc<RefCell<IslandHydrationScheduler>>,
                replayed: Rc<Cell<usize>>| {
        move |target_el: Option<web_sys::Element>,
              cx: i32,
              cy: i32,
              key: Option<String>,
              stop: &dyn Fn()| {
            let Ok(mut guard) = sched.try_borrow_mut() else {
                return;
            };
            if guard.is_hydrated(&island_id) {
                return;
            }
            let target_nid = target_el
                .as_ref()
                .and_then(|t| t.get_attribute("data-nve-id"))
                .and_then(|s| s.parse::<u32>().ok().and_then(NodeId::from_raw));
            let captured = CapturedInteraction {
                island_id: island_id.clone(),
                event_type: ev_type.to_owned(),
                target_node_id: target_nid,
                client_x: cx,
                client_y: cy,
                key,
            };
            let replays = guard.on_interaction(captured);
            drop(guard);
            if let Some(replays) = replays {
                stop();
                nve_dispatch_hydrated_event(
                    &island_el,
                    &island_id,
                    IslandTrigger::Interaction.as_str(),
                );
                if let Some(tgt) = target_el {
                    for rep in replays {
                        if nve_replay_interaction(
                            &tgt,
                            &rep.event_type,
                            rep.client_x,
                            rep.client_y,
                            rep.key.as_deref().unwrap_or(""),
                        ) {
                            replayed.set(replayed.get() + 1);
                        }
                    }
                }
            }
        }
    };

    let click_fn = fire(
        "click",
        island_id.clone(),
        el.clone(),
        Rc::clone(&scheduler),
        Rc::clone(&replayed_count),
    );
    let on_click = Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |ev: web_sys::MouseEvent| {
        let tgt = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        click_fn(tgt, ev.client_x(), ev.client_y(), None, &|| {
            ev.stop_immediate_propagation();
            ev.prevent_default();
        });
    });

    let key_fn = fire(
        "keydown",
        island_id.clone(),
        el.clone(),
        Rc::clone(&scheduler),
        Rc::clone(&replayed_count),
    );
    let on_keydown =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            let tgt = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            key_fn(tgt, 0, 0, Some(ev.key()), &|| {
                ev.stop_immediate_propagation();
                ev.prevent_default();
            });
        });

    let focus_fn = fire("focusin", island_id, el.clone(), scheduler, replayed_count);
    let on_focusin =
        Closure::<dyn Fn(web_sys::FocusEvent)>::new(move |ev: web_sys::FocusEvent| {
            let tgt = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            focus_fn(tgt, 0, 0, None, &|| {
                ev.stop_immediate_propagation();
            });
        });

    let _ = el.add_event_listener_with_callback_and_bool(
        "click",
        on_click.as_ref().unchecked_ref(),
        true,
    );
    let _ = el.add_event_listener_with_callback_and_bool(
        "keydown",
        on_keydown.as_ref().unchecked_ref(),
        true,
    );
    let _ = el.add_event_listener_with_callback_and_bool(
        "focusin",
        on_focusin.as_ref().unchecked_ref(),
        true,
    );

    InteractionCaptureHandle {
        el,
        on_click,
        on_keydown,
        on_focusin,
    }
}

#[wasm_bindgen]
impl ProgressiveIslandHost {
    pub fn attach(mount_id: &str) -> Result<ProgressiveIslandHost, JsValue> {
        let doc = web_sys::window()
            .and_then(|w| w.document())
            .ok_or_else(|| JsValue::from_str("missing document"))?;
        let container = doc
            .get_element_by_id(mount_id)
            .ok_or_else(|| JsValue::from_str(&format!("mount '#{mount_id}' not found")))?;

        let scheduler = Rc::new(RefCell::new(IslandHydrationScheduler::new()));
        let replayed_count = Rc::new(Cell::new(0usize));
        let island_elements: Rc<RefCell<HashMap<String, web_sys::Element>>> =
            Rc::new(RefCell::new(HashMap::default()));

        let mut visible_els = Vec::new();
        let mut interaction_els = Vec::new();
        let mut has_idle = false;

        let list = container
            .query_selector_all("[data-nve-island]")
            .map_err(|e| JsValue::from_str(&format!("query_selector_all failed: {e:?}")))?;
        for i in 0..list.length() {
            let Some(node) = list.item(i) else { continue };
            let Ok(el) = node.dyn_into::<web_sys::Element>() else {
                continue;
            };
            let island_id = el.get_attribute("data-nve-island").unwrap_or_default();
            if island_id.trim().is_empty() {
                continue;
            }
            let node_id = el
                .get_attribute("data-nve-id")
                .and_then(|s| s.parse::<u32>().ok().and_then(NodeId::from_raw))
                .unwrap_or(NodeId::NULL);
            let trigger = el
                .get_attribute("data-nve-hydrate")
                .and_then(|s| IslandTrigger::parse(&s))
                .unwrap_or(IslandTrigger::Load);

            scheduler
                .borrow_mut()
                .register(island_id.clone(), node_id, trigger);
            island_elements
                .borrow_mut()
                .insert(island_id.clone(), el.clone());

            match trigger {
                IslandTrigger::Load => {}
                IslandTrigger::Visible => visible_els.push(el),
                IslandTrigger::Interaction => interaction_els.push((island_id, el)),
                IslandTrigger::Idle => has_idle = true,
            }
        }

        let loaded_ids = scheduler.borrow_mut().on_load();
        for id in loaded_ids {
            let el = island_elements.borrow().get(&id).cloned();
            if let Some(el) = el {
                nve_dispatch_hydrated_event(&el, &id, IslandTrigger::Load.as_str());
            }
        }

        let (observer, on_intersect) = if !visible_els.is_empty() {
            let sched_vis = Rc::clone(&scheduler);
            let cb = Closure::<dyn FnMut(JsValue)>::new(move |entries: JsValue| {
                for target in nve_intersecting_targets(&entries) {
                    if let Some(id) = target.get_attribute("data-nve-island")
                        && let Ok(mut guard) = sched_vis.try_borrow_mut()
                    {
                        let newly_hydrated = guard.on_visible(&id);
                        drop(guard);
                        if newly_hydrated {
                            nve_dispatch_hydrated_event(
                                &target,
                                &id,
                                IslandTrigger::Visible.as_str(),
                            );
                        }
                    }
                }
            });
            match web_sys::IntersectionObserver::new(cb.as_ref().unchecked_ref()) {
                Ok(obs) => {
                    for el in &visible_els {
                        obs.observe(el);
                    }
                    (Some(obs), Some(cb))
                }
                Err(_) => (None, None),
            }
        } else {
            (None, None)
        };

        let interaction_handles = interaction_els
            .into_iter()
            .map(|(id, el)| {
                attach_interaction_trap(id, el, Rc::clone(&scheduler), Rc::clone(&replayed_count))
            })
            .collect();

        let (idle_handle, idle_cb) = if has_idle {
            let sched_idle = Rc::clone(&scheduler);
            let els_idle = Rc::clone(&island_elements);
            let cb = Closure::<dyn FnMut()>::new(move || {
                let Ok(mut guard) = sched_idle.try_borrow_mut() else {
                    return;
                };
                let idle_ids = guard.on_idle();
                drop(guard);
                for id in idle_ids {
                    let el = els_idle.borrow().get(&id).cloned();
                    if let Some(el) = el {
                        nve_dispatch_hydrated_event(&el, &id, IslandTrigger::Idle.as_str());
                    }
                }
            });
            let handle = nve_schedule_idle(cb.as_ref());
            (handle, Some(cb))
        } else {
            (0, None)
        };

        Ok(ProgressiveIslandHost {
            scheduler,
            replayed_count,
            observer,
            _on_intersect: on_intersect,
            idle_handle,
            _idle_cb: idle_cb,
            _interaction_handles: interaction_handles,
        })
    }

    pub fn hydrated_count(&self) -> usize {
        self.scheduler.borrow().hydrated_count()
    }

    pub fn pending_count(&self) -> usize {
        self.scheduler.borrow().pending_count()
    }

    pub fn is_hydrated(&self, island_id: &str) -> bool {
        self.scheduler.borrow().is_hydrated(island_id)
    }

    pub fn replayed_event_count(&self) -> usize {
        self.replayed_count.get()
    }
}
