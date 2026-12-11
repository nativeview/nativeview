//! TUI host session driving either an in-process [`ReactiveSurface`] or a hot-reloaded
//! `HotAppInstance` (`--dylib` + `--ws` with `client_kind: "tui"`) over [`TuiBackend`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{
    ColorScheme, EventBatchBuf, FrameId, KeyOutcome, NodeId, NvModStatus, OwnedHostOps, SurfaceId,
    SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_backend_tui::terminal::input::{TerminalInput, VtInputDecoder};
use nativeview_backend_tui::terminal::probe::{run_startup_probe, TerminalCaps};
use nativeview_backend_tui::terminal::tty::{self, TtyDriver, TtyRead};
use nativeview_backend_tui::{CellMetrics, RasterCaps, TuiBackend};
use nativeview_clipboard::Osc52Clipboard;
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{HotPatchMsg, StoreBackend, StoreWireReplica};
use nativeview_store::{ChangeSet, NodeStore, RealizationOrder};
use nativeview_system_env::{
    emit_system_env_theme_changed, LocaleSnapshot, NvModSystemEnvHostOps, RawThemeSnapshot,
    SystemEnvBackend, SystemEnvService, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_view::ReactiveSurface;
use nv_runtime::direct::nv_runtime_direct_event_sink;
use nv_runtime::{
    dispatch_with_close_request, resolve_dylib_path, CoreHostServices, PendingReloadAckTracker,
    RetainedSession, SlotHostBinding,
};

use crate::cli::LaunchTarget;
use crate::clipboard::{
    register_global_clipboard, Osc52TextExchange, TerminalIo, TtyOsc52Transport,
};
use crate::demo::{build_demo_surface, DemoThemeHandle};
use crate::dispatch::handle_terminal_input;

/// Live terminal [`SystemEnvBackend`] publishing OSC 11 / DEC mode 2031 dark/light polarity via
/// global Direct-FFI [`SystemEnvService`] ops and `EVENT_THEME_CHANGED`.
pub(crate) struct TuiSystemEnv {
    theme: Mutex<ThemeSnapshot>,
}

impl TuiSystemEnv {
    fn new(initial: ColorScheme) -> Self {
        Self {
            theme: Mutex::new(ThemeSnapshot {
                color_scheme: Some(initial),
                ..ThemeSnapshot::default()
            }),
        }
    }

    pub(crate) fn update_color_scheme(&self, scheme: ColorScheme) -> (ThemeSnapshot, bool) {
        let mut guard = self.theme.lock().unwrap_or_else(|e| e.into_inner());
        let changed = guard.color_scheme != Some(scheme);
        guard.color_scheme = Some(scheme);
        let snap = *guard;
        drop(guard);
        if changed {
            let _ = emit_system_env_theme_changed(
                nv_runtime_direct_event_sink(),
                SurfaceToken::NULL,
                RawThemeSnapshot::from(snap),
            );
        }
        (snap, changed)
    }
}

impl SystemEnvBackend for TuiSystemEnv {
    fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus> {
        Ok(RawThemeSnapshot::from(
            *self.theme.lock().unwrap_or_else(|e| e.into_inner()),
        ))
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus> {
        Ok(LocaleSnapshot::default())
    }
}

struct SystemEnvOpsGuard {
    ops: OwnedHostOps<NvModSystemEnvHostOps>,
}

impl Drop for SystemEnvOpsGuard {
    fn drop(&mut self) {
        self.ops.unregister_global();
    }
}

fn register_global_system_env(env: &Arc<TuiSystemEnv>) -> SystemEnvOpsGuard {
    let service = SystemEnvService::new(Arc::clone(env));
    let ops = service.host_ops();
    let _ = ops.register_global();
    let initial = *env.theme.lock().unwrap_or_else(|e| e.into_inner());
    let _ = emit_system_env_theme_changed(
        nv_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        RawThemeSnapshot::from(initial),
    );
    SystemEnvOpsGuard { ops }
}

const ESC_TIMEOUT: Duration = Duration::from_millis(35);
const PROBE_TIMEOUT: Duration = Duration::from_millis(150);

/// Backing NV app hosted by the TUI shell.
pub(crate) enum AppHost {
    InProcess {
        surface: Box<ReactiveSurface>,
        demo_theme: DemoThemeHandle,
        backend: Box<TuiBackend>,
    },
    HotDylib {
        dylib_path: PathBuf,
        instance: Box<HotAppInstance>,
        replica: Box<StoreWireReplica<TuiBackend>>,
        slot_binding: Option<Arc<SlotHostBinding>>,
    },
}

impl Drop for AppHost {
    fn drop(&mut self) {
        if let Self::HotDylib { instance, .. } = self {
            let _ = instance.bind_host(None);
        }
    }
}

fn register_tui_systems(backend: &mut TuiBackend) {
    nativeview_button_tui::register_on(backend);
    nativeview_canvas_tui::register_on(backend);
    nativeview_checkbox_tui::register_on(backend);
    nativeview_toggle_tui::register_on(backend);
    nativeview_select_tui::register_on(backend);
    nativeview_date_picker_tui::register_on(backend);
    nativeview_date_text_tui::register_on(backend);
    nativeview_time_picker_tui::register_on(backend);
    nativeview_color_picker_tui::register_on(backend);
    nativeview_image_tui::register_on(backend);
    nativeview_text_input_tui::register_on(backend);
    nativeview_shader_tui::register_on(backend);
    nativeview_slider_tui::register_on(backend);
    nativeview_progress_tui::register_on(backend);
    nativeview_stepper_tui::register_on(backend);
    nativeview_svg_tui::register_on(backend);
    nativeview_segmented_control_tui::register_on(backend);
    backend.register_frame_hook(nativeview_motion::MotionDriver::new());
    backend.register_frame_hook(nativeview_motion::MotionValueHook::new(
        nativeview_motion::MotionValues::global(),
    ));
}

impl AppHost {
    fn open(
        target: &LaunchTarget,
        cols: u16,
        rows: u16,
        initial_scheme: ColorScheme,
        services: Option<&Arc<CoreHostServices>>,
    ) -> Result<Self, String> {
        let mut backend = TuiBackend::new(cols, rows);
        let _ = backend.set_color_scheme(initial_scheme);
        register_tui_systems(&mut backend);
        match target {
            LaunchTarget::Demo => {
                let (surface, demo_theme) = build_demo_surface(SurfaceId::ROOT, initial_scheme);
                Ok(Self::InProcess {
                    surface: Box::new(surface),
                    demo_theme,
                    backend: Box::new(backend),
                })
            }
            LaunchTarget::Dylib(path) => {
                let mut instance = Box::new(
                    HotAppInstance::load(path, SurfaceId::ROOT, 1, None)
                        .map_err(|e| format!("failed to load dylib '{}': {e}", path.display()))?,
                );
                let slot_binding = services.map(|svc| {
                    let binding = svc.new_slot_binding();
                    let _ = instance.bind_host(Some(binding.callbacks()));
                    binding
                });
                let replica = Box::new(StoreWireReplica::new(backend, RealizationOrder::default()));
                Ok(Self::HotDylib {
                    dylib_path: path.clone(),
                    instance,
                    replica,
                    slot_binding,
                })
            }
        }
    }

    /// Applies a live terminal [`ColorScheme`] transition across [`TuiBackend`]'s `MediaEnv`,
    /// `TuiSystemEnv`, and the hosted app (`ReactiveSurface` / `HotAppInstance`), returning `true`
    /// when a re-render is needed.
    pub(crate) fn apply_color_scheme(
        &mut self,
        scheme: ColorScheme,
        sys_env: &TuiSystemEnv,
    ) -> bool {
        let (snap, env_changed) = sys_env.update_color_scheme(scheme);
        let media_changed = self.backend_mut().set_color_scheme(scheme);
        let app_changed = match self {
            Self::InProcess {
                surface,
                demo_theme,
                ..
            } => demo_theme.set_color_scheme(surface, scheme),
            Self::HotDylib { instance, .. } => instance.dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                &snap.to_repr_c_bytes(),
            ),
        };
        if media_changed && !app_changed {
            let (store, backend) = self.store_and_backend();
            let empty = ChangeSet::default();
            let _ = backend.commit(store, &empty);
        }
        env_changed || media_changed || app_changed
    }

    pub(crate) fn backend(&self) -> &TuiBackend {
        match self {
            Self::InProcess { backend, .. } => backend,
            Self::HotDylib { replica, .. } => replica.backend(),
        }
    }

    pub(crate) fn backend_mut(&mut self) -> &mut TuiBackend {
        match self {
            Self::InProcess { backend, .. } => backend,
            Self::HotDylib { replica, .. } => replica.backend_mut(),
        }
    }

    pub(crate) fn store_and_backend(&mut self) -> (&NodeStore, &mut TuiBackend) {
        match self {
            Self::InProcess {
                surface, backend, ..
            } => (surface.store(), backend),
            Self::HotDylib { replica, .. } => replica.store_and_backend_mut(),
        }
    }

    fn resize_and_recommit(&mut self, cols: u16, rows: u16) -> Result<(), String> {
        let (store, backend) = self.store_and_backend();
        backend.resize(cols, rows);
        let empty = ChangeSet::default();
        backend
            .commit(store, &empty)
            .map(|_| ())
            .map_err(|e| format!("resize commit failed: {e:?}"))
    }

    fn ensure_painted(&mut self) {
        let (store, backend) = self.store_and_backend();
        backend.ensure_painted_with_store(store);
    }

    fn commit_frame(&mut self, frame_id: FrameId) -> Result<(), String> {
        match self {
            Self::InProcess {
                surface, backend, ..
            } => {
                surface
                    .commit_to(frame_id, &mut **backend)
                    .map(|_| ())
                    .map_err(|e| format!("commit failed: {e:?}"))
            }
            Self::HotDylib {
                instance, replica, ..
            } => {
                let bytes = instance.render(frame_id);
                replica
                    .submit_nv02_frame(bytes)
                    .map(|_| ())
                    .map_err(|e| format!("wire frame submit failed: {e:?}"))
            }
        }
    }

    pub(crate) fn dispatch_events_with_close(
        &mut self,
        batch: &EventBatchBuf,
        close_buf: &mut EventBatchBuf,
    ) -> (bool, KeyOutcome) {
        match self {
            Self::InProcess {
                surface, backend, ..
            } => dispatch_with_close_request(
                backend.scene(),
                batch.as_validated(),
                close_buf,
                |part| {
                    let d = surface.dispatch_events(part);
                    let close = surface.take_close_request();
                    let outcome = surface.take_key_outcome();
                    (d, close, outcome)
                },
            ),
            Self::HotDylib {
                instance, replica, ..
            } => dispatch_with_close_request(
                replica.backend().scene(),
                batch.as_validated(),
                close_buf,
                |part| {
                    let d = instance.dispatch_events(part);
                    let close = instance.take_close_request();
                    let outcome = instance.take_key_outcome();
                    (d, close, outcome)
                },
            ),
        }
    }

    fn apply_hot_patch(&mut self, msg: &HotPatchMsg) -> Result<bool, String> {
        let Self::HotDylib {
            dylib_path,
            instance,
            replica,
            slot_binding,
        } = self
        else {
            return Ok(false);
        };
        match msg {
            HotPatchMsg::TemplatePatch { .. } => {
                let bytes = msg.to_bytes().map_err(|e| format!("encode patch: {e:?}"))?;
                Ok(instance.apply_hot_patch(&bytes))
            }
            HotPatchMsg::DylibReload {
                generation,
                dylib_path: raw,
                ..
            } => {
                let path = if raw.is_empty() {
                    dylib_path.clone()
                } else {
                    resolve_dylib_path(raw)
                };
                let prior = instance.snapshot_state().to_vec();
                let next_gen = (*generation).max(instance.generation().saturating_add(1));
                let mut next =
                    HotAppInstance::load(&path, SurfaceId::ROOT, next_gen, Some(&prior))
                        .map_err(|e| format!("hot reload failed: {e}"))?;
                let _ = instance.bind_host(None);
                if let Some(binding) = slot_binding.as_ref() {
                    let _ = next.bind_host(Some(binding.callbacks()));
                }
                **instance = next;
                replica.reset();
                Ok(true)
            }
            HotPatchMsg::DevStatus { .. }
            | HotPatchMsg::ReloadAck { .. }
            | HotPatchMsg::ClientHello { .. } => Ok(false),
        }
    }
}

/// Renders one headless frame of `target` at `cols × rows` and writes the plain-text cell grid to
/// `out_path` (or stdout when `out_path == "-"`).
pub fn run_headless_screenshot(
    target: &LaunchTarget,
    cols: u16,
    rows: u16,
    out_path: &Path,
) -> Result<(), String> {
    let mut host = AppHost::open(target, cols, rows, ColorScheme::Dark, None)?;
    host.commit_frame(FrameId(1))?;
    let text = host.backend().snapshot_text();
    if out_path == Path::new("-") {
        print!("{text}");
    } else {
        std::fs::write(out_path, text)
            .map_err(|e| format!("failed to write screenshot '{}': {e}", out_path.display()))?;
    }
    Ok(())
}

/// Runs the live interactive terminal event loop over a real TTY with RAII restoration.
pub fn run_interactive(target: &LaunchTarget, ws_url: Option<String>) -> Result<(), String> {
    let mut tty = TtyDriver::enter().map_err(|e| format!("failed to enter raw TTY mode: {e}"))?;
    let mut decoder = VtInputDecoder::new();
    let mut pending_inputs: Vec<TerminalInput> = Vec::new();
    let caps = run_startup_probe(&mut tty, &mut decoder, &mut pending_inputs, PROBE_TIMEOUT)
        .unwrap_or_else(|_| TerminalCaps::default());

    let size = tty.window_size().unwrap_or(tty::TerminalSize {
        cols: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
    });
    let wake = tty.wake_handle();
    let term_io = Arc::new(Mutex::new(TerminalIo::new(tty, decoder, pending_inputs)));
    let osc52_clipboard = Arc::new(Osc52Clipboard::new(TtyOsc52Transport::new(Arc::clone(
        &term_io,
    ))));
    let _clip_ops_guard = register_global_clipboard(&osc52_clipboard);

    let initial_scheme = caps.detected_color_scheme().unwrap_or(ColorScheme::Dark);
    let tui_sys_env = Arc::new(TuiSystemEnv::new(initial_scheme));
    let _sys_env_ops_guard = register_global_system_env(&tui_sys_env);

    let mut session = RetainedSession::new(30_000); // 30 Hz terminal frame pacing
    session.services().attach_wake_sink({
        let w = wake.clone();
        Arc::new(move || w.wake())
    });
    let mut host = AppHost::open(
        target,
        size.cols,
        size.rows,
        initial_scheme,
        Some(session.services()),
    )?;
    configure_backend_from_caps(host.backend_mut(), &caps, size);
    if let AppHost::HotDylib { instance, .. } = &mut host {
        let snap = *tui_sys_env.theme.lock().unwrap_or_else(|e| e.into_inner());
        let _ = instance.dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &snap.to_repr_c_bytes(),
        );
    }

    if let Some(url) = ws_url {
        session.connect_hot_reload(url, "tui", move || wake.wake());
    }

    let start = Instant::now();
    let mut ansi_out = Vec::with_capacity(64 * 1024);
    let mut raw_pointer_buf = EventBatchBuf::new();
    let mut clipboard = Osc52TextExchange::new(Arc::clone(&osc52_clipboard));
    let mut pending_batch: Vec<TerminalInput> = Vec::new();
    let mut read_buf = [0u8; 4096];
    let mut dirty = true;
    let mut last_tick_us = 0u64;
    let mut esc_since: Option<Instant> = None;
    let mut saved_focus: Option<NodeId> = None;
    let mut pending_reload_acks = PendingReloadAckTracker::<u8>::default();

    loop {
        if tty::exit_requested() {
            break;
        }

        if tty::take_resize_flag() {
            let next_sz = term_io
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .window_size();
            if let Ok(sz) = next_sz {
                host.resize_and_recommit(sz.cols, sz.rows)?;
                dirty = true;
            }
        }

        if session.services().take_pending_app_wake() {
            dirty = true;
        }

        // Drain incoming hot-reload messages; queue ReloadAck until after the new frame flushes.
        if let Some(ws) = session.hot_reload() {
            for msg in ws.try_drain() {
                let ack_gen = match &msg {
                    HotPatchMsg::TemplatePatch { generation, .. }
                    | HotPatchMsg::DylibReload { generation, .. } => Some(*generation),
                    _ => None,
                };
                let t0 = Instant::now();
                match host.apply_hot_patch(&msg) {
                    Ok(applied) => {
                        if applied {
                            dirty = true;
                        }
                        if let Some(generation) = ack_gen {
                            let visible = if applied { vec![0u8] } else { Vec::new() };
                            pending_reload_acks.queue_or_emit(
                                generation,
                                applied,
                                t0,
                                visible,
                                |g, a, ms| {
                                    let _ = ws.send_ack(&HotPatchMsg::ReloadAck {
                                        generation: g,
                                        ok: true,
                                        applied: a,
                                        applied_ms: ms,
                                        detail: String::new(),
                                    });
                                },
                            );
                        }
                    }
                    Err(err) => {
                        if let Some(generation) = ack_gen {
                            let _ = ws.send_ack(&HotPatchMsg::ReloadAck {
                                generation,
                                ok: false,
                                applied: false,
                                applied_ms: t0.elapsed().as_millis() as u64,
                                detail: err,
                            });
                        }
                    }
                }
            }
        }

        // Process any buffered/decoded terminal input events (holding no lock on `term_io` so
        // synchronous OSC 52 clipboard queries can read replies safely).
        let mut quit = false;
        {
            let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
            io.drain_pending_into(&mut pending_batch);
        }
        if !pending_batch.is_empty() {
            let now_us = start.elapsed().as_micros() as u64;
            for ev in pending_batch.drain(..) {
                let (ev_dirty, ev_quit) = handle_terminal_input(
                    &mut host,
                    ev,
                    now_us,
                    &mut session.events_buf,
                    &mut session.close_buf,
                    &mut raw_pointer_buf,
                    &mut clipboard,
                    &tui_sys_env,
                    &mut saved_focus,
                );
                dirty |= ev_dirty;
                quit |= ev_quit;
            }
        }
        if quit {
            break;
        }

        let now_us = start.elapsed().as_micros() as u64;
        let was_animating = host.backend().needs_next_frame();
        if (dirty || was_animating) && session.clock().is_frame_due(now_us) {
            let frame_id = session.clock_mut().next_frame(now_us);
            let dt_s = if was_animating {
                ((now_us.saturating_sub(last_tick_us)) as f32 / 1_000_000.0).clamp(0.0, 0.1)
            } else {
                0.0
            };
            last_tick_us = now_us;
            if dirty {
                host.commit_frame(frame_id)?;
            }
            if host.backend().needs_next_frame() && dt_s > 0.0 {
                let (store, backend) = host.store_and_backend();
                let _ = backend.advance_animations(store, dt_s);
            }
            host.ensure_painted();
            let hw_cursor = host.backend().hardware_cursor();
            ansi_out.clear();
            host.backend_mut().flush(hw_cursor, &mut ansi_out);
            if !ansi_out.is_empty() {
                let t_write = Instant::now();
                let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
                io.write_all(&ansi_out)
                    .map_err(|e| format!("tty write error: {e}"))?;
                drop(io);
                host.backend_mut()
                    .presenter_mut()
                    .report_write_duration(ansi_out.len(), t_write.elapsed());
            }
            dirty = false;
            if let Some(ws) = session.hot_reload() {
                pending_reload_acks.complete_window(0u8, |g, a, ms| {
                    let _ = ws.send_ack(&HotPatchMsg::ReloadAck {
                        generation: g,
                        ok: true,
                        applied: a,
                        applied_ms: ms,
                        detail: String::new(),
                    });
                });
            }
        }

        // Compute poll sleep timeout (short when ESC ambiguity timer or dirty/animating pacer is active).
        let active_render = dirty || host.backend().needs_next_frame();
        let poll_ms = if esc_since.is_some() {
            10
        } else {
            session.clock().next_poll_ms(now_us, active_render, 50)
        };

        let read_res = {
            let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
            if !io.pending.is_empty() {
                // Events were buffered during an OSC 52 read poll; process immediately.
                continue;
            }
            match io.tty.read_input(&mut read_buf, poll_ms) {
                Ok(TtyRead::Bytes(n)) => {
                    io.decoder.feed(&read_buf[..n]);
                    let mut tmp = Vec::new();
                    io.decoder.drain_into(&mut tmp);
                    io.pending.append(&mut tmp);
                    esc_since = io.decoder.has_pending_esc().then(Instant::now);
                    Ok(false)
                }
                Ok(TtyRead::Timeout) => {
                    if let Some(since) = esc_since
                        && since.elapsed() >= ESC_TIMEOUT
                    {
                        io.decoder.flush_pending_esc();
                        let mut tmp = Vec::new();
                        io.decoder.drain_into(&mut tmp);
                        io.pending.append(&mut tmp);
                        esc_since = None;
                    }
                    Ok(false)
                }
                Ok(TtyRead::Eof) => Ok(true),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(false),
                Err(e) => Err(format!("tty read error: {e}")),
            }
        };
        if read_res? {
            break;
        }
    }

    if let Some(ws) = session.hot_reload() {
        pending_reload_acks.flush_all(|g, a, ms| {
            let _ = ws.send_ack(&HotPatchMsg::ReloadAck {
                generation: g,
                ok: true,
                applied: a,
                applied_ms: ms,
                detail: String::new(),
            });
        });
    }

    Ok(())
}

fn configure_backend_from_caps(
    backend: &mut TuiBackend,
    caps: &TerminalCaps,
    size: tty::TerminalSize,
) {
    let metrics = caps.cell_metrics(size.cols, size.rows, size.pixel_width, size.pixel_height);
    if metrics != CellMetrics::default() {
        backend.set_cell_metrics(metrics);
    }
    backend.set_color_depth(caps.color_depth);
    backend.set_sync_output(caps.sync_output);
    backend.set_mode_2027(caps.mode_2027);
    if let Some(bg) = caps.bg_color {
        backend.set_default_bg(bg);
    }
    let mut raster_caps = RasterCaps::from_terminal_caps(caps);
    if raster_caps.cell_pixels.is_none()
        && size.pixel_width > 0
        && size.pixel_height > 0
        && size.cols > 0
        && size.rows > 0
    {
        raster_caps.cell_pixels = Some((
            (size.pixel_width / size.cols).max(4),
            (size.pixel_height / size.rows).max(8),
        ));
    }
    backend.configure_raster(&raster_caps);
}
