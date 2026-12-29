//! `module-native-component`: mounts a registered host Custom Element receiving `NvBinValue`
//! binary props and dispatching bubbling `nv-native-component` events back to Rust, alongside the
//! shared fallback placeholder for an unregistered component name.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

#[cfg(feature = "web")]
pub(crate) const RATING_CARD_NAME: &str = RATING_CARD;
#[cfg(feature = "web")]
pub(crate) const RATING_CARD_TAG: &str = "nv-demo-rating-card";

#[cfg(all(target_arch = "wasm32", feature = "web"))]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r##"
function decodeNvBinMap(bytes) {
  const out = Object.create(null);
  if (!(bytes instanceof Uint8Array) || bytes.length < 9 || bytes[0] !== 7) return out;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const payloadLen = dv.getUint32(1, true);
  const end = 5 + payloadLen;
  if (end > bytes.length || end < 9) return out;
  const dec = new TextDecoder();
  const count = dv.getUint32(5, true);
  let pos = 9;
  for (let i = 0; i < count && pos + 4 <= end; i++) {
    const klen = dv.getUint32(pos, true);
    pos += 4;
    if (pos + klen + 1 > end) break;
    const key = dec.decode(bytes.subarray(pos, pos + klen));
    pos += klen;
    const tag = bytes[pos++];
    if (tag === 0) {
      out[key] = null;
    } else if (tag === 1) {
      if (pos + 1 > end) break;
      out[key] = bytes[pos++] !== 0;
    } else if (tag === 2) {
      if (pos + 8 > end) break;
      out[key] = Number(dv.getBigInt64(pos, true));
      pos += 8;
    } else if (tag === 3) {
      if (pos + 8 > end) break;
      out[key] = dv.getFloat64(pos, true);
      pos += 8;
    } else if (tag === 4) {
      if (pos + 4 > end) break;
      const len = dv.getUint32(pos, true);
      pos += 4;
      if (pos + len > end) break;
      out[key] = dec.decode(bytes.subarray(pos, pos + len));
      pos += len;
    } else if (tag === 5 || tag === 6 || tag === 7) {
      if (pos + 4 > end) break;
      const skip = dv.getUint32(pos, true);
      pos += 4;
      if (pos + skip > end) break;
      pos += skip;
    } else {
      break;
    }
  }
  return out;
}

export function nv_define_rating_card() {
  if (typeof customElements === "undefined" || customElements.get("nv-demo-rating-card")) return;
  class NvDemoRatingCard extends HTMLElement {
    constructor() {
      super();
      this._props = { title: "Harbor Guide", rating: 4, dark: false };
      this._shadow = this.attachShadow({ mode: "open" });

      const style = document.createElement("style");
      style.textContent = `
        :host { display: block; width: 100%; font: 13px/1.35 system-ui, -apple-system, sans-serif; }
        .card {
          display: flex; align-items: center; justify-content: space-between; gap: 10px;
          padding: 12px 14px; border-radius: 12px; box-sizing: border-box;
          background: var(--rc-bg); border: 1px solid var(--rc-bd); color: var(--rc-fg);
        }
        .meta { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
        .title { font-weight: 600; font-size: 13.5px; }
        .sub { font-size: 11.5px; color: var(--rc-muted); font-variant-numeric: tabular-nums; }
        .stars { display: flex; gap: 2px; flex-shrink: 0; }
        button {
          width: 26px; height: 26px; border: 0; border-radius: 6px; padding: 0;
          background: transparent; cursor: pointer; font-size: 16px; line-height: 1;
          color: var(--rc-star-off); transition: transform 80ms ease;
        }
        button[data-on="1"] { color: var(--rc-star-on); }
        button:hover { transform: scale(1.12); }
        button:focus-visible { outline: 2px solid #3b82f6; outline-offset: 2px; }
        @media (prefers-reduced-motion: reduce) { button { transition: none; } }
      `;

      this._card = document.createElement("div");
      this._card.className = "card";
      const meta = document.createElement("div");
      meta.className = "meta";
      this._titleEl = document.createElement("span");
      this._titleEl.className = "title";
      this._subEl = document.createElement("span");
      this._subEl.className = "sub";
      meta.append(this._titleEl, this._subEl);

      this._starsEl = document.createElement("div");
      this._starsEl.className = "stars";
      this._starsEl.setAttribute("role", "radiogroup");
      this._starsEl.setAttribute("aria-label", "Rating");
      this._buttons = [];

      for (let n = 1; n <= 5; n++) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.setAttribute("role", "radio");
        btn.dataset.star = String(n);
        btn.setAttribute("aria-label", `Rate ${n} of 5`);
        btn.addEventListener("click", () => this._selectStar(n, false));
        btn.addEventListener("keydown", (ev) => {
          if (ev.key === "ArrowRight" || ev.key === "ArrowUp") {
            ev.preventDefault();
            this._selectStar(Math.min(5, n + 1), true);
          } else if (ev.key === "ArrowLeft" || ev.key === "ArrowDown") {
            ev.preventDefault();
            this._selectStar(Math.max(1, n - 1), true);
          }
        });
        this._buttons.push(btn);
        this._starsEl.append(btn);
      }

      this._card.append(meta, this._starsEl);
      this._shadow.append(style, this._card);
      this._render();
    }

    _selectStar(n, moveFocus) {
      if (moveFocus) this._buttons[n - 1]?.focus();
      this.dispatchEvent(new CustomEvent("nv-native-component", {
        bubbles: true,
        composed: true,
        detail: { name: "rate", data: new Uint8Array([n]) },
      }));
    }

    set nvProps(bytes) {
      const parsed = decodeNvBinMap(bytes);
      if (typeof parsed.title === "string") this._props.title = parsed.title;
      if (typeof parsed.rating === "number" && Number.isFinite(parsed.rating)) {
        this._props.rating = Math.max(1, Math.min(5, Math.round(parsed.rating)));
      }
      if (typeof parsed.dark === "boolean") this._props.dark = parsed.dark;
      this._render();
    }

    _render() {
      const { title, rating, dark } = this._props;
      this._card.style.setProperty("--rc-bg", dark ? "#1c1c22" : "#ffffff");
      this._card.style.setProperty("--rc-bd", dark ? "rgba(255,255,255,0.12)" : "rgba(0,0,0,0.10)");
      this._card.style.setProperty("--rc-fg", dark ? "#f4f4f5" : "#18181b");
      this._card.style.setProperty("--rc-muted", dark ? "#a1a1aa" : "#52525b");
      this._card.style.setProperty("--rc-star-on", dark ? "#fbbf24" : "#d97706");
      this._card.style.setProperty("--rc-star-off", "#71717a");
      this._titleEl.textContent = title;
      this._subEl.textContent = `Host element · ${rating}/5`;
      for (let i = 0; i < this._buttons.length; i++) {
        const n = i + 1;
        const btn = this._buttons[i];
        btn.dataset.on = n <= rating ? "1" : "0";
        btn.setAttribute("aria-checked", n === rating ? "true" : "false");
        btn.tabIndex = n === rating ? 0 : -1;
        btn.textContent = n <= rating ? "★" : "☆";
      }
    }
  }
  customElements.define("nv-demo-rating-card", NvDemoRatingCard);
}
"##)]
extern "C" {
    fn nv_define_rating_card();
}

// region: demo
use nativeview_abi::{BinWriter, FlexAlign, FlexJustify};
use nativeview_native_component::NativeComponentView;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaLive;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const RATING_CARD: &str = "RatingCard";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ComponentKind {
    Registered,
    Unregistered,
}

#[component]
pub fn HostRatingDemo(kind: LocalSignal<ComponentKind>) -> impl View {
    let rating = LocalSignal::new(4_u8);
    let on_rate = Callback::new(move |stars: u8| {
        if (1..=5).contains(&stars) {
            rating.set(stars);
        }
    });

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            {nativeview_view::Show::new(
                move || kind.get() == ComponentKind::Registered,
                move || {
                    NativeComponentView::new(RATING_CARD, move || {
                        let stars = rating.get();
                        let dark = use_theme().is_dark();
                        let mut w = BinWriter::new();
                        w.map(|m| {
                            m.key("title").str("Harbor Guide");
                            m.key("rating").i64(i64::from(stars));
                            m.key("dark").bool(dark);
                        });
                        w.finish()
                    })
                    .test_id("native-comp-registered")
                    .style(TypedStyle::new().width_pct(100.0).min_height_px(64.0))
                    .on_payload("rate", Some(on_rate), |bytes| bytes.first().copied())
                },
            )
            .fallback(move || {
                NativeComponentView::new("LegacyMapView", || {
                    let mut w = BinWriter::new();
                    w.map(|m| {
                        m.key("zoom").i64(12);
                    });
                    w.finish()
                })
                .test_id("native-comp-unregistered")
                .style(TypedStyle::new().width_pct(100.0).min_height_px(64.0).radius(10.0))
            })}

            Node(
                style: TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    move || match kind.get() {
                        ComponentKind::Registered => format!("Rust state: {} / 5 stars", rating.get()),
                        ComponentKind::Unregistered => "No factory registered — fallback shown".to_owned(),
                    },
                    test_id: "native-comp-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || {
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .flex_shrink(1.0)
                            .font_size(13.0)
                            .tabular_nums()
                            .color(use_theme().text.secondary)
                    },
                )
                if kind.get() == ComponentKind::Registered {
                    Node(style: TypedStyle::new().flex_shrink(0.0)) {
                        Button(
                            label: "Reset to 4★",
                            test_id: "native-comp-reset",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            disabled: move || rating.get() == 4,
                            on_press: move |()| rating.set(4),
                        )
                    }
                }
            }
        }
    }
}
// endregion: demo

const KINDS: [(ComponentKind, &str, &str); 2] = [
    (ComponentKind::Registered, "registered", "Registered"),
    (ComponentKind::Unregistered, "unregistered", "Unregistered"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("native_component.rs"), "demo")
}

#[component]
pub fn ModuleNativeComponentDemo() -> impl View {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    nv_define_rating_card();
    let kind = LocalSignal::new(ComponentKind::Registered);
    DemoPanel::new("pg-mod-native-component-root")
        .control(demo_choice(
            "pg-mod-native-component-kind",
            "Component",
            &KINDS,
            move || kind.get(),
            move |k| kind.set(k),
        ))
        .demo(HostRatingDemo::new(kind))
        .build()
}
