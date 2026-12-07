//! Browser `wasm32` mount entrypoint registering the `<nv-rating-card>` Custom Element and
//! installing `NativeComponentWebSystem` onto `WebBackend` via `start_surface_app_with_mode`.

use nativeview_abi::{NvDirectHostEnv, NvHostCallbacks};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{
    start_surface_app_with_mode, MountMode, OwnedHostBridge, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_native_component_web::NativeComponentWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::NativeComponentShowcaseApp;
use crate::rating_card;
use crate::RATING_CARD_ELEMENT_TAG;

#[wasm_bindgen(inline_js = r##"
const TD = new TextDecoder();
const TE = new TextEncoder();

function decodeNvBinMap(bytes) {
  const out = Object.create(null);
  if (!(bytes instanceof Uint8Array) || bytes.length < 9 || bytes[0] !== 7) {
    return out;
  }
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let pos = 1;
  const payloadLen = dv.getUint32(pos, true);
  pos += 4;
  const end = Math.min(bytes.length, pos + payloadLen);
  if (pos + 4 > end) return out;
  const count = dv.getUint32(pos, true);
  pos += 4;

  function readVal() {
    if (pos >= end) return undefined;
    const tag = bytes[pos++];
    switch (tag) {
      case 0: return null;
      case 1:
        if (pos + 1 > end) { pos = end; return undefined; }
        return bytes[pos++] === 1;
      case 2: {
        if (pos + 8 > end) { pos = end; return undefined; }
        const lo = dv.getUint32(pos, true);
        const hi = dv.getInt32(pos + 4, true);
        pos += 8;
        return hi * 4294967296 + lo;
      }
      case 3: {
        if (pos + 8 > end) { pos = end; return undefined; }
        const v = dv.getFloat64(pos, true);
        pos += 8;
        return v;
      }
      case 4: {
        if (pos + 4 > end) { pos = end; return undefined; }
        const len = dv.getUint32(pos, true);
        pos += 4;
        if (pos + len > end) { pos = end; return undefined; }
        const s = TD.decode(bytes.subarray(pos, pos + len));
        pos += len;
        return s;
      }
      case 5: {
        if (pos + 4 > end) { pos = end; return undefined; }
        const len = dv.getUint32(pos, true);
        pos += 4;
        if (pos + len > end) { pos = end; return undefined; }
        const b = bytes.subarray(pos, pos + len);
        pos += len;
        return b;
      }
      case 6:
      case 7: {
        if (pos + 4 > end) { pos = end; return undefined; }
        const plen = dv.getUint32(pos, true);
        pos += 4;
        if (pos + plen > end) { pos = end; return undefined; }
        pos += plen;
        return undefined;
      }
      default:
        pos = end;
        return undefined;
    }
  }

  for (let i = 0; i < count && pos + 4 <= end; i++) {
    const klen = dv.getUint32(pos, true);
    pos += 4;
    if (pos + klen > end) break;
    const key = TD.decode(bytes.subarray(pos, pos + klen));
    pos += klen;
    const val = readVal();
    if (val !== undefined) {
      out[key] = val;
    }
  }
  return out;
}

function clampInt(v, min, max, fallback) {
  if (typeof v !== "number" || !Number.isFinite(v)) return fallback;
  return Math.max(min, Math.min(max, Math.trunc(v)));
}

function clampOpacity(v, fallback) {
  if (typeof v !== "number" || !Number.isFinite(v)) return fallback;
  return Math.max(0.15, Math.min(1.0, v));
}

function encodeRateEventBin(rating, previousRating, source) {
  const k1 = TE.encode("rating");
  const k2 = TE.encode("previousRating");
  const k3 = TE.encode("source");
  const s = TE.encode(source);
  const bodyLen =
    (4 + k1.length + 1 + 8) +
    (4 + k2.length + 1 + 8) +
    (4 + k3.length + 1 + 4 + s.length);
  const payloadLen = 4 + bodyLen;
  const buf = new Uint8Array(1 + 4 + payloadLen);
  const dv = new DataView(buf.buffer);
  let pos = 0;
  buf[pos++] = 7;
  dv.setUint32(pos, payloadLen, true); pos += 4;
  dv.setUint32(pos, 3, true); pos += 4;

  const writeKey = (k) => {
    dv.setUint32(pos, k.length, true); pos += 4;
    buf.set(k, pos); pos += k.length;
  };
  const writeI64 = (n) => {
    buf[pos++] = 2;
    const v = Math.trunc(n);
    dv.setUint32(pos, v >>> 0, true);
    dv.setInt32(pos + 4, v < 0 ? -1 : 0, true);
    pos += 8;
  };

  writeKey(k1); writeI64(rating);
  writeKey(k2); writeI64(previousRating);
  writeKey(k3);
  buf[pos++] = 4;
  dv.setUint32(pos, s.length, true); pos += 4;
  buf.set(s, pos);
  return buf;
}

function rgbaCss(word, opacity) {
  const op = Number.isFinite(opacity) ? Math.max(0.15, Math.min(1.0, opacity)) : 1.0;
  const r = word & 0xff;
  const g = (word >>> 8) & 0xff;
  const b = (word >>> 16) & 0xff;
  const a = (((word >>> 24) & 0xff) / 255) * op;
  return `rgba(${r}, ${g}, ${b}, ${a.toFixed(3)})`;
}

export function register_rating_card_custom_element(tagName) {
  if (typeof customElements === "undefined" || customElements.get(tagName)) {
    return;
  }
  class NvRatingCardElement extends HTMLElement {
    constructor() {
      super();
      this._state = {
        title: "RatingCard",
        rating: 3,
        maxRating: 5,
        interactive: true,
        variant: "detailed",
        accentColor: 0xff0b9ef5,
        highlightOpacity: 1.0,
      };
      this._els = null;
      this.attachShadow({ mode: "open" });
    }

    _ensureDom() {
      if (this._els) return this._els;
      const root = this.shadowRoot;
      if (!root) return null;

      const card = document.createElement("div");
      card.className = "nv-rc-card";
      card.style.cssText = [
        "display:flex",
        "flex-direction:column",
        "gap:8px",
        "width:100%",
        "height:100%",
        "box-sizing:border-box",
        "overflow:hidden",
        "border-radius:10px",
        "background:#111827",
        "color:#f1f5f9",
        "font:13px system-ui,sans-serif",
      ].join(";");

      const head = document.createElement("div");
      head.className = "nv-rc-title";
      head.style.fontWeight = "600";
      card.appendChild(head);

      const row = document.createElement("div");
      row.className = "nv-rc-row";
      row.style.cssText = "display:flex;gap:6px;align-items:center;flex-wrap:wrap;";

      const reset = document.createElement("button");
      reset.type = "button";
      reset.setAttribute("data-action", "reset");
      reset.textContent = "Reset";
      reset.style.cssText = "margin-left:auto;padding:4px 8px;border-radius:6px;border:1px solid #475569;background:#1e293b;color:#e2e8f0;cursor:pointer;";
      reset.addEventListener("click", () => this._emitReset());
      row.appendChild(reset);
      card.appendChild(row);

      const slot = document.createElement("slot");
      slot.style.cssText = "display:block;margin-top:auto;";
      card.appendChild(slot);

      root.appendChild(card);
      this._els = { card, head, row, reset, slot, stars: [] };
      return this._els;
    }

    connectedCallback() {
      this._ensureDom();
      if (Object.prototype.hasOwnProperty.call(this, "nvProps")) {
        const value = this.nvProps;
        delete this.nvProps;
        this.nvProps = value;
      } else {
        this._render();
      }
    }

    set nvProps(bytes) {
      const parsed = decodeNvBinMap(bytes);
      this._state = {
        title: typeof parsed.title === "string" ? parsed.title : this._state.title,
        rating: clampInt(parsed.rating, 0, 20, this._state.rating),
        maxRating: clampInt(parsed.maxRating, 1, 20, this._state.maxRating),
        interactive: typeof parsed.interactive === "boolean" ? parsed.interactive : this._state.interactive,
        variant: typeof parsed.variant === "string" ? parsed.variant : this._state.variant,
        accentColor: typeof parsed.accentColor === "number" && Number.isFinite(parsed.accentColor)
          ? (parsed.accentColor >>> 0)
          : this._state.accentColor,
        highlightOpacity: clampOpacity(parsed.highlightOpacity, this._state.highlightOpacity),
      };
      this._render();
    }

    _emitRate(nextRating) {
      if (!this._state.interactive) return;
      const prev = this._state.rating;
      this.dispatchEvent(new CustomEvent("nv-native-component", {
        bubbles: true,
        composed: true,
        detail: {
          name: "onRate",
          data: encodeRateEventBin(nextRating, prev, "web"),
        },
      }));
    }

    _emitReset() {
      this.dispatchEvent(new CustomEvent("nv-native-component", {
        bubbles: true,
        composed: true,
        detail: {
          name: "onReset",
          data: new Uint8Array(0),
        },
      }));
    }

    _render() {
      const s = this._state;
      const accent = rgbaCss(s.accentColor >>> 0, s.highlightOpacity);
      this.setAttribute("data-title", s.title);
      this.setAttribute("data-rating", String(s.rating));
      this.setAttribute("data-max-rating", String(s.maxRating));
      this.setAttribute("data-interactive", String(s.interactive));
      this.setAttribute("data-variant", s.variant);
      this.setAttribute("data-opacity", s.highlightOpacity.toFixed(2));

      const els = this._ensureDom();
      if (!els) return;

      els.card.style.padding = s.variant === "compact" ? "8px 12px" : "10px 14px";
      els.card.style.border = `1.5px solid ${s.interactive ? accent : "#475569"}`;
      els.card.style.borderLeft = `10px solid ${accent}`;
      els.head.textContent = `${s.title} [${s.rating}/${s.maxRating}] (${s.variant})`;

      while (els.stars.length < s.maxRating) {
        const starIndex = els.stars.length + 1;
        const btn = document.createElement("button");
        btn.type = "button";
        btn.setAttribute("data-star", String(starIndex));
        btn.textContent = String(starIndex);
        btn.style.cssText = "min-width:28px;height:26px;border-radius:6px;cursor:pointer;font-weight:600;";
        btn.addEventListener("click", () => this._emitRate(starIndex));
        els.row.insertBefore(btn, els.reset);
        els.stars.push(btn);
      }
      while (els.stars.length > s.maxRating) {
        const removed = els.stars.pop();
        if (removed) removed.remove();
      }
      for (let idx = 0; idx < els.stars.length; idx++) {
        const btn = els.stars[idx];
        const filled = idx + 1 <= s.rating;
        btn.disabled = !s.interactive;
        btn.style.border = `1px solid ${filled ? accent : "#64748b"}`;
        btn.style.background = filled ? accent : "transparent";
        btn.style.color = filled ? "#0b101b" : "#cbd5e1";
      }
    }
  }
  customElements.define(tagName, NvRatingCardElement);
}
"##)]
extern "C" {
    fn register_rating_card_custom_element(tag_name: &str);
}

struct NativeComponentWebBridge;

impl OwnedHostBridge for NativeComponentWebBridge {
    fn cancel_before_drop(&mut self) {}

    fn register_web_systems(&self, backend: &mut WebBackend) {
        let system = NativeComponentWebSystem::new()
            .with_element(rating_card::COMPONENT_NAME, RATING_CARD_ELEMENT_TAG);
        nativeview_native_component_web::register(backend.table_registry_mut(), system);
    }
}

/// Live handle returned to `web/index.html` keeping the mounted showcase alive.
#[wasm_bindgen]
pub struct WebNativeComponentShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebNativeComponentShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebNativeComponentShowcaseHandle {
    /// Flushes queued DOM and Custom Element `nv-native-component` events synchronously.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }
}

/// Mounts the standalone `nativeview-native-component` showcase inside DOM element `container_id`.
#[wasm_bindgen]
pub fn mount_native_component_showcase(
    container_id: &str,
) -> Result<WebNativeComponentShowcaseHandle, JsValue> {
    register_rating_card_custom_element(RATING_CARD_ELEMENT_TAG);

    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(move |session, _| {
            let callbacks = NvHostCallbacks {
                host_ctx: core::ptr::null_mut(),
                invoke: None,
                channel_publish: None,
            };
            session.bind_owned_host_bridge(
                callbacks,
                NvDirectHostEnv::EMPTY,
                Box::new(NativeComponentWebBridge),
            );
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = start_surface_app_with_mode(
        "native-component-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            WebAppSession::new_reactive(
                sid,
                ReactiveRuntimeApp::from_view(sid, NativeComponentShowcaseApp::new),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )?;

    Ok(WebNativeComponentShowcaseHandle { controller })
}
