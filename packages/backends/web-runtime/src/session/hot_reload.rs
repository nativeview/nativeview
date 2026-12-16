//! Dev-only v2 binary hot-reload action types and `WebAppSession::handle_hot_patch*` methods.

use nativeview_engine::HotPatchMsg;

use crate::session::WebAppSession;

/// Outcome of handling one `nv dev` WebSocket `HotPatchMsg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotReloadAction {
    /// Tier-1 binary `RowPatch` / text patch applied live without reloading the page.
    TemplatePatched {
        /// Monotonic dev-server build generation number.
        generation: u64,
        /// Target template key that was patched.
        template_key: u64,
        /// Number of DOM mutations committed by the patch.
        mutations: u32,
    },
    /// Tier-2 dylib/WASM rebuild finished; browser shell should log and reload cleanly.
    ReloadPage {
        /// Monotonic dev-server build generation number.
        generation: u64,
        /// Rebuilt artifact path reported by `nv dev`.
        dylib_path: String,
        /// Rebuild duration in milliseconds.
        build_ms: u64,
    },
    /// Status heartbeat from `nv dev`.
    DevStatus {
        /// Human-readable status text from the dev server.
        message: String,
        /// Reported server-side latency in milliseconds.
        latency_ms: u64,
    },
    /// Multiplexed DevTools response frame to send back over the `nv dev` WebSocket.
    DebugResponse {
        /// Correlation identifier echoed from [`HotPatchMsg::DebugRequest`].
        req_id: u64,
        /// Encoded binary `NV_DEVTOOLS` response payload.
        payload: Vec<u8>,
    },
}

impl WebAppSession {
    /// Decodes and applies one binary v2 hot-patch frame from `nv dev`.
    pub fn handle_hot_patch_frame(&mut self, raw: &[u8]) -> Result<HotReloadAction, String> {
        let msg = HotPatchMsg::from_bytes(raw)
            .map_err(|e| format!("invalid NV_HOT_PATCH frame: {e}"))?;
        self.handle_hot_patch(msg)
    }

    /// Applies one decoded `HotPatchMsg` from `nv dev` through the unified `app.apply_hot_patch`
    /// -> `render_and_submit()` path (identical to desktop Skia and native hosts).
    pub fn handle_hot_patch(&mut self, msg: HotPatchMsg) -> Result<HotReloadAction, String> {
        match msg {
            ref msg @ HotPatchMsg::TemplatePatch {
                generation,
                template_key,
                ..
            } => {
                let mut mutations = 0u32;
                if self.app.apply_hot_patch(msg) {
                    let timing = self
                        .render_and_submit()
                        .map_err(|e| format!("failed to commit hot patch: {e}"))?;
                    mutations = timing.mutation_count;
                }
                Ok(HotReloadAction::TemplatePatched {
                    generation,
                    template_key,
                    mutations,
                })
            }
            HotPatchMsg::DylibReload {
                generation,
                dylib_path,
                build_ms,
            } => Ok(HotReloadAction::ReloadPage {
                generation,
                dylib_path,
                build_ms,
            }),
            HotPatchMsg::DevStatus {
                message,
                latency_ms,
            } => Ok(HotReloadAction::DevStatus {
                message,
                latency_ms,
            }),
            HotPatchMsg::DebugRequest { req_id, payload } => {
                let resp_bytes = self.handle_devtools_request(&payload);
                Ok(HotReloadAction::DebugResponse {
                    req_id,
                    payload: resp_bytes,
                })
            }
            HotPatchMsg::ReloadAck { .. }
            | HotPatchMsg::ClientHello { .. }
            | HotPatchMsg::DebugResponse { .. } => Ok(HotReloadAction::DevStatus {
                message: String::new(),
                latency_ms: 0,
            }),
        }
    }

    /// Registers (or replaces by `meta().id`) a runtime DevTools plugin on this web session.
    pub fn register_devtools_plugin(
        &mut self,
        plugin: Box<dyn nativeview_engine::devtools::DevToolsPlugin>,
    ) {
        self.devtools.register_plugin(plugin);
    }

    /// Unregisters a runtime DevTools plugin by `id` from this web session.
    pub fn unregister_devtools_plugin(&mut self, id: &str) -> bool {
        self.devtools.unregister_plugin(id)
    }

    /// Executes one binary `NV_DEVTOOLS` request against this web session's live `NodeStore` and DOM.
    pub fn handle_devtools_request(&mut self, raw_req: &[u8]) -> Vec<u8> {
        use nativeview_engine::devtools::{
            DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore, NodeDiagnostics,
            NodeHeatInfo, ReadOnlyStore,
        };
        use nativeview_engine::StoreBackend;
        use nativeview_store::{ChangeSet, NodeStore, Transaction};

        let req = match DevToolsRequest::from_bytes(raw_req) {
            Ok(r) => r,
            Err(err) => {
                return DevToolsResponse::Error { code: 400, message: format!("invalid devtools request: {err}") }
                    .to_bytes()
                    .unwrap_or_default();
            }
        };

        let is_mutation = matches!(req, DevToolsRequest::SetFieldOverride { .. } | DevToolsRequest::ResetOverrides { .. });
        let vp = self.backend.viewport();
        let (resp, effects) = if is_mutation {
            struct WebStoreMut<'a> {
                app: &'a mut dyn crate::session_app::WebSessionApp,
                backend: &'a mut nativeview_backend_web::WebBackend,
                changes: &'a mut ChangeSet,
            }
            impl DevToolsStore for WebStoreMut<'_> {
                fn store(&self) -> &NodeStore { self.app.store() }
                fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                    let Some(store) = self.app.store_mut() else { return Err("web app store is read-only".into()); };
                    let mut tx = store.tx();
                    f(&mut tx);
                    tx.commit_into(self.changes);
                    if !self.changes.is_empty() {
                        self.backend.commit(self.app.store(), self.changes).map_err(|e| e.to_string())?;
                    }
                    Ok(())
                }
            }
            let mut adapter = WebStoreMut { app: self.app.as_mut(), backend: &mut self.backend, changes: &mut self.hook_changes };
            self.devtools.handle(&req, &mut adapter, &DevToolsContext::noop(vp))
        } else {
            let app_ref = self.app.as_ref();
            #[cfg(target_arch = "wasm32")]
            let backend_ref = &self.backend;
            let layout_fn = |id: nativeview_abi::NodeId| -> Option<nativeview_engine::LayoutRect> {
                #[cfg(target_arch = "wasm32")]
                {
                    let r = backend_ref.live_elements().get(&id)?.get_bounding_client_rect();
                    Some(nativeview_engine::LayoutRect { x: r.x() as f32, y: r.y() as f32, width: r.width() as f32, height: r.height() as f32 })
                }
                #[cfg(not(target_arch = "wasm32"))] { let _ = id; None }
            };
            let hit_fn = |_: &NodeStore, x: f32, y: f32| -> Option<nativeview_abi::NodeId> {
                #[cfg(target_arch = "wasm32")]
                {
                    let mut cur = web_sys::window()?.document()?.element_from_point(x, y);
                    while let Some(el) = cur {
                        if let Some(raw) = el.get_attribute("data-nv-id").and_then(|s| s.parse::<u32>().ok())
                            && let Some(nid) = nativeview_abi::NodeId::from_raw(raw)
                            && backend_ref.live_elements().contains_key(&nid)
                        {
                            return Some(nid);
                        }
                        cur = el.parent_element();
                    }
                    None
                }
                #[cfg(not(target_arch = "wasm32"))] { let _ = (x, y); None }
            };
            let ctx = DevToolsContext {
                viewport: vp,
                overlay_flags: 0,
                selected_node: None,
                hovered_node: None,
                layout_of: &layout_fn,
                background_of: &|_, id| {
                    #[cfg(target_arch = "wasm32")]
                    {
                        use nativeview_style_syntax::{CssColorExpr, parse_color_expr};
                        let element = backend_ref.live_elements().get(&id)?;
                        let style = web_sys::window()?.get_computed_style(element).ok()??;
                        let color = style.get_property_value("background-color").ok()?;
                        let CssColorExpr::Rgb { r, g, b, alpha } = parse_color_expr(&color).ok()? else {
                            return None;
                        };
                        Some(nativeview_store::Rgba::new(
                            r.round() as u8,
                            g.round() as u8,
                            b.round() as u8,
                            (alpha.unwrap_or(1.0) * 255.0).round() as u8,
                        ))
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    { let _ = id; None }
                },
                diagnostics_of: &|_, _, _| NodeDiagnostics::default(),
                hit_test: &hit_fn,
                heat_of: &|_| NodeHeatInfo::default(),
                anchor_of: &|id| app_ref.anchor_of(id),
                component_stack_of: &|id| app_ref.component_stack_of(id),
                reactivity_graph: &|| app_ref.reactivity_graph(),
                animations: &|| {
                    let mut out = self.tick_hooks.collect_active_animations();
                    #[cfg(target_arch = "wasm32")]
                    collect_browser_waapi_animations(&mut out);
                    out
                },
            };
            let mut ro = ReadOnlyStore(app_ref.store());
            self.devtools.handle(&req, &mut ro, &ctx)
        };
        if let Some(tc) = effects.time_control {
            #[cfg(target_arch = "wasm32")]
            apply_browser_waapi_time_control(tc, effects.step_ms);
            let _ = tc;
        }
        if let Some(step_ms) = effects.step_ms
            && step_ms > 0.0
            && let Some(store) = self.app.store_mut()
        {
            let now_ms = self.tick_hooks.last_now_ms().unwrap_or(0);
            {
                let mut tx = store.tx();
                let _ = self.tick_hooks.tick_active(&mut tx, step_ms * 1e-3, now_ms);
                tx.commit_into(&mut self.hook_changes);
            }
            if !self.hook_changes.is_empty() {
                let _ = self.backend.commit(store, &self.hook_changes);
                self.tick_hooks
                    .refresh_active_with_store(store, &self.hook_changes, now_ms);
            }
        }
        resp.to_bytes().unwrap_or_default()
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_animations_array() -> Option<js_sys::Array> {
    let doc = web_sys::window()?.document()?;
    let func = js_sys::Reflect::get(&doc, &wasm_bindgen::JsValue::from_str("getAnimations")).ok()?;
    let f = js_sys::Function::from(func);
    let val = f.call0(&doc).ok()?;
    if js_sys::Array::is_array(&val) {
        Some(js_sys::Array::from(&val))
    } else {
        None
    }
}

#[cfg(target_arch = "wasm32")]
fn collect_browser_waapi_animations(
    out: &mut Vec<nativeview_engine::devtools::ActiveAnimationInfo>,
) {
    use wasm_bindgen::JsValue;
    let Some(arr) = browser_animations_array() else {
        return;
    };
    for anim in arr.iter() {
        let play_state = js_sys::Reflect::get(&anim, &JsValue::from_str("playState"))
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        let settled = play_state == "finished" || play_state == "idle";
        let label = js_sys::Reflect::get(&anim, &JsValue::from_str("animationName"))
            .ok()
            .and_then(|v| v.as_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                js_sys::Reflect::get(&anim, &JsValue::from_str("transitionProperty"))
                    .ok()
                    .and_then(|v| v.as_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                js_sys::Reflect::get(&anim, &JsValue::from_str("id"))
                    .ok()
                    .and_then(|v| v.as_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "waapi".to_owned());
        let current_ms = js_sys::Reflect::get(&anim, &JsValue::from_str("currentTime"))
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let mut progress = 0.0f32;
        let mut duration_ms = 0.0f32;
        let mut node_id = 0u32;
        if let Ok(eff) = js_sys::Reflect::get(&anim, &JsValue::from_str("effect"))
            && !eff.is_null()
            && !eff.is_undefined()
        {
            if let Ok(target) = js_sys::Reflect::get(&eff, &JsValue::from_str("target"))
                && let Ok(el) = wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(target)
                && let Some(raw) = el.get_attribute("data-nv-id").and_then(|s| s.parse::<u32>().ok())
            {
                node_id = raw;
            }
            if let Ok(get_timing) =
                js_sys::Reflect::get(&eff, &JsValue::from_str("getComputedTiming"))
                && let Ok(timing) = js_sys::Function::from(get_timing).call0(&eff)
            {
                if let Some(p) = js_sys::Reflect::get(&timing, &JsValue::from_str("progress"))
                    .ok()
                    .and_then(|v| v.as_f64())
                {
                    progress = (p as f32).clamp(0.0, 1.0);
                }
                if let Some(d) = js_sys::Reflect::get(&timing, &JsValue::from_str("duration"))
                    .ok()
                    .and_then(|v| v.as_f64())
                {
                    duration_ms = d as f32;
                }
            }
        }
        out.push(nativeview_engine::devtools::ActiveAnimationInfo {
            node_id,
            label,
            progress,
            current_value: current_ms,
            target_value: duration_ms,
            settled,
        });
    }
}

#[cfg(target_arch = "wasm32")]
fn apply_browser_waapi_time_control(
    tc: nativeview_engine::devtools::TimeControlState,
    step_ms: Option<f32>,
) {
    use wasm_bindgen::JsValue;
    let Some(arr) = browser_animations_array() else {
        return;
    };
    for anim in arr.iter() {
        let _ = js_sys::Reflect::set(
            &anim,
            &JsValue::from_str("playbackRate"),
            &JsValue::from_f64(f64::from(tc.time_scale)),
        );
        let method = if tc.paused { "pause" } else { "play" };
        if let Ok(fn_val) = js_sys::Reflect::get(&anim, &JsValue::from_str(method)) {
            let _ = js_sys::Function::from(fn_val).call0(&anim);
        }
        if let Some(ms) = step_ms
            && ms > 0.0
            && let Some(cur) = js_sys::Reflect::get(&anim, &JsValue::from_str("currentTime"))
                .ok()
                .and_then(|v| v.as_f64())
        {
            let _ = js_sys::Reflect::set(
                &anim,
                &JsValue::from_str("currentTime"),
                &JsValue::from_f64(cur + f64::from(ms)),
            );
        }
    }
}
