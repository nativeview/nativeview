//! Live Web list-marker synchronization:
//! 1. Aligns outside markers (`.nv-mk` with `position: absolute`) to their item's first-line text
//!    baseline via `--nv-mky` (clearing `--nv-mky` for inside markers or textless items).
//! 2. Refreshes `counter-reset: nv-li` on `<ol reversed>` lists without an explicit `start` so
//!    `@media` / state-hidden `<li>` items are excluded from the countdown.

use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(inline_js = r#"
let nvMkCtx = null;
function nvFontMetrics(cs) {
  const size = parseFloat(cs.fontSize) || 16;
  try {
    if (!nvMkCtx && typeof document !== 'undefined') {
      const c = document.createElement('canvas');
      nvMkCtx = c.getContext('2d');
    }
    if (nvMkCtx) {
      nvMkCtx.font = `${cs.fontStyle || 'normal'} ${cs.fontWeight || '400'} ${size}px ${cs.fontFamily || 'sans-serif'}`;
      const m = nvMkCtx.measureText('M');
      if (Number.isFinite(m.fontBoundingBoxAscent) && Number.isFinite(m.fontBoundingBoxDescent) &&
          m.fontBoundingBoxAscent > 0) {
        return [m.fontBoundingBoxAscent, m.fontBoundingBoxDescent];
      }
    }
  } catch (_) {}
  return [size * 0.8, size * 0.2];
}
function nvFirstTextNode(root, skipEl) {
  const stack = [];
  for (let i = root.childNodes.length - 1; i >= 0; i--) stack.push(root.childNodes[i]);
  let fallback = null;
  while (stack.length > 0) {
    const n = stack.pop();
    if (!n || n === skipEl) continue;
    if (n.nodeType === 3) {
      const txt = n.nodeValue || '';
      if (txt.trim().length > 0) return n;
      if (!fallback && txt.length > 0) fallback = n;
      continue;
    }
    if (n.nodeType === 1) {
      if (n.classList && n.classList.contains('nv-mk')) continue;
      const cs = getComputedStyle(n);
      if (cs.display === 'none') continue;
      for (let i = n.childNodes.length - 1; i >= 0; i--) stack.push(n.childNodes[i]);
    }
  }
  return fallback;
}
export function nv_sync_list_markers(root) {
  if (!root || typeof getComputedStyle !== 'function') return;
  const ols = root.querySelectorAll('ol.nv[reversed]:not([start])');
  for (let i = 0; i < ols.length; i++) {
    const ol = ols[i];
    let count = 0;
    for (let j = 0; j < ol.children.length; j++) {
      const ch = ol.children[j];
      if (ch.tagName === 'LI' && getComputedStyle(ch).display !== 'none') count++;
    }
    const want = `nv-li ${count + 1}`;
    if (ol.style.getPropertyValue('counter-reset').trim() !== want) {
      ol.style.setProperty('counter-reset', want);
    }
  }
  const mks = root.querySelectorAll('.nv-mk');
  if (mks.length === 0) return;
  const doc = root.ownerDocument || document;
  const range = doc.createRange();
  for (let i = 0; i < mks.length; i++) {
    const mk = mks[i];
    const mkCs = getComputedStyle(mk);
    if (mkCs.position !== 'absolute' || mkCs.display === 'none') {
      if (mk.style.getPropertyValue('--nv-mky')) mk.style.removeProperty('--nv-mky');
      continue;
    }
    const li = mk.parentElement;
    if (!li) continue;
    const tn = nvFirstTextNode(li, mk);
    if (!tn) {
      if (mk.style.getPropertyValue('--nv-mky')) mk.style.removeProperty('--nv-mky');
      continue;
    }
    const txt = tn.nodeValue || '';
    let off = 0;
    while (off < txt.length && /\s/.test(txt[off])) off++;
    if (off >= txt.length) off = 0;
    const step = (txt.codePointAt(off) ?? 0) > 0xFFFF ? 2 : 1;
    range.setStart(tn, off);
    range.setEnd(tn, Math.min(off + step, txt.length));
    const gRect = range.getBoundingClientRect();
    const mkRect = mk.getBoundingClientRect();
    if (gRect.height <= 0 || mkRect.height <= 0) continue;
    const liCs = getComputedStyle(li);
    const liTop = li.getBoundingClientRect().top + (parseFloat(liCs.borderTopWidth) || 0);
    const txtCs = getComputedStyle(tn.parentElement || li);
    const [txtAsc, txtDesc] = nvFontMetrics(txtCs);
    const [mkAsc, mkDesc] = nvFontMetrics(mkCs);
    const firstBaseY = gRect.top + (gRect.height - (txtAsc + txtDesc)) * 0.5 + txtAsc;
    const mkBaseOff = (mkRect.height - (mkAsc + mkDesc)) * 0.5 + mkAsc;
    const y = `${(firstBaseY - liTop - mkBaseOff).toFixed(2)}px`;
    if (mk.style.getPropertyValue('--nv-mky') !== y) mk.style.setProperty('--nv-mky', y);
  }
}
"#)]
extern "C" {
    fn nv_sync_list_markers(root: &web_sys::Element);
}

/// Synchronizes outside-marker first-line baselines and reversed `<ol>` hidden-item counts under `root`.
#[inline]
pub(crate) fn sync(root: &web_sys::Element) {
    nv_sync_list_markers(root);
}
