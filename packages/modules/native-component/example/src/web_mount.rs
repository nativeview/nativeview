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
  const out = {};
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
      case 1: return bytes[pos++] === 1;
      case 2: {
        const lo = dv.getUint32(pos, true);
        const hi = dv.getInt32(pos + 4, true);
        pos += 8;
        return hi * 4294967296 + lo;
      }
      case 3: {
        const v = dv.getFloat64(pos, true);
        pos += 8;
        return v;
      }
      case 4: {
        const len = dv.getUint32(pos, true);
        pos += 4;
        const s = TD.decode(bytes.subarray(pos, pos + len));
        pos += len;
        return s;
      }
      case 5: {
        const len = dv.getUint32(pos, true);
        pos += 4;
        const b = bytes.subarray(pos, pos + len);
        pos += len;
        return b;
      }
      case 6:
      case 7: {
        const plen = dv.getUint32(pos, true);
        pos += 4 + plen;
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
    out[key] = readVal();
  }
  return out;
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
  const r = word & 0xff;
  const g = (word >>> 8) & 0xff;
  const b = (word >>> 16) & 0xff;
  const a = (((word >>> 24) & 0xff) / 255) * opacity;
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
      this.attachShadow({ mode: "open" });
    }

    connectedCallback() {
      this._render();
    }

    set nvProps(bytes) {
      const parsed = decodeNvBinMap(bytes);
      this._state = {
        title: typeof parsed.title === "string" ? parsed.title : this._state.title,
        rating: typeof parsed.rating === "number" ? parsed.rating : this._state.rating,
        maxRating: typeof parsed.maxRating === "number" ? parsed.maxRating : this._state.maxRating,
        interactive: typeof parsed.interactive === "boolean" ? parsed.interactive : this._state.interactive,
        variant: typeof parsed.variant === "string" ? parsed.variant : this._state.variant,
        accentColor: typeof parsed.accentColor === "number" ? parsed.accentColor : this._state.accentColor,
        highlightOpacity: typeof parsed.highlightOpacity === "number" ? parsed.highlightOpacity : this._state.highlightOpacity,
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

      const root = this.shadowRoot;
      if (!root) return;
      root.innerHTML = "";

      const card = document.createElement("div");
      card.style.cssText = [
        "display:flex",
        "flex-direction:column",
        "gap:8px",
        "height:100%",
        "box-sizing:border-box",
        `padding:${s.variant === "compact" ? "8px 12px" : "12px 14px"}`,
        "border-radius:10px",
        `border:1.5px solid ${s.interactive ? accent : "#475569"}`,
        `border-left:10px solid ${accent}`,
        "background:#111827",
        "color:#f1f5f9",
        "font:13px system-ui,sans-serif",
      ].join(";");

      const head = document.createElement("div");
      head.className = "nv-rc-title";
      head.textContent = `${s.title} [${s.rating}/${s.maxRating}] (${s.variant})`;
      head.style.fontWeight = "600";
      card.appendChild(head);

      const row = document.createElement("div");
      row.style.cssText = "display:flex;gap:6px;align-items:center;";
      for (let i = 1; i <= s.maxRating; i++) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.setAttribute("data-star", String(i));
        btn.textContent = String(i);
        btn.disabled = !s.interactive;
        btn.style.cssText = [
          "min-width:28px",
          "height:26px",
          "border-radius:6px",
          "cursor:pointer",
          `border:1px solid ${i <= s.rating ? accent : "#64748b"}`,
          `background:${i <= s.rating ? accent : "transparent"}`,
          `color:${i <= s.rating ? "#0b101b" : "#cbd5e1"}`,
          "font-weight:600",
        ].join(";");
        btn.addEventListener("click", () => this._emitRate(i));
        row.appendChild(btn);
      }

      const reset = document.createElement("button");
      reset.type = "button";
      reset.setAttribute("data-action", "reset");
      reset.textContent = "Reset";
      reset.style.cssText = "margin-left:auto;padding:4px 8px;border-radius:6px;border:1px solid #475569;background:#1e293b;color:#e2e8f0;cursor:pointer;";
      reset.addEventListener("click", () => this._emitReset());
      row.appendChild(reset);
      card.appendChild(row);

      const slot = document.createElement("slot");
      card.appendChild(slot);
      root.appendChild(card);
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
