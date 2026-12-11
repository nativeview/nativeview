//! TUI host session driving either an in-process [`ReactiveSurface`] or a hot-reloaded
//! `HotAppInstance` (`--dylib` + `--ws` with `client_kind: "tui"`) over [`TuiBackend`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::{
    DispatchResult, EventBatchBuf, FocusMove, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
    NodeId, RawPointerInput, SurfaceId, TimestampUs, CLOSE_KEY_ESCAPE,
};
use nativeview_backend_tui::{CellMetrics, ColorDepth, TuiBackend};
use nativeview_engine::ext::vsync::{TimerVsyncPacer, VsyncPacer};
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{HotPatchMsg, StoreWireReplica};
use nativeview_store::{NodeStore, RealizationOrder};
use nativeview_tables::FocusModality;
use nativeview_view::ReactiveSurface;
use nativeview_wire::BinaryWsClient;

use crate::cli::LaunchTarget;
use crate::demo::build_demo_surface;
use crate::input::{KeyMods, KeyPhase, MouseKind, TerminalInput, VtInputDecoder};
use crate::probe::{run_startup_probe, TerminalCaps};
use crate::tty::{self, TtyDriver};

const ESC_TIMEOUT: Duration = Duration::from_millis(35);
const PROBE_TIMEOUT: Duration = Duration::from_millis(150);

/// Backing NV app hosted by the TUI shell.
enum AppHost {
    InProcess {
        surface: Box<ReactiveSurface>,
        backend: Box<TuiBackend>,
    },
    HotDylib {
        dylib_path: PathBuf,
        instance: Box<HotAppInstance>,
        replica: Box<StoreWireReplica<TuiBackend>>,
    },
}

impl AppHost {
    fn open(target: &LaunchTarget, cols: u16, rows: u16) -> Result<Self, String> {
        let backend = TuiBackend::new(cols, rows);
        match target {
            LaunchTarget::Demo => Ok(Self::InProcess {
                surface: Box::new(build_demo_surface(SurfaceId::ROOT)),
                backend: Box::new(backend),
            }),
            LaunchTarget::Dylib(path) => {
                let instance = Box::new(
                    HotAppInstance::load(path, SurfaceId::ROOT, 1, None)
                        .map_err(|e| format!("failed to load dylib '{}': {e}", path.display()))?,
                );
                let replica = Box::new(StoreWireReplica::new(backend, RealizationOrder::default()));
                Ok(Self::HotDylib {
                    dylib_path: path.clone(),
                    instance,
                    replica,
                })
            }
        }
    }

    fn backend(&self) -> &TuiBackend {
        match self {
            Self::InProcess { backend, .. } => backend,
            Self::HotDylib { replica, .. } => replica.backend(),
        }
    }

    fn backend_mut(&mut self) -> &mut TuiBackend {
        match self {
            Self::InProcess { backend, .. } => backend,
            Self::HotDylib { replica, .. } => replica.backend_mut(),
        }
    }

    fn store_and_backend(&mut self) -> (&NodeStore, &mut TuiBackend) {
        match self {
            Self::InProcess { surface, backend } => (surface.store(), backend),
            Self::HotDylib { replica, .. } => replica.store_and_backend_mut(),
        }
    }

    fn commit_frame(&mut self, frame_id: FrameId) -> Result<(), String> {
        match self {
            Self::InProcess { surface, backend } => {
                surface
                    .commit_to(frame_id, &mut **backend)
                    .map(|_| ())
                    .map_err(|e| format!("commit failed: {e:?}"))
            }
            Self::HotDylib { instance, replica, .. } => {
                let bytes = instance.render(frame_id);
                replica
                    .submit_nv02_frame(bytes)
                    .map(|_| ())
                    .map_err(|e| format!("wire frame submit failed: {e:?}"))
            }
        }
    }

    fn dispatch_events_with_close(&mut self, batch: &mut EventBatchBuf, close_buf: &mut EventBatchBuf) -> (bool, KeyOutcome) {
        match self {
            Self::InProcess { surface, backend } => {
                let mut outcome = KeyOutcome::Unconsumed;
                let dirty = backend.scene().dispatch_routing_close_request(
                    batch.as_validated(),
                    close_buf,
                    |part| {
                        let d = surface.dispatch_events(part);
                        let close = surface.take_close_request();
                        outcome = surface.take_key_outcome();
                        let mut bits = DispatchResult::empty();
                        if d {
                            bits |= DispatchResult::DIRTY;
                        }
                        if close {
                            bits |= DispatchResult::CLOSE_REQUEST;
                        }
                        bits
                    },
                );
                (dirty, outcome)
            }
            Self::HotDylib { instance, replica, .. } => {
                let mut outcome = KeyOutcome::Unconsumed;
                let dirty = replica.backend().scene().dispatch_routing_close_request(
                    batch.as_validated(),
                    close_buf,
                    |part| {
                        let d = instance.dispatch_events(part);
                        let close = instance.take_close_request();
                        outcome = instance.take_key_outcome();
                        let mut bits = DispatchResult::empty();
                        if d {
                            bits |= DispatchResult::DIRTY;
                        }
                        if close {
                            bits |= DispatchResult::CLOSE_REQUEST;
                        }
                        bits
                    },
                );
                (dirty, outcome)
            }
        }
    }

    fn apply_hot_patch(&mut self, msg: &HotPatchMsg) -> Result<bool, String> {
        let Self::HotDylib {
            dylib_path,
            instance,
            replica,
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
                    PathBuf::from(raw)
                };
                let prior = instance.snapshot_state().to_vec();
                let next_gen = (*generation).max(instance.generation().saturating_add(1));
                let next = HotAppInstance::load(&path, SurfaceId::ROOT, next_gen, Some(&prior))
                    .map_err(|e| format!("hot reload failed: {e}"))?;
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
    let mut host = AppHost::open(target, cols, rows)?;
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

/// Spawns a hot-reload WebSocket client announcing `client_kind: "tui"`.
fn spawn_tui_hot_reload(ws_url: String) -> BinaryWsClient<HotPatchMsg> {
    let on_connect = Arc::new(|| {
        HotPatchMsg::ClientHello {
            client_kind: "tui".into(),
            bundle_hash: String::new(),
            reloaded_generation: 0,
        }
        .to_bytes()
        .into_iter()
        .collect()
    });
    BinaryWsClient::spawn_decoded(
        ws_url,
        |raw| HotPatchMsg::from_bytes(raw).ok(),
        || {},
        Some(on_connect),
    )
}

/// Runs the live interactive terminal event loop over a real TTY with RAII restoration.
pub fn run_interactive(target: &LaunchTarget, ws_url: Option<String>) -> Result<(), String> {
    let mut tty = TtyDriver::enter().map_err(|e| format!("failed to enter raw TTY mode: {e}"))?;
    let mut decoder = VtInputDecoder::new();
    let mut pending_inputs: Vec<TerminalInput> = Vec::new();
    let caps = run_startup_probe(&mut tty, &mut decoder, &mut pending_inputs, PROBE_TIMEOUT)
        .unwrap_or_else(|_| TerminalCaps::default());

    let size = tty
        .window_size()
        .unwrap_or(tty::TerminalSize {
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
        });
    let mut host = AppHost::open(target, size.cols, size.rows)?;
    configure_backend_from_caps(host.backend_mut(), &caps, size);

    let hot_ws = ws_url.map(spawn_tui_hot_reload);

    let start = Instant::now();
    let mut pacer = TimerVsyncPacer::new(30_000); // 30 Hz terminal frame pacing
    pacer.set_active(true);

    let mut frame_id = FrameId(1);
    host.commit_frame(frame_id)?;

    let mut ansi_out = Vec::with_capacity(64 * 1024);
    let mut events_buf = EventBatchBuf::new();
    let mut close_buf = EventBatchBuf::new();
    let mut read_buf = [0u8; 4096];
    let mut last_frame_us: Option<u64> = None;
    let mut dirty = true;
    let mut esc_since: Option<Instant> = None;

    loop {
        if tty::exit_requested() {
            break;
        }

        if tty::take_resize_flag()
            && let Ok(sz) = tty.window_size()
        {
            host.backend_mut().resize(sz.cols, sz.rows);
            dirty = true;
        }

        // Drain incoming hot-reload messages if connected.
        if let Some(ws) = &hot_ws {
            for msg in ws.try_drain() {
                if let Ok(changed) = host.apply_hot_patch(&msg)
                    && changed
                {
                    dirty = true;
                }
            }
        }

        // Process any buffered/decoded terminal input events.
        let mut quit = false;
        if !pending_inputs.is_empty() {
            let now_us = start.elapsed().as_micros() as u64;
            for ev in pending_inputs.drain(..) {
                let (ev_dirty, ev_quit) =
                    handle_terminal_input(&mut host, ev, now_us, &mut events_buf, &mut close_buf);
                dirty |= ev_dirty;
                quit |= ev_quit;
            }
        }
        if quit {
            break;
        }

        let now_us = start.elapsed().as_micros() as u64;
        if dirty {
            let due = pacer
                .next_deadline_us(last_frame_us, now_us)
                .is_none_or(|deadline| now_us >= deadline);
            if due {
                frame_id = frame_id.next();
                host.commit_frame(frame_id)?;
                let hw_cursor = host.backend().hardware_cursor();
                ansi_out.clear();
                host.backend_mut().flush(hw_cursor, &mut ansi_out);
                if !ansi_out.is_empty() {
                    tty.write_all(&ansi_out)
                        .map_err(|e| format!("tty write error: {e}"))?;
                }
                last_frame_us = Some(now_us);
                dirty = false;
            }
        }

        // Compute poll sleep timeout (short when ESC ambiguity timer or dirty pacer deadline is active).
        let poll_ms = if esc_since.is_some() {
            10
        } else if dirty {
            pacer
                .next_deadline_us(last_frame_us, now_us)
                .map_or(16, |d| ((d.saturating_sub(now_us)) / 1000).clamp(1, 33) as i32)
        } else {
            50
        };

        match tty.read_input(&mut read_buf, poll_ms) {
            Ok(0) => {
                if let Some(since) = esc_since
                    && since.elapsed() >= ESC_TIMEOUT
                {
                    decoder.flush_pending_esc();
                    decoder.drain_into(&mut pending_inputs);
                    esc_since = None;
                }
            }
            Ok(n) => {
                decoder.feed(&read_buf[..n]);
                decoder.drain_into(&mut pending_inputs);
                esc_since = decoder.has_pending_esc().then(Instant::now);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("tty read error: {e}")),
        }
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
    if caps.color_depth == ColorDepth::NoColor {
        backend.set_color_depth(ColorDepth::NoColor);
    }
}

/// Routes one [`TerminalInput`] into `host`, returning `(dirty, should_quit)`.
fn handle_terminal_input(
    host: &mut AppHost,
    ev: TerminalInput,
    now_us: u64,
    batch: &mut EventBatchBuf,
    close_buf: &mut EventBatchBuf,
) -> (bool, bool) {
    let ts = TimestampUs(now_us);
    match ev {
        TerminalInput::Key {
            key,
            code,
            mods,
            phase,
        } => {
            if phase == KeyPhase::Release {
                let target = host.backend().focused_node().unwrap_or(NodeId::ROOT);
                batch.clear();
                batch.push_key_up(KeyEventInput {
                    surface: SurfaceId::ROOT,
                    node: target,
                    timestamp: ts,
                    key: &key,
                    code: &code,
                    flags: mods.to_event_flags(false),
                    key_code: 0,
                });
                let (dirty, _) = host.dispatch_events_with_close(batch, close_buf);
                return (dirty, false);
            }

            // Ctrl+C exits the shell cleanly (restoring terminal via RAII Drop).
            if mods.contains(KeyMods::CTRL) && key.eq_ignore_ascii_case("c") {
                return (false, true);
            }

            let target = host.backend().focused_node().unwrap_or(NodeId::ROOT);
            batch.clear();
            batch.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: target,
                timestamp: ts,
                key: &key,
                code: &code,
                flags: mods.to_event_flags(phase == KeyPhase::Repeat),
                key_code: 0,
            });
            let had_open_overlay = host.backend().scene().close_request_target().is_some();
            let (mut dirty, outcome) = host.dispatch_events_with_close(batch, close_buf);

            if outcome == KeyOutcome::DefaultPrevented {
                return (dirty, false);
            }

            // Default keyboard behaviors when app did not consume the key:
            if key == CLOSE_KEY_ESCAPE && !had_open_overlay {
                return (dirty, true);
            }
            if key == "Tab" {
                let dir = if mods.contains(KeyMods::SHIFT) {
                    FocusMove::Prev
                } else {
                    FocusMove::Next
                };
                let (store, backend) = host.store_and_backend();
                let _ = backend.traverse_focus(store, dir);
                return (true, false);
            }
            if key == "Enter" || key == " " {
                if let Some(focused) = host.backend().focused_node() {
                    let (cx, cy) = host
                        .backend()
                        .scene()
                        .layout_of(focused)
                        .map_or((0.0, 0.0), |r| (r.x + r.width * 0.5, r.y + r.height * 0.5));
                    batch.clear();
                    batch.push_press(SurfaceId::ROOT, focused, ts, cx, cy);
                    let (press_dirty, _) = host.dispatch_events_with_close(batch, close_buf);
                    dirty |= press_dirty;
                }
                return (dirty, false);
            }
            // Keyboard scrolling (PageUp/PageDown/ArrowUp/ArrowDown).
            let scroll_dy = match key.as_str() {
                "PageDown" => Some(f32::from(host.backend().rows().saturating_sub(4).max(1)) * host.backend().metrics().cell_height),
                "PageUp" => Some(-f32::from(host.backend().rows().saturating_sub(4).max(1)) * host.backend().metrics().cell_height),
                "ArrowDown" => Some(host.backend().metrics().cell_height),
                "ArrowUp" => Some(-host.backend().metrics().cell_height),
                _ => None,
            };
            if let Some(dy) = scroll_dy {
                let scrolled = scroll_active_container(host, 0.0, dy);
                return (dirty || scrolled, false);
            }
            (dirty, false)
        }
        TerminalInput::Mouse {
            col,
            row,
            button,
            kind,
            mods,
        } => {
            let (px, py) = host.backend().metrics().cell_center_points(col, row);
            match kind {
                MouseKind::ScrollUp | MouseKind::ScrollDown | MouseKind::ScrollLeft | MouseKind::ScrollRight => {
                    let step_y = host.backend().metrics().cell_height * 3.0;
                    let step_x = host.backend().metrics().cell_width * 4.0;
                    let (dx, dy) = match kind {
                        MouseKind::ScrollUp => (0.0, -step_y),
                        MouseKind::ScrollDown => (0.0, step_y),
                        MouseKind::ScrollLeft => (-step_x, 0.0),
                        MouseKind::ScrollRight => (step_x, 0.0),
                        _ => (0.0, 0.0),
                    };
                    let scrolled = scroll_at_cell(host, col, row, dx, dy);
                    (scrolled, false)
                }
                MouseKind::Down | MouseKind::Up | MouseKind::Move | MouseKind::Drag => {
                    let event_kind = match kind {
                        MouseKind::Down => InteractionEvent::PointerDown,
                        MouseKind::Up => InteractionEvent::PointerUp,
                        MouseKind::Move | MouseKind::Drag => InteractionEvent::PointerMove,
                        _ => return (false, false),
                    };
                    let mut raw_batch = EventBatchBuf::new();
                    raw_batch.push_pointer_raw(RawPointerInput {
                        surface: SurfaceId::ROOT,
                        timestamp: ts,
                        event: event_kind,
                        x: px,
                        y: py,
                        pointer_id: 1,
                        pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE,
                        buttons: if matches!(kind, MouseKind::Down | MouseKind::Drag) {
                            1u16 << button.min(4)
                        } else {
                            0
                        },
                        flags: mods.to_event_flags(false),
                    });
                    batch.clear();
                    let hit = {
                        let (store, backend) = host.store_and_backend();
                        let hit = backend.hit_test_cell(store, col, row);
                        if let Some(raw_ev) = raw_batch.as_validated().iter().next() {
                            let _ = backend.scene_mut().resolve_pointer(store, &raw_ev, batch);
                        }
                        if kind == MouseKind::Down {
                            backend.set_focus(store, hit, FocusModality::Pointer);
                        }
                        hit
                    };
                    let (mut dirty, _) = if !batch.is_empty() {
                        host.dispatch_events_with_close(batch, close_buf)
                    } else {
                        (false, KeyOutcome::Unconsumed)
                    };
                    if kind == MouseKind::Up
                        && let Some(target) = hit
                    {
                        batch.clear();
                        batch.push_press(SurfaceId::ROOT, target, ts, px, py);
                        let (p_dirty, _) = host.dispatch_events_with_close(batch, close_buf);
                        dirty |= p_dirty;
                    }
                    (dirty || kind == MouseKind::Down, false)
                }
            }
        }
        TerminalInput::Focus(_) | TerminalInput::Paste(_) | TerminalInput::Probe(_) => (false, false),
    }
}

fn find_scroll_ancestor(store: &NodeStore, backend: &TuiBackend, start: NodeId) -> Option<NodeId> {
    let mut cur = Some(start);
    while let Some(id) = cur {
        if backend.scene().scroll_container_state(store, id).is_some() {
            return Some(id);
        }
        cur = store.parent(id);
    }
    // Fallback: first scrollable node in the store (e.g. keyboard scroll before focus enters list).
    store
        .live_nodes()
        .find(|&id| backend.scene().scroll_container_state(store, id).is_some())
}

fn scroll_active_container(host: &mut AppHost, dx: f32, dy: f32) -> bool {
    let start = host.backend().focused_node().unwrap_or(NodeId::ROOT);
    let (store, backend) = host.store_and_backend();
    let Some(scroll_id) = find_scroll_ancestor(store, backend, start) else {
        return false;
    };
    backend.scroll_by(store, scroll_id, dx, dy)
}

fn scroll_at_cell(host: &mut AppHost, col: u16, row: u16, dx: f32, dy: f32) -> bool {
    let (store, backend) = host.store_and_backend();
    let start = backend.hit_test_cell(store, col, row).unwrap_or(NodeId::ROOT);
    let Some(scroll_id) = find_scroll_ancestor(store, backend, start) else {
        return false;
    };
    backend.scroll_by(store, scroll_id, dx, dy)
}
