//! Event handlers and zero-copy EventRing decoding (`nve_abi::encode_events` wire format).
//!
//! Handlers are keyed by node id. The compiled template already carries each node's static
//! `SetEventMask`, so hosts only report events nodes subscribed to; dispatch is a scan of the
//! live handlers (events are rare compared with frames, and the table holds one entry per handler).

use nve_abi::NativeEventKind;

use crate::rt::{with_rt, Id, Owned};

/// One decoded event, borrowing its payload from the ring buffer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Event<'a> {
    pub node: u32,
    /// `NativeEventKind` as `u8`.
    pub kind: u8,
    pub x: f32,
    pub y: f32,
    /// `TextChange` text.
    pub text: &'a str,
    /// `Custom` event name (`keydown`, `submit`, …).
    pub name: &'a str,
    /// `Custom` payload bytes.
    pub data: &'a [u8],
}

const CUSTOM: u8 = NativeEventKind::Custom as u8;

impl<'a> Event<'a> {
    /// Text of a `TextChange` or a `submit` payload.
    pub fn value(&self) -> &'a str {
        if self.kind == CUSTOM { std::str::from_utf8(self.data).unwrap_or("") } else { self.text }
    }

    /// Decodes an `NK1` keydown payload (`[N, K, 1, flags, utf8 key]`) or the UTF-8 shorthand key.
    /// Returns `(key, flags)`; flags bit 0 = meta, 1 = ctrl, 2 = shift, 3 = alt.
    pub fn key(&self) -> (&'a str, u8) {
        match self.data {
            [b'N', b'K', b'1', flags, key @ ..] => (std::str::from_utf8(key).unwrap_or(""), *flags),
            raw => (std::str::from_utf8(raw).unwrap_or(""), 0),
        }
    }
}

type HandlerFn = Box<dyn FnMut(&Event)>;

pub(crate) struct Handler {
    pub node: u32,
    pub kind: u8,
    pub name: &'static str,
    /// `None` while running.
    pub f: Option<HandlerFn>,
}

/// Registers a handler on `node` for `kind` (`name` filters `Custom` events).
#[doc(hidden)]
pub fn on(node: u32, kind: u8, name: &'static str, f: impl FnMut(&Event) + 'static) {
    on_boxed(node, kind, name, Box::new(f));
}

fn on_boxed(node: u32, kind: u8, name: &'static str, f: HandlerFn) {
    with_rt(|rt| {
        let (id, _) = rt.handlers.insert(Handler { node, kind, name, f: Some(f) });
        rt.own(Owned::Handler(id));
    });
}

fn custom_matches(want: &str, got: &str) -> bool {
    let got = got.strip_prefix("on").unwrap_or(got);
    want.eq_ignore_ascii_case(got)
}

/// Runs every handler matching `ev`; returns whether one ran.
pub fn dispatch_event(ev: &Event) -> bool {
    let ids: Vec<Id> = with_rt(|rt| {
        rt.handlers
            .iter()
            .filter(|(_, h)| h.node == ev.node && h.kind == ev.kind && (h.kind != CUSTOM || custom_matches(h.name, ev.name)))
            .map(|(i, _)| i)
            .collect()
    });
    for &id in &ids {
        let Some(mut f) = with_rt(|rt| rt.handlers.get_mut(id).and_then(|h| h.f.take())) else { continue };
        f(ev);
        with_rt(|rt| {
            if let Some(h) = rt.handlers.get_mut(id) {
                h.f = Some(f);
            }
        });
    }
    !ids.is_empty()
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }
    fn str(&mut self, n: usize) -> Option<&'a str> {
        std::str::from_utf8(self.take(n)?).ok()
    }
}

/// Decodes and dispatches an EventRing. A truncated or corrupt ring stops at the first bad
/// record (events before it are delivered). Returns whether any handler ran.
pub fn dispatch_ring(ring: &[u8]) -> bool {
    let mut r = Reader { b: ring, i: 0 };
    let Some(count) = r.u32() else { return false };
    let mut handled = false;
    for _ in 0..count {
        let Some(ev) = read_event(&mut r) else { break };
        handled |= dispatch_event(&ev);
    }
    handled
}

fn read_event<'a>(r: &mut Reader<'a>) -> Option<Event<'a>> {
    r.u32()?; // surface id
    let node = r.u32()?;
    r.take(8)?; // timestamp
    let head = r.take(2)?;
    let mut ev = Event { node, kind: head[0], ..Event::default() };
    match head[1] {
        0 => {}
        1 => {
            ev.x = r.f32()?;
            ev.y = r.f32()?;
        }
        2 | 4 => {
            ev.x = r.f32()?;
            ev.y = r.f32()?;
            r.take(8)?;
        }
        3 => {
            let n = r.u32()? as usize;
            ev.text = r.str(n)?;
        }
        5 => {
            let n = r.take(2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize)?;
            ev.name = r.str(n)?;
            let d = r.u32()? as usize;
            ev.data = r.take(d)?;
        }
        _ => return None,
    }
    Some(ev)
}
