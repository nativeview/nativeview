//! Skia Desktop Mode B (docked split-surface, default) & Mode A (detached native window) hosts
//! for [`crate::devtools_view`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::PixelBuffer;
use nativeview_backend_skia_desktop::{
    DesktopApp, DesktopHostError, DesktopPreviewOptions, DesktopSession, DesktopWindowHost,
    RuntimeAppDesktopBridge,
};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse};

use crate::build_devtools_app;
use crate::dock::{
    DEFAULT_DOCK_BOTTOM_HEIGHT, DEFAULT_DOCK_RIGHT_WIDTH, DevToolsDockMode, DockSplitRects,
};
use crate::state::{
    DevToolsCallbacks, DevToolsState, FnTransport, OVERLAY_PICKER, SharedTransport,
};

/// Composes an inspected [`DesktopSession`] alongside an isolated DevTools [`DesktopSession`]
/// inside one logical viewport (Mode B docked right/bottom by default, switchable to Mode A
/// detached where the app reclaims 100% of the window).
pub struct DockedSkiaSession<A: DesktopApp> {
    app: Rc<RefCell<DesktopSession<A>>>,
    panel: DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>,
    state: DevToolsState,
    dock_mode: Rc<Cell<DevToolsDockMode>>,
    closed: Rc<Cell<bool>>,
    panel_extent: f32,
    window_w: f32,
    window_h: f32,
    scale_factor: f32,
    composite: PixelBuffer,
}

impl<A: DesktopApp + 'static> DockedSkiaSession<A> {
    /// Wraps `app_session` with an isolated Mode B docked DevTools panel (`initial_dock` defaults
    /// to [`DevToolsDockMode::Right`]).
    pub fn new(
        app_session: DesktopSession<A>,
        window_w: f32,
        window_h: f32,
        scale_factor: f32,
        initial_dock: DevToolsDockMode,
    ) -> Self {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let panel_extent = match initial_dock {
            DevToolsDockMode::Bottom => DEFAULT_DOCK_BOTTOM_HEIGHT,
            DevToolsDockMode::Right | DevToolsDockMode::Detached => DEFAULT_DOCK_RIGHT_WIDTH,
        };
        let app = Rc::new(RefCell::new(app_session));
        let app_for_transport = Rc::clone(&app);
        let transport: SharedTransport =
            Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
                let raw = match req.to_bytes() {
                    Ok(b) => b,
                    Err(e) => {
                        return DevToolsResponse::Error {
                            code: 400,
                            message: e.to_string(),
                        };
                    }
                };
                let (resp_bytes, _redraw) =
                    app_for_transport.borrow_mut().handle_devtools_request(&raw);
                DevToolsResponse::from_bytes(&resp_bytes).unwrap_or_else(|e| {
                    DevToolsResponse::Error {
                        code: 500,
                        message: e.to_string(),
                    }
                })
            })));

        let dock_mode = Rc::new(Cell::new(initial_dock));
        let closed = Rc::new(Cell::new(false));
        let dock_cb_cell = Rc::clone(&dock_mode);
        let close_cb_cell = Rc::clone(&closed);
        let callbacks = DevToolsCallbacks {
            on_dock_change: Some(Rc::new(move |mode| dock_cb_cell.set(mode))),
            on_close: Some(Rc::new(move || close_cb_cell.set(true))),
            has_dev_status_channel: true,
            ..DevToolsCallbacks::default()
        };

        let (dt_app, state) = build_devtools_app(
            SurfaceId::from_raw_or_null(0xD700),
            transport,
            initial_dock,
            callbacks,
        );
        let rects = DockSplitRects::compute(window_w, window_h, initial_dock, panel_extent);
        let panel_vp = rects.panel.map_or(
            Viewport {
                width: DEFAULT_DOCK_RIGHT_WIDTH,
                height: window_h.max(200.0),
                scale_factor: scale,
            },
            |r| Viewport {
                width: r.width,
                height: r.height,
                scale_factor: scale,
            },
        );
        let mut panel = DesktopSession::new(
            RuntimeAppDesktopBridge::new(dt_app),
            SurfaceId::from_raw_or_null(0xD700),
            panel_vp,
            ColorRgba::rgb(15, 18, 25),
            false,
        );
        register_panel_skia_systems(&mut panel);

        let pw = (window_w * scale).round().max(1.0) as u32;
        let ph = (window_h * scale).round().max(1.0) as u32;
        Self {
            app,
            panel,
            state,
            dock_mode,
            closed,
            panel_extent,
            window_w,
            window_h,
            scale_factor: scale,
            composite: PixelBuffer::new(pw, ph),
        }
    }

    /// Returns the reactive [`DevToolsState`] driving the docked panel.
    #[inline]
    pub fn state(&self) -> &DevToolsState {
        &self.state
    }

    /// Runs `f` with the DevTools surface's reactive runtime entered on the current thread.
    #[inline]
    pub fn with_state<R>(&self, f: impl FnOnce(&DevToolsState) -> R) -> R {
        self.panel
            .app()
            .app()
            .surface()
            .run_in_runtime(|| f(&self.state))
    }

    /// Borrows the inspected application's [`DesktopSession`].
    #[inline]
    pub fn app_session(&self) -> &Rc<RefCell<DesktopSession<A>>> {
        &self.app
    }

    /// Returns the active [`DevToolsDockMode`].
    #[inline]
    pub fn dock_mode(&self) -> DevToolsDockMode {
        self.dock_mode.get()
    }

    /// Returns `true` when the user dismissed the DevTools panel.
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.closed.get()
    }

    /// Switches dock mode programmatically (`Right` / `Bottom` = Mode B, `Detached` = Mode A).
    pub fn set_dock_mode(&mut self, mode: DevToolsDockMode) {
        self.closed.set(false);
        self.dock_mode.set(mode);
        self.panel.app().app().surface().run_in_runtime(|| {
            self.state.dock_mode.set(mode);
        });
        self.panel_extent = match mode {
            DevToolsDockMode::Bottom => DEFAULT_DOCK_BOTTOM_HEIGHT,
            DevToolsDockMode::Right | DevToolsDockMode::Detached => DEFAULT_DOCK_RIGHT_WIDTH,
        };
    }

    /// Computes current split rectangles for this window.
    pub fn split_rects(&self) -> DockSplitRects {
        let mode = if self.closed.get() {
            DevToolsDockMode::Detached
        } else {
            self.dock_mode.get()
        };
        DockSplitRects::compute(self.window_w, self.window_h, mode, self.panel_extent)
    }

    /// Drains any `HotPatchMsg::DevStatus` messages received by the inspected app session and
    /// forwards them into [`DevToolsState::report_dev_status`].
    pub fn sync_dev_statuses(&mut self) {
        let statuses = self.app.borrow_mut().drain_dev_statuses();
        if !statuses.is_empty() {
            self.with_state(|state| {
                for msg in &statuses {
                    state.report_dev_status(msg, false);
                }
            });
        }
    }

    /// Processes a `HotPatchMsg` on the inspected app session and forwards any resulting
    /// `DevStatus` updates into the docked DevTools panel.
    pub fn handle_hot_patch(
        &mut self,
        msg: nativeview_engine::HotPatchMsg,
    ) -> Result<bool, DesktopHostError> {
        let changed = self.app.borrow_mut().handle_hot_patch(msg)?;
        self.sync_dev_statuses();
        Ok(changed)
    }

    /// Renders both the inspected app and (when docked) the isolated DevTools panel, compositing
    /// them into one unified RGBA [`PixelBuffer`] with a 4px divider.
    pub fn render_and_composite(&mut self) -> Result<&PixelBuffer, DesktopHostError> {
        self.sync_dev_statuses();
        let rects = self.split_rects();
        let scale = self.scale_factor;
        let full_pw = (self.window_w * scale).round().max(1.0) as u32;
        let full_ph = (self.window_h * scale).round().max(1.0) as u32;
        if self.composite.width() != full_pw || self.composite.height() != full_ph {
            self.composite.resize(full_pw, full_ph);
        }
        self.composite.clear(ColorRgba::rgb(15, 18, 25));

        // 1. Resize & render inspected app surface into `rects.app`.
        let app_pw = (rects.app.width * scale).round().max(1.0) as u32;
        let app_ph = (rects.app.height * scale).round().max(1.0) as u32;
        {
            let mut app = self.app.borrow_mut();
            if app.physical_size() != (app_pw, app_ph) {
                app.resize(app_pw, app_ph, scale)?;
            }
            app.render_and_rasterize()?;
            blit_pixel_buffer(&mut self.composite, app.pixel_buffer(), 0, 0);
        }

        // 2. Paint divider & isolated DevTools panel when docked (Mode B).
        if let Some(div) = rects.divider {
            let x0 = (div.x * scale).round() as i32;
            let y0 = (div.y * scale).round() as i32;
            let x1 = ((div.x + div.width) * scale).round() as i32;
            let y1 = ((div.y + div.height) * scale).round() as i32;
            self.composite
                .fill_rect_rgba(x0, y0, x1, y1, ColorRgba::rgb(51, 65, 85));
        }

        if let Some(panel_rect) = rects.panel {
            let pan_pw = (panel_rect.width * scale).round().max(1.0) as u32;
            let pan_ph = (panel_rect.height * scale).round().max(1.0) as u32;
            if self.panel.physical_size() != (pan_pw, pan_ph) {
                self.panel.resize(pan_pw, pan_ph, scale)?;
            }
            self.panel.render_and_rasterize()?;
            let ox = (panel_rect.x * scale).round() as u32;
            let oy = (panel_rect.y * scale).round() as u32;
            blit_pixel_buffer(&mut self.composite, self.panel.pixel_buffer(), ox, oy);
        }

        Ok(&self.composite)
    }

    /// Routes a logical click at `(x, y)` to either the inspected app (including Pick mode) or
    /// the docked DevTools panel, then re-composites.
    pub fn handle_click_logical(&mut self, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let rects = self.split_rects();
        if let Some(panel_rect) = rects.panel
            && DockSplitRects::contains(panel_rect, x, y)
        {
            let lx = x - panel_rect.x;
            let ly = y - panel_rect.y;
            let hit = self.panel.handle_click_logical(lx, ly)?;
            let _ = self.render_and_composite()?;
            return Ok(hit);
        }

        let picker_on = self
            .panel
            .app()
            .app()
            .surface()
            .run_in_runtime(|| (self.state.overlay_flags.get() & OVERLAY_PICKER) != 0);
        if picker_on {
            let picked = self
                .panel
                .app()
                .app()
                .surface()
                .run_in_runtime(|| self.state.pick_at(x, y));
            let _ = self.render_and_composite()?;
            return Ok(picked.is_some());
        }

        let hit = self.app.borrow_mut().handle_click_logical(x, y)?;
        let _ = self.render_and_composite()?;
        Ok(hit)
    }

    /// Returns the latest composited [`PixelBuffer`].
    #[inline]
    pub fn composite_pixels(&self) -> &PixelBuffer {
        &self.composite
    }
}

/// Launches a standalone Mode A detached native OS window hosting [`crate::devtools_view`] bound
/// to `transport`.
pub fn run_detached_devtools_window(
    transport: SharedTransport,
    title: impl Into<String>,
    width: f32,
    height: f32,
) -> Result<(), DesktopHostError> {
    run_detached_devtools_window_with_callbacks(
        transport,
        title,
        width,
        height,
        DevToolsCallbacks::default(),
    )
}

/// Launches a standalone Mode A detached native OS window hosting [`crate::devtools_view`] with
/// explicit host callbacks (such as an async background [`crate::SourceFn`] so long Tier-2 builds
/// never block the UI thread).
pub fn run_detached_devtools_window_with_callbacks(
    transport: SharedTransport,
    title: impl Into<String>,
    width: f32,
    height: f32,
    callbacks: DevToolsCallbacks,
) -> Result<(), DesktopHostError> {
    let (dt_app, _state) = build_devtools_app(
        SurfaceId::ROOT,
        transport,
        DevToolsDockMode::Detached,
        callbacks,
    );
    let options = DesktopPreviewOptions {
        title: title.into(),
        width: width.max(360.0),
        height: height.max(320.0),
        show_hud: false,
        ws_url: None,
        clear_color: ColorRgba::rgb(15, 18, 25),
        ..Default::default()
    };
    let host = DesktopWindowHost::new_runtime_app(dt_app, options)?;
    host.run()
}

fn register_panel_skia_systems<A: DesktopApp>(session: &mut DesktopSession<A>) {
    let backend = session.backend_mut();
    backend.register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new());
}

fn blit_pixel_buffer(dst: &mut PixelBuffer, src: &PixelBuffer, ox: u32, oy: u32) {
    let dw = dst.width() as usize;
    let dh = dst.height() as usize;
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let ox = ox as usize;
    let oy = oy as usize;
    if ox >= dw || oy >= dh {
        return;
    }
    let copy_w = sw.min(dw - ox);
    let copy_h = sh.min(dh - oy);
    let src_px = src.pixels();
    let dst_px = dst.pixels_mut();
    for row in 0..copy_h {
        let s_start = row * sw;
        let d_start = (oy + row) * dw + ox;
        dst_px[d_start..d_start + copy_w].copy_from_slice(&src_px[s_start..s_start + copy_w]);
    }
}
