// Minimal DOM for running nve_dom.js under `node --test` (zero npm deps). Implements exactly the
// surface nve_dom.js uses, with browser semantics that matter for parity: lowercased + validated
// attribute names, insertion-ordered attributes, `textContent` replacing children, hierarchy
// checks, capture/bubble dispatch through the window, and synchronous `focusout` when a focused
// subtree is detached (Chrome fires blur inside the mutation).

export class FakeEvent {
  constructor(type, init = {}) {
    Object.assign(this, { bubbles: true, isComposing: false, keyCode: 0, key: "", metaKey: false, ctrlKey: false, shiftKey: false, altKey: false }, init);
    this.type = type;
    this.defaultPrevented = false;
    this.stopped = false;
  }
  preventDefault() { this.defaultPrevented = true; }
  stopPropagation() { this.stopped = true; }
}

class Target {
  constructor() { this.listeners = []; }
  addEventListener(type, fn, capture = false) { this.listeners.push({ type, fn, capture: !!capture }); }
  removeEventListener(type, fn, capture = false) {
    this.listeners = this.listeners.filter((l) => !(l.type == type && l.fn == fn && l.capture == !!capture));
  }
  fire(ev, capture) {
    for (const l of [...this.listeners]) if (l.type == ev.type && l.capture == capture && !ev.stopped) l.fn(ev);
  }
}

class Node extends Target {
  // Children live in `kids` from index `head`: detaching the first child is O(1) (V8 cannot
  // left-trim large arrays, so `shift()` would make `while (firstChild) move` quadratic).
  constructor(doc) { super(); this.ownerDocument = doc; this.parentNode = null; this.kids = []; this.head = 0; }
  get childNodes() {
    if (this.head) this.kids = this.kids.slice(this.head), (this.head = 0);
    return this.kids;
  }
  get firstChild() { return this.kids[this.head] ?? null; }
  remove() { this.parentNode?.detach(this); }
  contains(n) { for (; n; n = n.parentNode) if (n === this) return true; return false; }
  get textContent() { return this.childNodes.map((c) => c.textContent).join(""); }
}

class Text extends Node {
  constructor(doc, data) { super(doc); this.nodeType = 3; this.data = data; }
  get textContent() { return this.data; }
}

const BAD_NAME = /^$|[\s\/>="'<\0]/;

export class Element extends Node {
  constructor(doc, tag) {
    super(doc);
    this.nodeType = 1;
    this.localName = tag;
    this.attrs = new Map();
    const attrs = this.attrs; // `style` reflects the `style` attribute, like the CSSOM
    this.style = { get cssText() { return attrs.get("style") ?? ""; }, set cssText(v) { v ? attrs.set("style", v) : attrs.delete("style"); } };
    this.rect = { width: 0, height: 0 };
    // Element-specific surface exists only on the matching element, like HTMLInputElement /
    // HTMLCanvasElement: code that forgets a retagged node is no input/canvas fails here too.
    if (tag == "input") this.value = "";
    if (tag == "canvas") Object.assign(this, { width: 300, height: 150, ctx: null, getContext });
  }
  setAttribute(name, value) {
    if (BAD_NAME.test(name)) throw new Error("InvalidCharacterError: " + JSON.stringify(name));
    this.attrs.set(name.replace(/[A-Z]+/g, (c) => c.toLowerCase()), String(value));
  }
  getAttribute(name) { return this.attrs.get(name) ?? null; }
  hasAttribute(name) { return this.attrs.has(name); }
  removeAttribute(name) { this.attrs.delete(name); }
  get attributes() { return [...this.attrs].map(([name, value]) => ({ name, value })); }
  set textContent(t) {
    for (const c of [...this.childNodes]) this.detach(c);
    if (t !== "") this.insertBefore(new Text(this.ownerDocument, t), null);
  }
  get textContent() { return super.textContent; }
  // Detaching a subtree that holds focus blurs it first (synchronous focusout, bubbling).
  detach(child) {
    const doc = this.ownerDocument, active = doc.activeElement;
    if (active && child.contains(active)) {
      doc.activeElement = null;
      doc.dispatch(active, new FakeEvent("focusout"));
    }
    if (child.parentNode !== this) return;
    child.parentNode = null;
    if (this.kids[this.head] === child) this.head++;
    else this.childNodes.splice(this.childNodes.indexOf(child), 1);
  }
  insertBefore(node, ref) {
    if (node.contains(this)) throw new Error("HierarchyRequestError");
    if (ref && ref.parentNode !== this) throw new Error("NotFoundError");
    if (node === ref) return node;
    node.parentNode?.detach(node);
    const i = ref ? this.childNodes.indexOf(ref) : this.childNodes.length;
    this.childNodes.splice(i, 0, node);
    node.parentNode = this;
    return node;
  }
  appendChild(node) { return this.insertBefore(node, null); }
  append(...nodes) { for (const n of nodes) this.insertBefore(n, null); }
  replaceWith(node) {
    const p = this.parentNode;
    if (!p) return;
    p.insertBefore(node, this);
    p.detach(this);
  }
  focus() {
    const doc = this.ownerDocument;
    if (doc.activeElement === this) return;
    if (doc.activeElement) doc.dispatch(doc.activeElement, new FakeEvent("focusout"));
    doc.activeElement = this;
    doc.dispatch(this, new FakeEvent("focusin"));
  }
  getBoundingClientRect() { return this.rect; }
}

function getContext(kind) {
  return kind == "2d" ? (this.ctx ??= recordingContext()) : null;
}

// Records every call and property write of a CanvasRenderingContext2D.
function recordingContext() {
  const log = [];
  return new Proxy({ log }, {
    get: (t, k) => (k in t ? t[k] : (...args) => log.push([k, ...args])),
    set: (t, k, v) => (log.push(["=" + String(k), v]), true),
  });
}

export class Document extends Target {
  constructor() {
    super();
    this.defaultView = new Target();
    this.defaultView.devicePixelRatio = 2;
    this.activeElement = null;
    this.body = new Element(this, "body");
  }
  createElement(tag) { return new Element(this, tag.toLowerCase()); }
  createElementNS(ns, tag) { return Object.assign(new Element(this, tag), { namespaceURI: ns }); }
  // Capture from the window down, then target + bubble up to the window.
  dispatch(target, ev) {
    ev.target = target;
    const path = [];
    for (let n = target; n; n = n.parentNode) path.push(n);
    path.push(this.defaultView);
    for (let i = path.length; i-- > 1;) path[i].fire(ev, true);
    target.fire(ev, true);
    target.fire(ev, false);
    if (ev.bubbles) for (const n of path.slice(1)) n.fire(ev, false);
    return ev;
  }
}

export function makeDocument() {
  const doc = new Document();
  const container = doc.createElement("div");
  doc.body.appendChild(container);
  return { doc, container };
}
