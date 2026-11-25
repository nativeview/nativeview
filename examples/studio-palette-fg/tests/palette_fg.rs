//! The ported palette on the real `WorkspaceState`, checked through the headless mirror.

use nve_abi::{encode_events, encode_keydown_bytes, Command, CommandDecoder, EventPayload, NativeEvent, NativeEventKind, RawPropValue};
use nve_backend_headless::HeadlessBackend;
use nve_engine::{RenderBackend, Viewport};
use nve_reactive::{signal, Signal, Surface};
use nve_studio_palette_fg::command_palette;
use nve_studio_workspace::state::{ActiveView, WorkspaceState};
use nve_studio_workspace::ui_palette::{filter_palette_items, MAX_VISIBLE_PALETTE_ITEMS};

struct T {
    s: Surface,
    h: HeadlessBackend,
    state: Signal<WorkspaceState>,
    f: u64,
}

impl T {
    fn new() -> Self {
        let mut st = WorkspaceState::default();
        st.toggle_palette();
        let state = signal(st);
        let mut h = HeadlessBackend::new();
        h.set_viewport(1, Viewport { width: 480.0, height: 800.0, scale_factor: 1.0 });
        let mut t = T { s: Surface::new(1, move || command_palette(state)), h, state, f: 0 };
        t.frame();
        t
    }
    fn frame(&mut self) -> Vec<Command> {
        self.f += 1;
        let b = self.s.render(self.f).to_vec();
        self.h.submit_frame(&b).unwrap();
        CommandDecoder::new(&b).unwrap().decode_all().unwrap().1
    }
    fn tid(&self, tid: &str) -> Option<u32> {
        self.h.nodes().values().find(|n| matches!(n.raw_props.get("test_id"), Some(RawPropValue::String(s)) if s == tid)).map(|n| n.id)
    }
    fn texts_under(&self, id: u32, out: &mut Vec<String>) {
        let n = self.h.node(id).unwrap();
        if let Some(t) = n.text.as_deref() {
            out.push(t.to_owned());
        }
        for &c in &n.children {
            self.texts_under(c, out);
        }
    }
    fn row_labels(&self) -> Vec<String> {
        (0..MAX_VISIBLE_PALETTE_ITEMS)
            .filter_map(|i| self.tid(&format!("palette-item-{i}")))
            .map(|id| {
                let mut v = Vec::new();
                self.texts_under(id, &mut v);
                v[1].clone()
            })
            .collect()
    }
    fn all_text(&self) -> Vec<String> {
        let mut v = Vec::new();
        self.texts_under(nve_abi::ROOT_NODE_ID, &mut v);
        v
    }
    fn send(&mut self, node: u32, kind: NativeEventKind, payload: EventPayload) -> bool {
        self.s.dispatch(&encode_events(&[NativeEvent { surface_id: 1, node_id: node, timestamp_us: 0, kind, payload }]))
    }
    fn key(&mut self, k: &str) -> bool {
        let input = self.tid("palette-input").unwrap();
        self.send(input, NativeEventKind::Custom, EventPayload::Custom { name: "keydown".into(), data: encode_keydown_bytes(k, false, false, false, false) })
    }
    fn expected_labels(&self) -> Vec<String> {
        self.state.with_untracked(|s| filter_palette_items(s).into_iter().take(MAX_VISIBLE_PALETTE_ITEMS).map(|i| i.label).collect())
    }
}

fn kinds(ops: &[Command]) -> (usize, usize, usize) {
    let c = ops.iter().filter(|c| matches!(c, Command::CreateNode { .. })).count();
    let r = ops.iter().filter(|c| matches!(c, Command::RemoveNode { .. })).count();
    let s = ops.iter().filter(|c| matches!(c, Command::SetStyle { .. } | Command::SetLayout { .. })).count();
    (c, r, s)
}

#[test]
fn frame0_shows_the_same_items_as_the_dioxus_palette_logic() {
    let t = T::new();
    assert_eq!(t.row_labels(), t.expected_labels());
    let total = t.state.with_untracked(|s| filter_palette_items(s).len());
    assert!(t.all_text().contains(&format!("{total} matches")));
    assert!(t.all_text().iter().filter(|s| *s == "Enter").count() == 1, "only the selected row shows Enter");
    assert!(t.tid("palette-empty").is_none());
}

#[test]
fn typing_filters_rows_and_reuses_surviving_rows() {
    let mut t = T::new();
    let input = t.tid("palette-input").unwrap();
    assert!(t.send(input, NativeEventKind::TextChange, EventPayload::Text("yoga".into())));
    let ops = t.frame();
    assert_eq!(t.row_labels(), t.expected_labels());
    assert_eq!(t.row_labels()[0], "Layout Engine: Yoga");
    assert!(ops.contains(&Command::SetRawProp { node_id: input, key: "value".into(), value: RawPropValue::String("yoga".into()) }));
    // The header, input and list container are never recreated.
    let (creates, _, _) = kinds(&ops);
    let rows = t.row_labels().len();
    assert!(creates <= rows * 6, "{creates} creates for {rows} rows");

    // No match: the empty state replaces the list; clearing restores the rows.
    t.send(input, NativeEventKind::TextChange, EventPayload::Text("zzzzqqq".into()));
    t.frame();
    assert!(t.tid("palette-empty").is_some());
    assert!(t.all_text().contains(&"0 matches".to_owned()));
    t.send(input, NativeEventKind::TextChange, EventPayload::Text(String::new()));
    t.frame();
    assert_eq!(t.row_labels(), t.expected_labels());
}

#[test]
fn arrow_keys_move_the_selection_with_style_ops_only() {
    let mut t = T::new();
    let row0 = t.tid("palette-item-0").unwrap();
    let row1 = t.tid("palette-item-1").unwrap();
    assert!(t.key("ArrowDown"));
    let ops = t.frame();
    let (creates, removes, styles) = kinds(&ops);
    // The "Enter" badge moves (1 remove + 1 create with its static style); the two rows'
    // background/border and the two label colors change: 5 style ops, nothing else rebuilt.
    assert_eq!((creates, removes, styles), (1, 1, 5));
    assert_eq!((t.tid("palette-item-0"), t.tid("palette-item-1")), (Some(row0), Some(row1)), "rows kept");
    let mut v = Vec::new();
    t.texts_under(row1, &mut v);
    assert_eq!(v.last().map(String::as_str), Some("Enter"));
    // Row 0 is back to CARD_BG, row 1 has the accent tint.
    let card = nve_abi::ColorRgba::rgb(0x1e, 0x29, 0x3b);
    assert_eq!(t.h.node(row0).unwrap().style.background, card);
    assert_ne!(t.h.node(row1).unwrap().style.background, card);
    // ArrowUp past the top wraps to the last visible row (palette logic `rem_euclid`).
    t.key("ArrowUp");
    t.key("ArrowUp");
    t.frame();
    let last = t.tid(&format!("palette-item-{}", MAX_VISIBLE_PALETTE_ITEMS - 1)).unwrap();
    assert_ne!(t.h.node(last).unwrap().style.background, card);
    assert_eq!(t.h.node(row0).unwrap().style.background, card);
    assert_eq!(t.h.node(row1).unwrap().style.background, card);
}

#[test]
fn enter_executes_and_close_hides() {
    let mut t = T::new();
    let input = t.tid("palette-input").unwrap();
    t.send(input, NativeEventKind::TextChange, EventPayload::Text("docs".into()));
    t.frame();
    assert_eq!(t.row_labels()[0], "View: Docs");
    assert!(t.key("Enter"));
    t.state.with_untracked(|s| {
        assert!(!s.palette.open);
        assert_eq!(s.current.active_view, ActiveView::Docs);
    });

    let mut t = T::new();
    let close = t.tid("palette-close").unwrap();
    assert!(t.send(close, NativeEventKind::Press, EventPayload::Point { x: 0.0, y: 0.0 }));
    assert!(!t.state.with_untracked(|s| s.palette.open));
    let row = t.tid("palette-item-2").unwrap();
    t.send(row, NativeEventKind::Press, EventPayload::Point { x: 0.0, y: 0.0 });
    assert!(!t.state.with_untracked(|s| s.palette.open));
}
