#![allow(dead_code)]

use nve_abi::{encode_events, Command, CommandDecoder, EventPayload, NativeEvent, NativeEventKind};
use nve_backend_headless::HeadlessBackend;
use nve_engine::{RenderBackend, Viewport};
use nve_reactive::{Surface, View};

/// A surface whose every frame is decoded with `nve_abi` and applied to the headless mirror.
pub struct Harness {
    pub s: Surface,
    pub h: HeadlessBackend,
    frame: u64,
}

impl Harness {
    pub fn new(app: impl FnOnce() -> View) -> (Self, Vec<Command>) {
        let mut h = HeadlessBackend::new();
        h.set_viewport(1, Viewport { width: 400.0, height: 800.0, scale_factor: 1.0 });
        let mut this = Self { s: Surface::new(1, app), h, frame: 0 };
        let ops = this.frame();
        (this, ops)
    }

    pub fn frame(&mut self) -> Vec<Command> {
        self.frame += 1;
        let bytes = self.s.render(self.frame).to_vec();
        let (hdr, ops) = CommandDecoder::new(&bytes).unwrap().decode_all().unwrap();
        assert_eq!((hdr.surface_id, hdr.frame_id, hdr.op_count as usize), (1, self.frame, ops.len()));
        assert_eq!(ops.last(), Some(&Command::Commit { sync_mount: false }));
        self.h.submit_frame(&bytes).unwrap();
        ops
    }

    pub fn texts(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.walk(nve_abi::ROOT_NODE_ID, &mut out);
        out
    }

    fn walk(&self, id: u32, out: &mut Vec<String>) {
        let n = self.h.node(id).unwrap();
        if let Some(t) = n.text.as_deref() {
            out.push(t.to_owned());
        }
        for &c in &n.children {
            self.walk(c, out);
        }
    }

    pub fn node_with_text(&self, text: &str) -> u32 {
        self.h.nodes().values().find(|n| n.text.as_deref() == Some(text)).unwrap_or_else(|| panic!("{text:?} not found in {:?}", self.texts())).id
    }

    pub fn node_with_test_id(&self, tid: &str) -> u32 {
        self.h
            .nodes()
            .values()
            .find(|n| matches!(n.raw_props.get("test_id"), Some(nve_abi::RawPropValue::String(s)) if s == tid))
            .unwrap_or_else(|| panic!("test_id {tid:?} not found"))
            .id
    }

    pub fn send(&mut self, node: u32, kind: NativeEventKind, payload: EventPayload) -> bool {
        self.s.dispatch(&encode_events(&[NativeEvent { surface_id: 1, node_id: node, timestamp_us: 0, kind, payload }]))
    }

    pub fn press(&mut self, node: u32) -> bool {
        self.send(node, NativeEventKind::Press, EventPayload::Point { x: 0.0, y: 0.0 })
    }
}

pub fn count(ops: &[Command], f: impl Fn(&Command) -> bool) -> usize {
    ops.iter().filter(|c| f(c)).count()
}

pub fn creates(ops: &[Command]) -> usize {
    count(ops, |c| matches!(c, Command::CreateNode { .. }))
}

pub fn removes(ops: &[Command]) -> Vec<u32> {
    ops.iter().filter_map(|c| if let Command::RemoveNode { node_id } = c { Some(*node_id) } else { None }).collect()
}

pub fn set_children(ops: &[Command]) -> Vec<(u32, Vec<u32>)> {
    ops.iter().filter_map(|c| if let Command::SetChildren { parent_id, children } = c { Some((*parent_id, children.clone())) } else { None }).collect()
}
