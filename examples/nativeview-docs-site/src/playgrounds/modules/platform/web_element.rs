//! `module-web-element`: embed a Shadow DOM custom element driven by `WebElement` and `WebElementAttrs`.

use nativeview_docs::{DemoPanel, demo_choice};


// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, table_effect, view};
use nativeview_web_element::{WebElement, WebElementAttrs};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ServiceRegion {
    Frankfurt,
    Tokyo,
    Oregon,
}

impl ServiceRegion {
    const fn label(self) -> &'static str {
        match self {
            Self::Frankfurt => "Frankfurt",
            Self::Tokyo => "Tokyo",
            Self::Oregon => "Oregon",
        }
    }

    const fn base_ms(self) -> u32 {
        match self {
            Self::Frankfurt => 18,
            Self::Tokyo => 42,
            Self::Oregon => 31,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Health {
    Operational,
    Degraded,
    Outage,
}

impl Health {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Degraded => "degraded",
            Self::Outage => "outage",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Operational => "Operational",
            Self::Degraded => "Degraded",
            Self::Outage => "Outage",
        }
    }

    const fn classes(self) -> &'static str {
        match self {
            Self::Operational => "uptime-bar is-ok",
            Self::Degraded => "uptime-bar is-warn",
            Self::Outage => "uptime-bar is-down",
        }
    }

    const fn incident(self) -> Option<&'static str> {
        match self {
            Self::Operational => None,
            Self::Degraded => Some("Elevated queue wait"),
            Self::Outage => Some("Edge node unreachable"),
        }
    }

    const fn latency_ms(self, region: ServiceRegion) -> u32 {
        match self {
            Self::Operational => region.base_ms(),
            Self::Degraded => region.base_ms() * 4 + 90,
            Self::Outage => 0,
        }
    }
}

#[cfg(all(target_arch = "wasm32", feature = "web"))]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function nv_define_uptime_bar() {
  if (typeof customElements === 'undefined' || customElements.get('nv-uptime-bar')) return;
  const COLORS = {
    operational: ['#22c55e', 'Operational'],
    degraded: ['#f59e0b', 'Degraded'],
    outage: ['#ef4444', 'Outage'],
  };
  class NvUptimeBar extends HTMLElement {
    static get observedAttributes() {
      return ['status', 'region', 'latency', 'incident'];
    }
    constructor() {
      super();
      const root = this.attachShadow({ mode: 'open' });
      const style = document.createElement('style');
      style.textContent = `
        :host { display: block; box-sizing: border-box; font-family: inherit; color: inherit; }
        .top { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 6px; margin-bottom: 10px; }
        .left { display: flex; align-items: center; gap: 8px; font-weight: 600; font-size: 14px; }
        .dot { width: 8px; height: 8px; border-radius: 999px; flex-shrink: 0; }
        .meta { font-size: 12px; opacity: 0.72; font-variant-numeric: tabular-nums; }
        .bars { display: grid; grid-template-columns: repeat(12, 1fr); gap: 4px; height: 26px; align-items: end; }
        .bar { border-radius: 3px; height: 100%; transition: background-color 160ms ease, height 160ms ease; }
        @media (prefers-reduced-motion: reduce) { .bar { transition: none; } }
        .note { margin-top: 8px; font-size: 12px; opacity: 0.8; }
      `;
      this._dot = document.createElement('span');
      this._dot.className = 'dot';
      this._title = document.createElement('span');
      const left = document.createElement('div');
      left.className = 'left';
      left.append(this._dot, this._title);
      this._meta = document.createElement('span');
      this._meta.className = 'meta';
      const top = document.createElement('div');
      top.className = 'top';
      top.append(left, this._meta);
      const bars = document.createElement('div');
      bars.className = 'bars';
      this._bars = Array.from({ length: 12 }, () => {
        const b = document.createElement('span');
        b.className = 'bar';
        bars.appendChild(b);
        return b;
      });
      this._note = document.createElement('div');
      this._note.className = 'note';
      root.append(style, top, bars, this._note);
    }
    connectedCallback() {
      // Component-owned token preserved across WebElement::classes and TypedStyle commits (ADR-019).
      this.classList.add('upgraded');
      this._render();
    }
    attributeChangedCallback() {
      this._render();
    }
    _render() {
      const st = this.getAttribute('status') || 'operational';
      const [color, label] = Object.hasOwn(COLORS, st) ? COLORS[st] : COLORS.operational;
      const region = this.getAttribute('region') || 'Frankfurt';
      const latency = this.getAttribute('latency') || '';
      const incident = this.getAttribute('incident');
      this._dot.style.backgroundColor = color;
      this._title.textContent = `${region} · ${label}`;
      this._meta.textContent = latency;
      this._bars.forEach((b, i) => {
        const affected = st === 'outage' ? i >= 8 : st === 'degraded' ? i >= 10 : false;
        b.style.backgroundColor = affected ? color : '#22c55e';
        b.style.height = affected ? (st === 'outage' ? '45%' : '72%') : '100%';
      });
      this._note.textContent = incident || '';
      this._note.style.display = incident ? 'block' : 'none';
    }
  }
  customElements.define('nv-uptime-bar', NvUptimeBar);
}
"#)]
extern "C" {
    fn nv_define_uptime_bar();
}

fn build_attrs(region: ServiceRegion, health: Health) -> WebElementAttrs {
    let latency = match health.latency_ms(region) {
        0 => "No response".to_owned(),
        ms => format!("{ms} ms"),
    };
    let mut pairs = vec![
        ("status".to_owned(), health.as_str().to_owned()),
        ("region".to_owned(), region.label().to_owned()),
        ("latency".to_owned(), latency),
    ];
    if let Some(note) = health.incident() {
        pairs.push(("incident".to_owned(), note.to_owned()));
    }
    WebElementAttrs::from_pairs(pairs)
}

#[component]
pub fn ServiceHealth(region: LocalSignal<ServiceRegion>) -> impl View {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    nv_define_uptime_bar();

    let health = LocalSignal::new(Health::Operational);
    let roomy = LocalSignal::new(false);

    let status_button = move |kind: Health, slug: &'static str| {
        view! {
            Button(
                label: kind.title(),
                test_id: format!("uptime-set-{slug}"),
                aria_pressed: move || Some(AriaTriState::from(health.get() == kind)),
                size: ButtonSize::Sm,
                variant: move || {
                    if health.get() == kind {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    }
                },
                on_press: move |()| health.set(kind),
            )
        }
    };

    let summary_text = move || {
        let reg = region.get();
        let st = health.get();
        match st.incident() {
            Some(note) => format!("{} · {} — {note}", reg.label(), st.title()),
            None => format!("{} · {} ({} ms)", reg.label(), st.title(), st.latency_ms(reg)),
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(340.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "uptime-bar",
                aria: AriaProps::new().role(AriaRole::Group).label("Service uptime status"),
                with: table_effect(
                    move || (region.get(), health.get()),
                    |tx, node, &(reg, st)| {
                        let attrs = build_attrs(reg, st);
                        tx.edit::<WebElement>(node)
                            .tag("nv-uptime-bar")
                            .classes(st.classes())
                            .attrs(Some(&attrs));
                    },
                ),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .padding(if roomy.get() { 20.0 } else { 14.0 })
                        .radius(14.0)
                        .border(1.0, theme.border.default)
                        .background(theme.surface.subtle)
                        .color(theme.text.primary)
                },
            ) {
                // Light-DOM fallback for SSR pre-upgrade and native hosts that ignore `WebElement`;
                // hidden automatically on Web once `<nv-uptime-bar>` attaches its Shadow DOM.
                Text(
                    summary_text,
                    style: move || TypedStyle::new()
                        .font_size(13.0)
                        .font_weight(500)
                        .tabular_nums()
                        .color(use_theme().text.primary),
                )
            }
            Node(
                style: TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0),
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                    {status_button(Health::Operational, "ok")}
                    {status_button(Health::Degraded, "warn")}
                    {status_button(Health::Outage, "down")}
                }
                Button(
                    label: "Roomy",
                    test_id: "uptime-density",
                    aria_pressed: move || Some(AriaTriState::from(roomy.get())),
                    size: ButtonSize::Sm,
                    variant: move || if roomy.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| roomy.set(!roomy.peek()),
                )
            }
            Text(
                summary_text,
                test_id: "uptime-summary",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new()
                    .font_size(13.0)
                    .tabular_nums()
                    .color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const REGIONS: [(ServiceRegion, &str, &str); 3] = [
    (ServiceRegion::Frankfurt, "frankfurt", "Frankfurt"),
    (ServiceRegion::Tokyo, "tokyo", "Tokyo"),
    (ServiceRegion::Oregon, "oregon", "Oregon"),
];

/// The file whose region `demo` the page shows.
pub(super) const FILE: &str = file!();

#[component]
pub fn ModuleWebElementDemo() -> impl View {
    let region_sig = LocalSignal::new(ServiceRegion::Frankfurt);
    DemoPanel::new("pg-mod-web-element-root")
        .control(demo_choice(
            "pg-mod-web-element-region",
            "Region",
            &REGIONS,
            move || region_sig.get(),
            move |r| region_sig.set(r),
        ))
        .demo(ServiceHealth::new(region_sig))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_attrs_add_and_remove_incident_attribute() {
        let ok = build_attrs(ServiceRegion::Frankfurt, Health::Operational);
        assert!(!ok.0.iter().any(|(k, _)| k == "incident"));
        let warn = build_attrs(ServiceRegion::Tokyo, Health::Degraded);
        assert!(warn.0.iter().any(|(k, v)| k == "incident" && v == "Elevated queue wait"));
    }
}
