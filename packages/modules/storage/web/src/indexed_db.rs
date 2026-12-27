//! Transactional browser `IndexedDB` implementation of [`nativeview_storage::AsyncObjectStore`]
//! via zero-`web-sys` `wasm_bindgen(inline_js)` using native binary `Uint8Array` keys & values,
//! with automatic [`nativeview_storage::MemoryObjectStore`] fallback on non-`wasm32` hosts.

use nativeview_storage::{
    validate_namespace, AsyncObjectStore, StorageEntry, StorageError, StorageFuture,
    StorageWriteOp, StoreWriteOp,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::MemoryObjectStore;

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use js_sys::{Array, Promise, Uint8Array};
    use nativeview_storage::{
        prefix_upper_bound, validate_batch, validate_key, validate_multi_batch, validate_namespace,
        validate_value, StorageEntry, StorageError, StorageFuture, StorageWriteOp, StoreWriteOp,
        MAX_BATCH_OPS, MAX_KEY_LEN,
    };
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;

    #[wasm_bindgen(inline_js = r#"
const conns = new Map();
const dbChains = new Map();
const handleInFlight = new Map();
const closedHandles = new Set();
let nextHandle = 1;
const classify = (e) => {
  const n = (e && typeof e.name === "string") ? e.name : "";
  const m = (e && typeof e.message === "string") ? e.message : String(e);
  if (n === "QuotaExceededError" || n === "NS_ERROR_DOM_QUOTA_REACHED") return ["quota", m];
  if (n === "SecurityError" || n === "InvalidStateError") return ["unavailable", m];
  if (n === "DataError" || n === "NotFoundError") return ["invalid", m];
  if (n === "NvCorruptError") return ["corrupt", m];
  return ["io", m];
};
const fail = (e) => [false, ...classify(e)];
const corruptErr = (m) => { const e = new Error(m); e.name = "NvCorruptError"; return e; };
const toU8Strict = (v) => {
  if (v === null || v === undefined) return null;
  if (v instanceof Uint8Array) return v;
  if (v instanceof ArrayBuffer) return new Uint8Array(v);
  if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
  throw corruptErr("unexpected non-binary IndexedDB value type");
};
const copyOnce = (u) => { const o = new Uint8Array(u.byteLength); o.set(u); return o; };
const reqP = (r) => new Promise((res, rej) => { r.onsuccess = () => res(r.result); r.onerror = () => rej(r.error || new Error("indexedDB request failed")); });
const txP = (t) => new Promise((res, rej) => { t.oncomplete = () => res(); t.onabort = () => rej(t.error || new Error("indexedDB aborted")); t.onerror = () => rej(t.error || new Error("indexedDB error")); });
function getFactory() {
  const f = (globalThis.window && globalThis.window.indexedDB) || globalThis.indexedDB;
  if (!f || typeof f.open !== "function") {
    const err = new Error("indexedDB is not available in this environment");
    err.name = "SecurityError";
    throw err;
  }
  return f;
}
function openVer(factory, dbName, version, stores) {
  return new Promise((res, rej) => {
    let settled = false;
    let req;
    try { req = version === undefined ? factory.open(dbName) : factory.open(dbName, version); } catch (e) { rej(e); return; }
    req.onupgradeneeded = () => { for (const s of stores) if (!req.result.objectStoreNames.contains(s)) req.result.createObjectStore(s); };
    req.onblocked = () => {
      if (!settled) { settled = true; rej(new DOMException("indexedDB upgrade blocked", "InvalidStateError")); }
    };
    req.onerror = () => {
      if (!settled) { settled = true; rej(req.error || new Error("indexedDB open failed")); }
    };
    req.onsuccess = () => {
      if (settled) { try { req.result.close(); } catch {} return; }
      settled = true;
      res(req.result);
    };
  });
}
function closeAllForDb(dbName) {
  for (const [h, db] of Array.from(conns.entries())) {
    if (db.name === dbName) {
      conns.delete(h);
      try { db.close(); } catch {}
    }
  }
}
function ensureDb(handle, dbName, needed) {
  handleInFlight.set(handle, (handleInFlight.get(handle) || 0) + 1);
  // Serialize opens and schema upgrades per database name so competing handles requesting
  // distinct stores coordinate cleanly without VersionError or missed object stores.
  const prev = dbChains.get(dbName) || Promise.resolve();
  const next = prev.catch(() => {}).then(async () => {
    const factory = getFactory();
    for (let attempt = 0; attempt < 6; attempt++) {
      if (closedHandles.has(handle)) {
        throw new DOMException("indexedDB handle is closed", "InvalidStateError");
      }
      let db = conns.get(handle) || null;
      if (db && needed.every((s) => db.objectStoreNames.contains(s))) {
        return db;
      }
      let targetVer = undefined;
      if (db) {
        targetVer = db.version + 1;
        closeAllForDb(dbName);
        db = null;
      }
      try {
        db = await openVer(factory, dbName, targetVer, needed);
      } catch (err) {
        if (err && err.name === "VersionError" && attempt + 1 < 6) continue;
        throw err;
      }
      if (!needed.every((s) => db.objectStoreNames.contains(s))) {
        const nextVer = db.version + 1;
        try { db.close(); } catch {}
        closeAllForDb(dbName);
        try {
          db = await openVer(factory, dbName, nextVer, needed);
        } catch (err) {
          if (err && err.name === "VersionError" && attempt + 1 < 6) continue;
          throw err;
        }
      }
      if (closedHandles.has(handle)) {
        try { db.close(); } catch {}
        throw new DOMException("indexedDB handle closed during open", "InvalidStateError");
      }
      if (needed.every((s) => db.objectStoreNames.contains(s))) {
        db.onversionchange = () => { try { db.close(); } catch {} if (conns.get(handle) === db) conns.delete(handle); };
        conns.set(handle, db);
        return db;
      }
      try { db.close(); } catch {}
    }
    throw new DOMException("indexedDB schema upgrade did not converge", "InvalidStateError");
  });
  const tracked = next.finally(() => {
    if (dbChains.get(dbName) === tracked) dbChains.delete(dbName);
    const rem = (handleInFlight.get(handle) || 1) - 1;
    if (rem <= 0) {
      handleInFlight.delete(handle);
      closedHandles.delete(handle);
    } else {
      handleInFlight.set(handle, rem);
    }
  });
  tracked.catch(() => {});
  dbChains.set(dbName, tracked);
  return next;
}
export function nvIdbAllocHandle() { return nextHandle++; }
export function nvIdbClose(h) {
  const db = conns.get(h);
  if (db) { conns.delete(h); try { db.close(); } catch {} }
  if (handleInFlight.has(h)) closedHandles.add(h);
}
export function nvIdbActiveConnections() { return conns.size >>> 0; }
export async function nvIdbDeleteDb(dbName) {
  try {
    const f = getFactory();
    closeAllForDb(dbName);
    await new Promise((res, rej) => {
      let settled = false;
      const r = f.deleteDatabase(dbName);
      r.onsuccess = () => { if (!settled) { settled = true; res(); } };
      r.onerror = () => { if (!settled) { settled = true; rej(r.error || new Error("deleteDatabase failed")); } };
      r.onblocked = () => { if (!settled) { settled = true; rej(new DOMException("indexedDB deleteDatabase blocked", "InvalidStateError")); } };
    });
    return [true, null, ""];
  } catch (e) { return fail(e); }
}
export function nvIdbGet(h, dbName, store, keyView) {
  // Single copy out of WASM linear memory synchronously before first await.
  const k = copyOnce(keyView);
  return (async () => {
    try {
      const db = await ensureDb(h, dbName, [store]);
      const tx = db.transaction([store], "readonly");
      const done = txP(tx);
      let val;
      try { val = await reqP(tx.objectStore(store).get(k)); } catch (err) { done.catch(() => {}); throw err; }
      await done;
      return [true, toU8Strict(val), ""];
    } catch (e) { return fail(e); }
  })();
}
export function nvIdbPut(h, dbName, store, keyView, valView) {
  const k = copyOnce(keyView);
  const v = copyOnce(valView);
  return (async () => {
    try {
      const db = await ensureDb(h, dbName, [store]);
      const tx = db.transaction([store], "readwrite");
      const done = txP(tx);
      try { tx.objectStore(store).put(v, k); } catch (err) { done.catch(() => {}); try { tx.abort(); } catch {} throw err; }
      await done;
      return [true, null, ""];
    } catch (e) { return fail(e); }
  })();
}
export function nvIdbDelete(h, dbName, store, keyView) {
  const k = copyOnce(keyView);
  return (async () => {
    try {
      const db = await ensureDb(h, dbName, [store]);
      const tx = db.transaction([store], "readwrite");
      const done = txP(tx);
      const os = tx.objectStore(store);
      let existed = false;
      try {
        existed = (await reqP(os.count(k))) > 0;
        if (existed) os.delete(k);
      } catch (err) { done.catch(() => {}); try { tx.abort(); } catch {} throw err; }
      await done;
      return [true, existed, ""];
    } catch (e) { return fail(e); }
  })();
}
export async function nvIdbClear(h, dbName, store) {
  try {
    const db = await ensureDb(h, dbName, [store]);
    const tx = db.transaction([store], "readwrite");
    const done = txP(tx);
    try { tx.objectStore(store).clear(); } catch (err) { done.catch(() => {}); try { tx.abort(); } catch {} throw err; }
    await done;
    return [true, null, ""];
  } catch (e) { return fail(e); }
}
export async function nvIdbCount(h, dbName, store) {
  try {
    const db = await ensureDb(h, dbName, [store]);
    const tx = db.transaction([store], "readonly");
    const done = txP(tx);
    let n;
    try { n = await reqP(tx.objectStore(store).count()); } catch (err) { done.catch(() => {}); throw err; }
    await done;
    return [true, Number(n), ""];
  } catch (e) { return fail(e); }
}
export function nvIdbScanRange(h, dbName, store, startView, endView, limit) {
  const lo = startView ? copyOnce(startView) : null;
  const hi = endView ? copyOnce(endView) : null;
  return (async () => {
    try {
      const db = await ensureDb(h, dbName, [store]);
      const tx = db.transaction([store], "readonly");
      const done = txP(tx);
      const os = tx.objectStore(store);
      const range = lo && hi ? IDBKeyRange.bound(lo, hi, false, true) : lo ? IDBKeyRange.lowerBound(lo, false) : hi ? IDBKeyRange.upperBound(hi, true) : null;
      const out = [];
      try {
        await new Promise((res, rej) => {
          const r = os.openCursor(range);
          r.onerror = () => rej(r.error || new Error("indexedDB cursor failed"));
          r.onsuccess = () => {
            const c = r.result;
            if (!c || out.length >= limit) { res(); return; }
            try {
              const kb = toU8Strict(c.key), vb = toU8Strict(c.value);
              if (!kb || !vb) throw corruptErr("unexpected null IndexedDB cursor key/value");
              out.push([kb, vb]);
              if (out.length >= limit) res(); else c.continue();
            } catch (err) { rej(err); }
          };
        });
      } catch (err) { done.catch(() => {}); try { tx.abort(); } catch {} throw err; }
      await done;
      return [true, out, ""];
    } catch (e) { return fail(e); }
  })();
}
export function nvIdbCommitMulti(h, dbName, stores, ops) {
  // Rust passes exact-length standalone Uint8Array payloads (zero detached-view hazard, single copy).
  return (async () => {
    try {
      const db = await ensureDb(h, dbName, stores);
      const tx = db.transaction(stores, "readwrite");
      const done = txP(tx);
      try {
        for (const op of ops) {
          const os = tx.objectStore(op[0]);
          if (op[1] === 1) os.put(op[3], op[2]); else os.delete(op[2]);
        }
      } catch (err) { done.catch(() => {}); try { tx.abort(); } catch {} throw err; }
      await done;
      return [true, null, ""];
    } catch (e) { return fail(e); }
  })();
}
"#)]
    extern "C" {
        #[wasm_bindgen(js_name = nvIdbAllocHandle)]
        pub(super) fn nv_idb_alloc_handle() -> u32;
        #[wasm_bindgen(js_name = nvIdbClose)]
        pub(super) fn nv_idb_close(handle: u32);
        #[wasm_bindgen(js_name = nvIdbActiveConnections)]
        pub(super) fn nv_idb_active_connections() -> u32;
        #[wasm_bindgen(js_name = nvIdbDeleteDb)]
        fn nv_idb_delete_db(db_name: &str) -> Promise;
        #[wasm_bindgen(js_name = nvIdbGet)]
        fn nv_idb_get(handle: u32, db_name: &str, store: &str, key: &[u8]) -> Promise;
        #[wasm_bindgen(js_name = nvIdbPut)]
        fn nv_idb_put(handle: u32, db_name: &str, store: &str, key: &[u8], val: &[u8]) -> Promise;
        #[wasm_bindgen(js_name = nvIdbDelete)]
        fn nv_idb_delete(handle: u32, db_name: &str, store: &str, key: &[u8]) -> Promise;
        #[wasm_bindgen(js_name = nvIdbClear)]
        fn nv_idb_clear(handle: u32, db_name: &str, store: &str) -> Promise;
        #[wasm_bindgen(js_name = nvIdbCount)]
        fn nv_idb_count(handle: u32, db_name: &str, store: &str) -> Promise;
        #[wasm_bindgen(js_name = nvIdbScanRange)]
        fn nv_idb_scan_range(handle: u32, db_name: &str, store: &str, start: Option<&[u8]>, end: Option<&[u8]>, limit: u32) -> Promise;
        #[wasm_bindgen(js_name = nvIdbCommitMulti)]
        fn nv_idb_commit_multi(handle: u32, db_name: &str, stores: Array, ops: Array) -> Promise;
    }

    type SettleClosures = (Closure<dyn FnMut(JsValue)>, Closure<dyn FnMut(JsValue)>);

    struct PromiseState {
        result: Option<Result<JsValue, JsValue>>,
        waker: Option<Waker>,
        cancelled: bool,
        /// Self-owned until settlement so dropping `JsPromiseFuture` mid-flight never frees a
        /// JS closure still registered on `Promise.then2` (zero UAF, zero leak).
        closures: Option<SettleClosures>,
    }

    struct JsPromiseFuture {
        state: Rc<RefCell<PromiseState>>,
    }

    impl JsPromiseFuture {
        fn new(promise: Promise) -> Self {
            let state = Rc::new(RefCell::new(PromiseState {
                result: None,
                waker: None,
                cancelled: false,
                closures: None,
            }));
            let settle = |st_rc: Rc<RefCell<PromiseState>>, outcome: Result<JsValue, JsValue>| {
                let (waker, dropped_closures) = {
                    let mut st = st_rc.borrow_mut();
                    let cls = st.closures.take();
                    if st.cancelled {
                        (None, cls)
                    } else {
                        st.result = Some(outcome);
                        (st.waker.take(), cls)
                    }
                };
                drop(dropped_closures);
                if let Some(w) = waker { w.wake(); }
            };
            let s1 = Rc::clone(&state);
            let on_resolve = Closure::once(move |v: JsValue| settle(s1, Ok(v)));
            let s2 = Rc::clone(&state);
            let on_reject = Closure::once(move |e: JsValue| settle(s2, Err(e)));
            let _ = promise.then2(&on_resolve, &on_reject);
            state.borrow_mut().closures = Some((on_resolve, on_reject));
            Self { state }
        }
    }

    impl Drop for JsPromiseFuture {
        fn drop(&mut self) {
            let mut st = self.state.borrow_mut();
            st.cancelled = true;
            st.waker = None;
        }
    }

    impl Future for JsPromiseFuture {
        type Output = Result<JsValue, JsValue>;
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let mut st = self.state.borrow_mut();
            if let Some(res) = st.result.take() { Poll::Ready(res) } else { st.waker = Some(cx.waker().clone()); Poll::Pending }
        }
    }

    fn decode_idb_error(arr: &Array) -> StorageError {
        let kind = arr.get(1).as_string().unwrap_or_default();
        let msg = arr.get(2).as_string().unwrap_or_else(|| "browser IndexedDB operation failed".to_owned());
        match kind.as_str() {
            "quota" => StorageError::QuotaExceeded(msg),
            "unavailable" => StorageError::Unavailable(msg),
            "invalid" => StorageError::InvalidArg(msg),
            "corrupt" => StorageError::Corrupt(msg),
            _ => StorageError::Io(msg),
        }
    }

    async fn await_tuple(promise: Promise) -> Result<Array, StorageError> {
        let val = JsPromiseFuture::new(promise).await.map_err(|err| StorageError::Io(format!("{err:?}")))?;
        let arr: Array = val.unchecked_into();
        if arr.get(0).as_bool().unwrap_or(false) { Ok(arr) } else { Err(decode_idb_error(&arr)) }
    }

    pub(super) fn delete_db(db_name: &str) -> StorageFuture<'static, Result<(), StorageError>> {
        if let Err(e) = validate_namespace(db_name) { return StorageFuture::ready(Err(e)); }
        let p = nv_idb_delete_db(db_name);
        StorageFuture::pending(async move { await_tuple(p).await.map(|_| ()) })
    }

    pub(super) fn get(h: u32, db: &str, store: &str, key: &[u8]) -> StorageFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        if let Err(e) = validate_namespace(store).and_then(|()| validate_key(key)) { return StorageFuture::ready(Err(e)); }
        let p = nv_idb_get(h, db, store, key);
        StorageFuture::pending(async move {
            let arr = await_tuple(p).await?;
            let val = arr.get(1);
            if val.is_null() || val.is_undefined() { Ok(None) } else { Ok(Some(val.unchecked_into::<Uint8Array>().to_vec())) }
        })
    }

    pub(super) fn put(h: u32, db: &str, store: &str, key: &[u8], value: &[u8]) -> StorageFuture<'static, Result<(), StorageError>> {
        if let Err(e) = validate_namespace(store).and_then(|()| validate_key(key)).and_then(|()| validate_value(value)) {
            return StorageFuture::ready(Err(e));
        }
        let p = nv_idb_put(h, db, store, key, value);
        StorageFuture::pending(async move { await_tuple(p).await.map(|_| ()) })
    }

    pub(super) fn delete(h: u32, db: &str, store: &str, key: &[u8]) -> StorageFuture<'static, Result<bool, StorageError>> {
        if let Err(e) = validate_namespace(store).and_then(|()| validate_key(key)) { return StorageFuture::ready(Err(e)); }
        let p = nv_idb_delete(h, db, store, key);
        StorageFuture::pending(async move { Ok(await_tuple(p).await?.get(1).as_bool().unwrap_or(false)) })
    }

    pub(super) fn clear(h: u32, db: &str, store: &str) -> StorageFuture<'static, Result<(), StorageError>> {
        if let Err(e) = validate_namespace(store) { return StorageFuture::ready(Err(e)); }
        let p = nv_idb_clear(h, db, store);
        StorageFuture::pending(async move { await_tuple(p).await.map(|_| ()) })
    }

    pub(super) fn count(h: u32, db: &str, store: &str) -> StorageFuture<'static, Result<u64, StorageError>> {
        if let Err(e) = validate_namespace(store) { return StorageFuture::ready(Err(e)); }
        let p = nv_idb_count(h, db, store);
        StorageFuture::pending(async move { Ok(await_tuple(p).await?.get(1).as_f64().unwrap_or(0.0).max(0.0) as u64) })
    }

    pub(super) fn scan_range(
        h: u32,
        db: &str,
        store: &str,
        start: Option<&[u8]>,
        end: Option<&[u8]>,
        limit: u32,
    ) -> StorageFuture<'static, Result<Vec<StorageEntry>, StorageError>> {
        if let Err(e) = validate_namespace(store) { return StorageFuture::ready(Err(e)); }
        if start.is_some_and(|s| s.len() > MAX_KEY_LEN) || end.is_some_and(|e| e.len() > MAX_KEY_LEN) {
            return StorageFuture::ready(Err(StorageError::InvalidArg("range bound exceeds MAX_KEY_LEN".into())));
        }
        let cap = (limit as usize).min(MAX_BATCH_OPS) as u32;
        if cap == 0 || matches!((start, end), (Some(s), Some(e)) if s >= e) {
            return StorageFuture::ready(Ok(Vec::new()));
        }
        let p = nv_idb_scan_range(h, db, store, start, end, cap);
        StorageFuture::pending(async move {
            let arr = await_tuple(p).await?;
            let raw: Array = arr.get(1).unchecked_into();
            let mut out = Vec::with_capacity(raw.length() as usize);
            for i in 0..raw.length() {
                let pair: Array = raw.get(i).unchecked_into();
                out.push(StorageEntry {
                    key: pair.get(0).unchecked_into::<Uint8Array>().to_vec(),
                    value: pair.get(1).unchecked_into::<Uint8Array>().to_vec(),
                });
            }
            Ok(out)
        })
    }

    pub(super) fn scan_prefix(h: u32, db: &str, store: &str, prefix: &[u8], limit: u32) -> StorageFuture<'static, Result<Vec<StorageEntry>, StorageError>> {
        if let Err(e) = validate_namespace(store) { return StorageFuture::ready(Err(e)); }
        if prefix.len() > MAX_KEY_LEN {
            return StorageFuture::ready(Err(StorageError::InvalidArg("storage prefix exceeds MAX_KEY_LEN".into())));
        }
        let upper = prefix_upper_bound(prefix);
        let start = (!prefix.is_empty()).then_some(prefix);
        scan_range(h, db, store, start, upper.as_deref(), limit)
    }

    pub(super) fn commit_batch(h: u32, db: &str, store: &str, ops: &[StorageWriteOp]) -> StorageFuture<'static, Result<(), StorageError>> {
        if let Err(e) = validate_namespace(store).and_then(|()| validate_batch(ops)) { return StorageFuture::ready(Err(e)); }
        if ops.is_empty() { return StorageFuture::ready(Ok(())); }
        let js_ops = Array::new_with_length(ops.len() as u32);
        let store_js = JsValue::from_str(store);
        for (i, op) in ops.iter().enumerate() {
            let entry = Array::new();
            entry.push(&store_js);
            match op {
                StorageWriteOp::Put { key, value } => {
                    entry.push(&JsValue::from_f64(1.0));
                    entry.push(&Uint8Array::from(key.as_slice()));
                    entry.push(&Uint8Array::from(value.as_slice()));
                }
                StorageWriteOp::Delete { key } => {
                    entry.push(&JsValue::from_f64(0.0));
                    entry.push(&Uint8Array::from(key.as_slice()));
                }
            }
            js_ops.set(i as u32, entry.into());
        }
        let js_stores = Array::of1(&store_js);
        let p = nv_idb_commit_multi(h, db, js_stores, js_ops);
        StorageFuture::pending(async move { await_tuple(p).await.map(|_| ()) })
    }

    pub(super) fn commit_multi(h: u32, db: &str, ops: &[StoreWriteOp]) -> StorageFuture<'static, Result<(), StorageError>> {
        if let Err(e) = validate_multi_batch(ops) { return StorageFuture::ready(Err(e)); }
        if ops.is_empty() { return StorageFuture::ready(Ok(())); }
        let mut stores: Vec<&str> = Vec::new();
        for op in ops {
            let s = match op {
                StoreWriteOp::Put { store, .. } | StoreWriteOp::Delete { store, .. } => store.as_str(),
            };
            if !stores.contains(&s) { stores.push(s); }
        }
        let js_stores = Array::new_with_length(stores.len() as u32);
        for (i, s) in stores.iter().enumerate() { js_stores.set(i as u32, JsValue::from_str(s)); }
        let js_ops = Array::new_with_length(ops.len() as u32);
        for (i, op) in ops.iter().enumerate() {
            let entry = Array::new();
            match op {
                StoreWriteOp::Put { store, key, value } => {
                    entry.push(&JsValue::from_str(store));
                    entry.push(&JsValue::from_f64(1.0));
                    entry.push(&Uint8Array::from(key.as_slice()));
                    entry.push(&Uint8Array::from(value.as_slice()));
                }
                StoreWriteOp::Delete { store, key } => {
                    entry.push(&JsValue::from_str(store));
                    entry.push(&JsValue::from_f64(0.0));
                    entry.push(&Uint8Array::from(key.as_slice()));
                }
            }
            js_ops.set(i as u32, entry.into());
        }
        let p = nv_idb_commit_multi(h, db, js_stores, js_ops);
        StorageFuture::pending(async move { await_tuple(p).await.map(|_| ()) })
    }
}

/// Portable browser `IndexedDB` [`AsyncObjectStore`] backed by native `globalThis.indexedDB` on
/// `wasm32` and [`nativeview_storage::MemoryObjectStore`] on native hosts.
pub struct BrowserIndexedDb {
    db_name: String,
    #[cfg(target_arch = "wasm32")]
    handle: u32,
    #[cfg(not(target_arch = "wasm32"))]
    inner: MemoryObjectStore,
}

impl BrowserIndexedDb {
    pub fn open(db_name: impl Into<String>) -> Result<Self, StorageError> {
        let db_name = db_name.into();
        validate_namespace(&db_name)?;
        #[cfg(target_arch = "wasm32")]
        { Ok(Self { db_name, handle: wasm::nv_idb_alloc_handle() }) }
        #[cfg(not(target_arch = "wasm32"))]
        { Ok(Self { inner: MemoryObjectStore::new(db_name.clone())?, db_name }) }
    }

    pub fn close(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm::nv_idb_close(self.handle);
    }

    #[must_use]
    pub fn active_connection_count() -> usize {
        #[cfg(target_arch = "wasm32")] { wasm::nv_idb_active_connections() as usize }
        #[cfg(not(target_arch = "wasm32"))] { 0 }
    }

    pub fn delete_database(db_name: &str) -> StorageFuture<'static, Result<(), StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::delete_db(db_name) }
        #[cfg(not(target_arch = "wasm32"))] { StorageFuture::ready(validate_namespace(db_name)) }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for BrowserIndexedDb {
    fn drop(&mut self) { wasm::nv_idb_close(self.handle); }
}

impl AsyncObjectStore for BrowserIndexedDb {
    fn db_name(&self) -> &str { &self.db_name }

    fn get<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<Option<Vec<u8>>, StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::get(self.handle, &self.db_name, store, key) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.get(store, key) }
    }

    fn put<'a>(&'a self, store: &'a str, key: &'a [u8], value: &'a [u8]) -> StorageFuture<'a, Result<(), StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::put(self.handle, &self.db_name, store, key, value) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.put(store, key, value) }
    }

    fn delete<'a>(&'a self, store: &'a str, key: &'a [u8]) -> StorageFuture<'a, Result<bool, StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::delete(self.handle, &self.db_name, store, key) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.delete(store, key) }
    }

    fn clear<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<(), StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::clear(self.handle, &self.db_name, store) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.clear(store) }
    }

    fn count<'a>(&'a self, store: &'a str) -> StorageFuture<'a, Result<u64, StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::count(self.handle, &self.db_name, store) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.count(store) }
    }

    fn scan_prefix<'a>(&'a self, store: &'a str, prefix: &'a [u8], limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::scan_prefix(self.handle, &self.db_name, store, prefix, limit) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.scan_prefix(store, prefix, limit) }
    }

    fn get_range<'a>(&'a self, store: &'a str, start: Option<&'a [u8]>, end: Option<&'a [u8]>, limit: u32) -> StorageFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::scan_range(self.handle, &self.db_name, store, start, end, limit) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.get_range(store, start, end, limit) }
    }

    fn commit_batch<'a>(&'a self, store: &'a str, ops: &'a [StorageWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::commit_batch(self.handle, &self.db_name, store, ops) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.commit_batch(store, ops) }
    }

    fn commit_multi_batch<'a>(&'a self, ops: &'a [StoreWriteOp]) -> StorageFuture<'a, Result<(), StorageError>> {
        #[cfg(target_arch = "wasm32")] { wasm::commit_multi(self.handle, &self.db_name, ops) }
        #[cfg(not(target_arch = "wasm32"))] { self.inner.commit_multi_batch(ops) }
    }
}
