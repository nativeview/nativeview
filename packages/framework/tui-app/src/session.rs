//! The event loop of a terminal: draws the app, routes input, answers signals and hot reload.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{ColorRgba, ColorScheme, EventBatchBuf, FrameId, NodeId, SurfaceId};
use nativeview_app_scene::AppSceneBackend;
use nativeview_backend_tui::terminal::input::{TerminalInput, VtInputDecoder};
use nativeview_backend_tui::terminal::probe::{
    TerminalCaps, color_scheme_from_bg, run_startup_probe,
};
use nativeview_backend_tui::terminal::tty::{self, TtyDriver, TtyRead};
use nativeview_backend_tui::{LinearReader, ScreenReaderMode};
use nativeview_clipboard::Osc52Clipboard;
use nativeview_engine::{HotPatchMsg, TickDemand};
use nv_runtime::{PendingReloadAckTracker, RetainedSession};

use crate::clipboard::{
    Osc52TextExchange, TerminalIo, TtyOsc52Transport, register_global_clipboard,
};
use crate::dispatch::handle_terminal_input;
use crate::host::{AppHost, TuiSystemEnv, register_global_system_env};
use crate::scene::{TuiAppScene, register_global_app_scene};
use crate::{TuiAppOptions, TuiAppSource, TuiSystems};

const ESC_TIMEOUT: Duration = Duration::from_millis(35);
const PROBE_TIMEOUT: Duration = Duration::from_millis(150);
const OSC11_QUERY_SEQ: &[u8] = b"\x1b]11;?\x1b\\";
const CELL_PIXEL_REPROBE_SEQ: &[u8] = b"\x1b[16t\x1b[14t";

/// Draws one frame of `source` without a terminal, at `cols` by `rows` cells.
pub(crate) fn snapshot(
    source: TuiAppSource,
    options: &TuiAppOptions,
    systems: TuiSystems,
    cols: u16,
    rows: u16,
) -> Result<TuiSnapshot, String> {
    let scheme = options.color_scheme.unwrap_or(ColorScheme::Dark);
    let sys_env = Arc::new(TuiSystemEnv::new(scheme));
    let _sys_env_ops_guard = register_global_system_env(&sys_env);
    let session = RetainedSession::new(30_000);
    let mut host = AppHost::open(
        source,
        systems,
        cols,
        rows,
        scheme,
        Some(session.services()),
        &options.props,
    )?;
    host.backend_mut().set_screen_mode(options.screen_mode);
    let _ = host.drain_async_and_direct();
    host.commit_frame(FrameId(1))?;
    if options.screen_reader == ScreenReaderMode::Linear {
        let mut bytes = Vec::new();
        render_lines(&mut host, &mut LinearReader::default(), &mut bytes);
        return Ok(TuiSnapshot {
            text: String::from_utf8(bytes).map_err(|e| e.to_string())?,
            svg: String::new(),
        });
    }
    host.ensure_painted();
    Ok(TuiSnapshot {
        text: host.backend().snapshot_text(),
        svg: host.backend().snapshot_svg(),
    })
}

fn render_lines(host: &mut AppHost, reader: &mut LinearReader, out: &mut Vec<u8>) {
    let (store, backend) = host.store_and_backend();
    reader.render(
        store,
        backend.scene().style_cascade(),
        backend.focused_node(),
        out,
    );
}

/// One frame of an app as a terminal shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiSnapshot {
    /// The characters, one line per row.
    pub text: String,
    /// The same frame with its colors, empty for an explicit linear transcript.
    pub svg: String,
}

struct ContentWakeGuard(TuiSystems);

impl Drop for ContentWakeGuard {
    fn drop(&mut self) {
        (self.0.set_wake)(None);
    }
}

#[cfg(unix)]
fn handle_suspend_resume(
    term_io: &Arc<Mutex<TerminalIo>>,
    caps: &TerminalCaps,
    host: &mut AppHost,
    tui_app_scene: &TuiAppScene,
    esc_since: &mut Option<Instant>,
    dirty: &mut bool,
) -> Result<bool, String> {
    let alt_screen = host.backend().screen_mode().is_alt_screen();
    let mut finish_buf = Vec::new();
    if !alt_screen {
        host.backend_mut().finish_inline(&mut finish_buf);
    }
    let resume_sz = {
        let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
        let TerminalIo { tty, decoder, .. } = &mut *io;
        if !finish_buf.is_empty() {
            let _ = tty.write_all(&finish_buf);
        }
        if let Err(e) = tty.park(alt_screen, decoder) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Ok(false);
            }
            return Err(format!("tty park error: {e}"));
        }
        decoder.discard_pending_esc();
        *esc_since = None;
        tty::suspend_process_via_sigtstp();
        if let Err(e) = tty.unpark(alt_screen, caps) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Ok(false);
            }
            return Err(format!("tty unpark error: {e}"));
        }
        let _ = tty::take_resize_flag();
        let sz = tty.window_size().ok();
        if !tty.is_linear() && tty.write_all(CELL_PIXEL_REPROBE_SEQ).is_ok() {
            tty.note_queries(2);
        }
        sz
    };
    if let Some(sz) = resume_sz {
        host.resize_and_recommit(sz)?;
        tui_app_scene.update_viewport(host.backend().viewport());
    }
    host.backend_mut().invalidate_for_resume();
    *dirty = true;
    Ok(true)
}

/// Runs `source` in the terminal of this process until it quits, and restores the terminal.
pub(crate) fn run(
    source: TuiAppSource,
    options: TuiAppOptions,
    systems: TuiSystems,
) -> Result<(), String> {
    let TuiAppOptions {
        title,
        color_scheme: theme,
        screen_mode,
        screen_reader,
        ws_url,
        props,
    } = options;
    let linear = screen_reader.enabled();
    let mut reader = linear.then(LinearReader::default);
    let mut tty = if linear {
        TtyDriver::enter_linear()
    } else {
        TtyDriver::enter_with_mode(screen_mode.is_alt_screen())
    }
    .map_err(|e| format!("failed to enter raw TTY mode: {e}"))?;
    let mut decoder = VtInputDecoder::new();
    let mut pending_inputs: Vec<TerminalInput> = Vec::new();
    let caps = if linear {
        TerminalCaps::default()
    } else {
        run_startup_probe(&mut tty, &mut decoder, &mut pending_inputs, PROBE_TIMEOUT)
            .unwrap_or_default()
    };

    let size = tty.window_size().unwrap_or(tty::TerminalSize {
        cols: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
    });
    let wake = tty.wake_handle();
    let io_waiters = Arc::new(AtomicUsize::new(0));
    let term_io = Arc::new(Mutex::new(TerminalIo::new(tty, decoder, pending_inputs)));
    let osc52_clipboard = Arc::new(Osc52Clipboard::new(TtyOsc52Transport::new(
        Arc::clone(&term_io),
        wake.clone(),
        Arc::clone(&io_waiters),
    )));
    let _clip_ops_guard = register_global_clipboard(&osc52_clipboard);

    let initial_scheme = theme
        .or_else(|| caps.detected_color_scheme())
        .unwrap_or(ColorScheme::Dark);
    let mut mode_2031_active = caps.color_scheme.is_some();
    let tui_sys_env = Arc::new(TuiSystemEnv::new(initial_scheme));
    let _sys_env_ops_guard = register_global_system_env(&tui_sys_env);

    let mut session = RetainedSession::new(30_000); // 30 Hz terminal frame pacing
    let wake_fn: Arc<dyn Fn() + Send + Sync> = {
        let w = wake.clone();
        Arc::new(move || w.wake())
    };
    session.services().attach_wake_sink(Arc::clone(&wake_fn));
    let app_wake: Arc<dyn Fn() + Send + Sync> = {
        let services = Arc::clone(session.services());
        Arc::new(move || services.request_frame_wake())
    };
    (systems.set_wake)(Some(Arc::clone(&app_wake)));
    let _content_wake_guard = ContentWakeGuard(systems);
    let initial_vp =
        nativeview_backend_tui::CellMetrics::default().viewport_for_cells(size.cols, size.rows);
    let tui_app_scene = Arc::new(TuiAppScene::new(initial_vp, wake_fn));
    let _app_scene_ops_guard = register_global_app_scene(&tui_app_scene);
    if let Some(title) = &title {
        let _ = tui_app_scene.set_surface_title(SurfaceId::ROOT.raw(), title);
    }
    let mut host = AppHost::open(
        source,
        systems,
        size.cols,
        size.rows,
        initial_scheme,
        Some(session.services()),
        &props,
    )?;
    host.backend_mut().configure_from_caps(&caps, size);
    host.backend_mut().set_screen_mode(if linear {
        nativeview_backend_tui::ScreenMode::Inline { max_rows: None }
    } else {
        screen_mode
    });
    tui_app_scene.update_viewport(host.backend().viewport());
    if let Some(pinned) = theme
        && color_scheme_from_bg(host.backend().grid().default_bg()) != pinned
    {
        host.backend_mut().set_default_bg(if pinned.is_dark() {
            ColorRgba::BLACK
        } else {
            ColorRgba::WHITE
        });
    }
    let _ = host.drain_direct_host_events();

    if let Some(url) = ws_url {
        let on_ws_wake = Arc::clone(&app_wake);
        session.connect_hot_reload(url, "tui", move || on_ws_wake());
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
        if tty::exit_requested() || tui_app_scene.quit_requested() {
            break;
        }

        #[cfg(unix)]
        if tty::take_suspend_flag() {
            if !handle_suspend_resume(
                &term_io,
                &caps,
                &mut host,
                &tui_app_scene,
                &mut esc_since,
                &mut dirty,
            )? {
                break;
            }
            continue;
        }

        if tty::take_resize_flag() {
            let next_sz = term_io
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .window_size();
            if let Ok(sz) = next_sz {
                host.resize_and_recommit(sz)?;
                tui_app_scene.update_viewport(host.backend().viewport());
                dirty = true;
                let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
                if !linear && io.write_all(CELL_PIXEL_REPROBE_SEQ).is_ok() {
                    io.tty.note_queries(2);
                }
            }
        }

        if session.services().take_pending_app_wake() {
            dirty = true;
        }
        if host.drain_async_and_direct() {
            dirty = true;
        }

        tui_app_scene.drain_chrome(&mut host);

        // Drain incoming hot-reload messages; queue ReloadAck until after the new frame flushes.
        if let Some(ws) = session.hot_reload() {
            for msg in ws.try_drain() {
                let ack_gen = msg.generation_to_acknowledge();
                let t0 = Instant::now();
                match host.apply_hot_patch(&msg, &tui_sys_env) {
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
        let mut suspend = false;
        let mut requery_osc11 = false;
        {
            let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
            io.drain_pending_into(&mut pending_batch);
        }
        if !pending_batch.is_empty() {
            let now_us = start.elapsed().as_micros() as u64;
            for ev in pending_batch.drain(..) {
                let out = handle_terminal_input(
                    &mut host,
                    ev,
                    now_us,
                    &mut session.events_buf,
                    &mut session.close_buf,
                    &mut raw_pointer_buf,
                    &mut clipboard,
                    &tui_sys_env,
                    theme,
                    &mut mode_2031_active,
                    &mut saved_focus,
                );
                dirty |= out.dirty;
                quit |= out.quit;
                suspend |= out.suspend;
                requery_osc11 |= out.requery_osc11;
            }
            tui_app_scene.update_viewport(host.backend().viewport());
        }
        if quit || tui_app_scene.quit_requested() {
            break;
        }
        #[cfg(unix)]
        if suspend {
            if !handle_suspend_resume(
                &term_io,
                &caps,
                &mut host,
                &tui_app_scene,
                &mut esc_since,
                &mut dirty,
            )? {
                break;
            }
            continue;
        }
        #[cfg(not(unix))]
        let _ = suspend;
        tui_app_scene.drain_chrome(&mut host);
        if !linear && requery_osc11 {
            let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
            if io.write_all(OSC11_QUERY_SEQ).is_ok() {
                io.tty.note_query();
            }
        }

        let now_us = start.elapsed().as_micros() as u64;
        let now_ms = now_us / 1_000;
        let was_animating = host.backend().needs_next_frame();
        let pending_chrome = !linear && host.backend().has_pending_chrome();
        let tick_due = matches!(host.tick_demand(now_ms), TickDemand::NextFrame);
        if (dirty || was_animating || pending_chrome || tick_due)
            && session.clock().is_frame_due(now_us)
        {
            let frame_id = session.clock_mut().next_frame(now_us);
            let dt_s = if was_animating {
                ((now_us.saturating_sub(last_tick_us)) as f32 / 1_000_000.0).clamp(0.0, 0.1)
            } else {
                0.0
            };
            last_tick_us = now_us;
            if tick_due && host.run_due_tick(now_ms) {
                dirty = true;
            }
            if dirty {
                let _ = session.services().take_pending_app_wake();
                let _ = host.drain_async_and_direct();
                host.commit_frame(frame_id)?;
                if host.flush_edit_geometry_events(
                    nativeview_abi::TimestampUs(now_us),
                    &mut session.events_buf,
                    &mut session.close_buf,
                ) {
                    host.commit_frame(session.clock_mut().next_frame(now_us))?;
                }
                tui_app_scene.update_viewport(host.backend().viewport());
                tui_app_scene.drain_chrome(&mut host);
            }
            if host.backend().needs_next_frame() && dt_s > 0.0 {
                let (store, backend) = host.store_and_backend();
                let _ = backend.advance_animations(store, dt_s);
            }
            ansi_out.clear();
            if let Some(reader) = reader.as_mut() {
                render_lines(&mut host, reader, &mut ansi_out);
            } else if dirty || was_animating {
                host.ensure_painted();
                let hw_cursor = host.backend().hardware_cursor();
                host.backend_mut().flush(hw_cursor, &mut ansi_out);
            } else {
                host.backend_mut().flush_pending_chrome(&mut ansi_out);
            }
            if !ansi_out.is_empty() {
                let t_write = Instant::now();
                let write_res = {
                    let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
                    io.write_all(&ansi_out)
                };
                if let Err(e) = write_res {
                    host.backend_mut().presenter_mut().unlink_unwritten_shm();
                    if e.kind() == io::ErrorKind::BrokenPipe {
                        break;
                    }
                    return Err(format!("tty write error: {e}"));
                }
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

        // Sync `esc_since` from decoder state (handles bare 0x1B buffered during OSC 52 queries)
        // and immediately loop when buffered input events are already waiting.
        let mut has_buffered = false;
        {
            let io = term_io.lock().unwrap_or_else(|e| e.into_inner());
            if !io.pending.is_empty() {
                has_buffered = true;
            }
            if io.decoder.has_pending_esc() {
                esc_since.get_or_insert_with(Instant::now);
            } else {
                esc_since = None;
            }
        }
        if has_buffered {
            continue;
        }

        // Re-check signals, async app/WS/image wakes, and waiting OSC 52 callers before parking
        // indefinitely so a wake drained inside `query_sequence` or a concurrent mutex waiter can
        // never be missed or deadlock in `poll(-1)`.
        if tty::exit_requested()
            || tty::resize_pending()
            || tty::suspend_pending()
            || tui_app_scene.quit_requested()
            || session.has_pending_hot_reload()
        {
            continue;
        }
        if session.services().take_pending_app_wake() {
            dirty = true;
            continue;
        }
        if io_waiters.load(Ordering::SeqCst) > 0 {
            std::thread::yield_now();
            continue;
        }
        tui_app_scene.drain_chrome(&mut host);

        // Compute poll sleep timeout: short while ESC ambiguity timer or dirty/animating pacer is
        // active; `-1` (infinite wait) when completely idle for zero-wakeup parking.
        let tick_demand = host.tick_demand(start.elapsed().as_millis() as u64);
        let active_render = dirty
            || host.backend().needs_next_frame()
            || (!linear && host.backend().has_pending_chrome())
            || matches!(tick_demand, TickDemand::NextFrame);
        let poll_ms = if esc_since.is_some() {
            10
        } else if !active_render {
            match tick_demand {
                TickDemand::AfterMs(ms) => ms.clamp(1, i32::MAX as u32) as i32,
                _ => -1,
            }
        } else {
            session.clock().next_poll_ms(now_us, active_render, 50)
        };

        let read_res = {
            let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
            if !io.pending.is_empty()
                || tty::exit_requested()
                || tty::resize_pending()
                || tty::suspend_pending()
                || tui_app_scene.quit_requested()
                || tui_app_scene.has_pending_chrome()
                || session.has_pending_hot_reload()
            {
                continue;
            }
            if session.services().take_pending_app_wake() {
                dirty = true;
                continue;
            }
            if io_waiters.load(Ordering::SeqCst) > 0 {
                drop(io);
                std::thread::yield_now();
                continue;
            }
            let TerminalIo {
                tty,
                decoder,
                pending,
            } = &mut *io;
            match tty.read_input(&mut read_buf, poll_ms) {
                Ok(TtyRead::Bytes(n)) => {
                    decoder.feed(&read_buf[..n]);
                    decoder.drain_into(pending);
                    esc_since = decoder.has_pending_esc().then(Instant::now);
                    Ok(false)
                }
                Ok(TtyRead::Timeout) => {
                    if let Some(since) = esc_since
                        && since.elapsed() >= ESC_TIMEOUT
                    {
                        decoder.flush_pending_esc();
                        decoder.drain_into(pending);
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

    // On clean exit, move past any rendered inline rows (no-op in AltScreen), flush exit chrome
    // (clearing active title, OSC 9;4 indicator, and transient Working/Blocked/Idle OSC 7501
    // status while preserving Done/Error and OSC 7577 resume), disable input reporting so pointer
    // motion cannot flood the drain, and drain in-flight queries.
    ansi_out.clear();
    if !linear {
        host.backend_mut().finish_inline(&mut ansi_out);
        host.backend_mut().flush_exit_chrome(&mut ansi_out);
        let mut io = term_io.lock().unwrap_or_else(|e| e.into_inner());
        let TerminalIo { tty, decoder, .. } = &mut *io;
        if !ansi_out.is_empty() {
            let _ = tty.write_all(&ansi_out);
        }
        if tty.has_in_flight_queries() || decoder.is_mid_sequence() {
            let _ = tty.write_all(tty::DISABLE_INPUT_REPORTING);
            tty.drain_queries(decoder, tty::DEFAULT_QUERY_DRAIN_WAIT);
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
