//! `Host::Tui` runner of the host conformance spec (`[INV:host-conformance-single-source]`).
//!
//! Feeds each case's `NV02` frames into a real [`StoreWireReplica<TuiBackend>`] at exact
//! cell-multiple U1 `Viewport` dimensions, verifies every emitted ANSI byte stream with `vtparse`
//! (well-formed CSI/OSC/DCS/APC sequences, balanced DEC mode 2026 sync output, balanced OSC 8),
//! replays it into a headless `vt100::Parser`, and observes layout, hit-testing, pointer/keyboard
//! interaction, focus, top-layer overlays, scrolling, accessibility, and cell colors.

mod common;

use std::num::NonZero;

use accesskit::Toggled;
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, KeyOutcome, NodeId,
    RawPointerInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_accessibility::{aria_role_to_accesskit, A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_backend_tui::terminal::tty::{
    ENTER_TUI_MODES, KITTY_KB_POP, KITTY_KB_PUSH, LEAVE_TUI_MODES, MODE_2027_ENABLE,
    MODE_2031_DISABLE, MODE_2031_ENABLE,
};
use nativeview_backend_tui::{
    AnsiFlusher, CellBuffer, CellMetrics, CellRect, ColorDepth, CursorShape, HardwareCursor,
    PixelBuffer, PixelPresenter, RasterFallback, RasterProtocol, TuiBackend,
};
use nativeview_engine::{LayoutRect, StoreBackend, StoreWireReplica};
use nativeview_host_conformance::{cases, run, A11y, CaseVector, Event, Host, Probe, Rect};
use nativeview_store::RealizationOrder;
use nativeview_tables::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_tables::FocusModality;
use nv_runtime::{classify_unconsumed_key, dispatch_with_close_request, RetainedKeyDirective};
use vtparse::{CsiParam, VTActor, VTParser};

use common::resolve_vt_color;

/// `vtparse` escape-stream validator verifying balanced mode 2026 synchronized output, balanced
/// OSC 8 hyperlinks, properly terminated DCS/APC/OSC strings, and clean cursor/mode teardown.
#[derive(Default)]
struct VtStreamAudit {
    sync_depth: i32,
    sync_pairs: usize,
    sync_underflow: bool,
    osc8_open: bool,
    osc8_unbalanced: bool,
    dcs_depth: i32,
    dcs_underflow: bool,
    dcs_count: usize,
    apc_count: usize,
    osc_count: usize,
    csi_count: usize,
    esc_count: usize,
    invalid_c0: Vec<u8>,
    alt_screen_depth: i32,
    cursor_visible: Option<bool>,
    cursor_shape: Option<i64>,
    sgr_resets: usize,
    kitty_kb_depth: i32,
    dec_private_set: Vec<i64>,
    dec_private_reset: Vec<i64>,
}

impl VtStreamAudit {
    fn feed(&mut self, bytes: &[u8]) {
        let mut parser = VTParser::new();
        parser.parse(bytes, self);
        // Probe ground-state cleanliness: feeding an ASCII sentinel after a well-formed stream
        // must print `'!'` immediately (never swallowed by an unterminated CSI/OSC/DCS/APC).
        struct Sentinel(bool);
        impl VTActor for Sentinel {
            fn print(&mut self, b: char) {
                if b == '!' {
                    self.0 = true;
                }
            }
            fn execute_c0_or_c1(&mut self, _control: u8) {}
            fn dcs_hook(&mut self, _byte: u8, _params: &[i64], _intermediates: &[u8], _ignored: bool) {}
            fn dcs_put(&mut self, _byte: u8) {}
            fn dcs_unhook(&mut self) {}
            fn esc_dispatch(&mut self, _params: &[i64], _intermediates: &[u8], _ignored: bool, _byte: u8) {}
            fn csi_dispatch(&mut self, _params: &[CsiParam], _truncated: bool, _byte: u8) {}
            fn osc_dispatch(&mut self, _params: &[&[u8]]) {}
            fn apc_dispatch(&mut self, _data: Vec<u8>) {}
        }
        let mut sentinel = Sentinel(false);
        parser.parse(b"!", &mut sentinel);
        assert!(
            sentinel.0,
            "vtparse did not return to ground state after ANSI stream (unterminated CSI/OSC/DCS/APC)"
        );
    }

    fn assert_frame_clean(&self, context: &str) {
        assert!(!self.sync_underflow, "{context}: mode 2026 ESU without matching BSU");
        assert_eq!(self.sync_depth, 0, "{context}: unbalanced mode 2026 sync output (depth={})", self.sync_depth);
        assert!(!self.osc8_open && !self.osc8_unbalanced, "{context}: unbalanced OSC 8 hyperlink sequence");
        assert!(!self.dcs_underflow && self.dcs_depth == 0, "{context}: unbalanced DCS sequence");
        assert!(self.invalid_c0.is_empty(), "{context}: unexpected C0/C1 control bytes {:?}", self.invalid_c0);
    }
}

impl VTActor for VtStreamAudit {
    fn print(&mut self, _b: char) {}

    fn execute_c0_or_c1(&mut self, control: u8) {
        if !matches!(control, b'\n' | b'\r' | b'\t' | 0x08) {
            self.invalid_c0.push(control);
        }
    }

    fn dcs_hook(&mut self, _byte: u8, _params: &[i64], _intermediates: &[u8], _ignored: bool) {
        self.dcs_depth += 1;
        self.dcs_count += 1;
    }

    fn dcs_put(&mut self, _byte: u8) {}

    fn dcs_unhook(&mut self) {
        self.dcs_depth -= 1;
        if self.dcs_depth < 0 {
            self.dcs_underflow = true;
        }
    }

    fn esc_dispatch(&mut self, _params: &[i64], _intermediates: &[u8], _ignored: bool, _byte: u8) {
        self.esc_count += 1;
    }

    fn csi_dispatch(&mut self, params: &[CsiParam], _truncated: bool, byte: u8) {
        self.csi_count += 1;
        let is_private_q = matches!(params.first(), Some(CsiParam::P(b'?')));
        let is_gt = matches!(params.first(), Some(CsiParam::P(b'>')));
        let is_lt = matches!(params.first(), Some(CsiParam::P(b'<')));
        let first_num = params.iter().find_map(|p| match *p {
            CsiParam::Integer(n) => Some(n),
            _ => None,
        });
        match (is_private_q, byte) {
            (true, b'h') => {
                if let Some(n) = first_num {
                    self.dec_private_set.push(n);
                    match n {
                        2026 => self.sync_depth += 1,
                        1049 => self.alt_screen_depth += 1,
                        25 => self.cursor_visible = Some(true),
                        _ => {}
                    }
                }
            }
            (true, b'l') => {
                if let Some(n) = first_num {
                    self.dec_private_reset.push(n);
                    match n {
                        2026 => {
                            self.sync_depth -= 1;
                            if self.sync_depth < 0 {
                                self.sync_underflow = true;
                            } else {
                                self.sync_pairs += 1;
                            }
                        }
                        1049 => self.alt_screen_depth -= 1,
                        25 => self.cursor_visible = Some(false),
                        _ => {}
                    }
                }
            }
            (false, b'q') if params.iter().any(|p| matches!(p, CsiParam::P(b' '))) => {
                self.cursor_shape = Some(first_num.unwrap_or(0));
            }
            (false, b'm') => {
                if params.is_empty() || matches!(first_num, Some(0)) {
                    self.sgr_resets += 1;
                }
            }
            (false, b'u') if is_gt => self.kitty_kb_depth += 1,
            (false, b'u') if is_lt => self.kitty_kb_depth -= 1,
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]]) {
        self.osc_count += 1;
        if params.first() == Some(&&b"8"[..]) {
            let uri = params.get(2).copied().unwrap_or_default();
            if uri.is_empty() {
                if !self.osc8_open {
                    self.osc8_unbalanced = true;
                }
                self.osc8_open = false;
            } else {
                self.osc8_open = true;
            }
        }
    }

    fn apc_dispatch(&mut self, _data: Vec<u8>) {
        self.apc_count += 1;
    }
}

struct TuiA11yGeo<'a> {
    backend: &'a TuiBackend,
}

impl A11yGeometryProvider for TuiA11yGeo<'_> {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.backend.layout_of(id)
    }

    fn focused_node(&self) -> Option<NodeId> {
        self.backend.focused_node()
    }

    fn scale_factor(&self) -> f32 {
        self.backend.viewport().scale_factor
    }
}

fn node(raw: u32) -> NodeId {
    NodeId::from_raw_or_null(raw)
}

fn is_stroke_glyph(s: &str) -> bool {
    matches!(
        s,
        "─" | "│"
            | "┌"
            | "┐"
            | "└"
            | "┘"
            | "╭"
            | "╮"
            | "╰"
            | "╯"
            | "━"
            | "┃"
            | "┏"
            | "┓"
            | "┗"
            | "┛"
            | "═"
            | "║"
            | "╔"
            | "╗"
            | "╚"
            | "╝"
            | "▪"
    )
}

struct TuiProbe {
    case_name: &'static str,
    replica: StoreWireReplica<TuiBackend>,
    vt: vt100::Parser,
    ansi_buf: Vec<u8>,
    events: Vec<Event>,
    close_events: Vec<u32>,
    ts: u64,
    cols: u16,
    rows: u16,
}

impl TuiProbe {
    fn new(case: &CaseVector) -> Self {
        let metrics = CellMetrics::default();
        let cols = (case.viewport.0 / metrics.cell_width).round().max(1.0) as u16;
        let rows = (case.viewport.1 / metrics.cell_height).round().max(1.0) as u16;
        let mut backend = TuiBackend::new(cols, rows);
        assert_eq!(
            backend.viewport(),
            metrics.viewport_for_cells(cols, rows),
            "TUI viewport must be exact U1 cell multiples"
        );
        backend.set_default_bg(ColorRgba::BLACK);
        let replica = StoreWireReplica::new(backend, RealizationOrder::default());
        let vt = vt100::Parser::new(
            NonZero::new(rows).expect("rows >= 1"),
            NonZero::new(cols).expect("cols >= 1"),
            0,
        );
        Self {
            case_name: case.name,
            replica,
            vt,
            ansi_buf: Vec::with_capacity(16_384),
            events: Vec::new(),
            close_events: Vec::new(),
            ts: 1_000,
            cols,
            rows,
        }
    }

    fn next_ts(&mut self) -> TimestampUs {
        self.ts += 1_000;
        TimestampUs(self.ts)
    }

    fn flush_and_audit(&mut self) {
        let (store, backend) = self.replica.store_and_backend_mut();
        backend.ensure_painted_with_store(store);
        let cursor = backend.hardware_cursor();
        self.ansi_buf.clear();
        backend.flush_retaining_grid(cursor, &mut self.ansi_buf);
        if !self.ansi_buf.is_empty() {
            let mut audit = VtStreamAudit::default();
            audit.feed(&self.ansi_buf);
            audit.assert_frame_clean(self.case_name);
            assert!(
                audit.sync_pairs >= 1,
                "{}: non-empty flush must wrap output in DEC mode 2026 sync pair",
                self.case_name
            );
            self.vt.process(&self.ansi_buf);
        }
    }

    fn dispatch_batch(&mut self, batch: &EventBatchBuf) -> (bool, KeyOutcome) {
        let mut close_buf = EventBatchBuf::new();
        let mut close_request = false;
        let events_out = &mut self.events;
        let close_out = &mut self.close_events;
        let scene = self.replica.backend().scene();
        dispatch_with_close_request(scene, batch.as_validated(), &mut close_buf, |part| {
            for ev in part.iter() {
                if let Some(kind) = ev.interaction() {
                    if ev.is_close_request_key_down() {
                        close_request = true;
                    }
                    events_out.push((ev.node().raw(), kind as u32));
                } else if ev.is_custom() && ev.custom_name() == "close" {
                    close_out.push(ev.node().raw());
                }
            }
            (false, std::mem::take(&mut close_request), KeyOutcome::Unconsumed)
        })
    }

    fn send_pointer(&mut self, kind: InteractionEvent, x: f32, y: f32, buttons: u16) {
        let ts = self.next_ts();
        let mut raw = EventBatchBuf::new();
        raw.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: ts,
            event: kind,
            x,
            y,
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            buttons,
            flags: EventFlags::EMPTY,
        });
        let mut resolved_batch = EventBatchBuf::new();
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            let res = raw
                .as_validated()
                .iter()
                .next()
                .and_then(|ev| backend.scene_mut().resolve_pointer(store, &ev, &mut resolved_batch));
            let state_dirty = res.is_some_and(|r| r.changed || r.relayout || r.scrolled);
            let relayout = res.is_some_and(|r| r.relayout);
            if kind == InteractionEvent::PointerDown {
                let prev_focus = backend.focused_node();
                let press_hit = res.and_then(|r| r.painted);
                let next_focus = nativeview_engine::press_focus_target(
                    store,
                    &backend.scene().style_cascade(),
                    press_hit,
                    prev_focus,
                );
                if next_focus != prev_focus {
                    backend.set_focus(store, next_focus, FocusModality::Pointer);
                } else if state_dirty {
                    backend.sync_interaction_state(store, relayout);
                }
            } else if state_dirty {
                backend.sync_interaction_state(store, relayout);
            }
        }
        if !resolved_batch.is_empty() {
            let _ = self.dispatch_batch(&resolved_batch);
        }
    }
}

impl Probe for TuiProbe {
    fn deliver(&mut self, frame: &[u8]) {
        self.replica.submit_nv02_frame(frame).expect("replay NV02 frame applies");
        self.flush_and_audit();
    }

    fn frame(&mut self, raw: u32) -> Option<Rect> {
        let id = node(raw);
        let store = self.replica.store();
        let scene = self.replica.backend().scene();
        let mut cur = id;
        if !store.is_live(cur) || scene.style_cascade().is_display_contents(store, id) {
            return None;
        }
        while !cur.is_null() {
            if !scene.is_displayed(store, cur) {
                return None;
            }
            cur = store.parent(cur).unwrap_or(NodeId::NULL);
        }
        let r = self.replica.backend().layout_of(id)?;
        Some(Rect { x: r.x, y: r.y, width: r.width, height: r.height })
    }

    fn hit(&mut self, x: f32, y: f32) -> u32 {
        let store = self.replica.store();
        self.replica.backend().scene().hit_test_painted(store, x, y).map_or(0, NodeId::raw)
    }

    fn click(&mut self, x: f32, y: f32) {
        self.send_pointer(InteractionEvent::PointerDown, x, y, 1);
        self.send_pointer(InteractionEvent::PointerUp, x, y, 0);
        self.flush_and_audit();
    }

    fn key(&mut self, raw: u32, key: &str) {
        self.focus(raw);
        let target = node(raw);
        let had_open_overlay = self.replica.backend().scene().close_request_target().is_some();

        let ts_down = self.next_ts();
        let mut down_batch = EventBatchBuf::new();
        down_batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: target,
            timestamp: ts_down,
            key,
            code: "",
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        let (_, outcome) = self.dispatch_batch(&down_batch);
        if outcome != KeyOutcome::DefaultPrevented {
            let page_lines = i32::from(self.rows.saturating_sub(4).max(1));
            if let RetainedKeyDirective::TraverseFocus(dir) =
                classify_unconsumed_key(key, false, had_open_overlay, page_lines)
            {
                let (store, backend) = self.replica.store_and_backend_mut();
                let _ = backend.traverse_focus(store, dir);
            }
        }

        let ts_up = self.next_ts();
        let mut up_batch = EventBatchBuf::new();
        up_batch.push_key_up(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: self.replica.backend().focused_node().unwrap_or(target),
            timestamp: ts_up,
            key,
            code: "",
            flags: EventFlags::EMPTY,
            key_code: 0,
        });
        let _ = self.dispatch_batch(&up_batch);
        self.flush_and_audit();
    }

    fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn a11y(&mut self, raw: u32) -> Option<A11y> {
        let mut bridge = AccessKitTreeBridge::new();
        bridge.activate();
        let geo = TuiA11yGeo {
            backend: self.replica.backend(),
        };
        let tree = bridge.build_full_tree_update(self.replica.store(), &geo, "conformance");
        let key = bridge.encode_store_node_id(node(raw));
        let (_, n) = tree.nodes.into_iter().find(|(k, _)| *k == key)?;
        let role = AriaRole::ALL
            .iter()
            .find(|&&r| aria_role_to_accesskit(r) == n.role())
            .map_or(u8::MAX, |&r| r as u8);
        let checked = n.toggled().map(|t| match t {
            Toggled::False => AriaTriState::False as u8,
            Toggled::True => AriaTriState::True as u8,
            Toggled::Mixed => AriaTriState::Mixed as u8,
        });
        let value_now = n.numeric_value().map(|v| v as f32);
        Some(A11y {
            role,
            label: n.label().unwrap_or_default().to_owned(),
            checked,
            value_now,
        })
    }

    fn pixel(&mut self, x: f32, y: f32) -> Option<u32> {
        let metrics = self.replica.backend().metrics();
        let col = (x / metrics.cell_width)
            .floor()
            .clamp(0.0, f32::from(self.cols.saturating_sub(1))) as u16;
        let row = (y / metrics.cell_height)
            .floor()
            .clamp(0.0, f32::from(self.rows.saturating_sub(1))) as u16;
        let cell = self.vt.screen().cell(row, col)?;
        let glyph = cell.contents();
        let (r, g, b) = if is_stroke_glyph(glyph) {
            resolve_vt_color(cell.fgcolor(), (255, 255, 255))
        } else {
            resolve_vt_color(cell.bgcolor(), (0, 0, 0))
        };
        Some(u32::from_be_bytes([r, g, b, 0xFF]))
    }

    fn focus(&mut self, raw: u32) {
        let (store, backend) = self.replica.store_and_backend_mut();
        let target = (!node(raw).is_null()).then_some(node(raw));
        backend.set_focus(store, target, FocusModality::Programmatic);
        self.flush_and_audit();
    }

    fn focused(&mut self) -> u32 {
        self.replica.backend().focused_node().map_or(0, NodeId::raw)
    }

    fn take_close_events(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.close_events)
    }

    fn scroll(&mut self, raw: u32, dx: f32, dy: f32) {
        let (store, backend) = self.replica.store_and_backend_mut();
        let _ = backend.scroll_by(store, node(raw), dx, dy);
        self.flush_and_audit();
    }

    fn scroll_offset(&mut self, raw: u32) -> Option<(f32, f32)> {
        Some(self.replica.backend().scene().scroll_offset(node(raw)))
    }
}

#[test]
fn tui_runs_every_conformance_case() {
    run(Host::Tui, &cases(), TuiProbe::new).assert_complete(Host::Tui);
}

#[test]
fn vtparse_validates_tty_enter_leave_and_raii_teardown_sequences() {
    let mut stream = Vec::new();
    stream.extend_from_slice(ENTER_TUI_MODES);
    stream.extend_from_slice(KITTY_KB_PUSH);
    stream.extend_from_slice(MODE_2027_ENABLE);
    stream.extend_from_slice(MODE_2031_ENABLE);
    stream.extend_from_slice(MODE_2031_DISABLE);
    stream.extend_from_slice(KITTY_KB_POP);
    stream.extend_from_slice(LEAVE_TUI_MODES);

    let mut audit = VtStreamAudit::default();
    audit.feed(&stream);
    audit.assert_frame_clean("tty enter/leave lifecycle");
    assert_eq!(audit.alt_screen_depth, 0, "alt screen ?1049h/?1049l must be balanced");
    assert_eq!(audit.kitty_kb_depth, 0, "Kitty keyboard push/pop must be balanced");
    assert_eq!(audit.cursor_visible, Some(true), "teardown must restore visible cursor (?25h)");
    assert_eq!(audit.cursor_shape, Some(0), "teardown must reset cursor shape (DECSCUSR 0)");
    assert!(audit.sgr_resets >= 1, "teardown must emit SGR reset (CSI 0 m)");
    for mode in [1000, 1002, 1003, 1004, 1006, 2004, 2027, 2031] {
        assert!(
            audit.dec_private_reset.contains(&mode),
            "LEAVE_TUI_MODES must disable DEC private mode ?{mode}l"
        );
    }
}

#[test]
fn vtparse_validates_ansi_flusher_modes_osc8_cursor_and_raster_protocols() {
    let mut out = Vec::new();
    let rgba = [255u8, 128, 64, 255].repeat(16);
    let px = PixelBuffer::new(&rgba, 4, 4);
    let rect = CellRect::new(1, 1, 4, 2);
    let clip = CellRect::new(0, 0, 24, 6);

    for depth in [
        ColorDepth::TrueColor,
        ColorDepth::Ansi256,
        ColorDepth::Ansi16,
        ColorDepth::NoColor,
    ] {
        let protocols: &[RasterProtocol] = &[
            RasterProtocol::KittyDirect,
            RasterProtocol::Iterm2,
            #[cfg(feature = "sixel")]
            RasterProtocol::Sixel,
            RasterProtocol::Unicode(RasterFallback::HalfBlock),
        ];
        for &proto in protocols {
            let mut buf = CellBuffer::new(24, 6);
            let uri_id = buf.curr_mut().intern_uri("https://nativeview.org/docs/tui");
            buf.curr_mut().set_grapheme(
                0,
                0,
                "T",
                1,
                nativeview_backend_tui::TermColor::Rgb(220, 220, 255),
                nativeview_backend_tui::TermColor::Rgb(16, 20, 28),
                nativeview_backend_tui::CellAttrs::BOLD,
                uri_id,
            );
            let mut presenter = PixelPresenter::default();
            presenter.set_protocol(proto);
            presenter.begin_frame();
            assert!(presenter.present(buf.curr_mut(), rect, clip, &px, 1.0, 42));

            let mut flusher = AnsiFlusher::new(depth);
            out.clear();
            flusher.flush_with_rasters(
                &mut buf,
                Some(HardwareCursor {
                    col: 2,
                    row: 1,
                    visible: true,
                    shape: CursorShape::Bar,
                    blink: false,
                    color: None,
                }),
                Some(&mut presenter),
                &mut out,
            );
            buf.commit_present();

            let mut audit = VtStreamAudit::default();
            audit.feed(&out);
            audit.assert_frame_clean("flusher + raster");
            assert_eq!(audit.sync_pairs, 1, "expected balanced mode 2026 pair for {depth:?}/{proto:?}");
            assert_eq!(audit.cursor_visible, Some(true));
            assert_eq!(audit.cursor_shape, Some(6));
            if proto == RasterProtocol::KittyDirect {
                assert!(audit.apc_count >= 1, "Kitty protocol must emit well-formed APC sequences");
            }
            if proto == RasterProtocol::Iterm2 {
                assert!(audit.osc_count >= 1, "iTerm2 protocol must emit well-formed OSC 1337 sequences");
            }
            #[cfg(feature = "sixel")]
            if proto == RasterProtocol::Sixel {
                assert!(audit.dcs_count >= 1, "Sixel protocol must emit well-formed DCS sequences");
            }

            // Blur cursor with zero dirty cells -> must still emit balanced sync + hide cursor.
            out.clear();
            flusher.flush_with_rasters(&mut buf, None, Some(&mut presenter), &mut out);
            let mut hide_audit = VtStreamAudit::default();
            hide_audit.feed(&out);
            hide_audit.assert_frame_clean("cursor hide");
            assert_eq!(hide_audit.cursor_visible, Some(false));
        }
    }
}
