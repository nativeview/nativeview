//! Terminal input event routing (keyboard, mouse, focus/blur, bracketed paste, and scrolling)
//! from [`TerminalInput`] into [`AppHost`].

use nativeview_abi::{
    ColorRgba, ColorScheme, EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, KeyOutcome,
    NodeId, RawPointerInput, SurfaceId, TimestampUs, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_tui::terminal::input::{
    KeyMods, KeyPhase, MouseKind, ProbeReply, TerminalInput,
};
use nativeview_backend_tui::terminal::probe::color_scheme_from_bg;
use nativeview_backend_tui::{EditKeyInput, EditKeyOutcome, TuiBackend};
use nativeview_clipboard::osc52::target_matches;
use nativeview_clipboard::Osc52Transport;
use nativeview_store::NodeStore;
use nativeview_tables::{FocusModality, InteractionState};
use nv_runtime::{classify_unconsumed_key, RetainedKeyDirective};

use crate::clipboard::Osc52TextExchange;
use crate::host::{AppHost, TuiSystemEnv};

/// Outcome of routing one [`TerminalInput`] into [`AppHost`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct InputOutcome {
    pub(crate) dirty: bool,
    pub(crate) quit: bool,
    pub(crate) suspend: bool,
    pub(crate) requery_osc11: bool,
}

impl InputOutcome {
    #[inline]
    const fn of(dirty: bool, quit: bool) -> Self {
        Self {
            dirty,
            quit,
            suspend: false,
            requery_osc11: false,
        }
    }

    #[inline]
    const fn suspend() -> Self {
        Self {
            dirty: false,
            quit: false,
            suspend: true,
            requery_osc11: false,
        }
    }
}

/// Routes one [`TerminalInput`] into `host`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_terminal_input<T: Osc52Transport>(
    host: &mut AppHost,
    ev: TerminalInput,
    now_us: u64,
    batch: &mut EventBatchBuf,
    close_buf: &mut EventBatchBuf,
    raw_batch: &mut EventBatchBuf,
    clipboard: &mut Osc52TextExchange<T>,
    sys_env: &TuiSystemEnv,
    pinned_theme: Option<ColorScheme>,
    mode_2031_active: &mut bool,
    saved_focus: &mut Option<NodeId>,
) -> InputOutcome {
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
                return InputOutcome::of(dirty, false);
            }

            let target = host.backend().focused_node().unwrap_or(NodeId::ROOT);
            let is_editable = {
                let (store, backend) = host.store_and_backend();
                backend
                    .focused_node()
                    .is_some_and(|id| backend.is_editable_node(store, id))
            };
            let is_ctrl_only = mods.contains(KeyMods::CTRL)
                && !mods.contains(KeyMods::SHIFT)
                && !mods.contains(KeyMods::ALT)
                && !mods.contains(KeyMods::SUPER);
            let is_ctrl_c = is_ctrl_only && key.eq_ignore_ascii_case("c");
            let is_ctrl_z = cfg!(unix) && is_ctrl_only && key.eq_ignore_ascii_case("z");
            // Ctrl+C exits the shell cleanly outside editable inputs (inside an editable input,
            // give Copy first chance when text is selected; exit cleanly if nothing is selected).
            if is_ctrl_c && !is_editable {
                return InputOutcome::of(false, true);
            }
            // In raw mode (`ISIG` cleared), Unix Ctrl+Z arrives as `0x1A` / `Key { "z", CTRL }`:
            // suspend cleanly outside editable inputs (inside an editable input, give Undo first
            // chance before falling back to suspend).
            if is_ctrl_z && !is_editable {
                return InputOutcome::suspend();
            }
            let base_flags = mods.to_event_flags(phase == KeyPhase::Repeat)
                | if is_editable {
                    EventFlags::IN_TEXT_INPUT
                } else {
                    EventFlags::EMPTY
                };
            batch.clear();
            batch.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: target,
                timestamp: ts,
                key: &key,
                code: &code,
                flags: base_flags,
                key_code: 0,
            });
            let had_open_overlay = host.backend().scene().close_request_target().is_some();
            let (mut dirty, outcome) = host.dispatch_events_with_close(batch, close_buf);

            if outcome == KeyOutcome::DefaultPrevented {
                return InputOutcome::of(dirty, false);
            }

            if is_editable {
                let printable = (!mods.contains(KeyMods::CTRL)
                    && !mods.contains(KeyMods::ALT)
                    && !mods.contains(KeyMods::SUPER)
                    && key.chars().count() == 1
                    && key.chars().next().is_some_and(|c| !c.is_control()))
                .then_some(key.as_str());
                batch.clear();
                let edit_out = {
                    let (store, backend) = host.store_and_backend();
                    backend.handle_focused_key(
                        store,
                        SurfaceId::ROOT,
                        ts,
                        EditKeyInput {
                            key: &key,
                            code: &code,
                            text: printable,
                            flags: base_flags,
                        },
                        clipboard,
                        batch,
                    )
                };
                match edit_out {
                    Some(EditKeyOutcome::Consumed { visual_changed })
                    | Some(EditKeyOutcome::EmitOrFallbackKeydown { visual_changed, .. }) => {
                        dirty |= visual_changed;
                        if !batch.is_empty() {
                            let (app_dirty, _) = host.dispatch_events_with_close(batch, close_buf);
                            dirty |= app_dirty;
                        }
                        return InputOutcome::of(dirty, false);
                    }
                    Some(EditKeyOutcome::Ignored) => {
                        return InputOutcome {
                            dirty,
                            quit: is_ctrl_c,
                            suspend: is_ctrl_z,
                            requery_osc11: false,
                        };
                    }
                    Some(EditKeyOutcome::ForwardKeydown) | None => {
                        if is_ctrl_c {
                            return InputOutcome::of(dirty, true);
                        }
                        if is_ctrl_z {
                            return InputOutcome {
                                dirty,
                                quit: false,
                                suspend: true,
                                requery_osc11: false,
                            };
                        }
                    }
                }
            }

            // Default keyboard behaviors when app did not consume the key:
            let page_lines = i32::from(host.backend().rows().saturating_sub(4).max(1));
            match classify_unconsumed_key(
                &key,
                mods.contains(KeyMods::SHIFT),
                had_open_overlay,
                page_lines,
            ) {
                RetainedKeyDirective::EscapeExit => InputOutcome::of(dirty, true),
                RetainedKeyDirective::TraverseFocus(dir) => {
                    let (store, backend) = host.store_and_backend();
                    let _ = backend.traverse_focus(store, dir);
                    InputOutcome::of(true, false)
                }
                RetainedKeyDirective::ScrollLines(lines) => {
                    let dy = (lines as f32) * host.backend().metrics().cell_height;
                    let scrolled = scroll_active_container(host, 0.0, dy);
                    InputOutcome::of(dirty || scrolled, false)
                }
                RetainedKeyDirective::None => InputOutcome::of(dirty, false),
            }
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
                MouseKind::ScrollUp
                | MouseKind::ScrollDown
                | MouseKind::ScrollLeft
                | MouseKind::ScrollRight => {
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
                    InputOutcome::of(scrolled, false)
                }
                MouseKind::Down | MouseKind::Up | MouseKind::Move | MouseKind::Drag => {
                    let event_kind = match kind {
                        MouseKind::Down => InteractionEvent::PointerDown,
                        MouseKind::Up => InteractionEvent::PointerUp,
                        MouseKind::Move | MouseKind::Drag => InteractionEvent::PointerMove,
                        _ => return InputOutcome::default(),
                    };
                    raw_batch.clear();
                    raw_batch.push_pointer_raw(RawPointerInput {
                        surface: SurfaceId::ROOT,
                        timestamp: ts,
                        event: event_kind,
                        x: px,
                        y: py,
                        pointer_id: 1,
                        pointer_type: NV_POINTER_TYPE_MOUSE,
                        buttons: if matches!(kind, MouseKind::Down | MouseKind::Drag) {
                            1u16 << button.min(7)
                        } else {
                            0
                        },
                        flags: mods.to_event_flags(false),
                    });
                    batch.clear();
                    let mut visual_changed = false;
                    {
                        let (store, backend) = host.store_and_backend();
                        let res = raw_batch
                            .as_validated()
                            .iter()
                            .next()
                            .and_then(|raw_ev| backend.scene_mut().resolve_pointer(store, &raw_ev, batch));
                        backend.annotate_cell_pointer_norms(store, col, row, batch);

                        let state_dirty = res.is_some_and(|r| r.changed || r.relayout || r.scrolled);
                        let relayout = res.is_some_and(|r| r.relayout);

                        if kind == MouseKind::Down && button == 0 {
                            let prev_focus = backend.focused_node();
                            let prev_modality = backend.scene().interaction_tracker().focus_modality();
                            let click_count = res.map_or(1, |r| r.click_count);
                            let press_hit = res
                                .and_then(|r| r.painted)
                                .or_else(|| backend.hit_test_cell(store, col, row));
                            let next_focus = nativeview_engine::press_focus_target(
                                store,
                                &backend.scene().style_cascade(),
                                press_hit,
                                prev_focus,
                            );
                            if next_focus != prev_focus
                                || (next_focus.is_some() && prev_modality != FocusModality::Pointer)
                            {
                                backend.set_focus(store, next_focus, FocusModality::Pointer);
                                visual_changed = true;
                                let resolved = backend.focused_node();
                                if resolved != prev_focus {
                                    if let Some(old_id) = prev_focus {
                                        batch.push_blur(SurfaceId::ROOT, old_id, ts);
                                    }
                                    if let Some(new_id) = resolved {
                                        let fv = backend
                                            .scene()
                                            .interaction_tracker()
                                            .state(new_id)
                                            .contains(InteractionState::FOCUS_VISIBLE);
                                        batch.push_focus_with_flags(
                                            SurfaceId::ROOT,
                                            new_id,
                                            ts,
                                            if fv {
                                                EventFlags::FOCUS_VISIBLE
                                            } else {
                                                EventFlags::EMPTY
                                            },
                                        );
                                    }
                                }
                            } else if state_dirty {
                                backend.sync_interaction_state(store, relayout);
                                visual_changed = true;
                            }
                            let resolved_focus = backend.focused_node();
                            if backend.handle_focused_pointer_down(
                                store,
                                SurfaceId::ROOT,
                                ts,
                                resolved_focus,
                                px,
                                py,
                                click_count,
                                batch,
                            ) {
                                visual_changed = true;
                            }
                        } else if kind == MouseKind::Drag && backend.is_dragging_selection() {
                            if backend
                                .handle_focused_pointer_move(
                                    store,
                                    SurfaceId::ROOT,
                                    ts,
                                    px,
                                    py,
                                    batch,
                                )
                                .is_some()
                            {
                                visual_changed = true;
                            }
                        } else {
                            if matches!(kind, MouseKind::Up | MouseKind::Move)
                                && backend.is_dragging_selection()
                            {
                                backend.clear_focused_pointer_drag();
                            }
                            if state_dirty {
                                backend.sync_interaction_state(store, relayout);
                                visual_changed = true;
                            }
                        }
                    }
                    let (dirty, _) = if !batch.is_empty() {
                        host.dispatch_events_with_close(batch, close_buf)
                    } else {
                        (false, KeyOutcome::Unconsumed)
                    };
                    InputOutcome::of(dirty || visual_changed, false)
                }
            }
        }
        TerminalInput::Focus(focused) => {
            batch.clear();
            let mut visual_changed = false;
            if !focused {
                raw_batch.clear();
                raw_batch.push_pointer_raw(RawPointerInput {
                    surface: SurfaceId::ROOT,
                    timestamp: ts,
                    event: InteractionEvent::PointerCancel,
                    x: 0.0,
                    y: 0.0,
                    pointer_id: NV_POINTER_ID_ALL,
                    pointer_type: NV_POINTER_TYPE_MOUSE,
                    buttons: 0,
                    flags: EventFlags::EMPTY,
                });
                let (store, backend) = host.store_and_backend();
                backend.clear_focused_pointer_drag();
                if let Some(raw_ev) = raw_batch.as_validated().iter().next()
                    && let Some(r) = backend.scene_mut().resolve_pointer(store, &raw_ev, batch)
                    && (r.changed || r.relayout || r.scrolled)
                {
                    backend.sync_interaction_state(store, r.relayout);
                    visual_changed = true;
                }
                if let Some(fid) = backend.focused_node() {
                    *saved_focus = Some(fid);
                    backend.set_focus(store, None, FocusModality::Programmatic);
                    batch.push_blur(SurfaceId::ROOT, fid, ts);
                    visual_changed = true;
                }
            } else {
                let (store, backend) = host.store_and_backend();
                if backend.focused_node().is_none()
                    && let Some(fid) = saved_focus.take()
                    && store.is_live(fid)
                {
                    backend.set_focus(store, Some(fid), FocusModality::Keyboard);
                    batch.push_focus_with_flags(
                        SurfaceId::ROOT,
                        fid,
                        ts,
                        EventFlags::FOCUS_VISIBLE,
                    );
                    visual_changed = true;
                }
            }
            let (dirty, _) = if !batch.is_empty() {
                host.dispatch_events_with_close(batch, close_buf)
            } else {
                (false, KeyOutcome::Unconsumed)
            };
            InputOutcome::of(dirty || visual_changed, false)
        }
        TerminalInput::Paste(text) => {
            if text.is_empty() {
                return InputOutcome::default();
            }
            batch.clear();
            let paste_out = {
                let (store, backend) = host.store_and_backend();
                backend.handle_focused_paste(store, SurfaceId::ROOT, ts, &text, batch)
            };
            if paste_out.handled {
                let (app_dirty, _) = if !batch.is_empty() {
                    host.dispatch_events_with_close(batch, close_buf)
                } else {
                    (false, KeyOutcome::Unconsumed)
                };
                return InputOutcome::of(paste_out.visual_changed || app_dirty, false);
            }
            let target = host.backend().focused_node().unwrap_or(NodeId::ROOT);
            batch.clear();
            batch.push_custom(SurfaceId::ROOT, target, ts, "paste", text.as_bytes());
            let (dirty, _) = host.dispatch_events_with_close(batch, close_buf);
            InputOutcome::of(dirty, false)
        }
        TerminalInput::Osc52 { target, payload } => {
            if target_matches(&target, clipboard.target_str()) {
                clipboard.ingest_reply(&payload);
            }
            InputOutcome::default()
        }
        TerminalInput::ColorScheme(scheme) => {
            *mode_2031_active = true;
            if pinned_theme.is_some() {
                return InputOutcome::default();
            }
            if color_scheme_from_bg(host.backend().grid().default_bg()) != scheme {
                host.backend_mut().set_default_bg(if scheme.is_dark() {
                    ColorRgba::BLACK
                } else {
                    ColorRgba::WHITE
                });
            }
            let changed = host.apply_color_scheme(scheme, sys_env);
            InputOutcome {
                dirty: changed,
                quit: false,
                suspend: false,
                requery_osc11: changed,
            }
        }
        TerminalInput::Probe(ProbeReply::OscColor {
            index: 11,
            r,
            g,
            b,
        }) => {
            if pinned_theme.is_some() {
                return InputOutcome::default();
            }
            let bg = ColorRgba::rgb(r, g, b);
            let bg_changed = host.backend().grid().default_bg() != bg;
            host.backend_mut().set_default_bg(bg);
            let scheme_changed = if !*mode_2031_active {
                host.apply_color_scheme(color_scheme_from_bg(bg), sys_env)
            } else {
                false
            };
            InputOutcome::of(bg_changed || scheme_changed, false)
        }
        TerminalInput::Probe(ProbeReply::CellPixels { height, width }) => {
            let changed = host.backend_mut().apply_cell_pixels(width, height);
            InputOutcome::of(changed, false)
        }
        TerminalInput::Probe(ProbeReply::WindowPixels { height, width }) => {
            let changed = host.backend_mut().apply_window_pixels(width, height);
            InputOutcome::of(changed, false)
        }
        TerminalInput::Probe(_) => InputOutcome::default(),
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
