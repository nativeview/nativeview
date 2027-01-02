//! Background full-duplex WebSocket client subscribing to `nv dev` (binary `HotPatchMsg`
//! frames), waking the `winit` event loop on incoming patches, and sending `ClientHello` /
//! `ReloadAck` frames back with `<1 ms` latency via [`nativeview_wire::BinaryWsClient`].

use std::time::Instant;

use nativeview_engine::HotPatchMsg;

pub use nv_runtime::{HotReloadClient, resolve_dylib_path};

impl<A: crate::DesktopApp> crate::session::DesktopSession<A> {
    /// Processes a 2-tier hot-reload message from `nv dev` and returns `true` when the app
    /// state / frame changed.
    pub fn handle_hot_patch(&mut self, msg: HotPatchMsg) -> Result<bool, crate::DesktopHostError> {
        self.handle_hot_patch_ref(&msg, None)
    }

    pub(crate) fn handle_hot_patch_ref(
        &mut self,
        msg: &HotPatchMsg,
        encoded: Option<&[u8]>,
    ) -> Result<bool, crate::DesktopHostError> {
        match msg {
            HotPatchMsg::SourceEdits { generation, .. } => {
                let owned;
                let bytes = match encoded {
                    Some(b) => b,
                    None => {
                        owned = msg
                            .to_bytes()
                            .map_err(|e| crate::DesktopHostError::Reload(e.to_string()))?;
                        &owned
                    }
                };
                let changed = msg
                    .outcome(self.app.apply_hot_patch(bytes))
                    .map_err(|why| crate::DesktopHostError::Reload(why.to_owned()))?;
                self.status_banner = Some(format!("Tier-1 patch gen #{generation}"));
                if changed {
                    self.render_and_rasterize()?;
                } else {
                    self.rasterize_current();
                }
                Ok(changed)
            }
            HotPatchMsg::DylibReload {
                generation,
                base_generation,
                dylib_path,
                build_ms,
                place_remap,
            } => {
                let t0 = Instant::now();
                let resolved = resolve_dylib_path(dylib_path);
                let layout = match self
                    .layout_choice
                    .build_layout_engine_with(self.host_bridge.as_deref())
                {
                    Ok(layout) => layout,
                    Err(err) => {
                        self.status_banner =
                            Some(format!("Reload gen #{generation} failed: {err}"));
                        self.rasterize_current();
                        return Err(err);
                    }
                };
                match self.app.reload(
                    &resolved,
                    self.surface_id,
                    *generation,
                    *base_generation,
                    place_remap,
                ) {
                    Ok(new_gen) => {
                        self.reset_replica_after_reload(layout);
                        let swap_ms = t0.elapsed().as_millis();
                        self.status_banner = Some(format!(
                            "Hot reload gen #{new_gen} (build {build_ms}ms, swap {swap_ms}ms)"
                        ));
                        self.render_and_rasterize()?;
                        Ok(true)
                    }
                    Err(err) => {
                        self.status_banner =
                            Some(format!("Reload gen #{generation} failed: {err}"));
                        self.rasterize_current();
                        Err(err)
                    }
                }
            }
            HotPatchMsg::DevStatus {
                message,
                latency_ms,
            } => {
                self.pending_dev_statuses.push(message.clone());
                self.status_banner = Some(if *latency_ms > 0 {
                    format!("{message} ({latency_ms}ms)")
                } else {
                    message.clone()
                });
                self.rasterize_current();
                Ok(true)
            }
            HotPatchMsg::ReloadAck { .. }
            | HotPatchMsg::ClientHello { .. }
            | HotPatchMsg::DebugRequest { .. }
            | HotPatchMsg::DebugResponse { .. } => Ok(false),
        }
    }

    /// Registers (or replaces by `meta().id`) a runtime DevTools plugin on this session.
    #[cfg(feature = "devtools")]
    pub fn register_devtools_plugin(
        &mut self,
        plugin: Box<dyn nativeview_engine::devtools::DevToolsPlugin>,
    ) {
        self.devtools.register_plugin(plugin);
    }

    /// Unregisters a runtime DevTools plugin by `id` from this session.
    #[cfg(feature = "devtools")]
    pub fn unregister_devtools_plugin(&mut self, id: &str) -> bool {
        self.devtools.unregister_plugin(id)
    }

    /// Processes a binary `NV_DEVTOOLS` request against this session's live replica & overlay,
    /// returning the binary `NV_DEVTOOLS` response bytes and whether the viewport must redraw.
    #[cfg(feature = "devtools")]
    pub fn handle_devtools_request(&mut self, raw_req: &[u8]) -> (Vec<u8>, bool) {
        use nativeview_engine::devtools::{
            DevToolsContext, DevToolsRequest, DevToolsResponse, NodeHeatInfo, OverlayFlags,
            ReadOnlyStore,
        };
        use nativeview_layout::{StoreLayoutEngine, compute_node_diagnostics};

        let req = match DevToolsRequest::from_bytes(raw_req) {
            Ok(r) => r,
            Err(err) => {
                let b = DevToolsResponse::Error {
                    code: 400,
                    message: format!("invalid devtools request: {err}"),
                }
                .to_bytes()
                .unwrap_or_default();
                return (b, false);
            }
        };

        let is_mutation = matches!(
            req,
            DevToolsRequest::SetFieldOverride { .. } | DevToolsRequest::ResetOverrides { .. }
        );
        let vp = self.viewport;
        let (resp, effects) = if is_mutation {
            self.devtools
                .handle(&req, &mut self.replica, &DevToolsContext::noop(vp))
        } else {
            let overlay = &*self.debug_overlay;
            let lt = self.replica.backend().layout_tree();
            let ctx = DevToolsContext {
                viewport: vp,
                overlay_flags: OverlayFlags(overlay.flags_bits()),
                selected_node: overlay.selected_node(),
                hovered_node: overlay.hovered_node(),
                layout_of: &|id| lt.layout_of(id),
                styles: &lt.scene().style_cascade(),
                background_of: &|store, id| {
                    Some(lt.scene().style_cascade().scalar(
                        store,
                        id,
                        nativeview_tables::tables::Visual::BACKGROUND,
                    ))
                },
                diagnostics_of: &|s, id, rect| {
                    compute_node_diagnostics(s, id, rect, vp, lt.layout_engine().box_edges_of(id))
                },
                hit_test: &|s, x, y| lt.scene().hit_test_painted(s, x, y),
                heat_of: &|id| {
                    overlay
                        .heat_of(id)
                        .map_or_else(NodeHeatInfo::default, |(d, p, l)| NodeHeatInfo {
                            dirty_commits: d,
                            paint_reemits: p,
                            layout_commits: l,
                        })
                },
                origins_of: &|nodes, fields| self.app.origins_of(nodes, fields),
                reactivity_graph: &|| self.app.reactivity_graph(),
                animations: &|| {
                    let mut out = self.tick_hooks.collect_active_animations();
                    out.extend(
                        self.replica
                            .backend()
                            .frame_hooks()
                            .collect_active_animations(),
                    );
                    out
                },
                component_page: &|cp_req| self.app.component_page(cp_req),
            };
            let mut ro = ReadOnlyStore(self.replica.store());
            self.devtools.handle(&req, &mut ro, &ctx)
        };

        let mut redraw = effects.mutated_store;
        if let Some(bits) = effects.overlay_flags {
            self.set_debug_overlay_flags_bits(bits.bits());
            redraw = true;
        }
        if let Some(sel) = effects.selected_node {
            self.debug_overlay.set_selected_node(sel);
            redraw = true;
        }
        if let Some(hov) = effects.hovered_node {
            self.debug_overlay.set_hovered_node(hov);
            redraw = true;
        }
        if let Some(step_ms) = effects.step_ms
            && step_ms.raw() > 0.0
        {
            let _ = self.scrub_animations_dt(step_ms.raw() * 1e-3);
            redraw = true;
        }
        if effects.component_page_changed {
            let _ = self.render_and_rasterize();
            redraw = true;
        }
        if redraw {
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
        }
        (resp.to_bytes().unwrap_or_default(), redraw)
    }

    /// Transactionally reloads this session onto a pre-loaded shared [`nativeview_engine::NvAppModule`]
    /// so multi-surface apps share one `dlopen` handle across reload generations.
    pub fn handle_shared_module_reload(
        &mut self,
        new_module: &nativeview_engine::NvAppModule,
        generation: u64,
        base_generation: u64,
        build_ms: u64,
        place_remap: &[u8],
        rasterize: bool,
    ) -> Result<bool, crate::DesktopHostError> {
        let t0 = Instant::now();
        let layout = self
            .layout_choice
            .build_layout_engine_with(self.host_bridge.as_deref())?;
        let new_gen = self
            .app
            .reload_from_module(new_module, base_generation, place_remap)?;
        self.reset_replica_after_reload(layout);
        let swap_ms = t0.elapsed().as_millis();
        self.status_banner = Some(format!(
            "Hot reload gen #{new_gen} (build {build_ms}ms, swap {swap_ms}ms, srv #{generation})"
        ));
        if rasterize {
            self.render_and_rasterize()?;
        } else {
            self.ingest_frame()?;
        }
        Ok(true)
    }

    fn reset_replica_after_reload(&mut self, layout: nativeview_layout::DynLayoutEngine) {
        let prev_overlay_bits = self.debug_overlay_flags_bits();
        self.replica = crate::session::new_shell_skia_replica_with_bridge(
            self.surface_id,
            self.viewport,
            layout,
            self.host_bridge.as_deref(),
        );
        self.replica.backend_mut().register_frame_hook(
            nativeview_backend_skia::AppTickHooksCompositorHook::new(self.app_tick_hooks.clone()),
        );
        if prev_overlay_bits != 0 {
            self.debug_overlay
                .set_flags_bits_no_store(self.replica.backend_mut(), prev_overlay_bits);
        }
        #[cfg(feature = "devtools")]
        self.devtools.reset_session();
        self.drag = crate::drag::DragSession::default();
        self.store_generation = self.store_generation.wrapping_add(1).max(1);
        self.a11y_synced_wire_frame = 0;
        self.a11y_dirty_nodes.clear();
        self.a11y_needs_full_sync = false;
        self.last_frame_bytes.clear();
        let _ = self.report_host_environment();
        self.app.apply_initial_viewport(self.surface_id, self.viewport);
    }
}
