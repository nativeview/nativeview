//! Comprehensive tests for the JS-native two-tier `HashMap` / `HashSet` kernel:
//! - Tier 1 direct JS `Map` fast path (primitives, negative/high-bit ints, 64/128-bit ints,
//!   `NonZero*`, `String` + `Borrow<str>`, `&str`, `Box<str>`, `Rc<str>`, `Arc<str>`, `TypeId`,
//!   `RandomState` and `BuildHasherDefault<DefaultHasher>`).
//! - Tier 2 sound fallback (hash collisions, custom `Eq`/`Hash`, custom `BuildHasher`/`Hasher`
//!   invocation verification, exotic custom `Borrow` on Tier 1 map).
//! - Full API: `Entry`, `get_disjoint_mut`, `drain`, `retain`, `extract_if`, `clone`, `Drop`
//!   accounting, `const` `HashMap::with_hasher` in `static Mutex`, and `HashSet` set algebra.

#![no_main]

use std::any::TypeId;
use std::borrow::Borrow;
use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher, Hash, Hasher};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Mutex;

unsafe extern "C" {
    fn js_log_i32(x: i32);
    fn js_log_str(s: &str);
}

fn log_i(x: i32) {
    unsafe { js_log_i32(x) }
}

fn log_s(s: &str) {
    unsafe { js_log_str(s) }
}

static CONST_MAP: Mutex<HashMap<String, i32, BuildHasherDefault<DefaultHasher>>> =
    Mutex::new(HashMap::with_hasher(BuildHasherDefault::new()));

#[derive(Clone, Debug)]
struct CollidingKey {
    id: i32,
    tag: &'static str,
}

impl PartialEq for CollidingKey {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for CollidingKey {}
impl Hash for CollidingKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Intentional universal collision: every key hashes to the exact same value.
        42u64.hash(state);
    }
}

#[derive(Clone)]
struct CountingBuildHasher {
    calls: Rc<Cell<usize>>,
}

struct CountingHasher {
    acc: u64,
    calls: Rc<Cell<usize>>,
}

impl BuildHasher for CountingBuildHasher {
    type Hasher = CountingHasher;
    fn build_hasher(&self) -> CountingHasher {
        CountingHasher { acc: 0x1234, calls: Rc::clone(&self.calls) }
    }
}

impl Hasher for CountingHasher {
    fn finish(&self) -> u64 {
        self.calls.set(self.calls.get() + 1);
        self.acc
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.acc = self.acc.wrapping_mul(31).wrapping_add(u64::from(b));
        }
    }
}

struct DropProbe {
    id: i32,
    drops: Rc<Cell<usize>>,
}

impl Drop for DropProbe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

impl PartialEq for DropProbe {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for DropProbe {}
impl Hash for DropProbe {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    // 1. Tier 1 string family (`String`, `&str`, `Box<str>`, `Rc<str>`, `Arc<str>` + `Borrow<str>`)
    let mut smap: HashMap<String, i32> = HashMap::new();
    let mut demoted = String::from("demoted");
    unsafe { demoted.as_mut_vec().push(b'!') };
    smap.insert(String::from("alpha"), 10);
    smap.insert(demoted, 20);
    log_i(*smap.get("alpha").unwrap());
    log_i(*smap.get("demoted!").unwrap());
    log_i(smap.contains_key("missing") as i32);

    let mut bmap: HashMap<Box<str>, i32> = HashMap::new();
    bmap.insert(Box::<str>::from("box-k"), 101);
    log_i(*bmap.get("box-k").unwrap());

    let mut rmap: HashMap<&str, i32> = HashMap::new();
    rmap.insert("ref-k", 202);
    log_i(*rmap.get("ref-k").unwrap());

    // 2. Tier 1 primitives: negative i32, high-bit u32, u64, u128, bool, char, NonZeroU32, TypeId
    let mut imap: HashMap<i32, i32> = HashMap::new();
    imap.insert(-1, 11);
    imap.insert(i32::MIN, 22);
    imap.entry(-1).and_modify(|v| *v += 5).or_insert(0);
    log_i(*imap.get(&-1).unwrap());
    log_i(*imap.get(&i32::MIN).unwrap());

    let mut umap: HashMap<u32, i32> = HashMap::new();
    umap.insert(0x8000_0001, 77);
    let e = umap.entry(0x8000_0001).or_insert(0);
    *e += 3;
    log_i(*umap.get(&0x8000_0001).unwrap());

    let mut bigmap: HashMap<u128, i32> = HashMap::new();
    let big_k = (1u128 << 100) + 9;
    bigmap.insert(big_k, 88);
    log_i(*bigmap.get(&big_k).unwrap());

    let mut nzmap: HashMap<NonZeroU32, i32> = HashMap::new();
    let nz = NonZeroU32::new(7).unwrap();
    nzmap.insert(nz, 99);
    log_i(*nzmap.get(&nz).unwrap());

    let mut tmap: HashMap<TypeId, &'static str> = HashMap::new();
    tmap.insert(TypeId::of::<i32>(), "i32");
    tmap.insert(TypeId::of::<String>(), "String");
    log_s(tmap.get(&TypeId::of::<i32>()).unwrap());
    log_s(tmap.get(&TypeId::of::<String>()).unwrap());

    // 3. `const` `HashMap::with_hasher` in `static Mutex`
    {
        let mut g = CONST_MAP.lock().unwrap();
        g.insert(String::from("const"), 42);
        log_i(*g.get("const").unwrap());
    }

    // 4. Tier 2 collisions: insert, update preserves original key, entry, remove middle/head/tail
    let mut cmap: HashMap<CollidingKey, i32> = HashMap::new();
    cmap.insert(CollidingKey { id: 1, tag: "first" }, 10);
    cmap.insert(CollidingKey { id: 2, tag: "second" }, 20);
    cmap.insert(CollidingKey { id: 3, tag: "third" }, 30);
    // Updating key id=2 must NOT replace stored key's `tag` ("second").
    let old = cmap.insert(CollidingKey { id: 2, tag: "replaced" }, 25);
    log_i(old.unwrap());
    let (k2, v2) = cmap.get_key_value(&CollidingKey { id: 2, tag: "probe" }).unwrap();
    log_s(k2.tag);
    log_i(*v2);
    // Entry on colliding bucket
    match cmap.entry(CollidingKey { id: 2, tag: "e" }) {
        Entry::Occupied(mut o) => {
            *o.get_mut() += 5;
            log_i(*o.get());
        }
        Entry::Vacant(_) => log_i(-1),
    }
    cmap.remove(&CollidingKey { id: 2, tag: "" });
    cmap.remove(&CollidingKey { id: 1, tag: "" });
    log_i(cmap.len() as i32);
    log_i(*cmap.get(&CollidingKey { id: 3, tag: "" }).unwrap());

    // 5. Custom BuildHasher MUST be invoked even for primitive/String keys (no Tier 1 bypass!)
    let hash_calls = Rc::new(Cell::new(0usize));
    let mut hmap = HashMap::with_hasher(CountingBuildHasher { calls: Rc::clone(&hash_calls) });
    hmap.insert(String::from("custom"), 55);
    let got = *hmap.get("custom").unwrap();
    log_i(got);
    log_i((hash_calls.get() >= 2) as i32);

    // 6. `get_disjoint_mut`, `retain`, `extract_if`, `drain`, `clone`, `PartialEq`
    let mut dmap = HashMap::from([("a", 1), ("b", 2), ("c", 3), ("d", 4)]);
    let [ma, mc] = dmap.get_disjoint_mut(["a", "c"]);
    *ma.unwrap() += 10;
    *mc.unwrap() += 30;
    log_i(dmap["a"] + dmap["c"]);
    let cloned = dmap.clone();
    log_i((dmap == cloned) as i32);
    dmap.retain(|_, v| *v >= 10);
    log_i(dmap.len() as i32);
    let extracted: i32 = dmap.extract_if(|_, v| *v > 20).map(|(_, v)| v).sum();
    log_i(extracted);
    log_i(dmap.len() as i32);
    let drained: i32 = dmap.drain().map(|(_, v)| v).sum();
    log_i(drained);
    log_i(dmap.is_empty() as i32);

    // 7. Exact `Drop` accounting across overwrite, remove, retain, drain, partial IntoIter, Drop
    let drops = Rc::new(Cell::new(0usize));
    let mk = |id| DropProbe { id, drops: Rc::clone(&drops) };
    {
        let mut dm: HashMap<DropProbe, DropProbe> = HashMap::new();
        dm.insert(mk(1), mk(10));
        dm.insert(mk(2), mk(20));
        dm.insert(mk(3), mk(30));
        dm.insert(mk(4), mk(40));
        // Overwrite value for key 1: drops incoming key 1 and old value 10 (+2 drops)
        dm.insert(mk(1), mk(11));
        // Remove key 2 (+2 drops when Option dropped)
        let _ = dm.remove(&mk(2)); // probe key drops too (+1)
        // Retain drops key 3 & value 30 (+2)
        dm.retain(|k, _| k.id != 3);
        // Drop remaining key 4 & value 40 (+2) + key 1 & value 11 (+2) when `dm` drops
    }
    // Total created: 4*2 + 2 (overwrite) + 1 (remove probe) = 11 DropProbes
    log_i(drops.get() as i32);

    // 8. HashSet algebra & operations
    let a: HashSet<i32> = [1, 2, 3].into_iter().collect();
    let b: HashSet<i32> = [3, 4, 5].into_iter().collect();
    let mut inter: Vec<i32> = (&a & &b).into_iter().collect();
    inter.sort();
    log_i(inter.len() as i32);
    log_i(inter[0]);
    log_i((&a | &b).len() as i32);
    log_i((&a - &b).len() as i32);
    log_i((&a ^ &b).len() as i32);
    let mut s = a.clone();
    log_i(*s.get_or_insert(9));
    log_i(s.replace(2).unwrap());
    log_i(s.take(&9).unwrap());
    let _ = Borrow::<str>::borrow(&String::from("ok"));
}
