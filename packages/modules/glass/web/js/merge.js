// Merge the material only. Descendants, hit targets and focus rings stay in
// their original stacking contexts. The browser does the convolution.
const motionEvents = ['transitionrun', 'transitionend', 'transitioncancel'];
const surfaces = new WeakMap();
const layers = new WeakSet();
const markers = new WeakMap();
const styles = new WeakMap();
const containers = new WeakMap();
const liveGroups = new Set();
const scrollTargets = new Map();

function shadowContains(ancestor, node) {
  if (!(ancestor instanceof Node) || !(node instanceof Node)) return false;
  let cur = node;
  while (cur) {
    if (ancestor.contains(cur)) return true;
    const root = cur.getRootNode();
    cur = root instanceof ShadowRoot ? root.host : null;
  }
  return false;
}

function scrollTargetsFor(root) {
  const targets = [window];
  let cur = root.getRootNode();
  while (cur instanceof ShadowRoot) {
    targets.push(cur);
    cur = cur.host.getRootNode();
  }
  return targets;
}

function onAnyScroll(event) {
  const target = event.target;
  for (const group of liveGroups) {
    if (
      target === document ||
      target === window ||
      target === group.root ||
      shadowContains(target, group.root) ||
      shadowContains(group.root, target)
    ) {
      group.schedule();
    }
  }
}

function attachScrollTargets(group) {
  group.scrollTargets = scrollTargetsFor(group.root);
  for (const target of group.scrollTargets) {
    const count = scrollTargets.get(target) ?? 0;
    if (count === 0) target.addEventListener('scroll', onAnyScroll, { capture: true, passive: true });
    scrollTargets.set(target, count + 1);
  }
}

function detachScrollTargets(group) {
  if (!group.scrollTargets) return;
  for (const target of group.scrollTargets) {
    const next = (scrollTargets.get(target) ?? 1) - 1;
    if (next <= 0) {
      scrollTargets.delete(target);
      target.removeEventListener('scroll', onAnyScroll, { capture: true });
    } else {
      scrollTargets.set(target, next);
    }
  }
  group.scrollTargets = null;
}

function installStyle(root) {
  if (styles.has(root)) return;
  const style = document.createElement('style');
  style.dataset.nvGlass = '';
  style.textContent = rules + ':where([data-nv-glass-root]){position:relative;isolation:isolate}';
  (root.head ?? root).append(style);
  styles.set(root, style);
}

function detachLens(marker) {
  marker.member?.removeAttribute('data-nv-glass-lens');
  marker.lens?.remove();
  marker.lens = null;
  const rule = marker.lensRule;
  if (!rule) return;
  const sheet = rule.parentStyleSheet;
  if (sheet) {
    const index = Array.prototype.indexOf.call(sheet.cssRules, rule);
    if (index >= 0) sheet.deleteRule(index);
  }
  marker.lensRule = null;
}

function syncLens(marker, active) {
  const member = marker?.member;
  if (!member) return;
  if (!active || !marker.markup) {
    if (marker.lens) detachLens(marker);
    return;
  }
  if (marker.lens) return;
  const sheet = styles.get(member.getRootNode())?.sheet;
  if (!sheet) return;
  // The renderer replaces the complete style attribute on unrelated commits.
  // Keep the marker's scoped URL in the root stylesheet, outside that attribute.
  const id = CSS.escape(marker.filterId);
  const index = sheet.insertRule(
    `[data-nv-glass-lens="${id}"]{--nv-glass-lens:url(#${id})}`,
    sheet.cssRules.length,
  );
  marker.lensRule = sheet.cssRules[index];
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.style.cssText = 'position:absolute;width:0;height:0;pointer-events:none;';
  svg.innerHTML = marker.markup;
  marker.append(svg);
  marker.lens = svg;
  member.setAttribute('data-nv-glass-lens', marker.filterId);
}

const rules = `
:where([data-nv-glass-member]) { --nv-glass-lens:initial }
[data-nv-glass-merged] {
  --nv-glass-lens:initial!important;
  background-color:transparent!important; box-shadow:none!important;
  backdrop-filter:none!important; -webkit-backdrop-filter:none!important;
}
@media (prefers-reduced-motion:reduce) {
  [data-nv-glass-interactive] { transition:none!important }
}`;

export function mask(shapes, width, height, spacing, left = 0, top = 0) {
  let rects = '';
  let sigma = spacing / 2.7;
  for (const shape of shapes) {
    const { x, y, w, h, r } = shape;
    rects += `<rect x="${x - left}" y="${y - top}" width="${w}" height="${h}" rx="${r}"/>`;
    sigma = Math.min(sigma, Math.min(w, h) / 4);
  }
  // At 50% coverage two parallel edges meet at a gap of 1.349 sigma.
  // Polynomial smin crosses zero at gap k/2. Union the original shapes
  // back in so that convolution never erodes isolated corners.
  const blend = sigma > 0 ? `<filter id="join" x="-100%" y="-100%" width="300%" height="300%">
    <feGaussianBlur stdDeviation="${sigma}"/>
    <feComponentTransfer><feFuncA type="linear" slope="20" intercept="-9.5"/></feComponentTransfer>
    </filter><g filter="url(#join)">${rects}</g>` : '';
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">${blend}${rects}</svg>`;
  return `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
}

function paint(group) {
  const { root, layer, members } = group;
  if (!root.isConnected) return;
  const bounds = root.getBoundingClientRect();
  const scrollLeft = root.scrollLeft - root.clientLeft;
  const scrollTop = root.scrollTop - root.clientTop;
  const sx = bounds.width / root.offsetWidth || 1;
  const sy = bounds.height / root.offsetHeight || 1;
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  const shapes = group.shapes;
  let count = 0;
  const owner = containers.get(root);
  let spacing = 0;
  let changed = false;
  let filter = '', strongest = -1, specular = 0, mixed = false;
  for (const el of members) {
    const rect = el.getBoundingClientRect();
    const marker = markers.get(el);
    const style = getComputedStyle(el);
    marker.visible = rect.width > 0 && rect.height > 0 && style.visibility === 'visible';
    if (!marker.visible) continue;
    spacing = Math.max(spacing, marker.spacing);
    const x = (rect.left - bounds.left) / sx;
    const y = (rect.top - bounds.top) / sy;
    const w = rect.width / sx, h = rect.height / sy;
    const r = Math.min(w / 2, h / 2, parseFloat(style.borderTopLeftRadius) || 0);
    const shape = shapes[count] ??= {};
    const light = style.getPropertyValue('--nv-glass-wash').trim();
    const dark = style.getPropertyValue('--nv-glass-dark').trim();
    shape.wash = dark && dark !== light && CSS.supports('color', 'light-dark(white,black)')
      ? `light-dark(${light},${dark})` : light;
    mixed ||= count > 0 && shape.wash !== shapes[0].wash;
    const material = style.getPropertyValue('--nv-glass-filter').trim();
    const blur = parseFloat(material.slice(5)) || 0;
    if (blur > strongest) { strongest = blur; filter = material; }
    specular = Math.max(specular, parseFloat(style.getPropertyValue('--nv-glass-rim')) || 0);
    ++count;
    if (shape.x !== x || shape.y !== y || shape.w !== w || shape.h !== h || shape.r !== r) {
      shape.x = x; shape.y = y; shape.w = w; shape.h = h; shape.r = r;
      changed = true;
    }
    left = Math.min(left, x); top = Math.min(top, y);
    right = Math.max(right, x + w); bottom = Math.max(bottom, y + h);
  }
  if (shapes.length !== count) { shapes.length = count; changed = true; }
  const enabled = count >= 2;
  if (owner && owner.key === group.key) spacing = owner.spacing;
  changed ||= group.paintedSpacing !== spacing;
  for (const el of members) {
    const marker = markers.get(el);
    el.toggleAttribute('data-nv-glass-merged', enabled && marker.visible);
    syncLens(marker, !enabled && marker.visible);
  }
  layer.hidden = !enabled;
  if (!enabled) return;
  const w = right - left, h = bottom - top;
  const css = layer.style;
  css.left = `${left + scrollLeft}px`;
  css.top = `${top + scrollTop}px`;
  const rim = layer.firstChild.style;
  if (changed) {
    group.paintedSpacing = spacing;
    const silhouette = mask(shapes, w, h, spacing, left, top);
    css.width = `${w}px`; css.height = `${h}px`;
    css.maskImage = css.webkitMaskImage = silhouette;
    // Subtract a one-pixel-shifted silhouette to expose only the upper rim.
    rim.maskImage = rim.webkitMaskImage = `linear-gradient(white,white),${silhouette}`;
  }
  css.backdropFilter = css.webkitBackdropFilter = filter;
  // Share one backdrop pass, interpolating the visible members' individual
  // tints along the primary axis instead of flattening them to the first one.
  if (mixed) {
    const horizontal = w >= h;
    const stops = shapes.map(shape => ({
      color: shape.wash,
      offset: horizontal ? (shape.x - left + shape.w / 2) / w : (shape.y - top + shape.h / 2) / h,
    })).sort((a, b) => a.offset - b.offset);
    css.backgroundColor = 'transparent';
    css.backgroundImage = `linear-gradient(${horizontal ? 'to right' : 'to bottom'},${stops.map(s => s.color + ' ' + s.offset * 100 + '%').join(',')})`;
  } else {
    css.backgroundImage = 'none';
    css.backgroundColor = shapes[0].wash;
  }
  rim.backgroundColor = `rgba(255,255,255,${specular})`;
}

function newGroup(root, key, groups) {
  const layer = document.createElement('div');
  layers.add(layer);
  layer.setAttribute('data-nv-decoration', '');
  layer.setAttribute('data-nv-glass-layer', '');
  layer.setAttribute('aria-hidden', 'true');
  layer.style.cssText = 'position:absolute;z-index:-1;pointer-events:none;mask-size:100% 100%;mask-repeat:no-repeat;';
  const rim = document.createElement('div');
  layers.add(rim);
  rim.style.cssText = 'position:absolute;inset:0;-webkit-mask-size:100% 100%;-webkit-mask-repeat:no-repeat;-webkit-mask-composite:xor;-webkit-mask-position:0 0,0 1px;mask-size:100% 100%;mask-repeat:no-repeat;mask-composite:exclude;mask-position:0 0,0 1px;';
  layer.append(rim);
  const group = { root, key, groups, layer, members: new Set(), shapes: [], pending: false };
  const flush = () => {
    group.pending = false;
    if (group.members.size) paint(group);
  };
  group.schedule = () => {
    if (group.pending) return;
    group.pending = true;
    queueMicrotask(flush);
  };
  // ResizeObserver doesn't see transforms. Sample only while a member is
  // actually transitioning, including an interrupted or reversed transition.
  group.moving = new Set();
  const tick = () => {
    group.frame = 0;
    if (!group.moving.size) return;
    group.schedule();
    group.frame = requestAnimationFrame(tick);
  };
  group.motion = event => {
    if (!group.members.has(event.target) || event.propertyName !== 'transform') return;
    if (event.type === 'transitionrun') {
      group.moving.add(event.target);
      if (!group.frame) group.frame = requestAnimationFrame(tick);
    } else {
      group.moving.delete(event.target);
      group.schedule();
    }
  };
  for (const type of motionEvents) root.addEventListener(type, group.motion);
  group.resize = new ResizeObserver(group.schedule);
  group.resize.observe(root);
  group.changes = new MutationObserver(records => {
    for (const record of records) {
      if (!layers.has(record.target)) { group.schedule(); return; }
    }
  });
  group.changes.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style'] });
  root.append(layer);
  groups.set(key, group);
  liveGroups.add(group);
  attachScrollTargets(group);
  return group;
}

function leave(el, group) {
  el.removeAttribute('data-nv-glass-merged');
  group.members.delete(el);
  group.moving.delete(el);
  markers.delete(el);
  group.resize.unobserve(el);
  if (group.members.size) { group.schedule(); return; }
  if (group.frame) cancelAnimationFrame(group.frame);
  for (const type of motionEvents) group.root.removeEventListener(type, group.motion);
  group.resize.disconnect();
  group.changes.disconnect();
  group.layer.remove();
  group.groups.delete(group.key);
  liveGroups.delete(group);
  detachScrollTargets(group);
  if (!group.groups.size) group.root.removeAttribute('data-nv-glass-root');
}

// Registration lives on a renderer-owned decoration. Browser disconnects
// cover removals, retagging, reparenting and entire surface teardown.
export function decoration() {
  if (!customElements.get('nv-glass-decoration')) {
    customElements.define('nv-glass-decoration', class extends HTMLElement {
      connectedCallback() { installStyle(this.getRootNode()); this.join(); }
      connectedMoveCallback() { this.join(); }
      disconnectedCallback() {
        this.member?.removeAttribute('data-nv-glass-interactive');
        if (this.group) leave(this.member, this.group);
        detachLens(this);
        this.member?.removeAttribute('data-nv-glass-member');
        this.member = null;
        this.group = null;
      }
      join() {
        if (!this.isConnected || !this.parentElement) return;
        const el = this.parentElement;
        let root = el;
        for (let i = 0; i < this.depth && root; ++i) root = root.parentElement;
        if (this.group && (root !== this.group.root || this.key !== this.group.key || !this.depth))
          this.disconnectedCallback();
        this.member = el;
        el.setAttribute('data-nv-glass-member', '');
        el.toggleAttribute('data-nv-glass-interactive', !!this.interactive);
        if (!root || !this.depth) { syncLens(this, true); return; }
        let groups = surfaces.get(root);
        if (!groups) { groups = new Map(); surfaces.set(root, groups); }
        root.setAttribute('data-nv-glass-root', '');
        const group = groups.get(this.key) ?? newGroup(root, this.key, groups);
        this.group = group;
        group.members.add(el);
        markers.set(el, this);
        group.resize.observe(el);
        group.schedule();
      }
    });
  }
  return document.createElement('nv-glass-decoration');
}

export function updateContainer(root, key, spacing) {
  containers.set(root, {key, spacing});
  const groups = surfaces.get(root);
  if (!groups) return;
  for (const group of [...groups.values()]) {
    group.schedule();
    for (const member of [...group.members]) {
      const marker = markers.get(member);
      if (marker?.inherited && (key !== marker.key || spacing !== marker.spacing))
        configure(marker, marker.depth, key, spacing, marker.interactive, true);
    }
  }
}

export function configure(el, depth, key, spacing, interactive, inherited = false) {
  if (el.depth === depth && el.key === key && el.spacing === spacing &&
      el.interactive === interactive && el.inherited === inherited) return;
  el.inherited = inherited;
  el.interactive = interactive;
  el.depth = depth;
  el.key = key;
  el.spacing = spacing;
  el.join();
}

export function lens(el, id, markup) {
  if (el.markup !== markup || el.filterId !== id) {
    detachLens(el);
    el.markup = markup;
    el.filterId = id;
  }
  if (el.group) el.group.schedule();
  else syncLens(el, true);
}
