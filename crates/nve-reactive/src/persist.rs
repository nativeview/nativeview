//! Tier-2 state preservation: signals created with [`persisted`] are keyed by a stable slot id
//! (FNV-1a of their key) and survive a dylib hot swap via [`snapshot`] / [`restore`].
//!
//! Wire format `NVS1`: `magic u32, count u32, count × (slot u64, len u32, bytes)`. The production
//! version reuses nve-dioxus' framework-agnostic `NVE_SIG1` archive + WAL codec once it moves out
//! of nve-dioxus (see docs/design/fine-grained-runtime.md).

use std::any::Any;
use std::cell::RefCell;

use crate::control::fnv64;
use crate::rt::{with_rt, Id};
use crate::signal::{signal, Signal};

const MAGIC: &[u8; 4] = b"NVS1";

/// Values that can live in a persisted signal.
pub trait Persist: Sized + 'static {
    fn save(&self, out: &mut Vec<u8>);
    fn load(b: &[u8]) -> Option<Self>;
}

macro_rules! num_persist {
    ($($t:ty),*) => {$(impl Persist for $t {
        fn save(&self, out: &mut Vec<u8>) { out.extend_from_slice(&self.to_le_bytes()) }
        fn load(b: &[u8]) -> Option<Self> { Some(<$t>::from_le_bytes(b.try_into().ok()?)) }
    })*};
}
num_persist!(i32, i64, u32, u64, f32, f64);

impl Persist for bool {
    fn save(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn load(b: &[u8]) -> Option<Self> {
        match b {
            [v] => Some(*v != 0),
            _ => None,
        }
    }
}
impl Persist for String {
    fn save(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.as_bytes());
    }
    fn load(b: &[u8]) -> Option<Self> {
        String::from_utf8(b.to_vec()).ok()
    }
}

type Encode = fn(&dyn Any, &mut Vec<u8>);

pub(crate) struct Store {
    live: Vec<(u64, Id, u32, Encode)>,
    stash: Vec<(u64, Vec<u8>)>,
}

impl Store {
    pub const fn new() -> Self {
        Self { live: Vec::new(), stash: Vec::new() }
    }
}

fn encode<T: Persist>(v: &dyn Any, out: &mut Vec<u8>) {
    v.downcast_ref::<RefCell<T>>().unwrap().borrow().save(out);
}

/// A signal whose value is carried across a Tier-2 reload under `key`.
pub fn persisted<T: Persist>(key: &str, init: impl FnOnce() -> T) -> Signal<T> {
    let slot = fnv64(key.as_bytes());
    let restored = with_rt(|rt| {
        let i = rt.persist.stash.iter().position(|(s, _)| *s == slot)?;
        Some(rt.persist.stash.swap_remove(i).1)
    });
    let s = signal(restored.and_then(|b| T::load(&b)).unwrap_or_else(init));
    with_rt(|rt| rt.persist.live.push((slot, s.id, s.epoch, encode::<T>)));
    s
}

/// Encodes every live persisted signal.
pub fn snapshot() -> Vec<u8> {
    with_rt(|rt| {
        let sigs = &rt.sigs;
        rt.persist.live.retain(|&(_, id, epoch, _)| sigs.get_gen(id, epoch).is_some());
        let mut out = Vec::from(&MAGIC[..]);
        out.extend_from_slice(&(rt.persist.live.len() as u32).to_le_bytes());
        let mut val = Vec::new();
        for &(slot, id, epoch, enc) in &rt.persist.live {
            val.clear();
            enc(&*sigs.get_gen(id, epoch).unwrap().val, &mut val);
            out.extend_from_slice(&slot.to_le_bytes());
            out.extend_from_slice(&(val.len() as u32).to_le_bytes());
            out.extend_from_slice(&val);
        }
        out
    })
}

/// Stages a snapshot for the next `persisted` calls. Rejects corrupt input as a whole.
pub fn restore(bytes: &[u8]) -> bool {
    let parse = || -> Option<Vec<(u64, Vec<u8>)>> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let count = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let mut i = 4;
        let mut out = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            let slot = u64::from_le_bytes(rest.get(i..i + 8)?.try_into().ok()?);
            let len = u32::from_le_bytes(rest.get(i + 8..i + 12)?.try_into().ok()?) as usize;
            let v = rest.get(i + 12..(i + 12).checked_add(len)?)?.to_vec();
            out.push((slot, v));
            i += 12 + len;
        }
        (i == rest.len()).then_some(out)
    };
    match parse() {
        Some(stash) => {
            with_rt(|rt| rt.persist.stash = stash);
            true
        }
        None => false,
    }
}
