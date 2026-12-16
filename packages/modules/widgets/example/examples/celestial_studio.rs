//! Generates a self-contained interactive Web Studio HTML preview page for the Daytime / Moon
//! Live Activity demo (`kind = "celestial"`) using `nativeview_widgets_web::WidgetPreviewSurface`.
//!
//! Usage:
//!   cargo run --manifest-path packages/modules/widgets/example/Cargo.toml \
//!     --example celestial_studio -- /tmp/celestial-studio.html

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;

use nativeview_codec::NvEncode;
use nativeview_svg_web::SvgWebSystem;
use nativeview_widgets::{WidgetBatchSession, WidgetEntryInput, WidgetFamily};
use nativeview_widgets_demo::celestial::CelestialLiveActivity;
use nativeview_widgets_demo::model::{CelestialMode, DemoDomain, KIND_CELESTIAL};
use nativeview_widgets_view::ViewWidgetBatchSession;
use nativeview_widgets_web::{WidgetPreviewAppearance, WidgetPreviewConfig, WidgetPreviewSurface};

const LIVE_ACTIVITY_FAMILIES: [WidgetFamily; 8] = [
    WidgetFamily::LiveActivityLockScreen,
    WidgetFamily::LiveActivityDynamicIslandCompactLeading,
    WidgetFamily::LiveActivityDynamicIslandCompactTrailing,
    WidgetFamily::LiveActivityDynamicIslandMinimal,
    WidgetFamily::LiveActivityDynamicIslandExpandedLeading,
    WidgetFamily::LiveActivityDynamicIslandExpandedTrailing,
    WidgetFamily::LiveActivityDynamicIslandExpandedCenter,
    WidgetFamily::LiveActivityDynamicIslandExpandedBottom,
];

fn render_mode_fragments(
    mode: CelestialMode,
    base_css_out: &mut String,
    style_css_out: &mut String,
    preview_css_out: &mut String,
) -> BTreeMap<&'static str, String> {
    let domain = DemoDomain {
        celestial_mode: mode,
        celestial_rev: match mode {
            CelestialMode::Daytime => 1,
            CelestialMode::Moon => 2,
        },
        ..DemoDomain::default()
    };
    let state_bytes = domain.encode_to_vec().expect("encode DemoDomain");
    let mut fragments = BTreeMap::new();

    for family in LIVE_ACTIVITY_FAMILIES {
        let mut session =
            ViewWidgetBatchSession::new(CelestialLiveActivity::new, KIND_CELESTIAL, family, &[], None);
        let input = WidgetEntryInput {
            kind: KIND_CELESTIAL,
            family,
            config: &[],
            effective_epoch_s: 1_750_000_000,
            state_bytes: &state_bytes,
        };
        let store = session.render_entry(&input).expect("render celestial family");
        let cfg = WidgetPreviewConfig::new(family).with_appearance(WidgetPreviewAppearance::Dark);
        let mut surface = WidgetPreviewSurface::new(cfg);
        surface.register_table_system(SvgWebSystem);
        let ssr = surface.render_preview_ssr(store);
        if base_css_out.is_empty() {
            base_css_out.push_str(&ssr.base_css);
        }
        if preview_css_out.is_empty() {
            preview_css_out.push_str(ssr.preview_css);
        }
        style_css_out.push_str(&ssr.style_css);
        style_css_out.push('\n');
        fragments.insert(family_key(family), ssr.html);
    }
    fragments
}

fn family_key(family: WidgetFamily) -> &'static str {
    match family {
        WidgetFamily::LiveActivityLockScreen => "lock",
        WidgetFamily::LiveActivityDynamicIslandCompactLeading => "compact-leading",
        WidgetFamily::LiveActivityDynamicIslandCompactTrailing => "compact-trailing",
        WidgetFamily::LiveActivityDynamicIslandMinimal => "minimal",
        WidgetFamily::LiveActivityDynamicIslandExpandedLeading => "expanded-leading",
        WidgetFamily::LiveActivityDynamicIslandExpandedTrailing => "expanded-trailing",
        WidgetFamily::LiveActivityDynamicIslandExpandedCenter => "expanded-center",
        WidgetFamily::LiveActivityDynamicIslandExpandedBottom => "expanded-bottom",
        _ => "other",
    }
}

fn render_island_group(id: &str, active: bool, fragments: &BTreeMap<&'static str, String>) -> String {
    let hidden = if active { "" } else { " hidden" };
    format!(
        r#"<div class="mode-panel" data-mode="{id}"{hidden}>
  <div class="island-row">
    <div class="studio-col">
      <div class="slot-label">Dynamic Island · Compact</div>
      <div class="island-pill">
        <div class="island-slot">{cl}</div>
        <div class="island-camera"></div>
        <div class="island-slot">{ct}</div>
      </div>
    </div>
    <div class="studio-col">
      <div class="slot-label">Dynamic Island · Minimal</div>
      <div class="island-minimal">{min}</div>
    </div>
  </div>
  <div class="studio-col">
    <div class="slot-label">Lock Screen Live Activity</div>
    <div class="lock-frame">{lock}</div>
  </div>
  <div class="studio-col">
    <div class="slot-label">Dynamic Island · Expanded</div>
    <div class="island-expanded">
      <div class="island-expanded-top">
        <div class="exp-slot">{el}</div>
        <div class="exp-slot exp-slot-center">{ec}</div>
        <div class="exp-slot">{et}</div>
      </div>
      <div class="exp-bottom">{eb}</div>
    </div>
  </div>
</div>"#,
        cl = fragments["compact-leading"],
        ct = fragments["compact-trailing"],
        min = fragments["minimal"],
        lock = fragments["lock"],
        el = fragments["expanded-leading"],
        ec = fragments["expanded-center"],
        et = fragments["expanded-trailing"],
        eb = fragments["expanded-bottom"],
    )
}

pub fn build_celestial_studio_html() -> String {
    let mut base_css = String::new();
    let mut style_css = String::new();
    let mut preview_css = String::new();

    let daytime = render_mode_fragments(
        CelestialMode::Daytime,
        &mut base_css,
        &mut style_css,
        &mut preview_css,
    );
    let moon = render_mode_fragments(
        CelestialMode::Moon,
        &mut base_css,
        &mut style_css,
        &mut preview_css,
    );

    let daytime_html = render_island_group("daytime", true, &daytime);
    let moon_html = render_island_group("moon", false, &moon);

    let head_meta = nativeview_tables::document_head::DOCUMENT_HEAD_META;
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
{head_meta}
<title>NV Celestial Live Activity · Web Studio Preview</title>
<style>
{base_css}
{preview_css}
{style_css}
body {{
  margin: 0;
  min-height: 100vh;
  background: radial-gradient(circle at 20% 10%, #1e293b 0%, #090d16 70%);
  color: #f8fafc;
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Display", "Inter", sans-serif;
  display: flex;
  justify-content: center;
  padding: 28px 20px 48px;
}}
.studio {{
  width: 100%;
  max-width: 720px;
  display: flex;
  flex-direction: column;
  gap: 20px;
}}
.toolbar {{
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 18px;
  border-radius: 16px;
  background: rgba(255, 255, 255, 0.06);
  border: 1px solid rgba(255, 255, 255, 0.12);
}}
.toolbar h1 {{
  margin: 0;
  font-size: 16px;
  font-weight: 650;
}}
.toolbar .meta {{
  font-size: 12px;
  color: #94a3b8;
}}
.toggle-btn {{
  appearance: none;
  border: 1px solid rgba(255, 255, 255, 0.22);
  background: linear-gradient(135deg, #2563eb, #4f46e5);
  color: #fff;
  font-size: 13px;
  font-weight: 600;
  padding: 9px 16px;
  border-radius: 999px;
  cursor: pointer;
  transition: transform 180ms ease, filter 180ms ease;
}}
.toggle-btn:hover {{ filter: brightness(1.1); }}
.toggle-btn:active {{ transform: scale(0.97); }}
.mode-panel {{
  display: flex;
  flex-direction: column;
  gap: 22px;
}}
.mode-panel[hidden] {{ display: none; }}
.island-row {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 24px;
}}
.studio-col {{
  display: flex;
  flex-direction: column;
  gap: 8px;
}}
.slot-label {{
  font-size: 11px;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: #94a3b8;
}}
.island-pill {{
  display: inline-flex;
  align-items: center;
  align-self: flex-start;
  width: fit-content;
  gap: 10px;
  padding: 4px 10px;
  background: #000;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
}}
.island-camera {{
  width: 54px;
  height: 18px;
  border-radius: 999px;
  background: #0a0a0c;
}}
.island-minimal {{
  display: inline-flex;
  align-items: center;
  justify-content: center;
  align-self: flex-start;
  width: fit-content;
  background: #000;
  border-radius: 999px;
  padding: 2px;
  border: 1px solid rgba(255, 255, 255, 0.14);
}}
.island-expanded {{
  width: 416px;
  max-width: 100%;
  box-sizing: border-box;
  padding: 12px 14px;
  border-radius: 32px;
  background: #02040a;
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 18px 46px rgba(0, 0, 0, 0.55);
  display: flex;
  flex-direction: column;
  gap: 6px;
}}
.island-expanded-top {{
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  width: 100%;
}}
.exp-slot {{
  min-width: 0;
  flex: 0 1 auto;
}}
.exp-slot-center {{
  flex: 1 1 auto;
  display: flex;
  justify-content: center;
}}
.exp-slot [data-nv-widget-preview="true"] {{
  width: auto !important;
  max-width: 100%;
}}
.exp-slot [data-nv-widget-preview="true"] * {{
  white-space: nowrap;
}}
.exp-bottom {{
  width: 100%;
}}
.exp-bottom [data-nv-widget-preview="true"] {{
  width: 100% !important;
}}
.lock-frame {{
  display: inline-block;
  width: fit-content;
  max-width: 364px;
  align-self: flex-start;
  border-radius: 22px;
  overflow: hidden;
  box-shadow: 0 18px 42px rgba(0, 0, 0, 0.45);
}}
[data-nv-widget-preview="true"] {{
  transition: background 450ms ease, opacity 350ms ease, transform 450ms cubic-bezier(0.22, 1, 0.36, 1);
}}
</style>
</head>
<body>
  <main class="studio">
    <header class="toolbar">
      <div>
        <h1>Celestial Live Activity · Web Studio</h1>
        <div class="meta" id="mode-indicator">Active mode: Daytime (82% done)</div>
      </div>
      <button class="toggle-btn" id="toggle-celestial-btn" type="button">Toggle Daytime / Moon</button>
    </header>
    {daytime_html}
    {moon_html}
  </main>
<script>
(function() {{
  let mode = "daytime";
  const indicator = document.getElementById("mode-indicator");
  const panels = Array.from(document.querySelectorAll(".mode-panel"));
  function applyMode(next) {{
    mode = next;
    for (const panel of panels) {{
      panel.hidden = panel.getAttribute("data-mode") !== mode;
    }}
    indicator.textContent = mode === "daytime"
      ? "Active mode: Daytime (82% done)"
      : "Active mode: Moon (80.4% lit)";
  }}
  function toggle() {{
    applyMode(mode === "daytime" ? "moon" : "daytime");
  }}
  document.getElementById("toggle-celestial-btn").addEventListener("click", toggle);
  document.addEventListener("click", function(ev) {{
    const actionEl = ev.target.closest("[data-nv-widget-action-id]");
    if (actionEl) {{
      ev.preventDefault();
      toggle();
    }}
  }});
}})();
</script>
</body>
</html>
"#
    )
}

fn main() {
    let html = build_celestial_studio_html();
    if let Some(out_path) = env::args().nth(1) {
        let path = PathBuf::from(out_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).expect("create output directory");
            }
        }
        fs::write(&path, html).expect("write celestial studio HTML");
        println!("Wrote Celestial Web Studio preview to {}", path.display());
    } else {
        print!("{html}");
    }
}
