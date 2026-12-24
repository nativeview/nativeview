/** In-memory browser API fakes for the `web/js` node tests. */

// The class browsers expose next to OPFS; the host requires `createWritable` on it.
globalThis.FileSystemFileHandle ??= class {
  createWritable() {}
};

export function domError(name, message = name) {
  return new DOMException(message, name);
}

export function withGlobals(overrides, fn) {
  const saved = new Map();
  for (const [key, val] of Object.entries(overrides)) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    if (val === undefined) {
      delete globalThis[key];
    } else {
      Object.defineProperty(globalThis, key, {
        configurable: true,
        writable: true,
        value: val,
      });
    }
  }
  return Promise.resolve()
    .then(fn)
    .finally(() => {
      for (const [key, desc] of saved.entries()) {
        if (desc) {
          Object.defineProperty(globalThis, key, desc);
        } else {
          delete globalThis[key];
        }
      }
    });
}

export function makeFakeFileHandle(name, initialBytes = new Uint8Array(), opts = {}) {
  let bytes = new Uint8Array(initialBytes);
  let removed = false;
  const handle = {
    kind: 'file',
    name,
    getBytes: () => bytes,
    isRemoved: () => removed,
    async getFile() {
      if (opts.readError) throw opts.readError;
      if (removed) throw domError('NotFoundError', 'file removed');
      return {
        name,
        async arrayBuffer() {
          return bytes.slice().buffer;
        },
      };
    },
    async createWritable() {
      if (opts.writeError) throw opts.writeError;
      let staged = new Uint8Array();
      return {
        async write(data) {
          staged = new Uint8Array(data);
        },
        async close() {
          bytes = staged;
        },
        async abort() {},
      };
    },
  };
  if (opts.removable !== false) {
    handle.remove = async () => {
      removed = true;
    };
  }
  if (opts.queryPermission) {
    handle.queryPermission = opts.queryPermission;
  }
  if (opts.requestPermission) {
    handle.requestPermission = opts.requestPermission;
  }
  return handle;
}

export function makeFakeDirectoryHandle(name = 'root') {
  const dirs = new Map();
  const files = new Map();
  return {
    kind: 'directory',
    name,
    async getDirectoryHandle(child, { create = false } = {}) {
      if (files.has(child)) throw domError('TypeMismatchError', `${child} is a file`);
      let sub = dirs.get(child);
      if (!sub) {
        if (!create) throw domError('NotFoundError', `missing dir ${child}`);
        sub = makeFakeDirectoryHandle(child);
        dirs.set(child, sub);
      }
      return sub;
    },
    async getFileHandle(child, { create = false } = {}) {
      if (dirs.has(child)) throw domError('TypeMismatchError', `${child} is a directory`);
      let fh = files.get(child);
      if (!fh) {
        if (!create) throw domError('NotFoundError', `missing file ${child}`);
        fh = makeFakeFileHandle(child);
        files.set(child, fh);
      }
      return fh;
    },
    async removeEntry(child) {
      if (files.delete(child) || dirs.delete(child)) return;
      throw domError('NotFoundError', `missing entry ${child}`);
    },
  };
}

/** In-memory IndexedDB with the parts `GrantStore` uses. `failNextCommit(err)` aborts one transaction. */
export function makeFakeIndexedDb() {
  const map = new Map();
  let created = false;
  let commitError = null;
  const connections = [];
  return {
    map,
    connections,
    failNextCommit(err) {
      commitError = err;
    },
    open() {
      const req = {};
      queueMicrotask(() => {
        const db = {
          closed: false,
          createObjectStore() {
            created = true;
          },
          close() {
            db.closed = true;
          },
          transaction() {
            if (db.closed) throw domError('InvalidStateError', 'connection is closing');
            const tx = { error: null };
            const run = (op) => {
              const r = {};
              queueMicrotask(() => {
                if (commitError) {
                  tx.error = commitError;
                  commitError = null;
                  tx.onabort();
                  return;
                }
                r.result = op();
                tx.oncomplete();
              });
              return r;
            };
            tx.objectStore = () => ({
              put: (val, key) => run(() => (map.set(key, val), key)),
              get: (key) => run(() => map.get(key)),
              delete: (key) => run(() => void map.delete(key)),
            });
            return tx;
          },
        };
        connections.push(db);
        req.result = db;
        if (!created) req.onupgradeneeded();
        req.onsuccess();
      });
      return req;
    },
  };
}

export function makeFakeDocument() {
  const appended = [];
  const created = [];
  const doc = {
    body: {
      appendChild(el) {
        appended.push(el);
        el.parentNode = doc.body;
      },
      removeChild(el) {
        const idx = appended.indexOf(el);
        if (idx >= 0) appended.splice(idx, 1);
        el.parentNode = null;
      },
    },
    appended,
    created,
    createElement(tag) {
      const listeners = new Map();
      const el = {
        tagName: tag.toUpperCase(),
        style: {},
        attrs: {},
        clicked: false,
        files: [],
        ...(tag === 'input' && { webkitdirectory: false }),
        parentNode: null,
        setAttribute(k, v) {
          el.attrs[k] = v;
        },
        addEventListener(type, fn) {
          listeners.set(type, fn);
        },
        removeEventListener(type, fn) {
          if (listeners.get(type) === fn) listeners.delete(type);
        },
        dispatch(type) {
          listeners.get(type)?.({ type });
        },
        click() {
          el.clicked = true;
          el.onClick?.(el);
        },
        remove() {
          if (el.parentNode) el.parentNode.removeChild(el);
        },
      };
      created.push(el);
      return el;
    },
  };
  return doc;
}
