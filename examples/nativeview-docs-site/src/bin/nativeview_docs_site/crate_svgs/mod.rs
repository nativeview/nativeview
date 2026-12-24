//! Branded documentation SVG asset generator (`<out_dir>/assets/docs/`).
//!
//! Emits crisp, pure-SVG visuals (zero `<style>`, zero `<foreignObject>`, zero `<script>`,
//! system sans/mono fonts) hosted at `https://nativeview.org/assets/docs/<name>.svg` so the root
//! `README.md`, `crates.io` package pages, and `docs.rs` crate docs share one live visual system
//! without committing generated assets to git.

mod controls;
mod graphics;
mod indicators;
mod modules;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_charts::svg::{render_standalone_svg, write_xml_escaped};
use nativeview_charts::{ChartColorSlot, ChartPalette, ChartPoint, ChartSeries, ChartSpec};
use nativeview_store::Rgba;
use nativeview_ui::{Appearance, Skin, TenantBrand, ThemeConfig};

const SANS_FONT: &str =
    "-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica Neue,sans-serif";
const MONO_FONT: &str = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace";

#[derive(Clone, Copy)]
pub(super) struct DocTheme {
    pub(super) canvas: Rgba,
    pub(super) card: Rgba,
    pub(super) elevated: Rgba,
    pub(super) border: Rgba,
    pub(super) text: Rgba,
    pub(super) muted: Rgba,
    pub(super) accent: Rgba,
    pub(super) accent_fill: Rgba,
    pub(super) on_accent: Rgba,
    pub(super) accent_soft: Rgba,
    pub(super) teal: Rgba,
    pub(super) amber: Rgba,
    pub(super) violet: Rgba,
    pub(super) rose: Rgba,
    pub(super) palette: ChartPalette,
}

impl DocTheme {
    pub(super) fn from_appearance(appearance: Appearance) -> Self {
        let th = ThemeConfig::new(Skin::Precision)
            .with_tenant(TenantBrand::DOCS)
            .resolve(appearance);
        Self {
            canvas: Rgba::from(th.surface.canvas),
            card: Rgba::from(th.surface.base),
            elevated: Rgba::from(th.surface.subtle),
            border: Rgba::from(th.border.default),
            text: Rgba::from(th.text.primary),
            muted: Rgba::from(th.text.secondary),
            accent: Rgba::from(th.status.accent.text),
            accent_fill: Rgba::from(th.status.accent.solid),
            on_accent: Rgba::from(th.status.accent.on_solid),
            accent_soft: Rgba::from(th.status.accent.subtle),
            teal: Rgba::from(th.status.success.text),
            amber: Rgba::from(th.status.warning.text),
            violet: Rgba::from(th.status.info.text),
            rose: Rgba::from(th.status.danger.text),
            palette: th.charts,
        }
    }

    pub(super) fn dark() -> Self {
        Self::from_appearance(Appearance::DARK)
    }

    pub(super) fn light() -> Self {
        Self::from_appearance(Appearance::LIGHT)
    }

    pub(super) fn high_contrast(scheme: ColorScheme) -> Self {
        Self::from_appearance(Appearance {
            scheme,
            contrast: ContrastLevel::High,
        })
    }
}

/// Emits all branded documentation SVGs into `<out_dir>/assets/docs/`.
pub(crate) fn emit_docs_svgs(out_dir: &Path) -> Result<Vec<(String, usize)>, String> {
    let docs_dir = out_dir.join("assets").join("docs");
    fs::create_dir_all(&docs_dir)
        .map_err(|e| format!("create {}: {e}", docs_dir.display()))?;

    let files = build_all_docs_svgs();
    let mut summary = Vec::with_capacity(files.len());
    for (name, content) in files {
        let path = docs_dir.join(&name);
        fs::write(&path, &content).map_err(|e| format!("write {}: {e}", path.display()))?;
        summary.push((format!("docs/{name}"), content.len()));
    }
    Ok(summary)
}

fn build_all_docs_svgs() -> Vec<(String, String)> {
    let dark = DocTheme::dark();
    let light = DocTheme::light();
    let mut out = vec![
        ("logo.svg".to_owned(), render_brand_logo(dark, false)),
        ("favicon.svg".to_owned(), render_brand_logo(dark, true)),
        ("hero-dark.svg".to_owned(), render_hero_svg(dark)),
        ("hero-light.svg".to_owned(), render_hero_svg(light)),
    ];
    type ThemedSvgEntry = (&'static str, fn(DocTheme) -> String);
    let themed: [ThemedSvgEntry; 24] = [
        ("arch-overview", render_arch_svg),
        ("reactivity-flow", render_reactivity_svg),
        ("nodestore-layout", render_nodestore_svg),
        ("fullstack-flow", render_fullstack_svg),
        ("ui-theme-showcase", modules::render_ui_theme_svg),
        ("backends-pipeline", modules::render_backends_svg),
        ("module-charts", modules::render_charts_showcase_svg),
        ("module-platform-host", modules::render_platform_host_svg),
        ("module-camera", modules::render_camera_svg),
        ("module-gauge", indicators::render_gauge_svg),
        ("module-progress", indicators::render_progress_svg),
        ("module-toggle", indicators::render_toggle_svg),
        ("module-date-text", indicators::render_date_text_svg),
        ("module-svg", graphics::render_svg_module_svg),
        ("module-motion", graphics::render_motion_svg),
        ("module-physics", graphics::render_physics_svg),
        ("module-graph-layout", graphics::render_graph_layout_svg),
        ("module-icons", graphics::render_icons_svg),
        ("module-text-input", controls::render_text_input_svg),
        ("module-shortcuts", controls::render_shortcuts_svg),
        ("module-adaptive-paint", controls::render_adaptive_paint_svg),
        ("core-style", controls::render_style_svg),
        ("framework-i18n", controls::render_i18n_svg),
        ("framework-docs-mdx", controls::render_docs_mdx_svg),
    ];
    for (base, render) in themed {
        let dark_svg = render(dark);
        let light_svg = render(light);
        out.push((format!("{base}-dark.svg"), dark_svg.clone()));
        out.push((format!("{base}-light.svg"), light_svg));
        out.push((format!("{base}.svg"), dark_svg));
    }
    out
}

pub(super) fn hex(c: Rgba) -> String {
    let mut s = String::with_capacity(16);
    ChartPalette::write_svg_color(c, &mut s);
    s
}

pub(super) fn finish_svg(w: f32, h: f32, title: &str, defs: &str, body: &str) -> String {
    let mut out = String::with_capacity(defs.len() + body.len() + 256);
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w:.0} {h:.0}\" width=\"{w:.0}\" height=\"{h:.0}\" role=\"img\"><title>"
    );
    write_xml_escaped(title, &mut out);
    out.push_str("</title>");
    if !defs.is_empty() {
        out.push_str("<defs>");
        out.push_str(defs);
        out.push_str("</defs>");
    }
    out.push_str(body);
    out.push_str("</svg>\n");
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) fn rect(
    out: &mut String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rx: f32,
    fill: Rgba,
    stroke: Option<Rgba>,
) {
    match stroke {
        Some(st) => {
            let _ = write!(
                out,
                "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"{rx:.1}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                hex(fill),
                hex(st)
            );
        }
        None => {
            let _ = write!(
                out,
                "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"{rx:.1}\" fill=\"{}\"/>",
                hex(fill)
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn text(
    out: &mut String,
    x: f32,
    y: f32,
    size: u8,
    weight: u16,
    mono: bool,
    fill: Rgba,
    anchor: &str,
    content: &str,
) {
    let font = if mono { MONO_FONT } else { SANS_FONT };
    let _ = write!(
        out,
        "<text x=\"{x:.1}\" y=\"{y:.1}\" text-anchor=\"{anchor}\" font-family=\"{font}\" font-size=\"{size}\" font-weight=\"{weight}\" fill=\"{}\">",
        hex(fill)
    );
    write_xml_escaped(content, out);
    out.push_str("</text>");
}

pub(super) fn pill(out: &mut String, x: f32, y: f32, w: f32, label: &str, bg: Rgba, fg: Rgba) {
    rect(out, x, y, w, 22.0, 11.0, bg, None);
    text(out, x + w * 0.5, y + 14.5, 10, 700, true, fg, "middle", label);
}

pub(super) fn arrow_h(out: &mut String, x1: f32, x2: f32, y: f32, color: Rgba) {
    let c = hex(color);
    let tip = x2 - 6.0;
    let _ = write!(
        out,
        "<line x1=\"{x1:.1}\" y1=\"{y:.1}\" x2=\"{tip:.1}\" y2=\"{y:.1}\" stroke=\"{c}\" stroke-width=\"1.8\"/><polygon points=\"{x2:.1},{y:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"{c}\"/>",
        x2 - 7.0,
        y - 4.0,
        x2 - 7.0,
        y + 4.0
    );
}

fn arrow_v(out: &mut String, x: f32, y1: f32, y2: f32, color: Rgba) {
    let c = hex(color);
    let tip = y2 - 6.0;
    let _ = write!(
        out,
        "<line x1=\"{x:.1}\" y1=\"{y1:.1}\" x2=\"{x:.1}\" y2=\"{tip:.1}\" stroke=\"{c}\" stroke-width=\"1.8\"/><polygon points=\"{x:.1},{y2:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"{c}\"/>",
        x - 4.0,
        y2 - 7.0,
        x + 4.0,
        y2 - 7.0
    );
}

fn brand_mark(out: &mut String, x: f32, y: f32, scale: f32, accent: Rgba, fg: Rgba) {
    let _ = write!(out, "<g transform=\"translate({x:.1},{y:.1}) scale({scale:.3})\">");
    rect(out, 0.0, 0.0, 48.0, 11.5, 3.5, accent, None);
    rect(out, 0.0, 16.25, 21.75, 11.5, 3.5, fg, None);
    rect(out, 26.25, 16.25, 21.75, 11.5, 3.5, fg, None);
    rect(out, 0.0, 32.5, 13.0, 11.5, 3.5, fg, None);
    rect(out, 17.5, 32.5, 13.0, 11.5, 3.5, fg, None);
    rect(out, 35.0, 32.5, 13.0, 11.5, 3.5, fg, None);
    out.push_str("</g>");
}

fn render_brand_logo(t: DocTheme, rounded_bg: bool) -> String {
    let mut body = String::with_capacity(512);
    rect(&mut body, 0.0, 0.0, 64.0, 64.0, 14.0, t.canvas, None);
    if rounded_bg {
        brand_mark(&mut body, 13.0, 15.0, 0.792, t.accent_fill, t.text);
    } else {
        brand_mark(&mut body, 8.0, 10.0, 1.0, t.accent_fill, t.text);
    }
    finish_svg(64.0, 64.0, "Native View Engine", "", &body)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn embed_chart(
    spec: &ChartSpec,
    palette: &ChartPalette,
    tx: f32,
    ty: f32,
    w: f32,
    h: f32,
    defs: &mut String,
    seen_ids: &mut BTreeSet<String>,
    body: &mut String,
) {
    let raw = render_standalone_svg(spec, palette, w, h);
    let (Some(open_end), Some(close_start)) = (raw.find('>'), raw.rfind("</svg>")) else {
        return;
    };
    let inner = &raw[open_end + 1..close_start];
    if let (Some(ds), Some(de)) = (inner.find("<defs>"), inner.find("</defs>")) {
        let frag = inner[ds + 6..de].trim();
        if !frag.is_empty() && seen_ids.insert(frag.to_owned()) {
            defs.push_str(frag);
        }
        let _ = write!(body, "<g transform=\"translate({tx:.1},{ty:.1})\">");
        body.push_str(&inner[..ds]);
        body.push_str(&inner[de + 7..]);
        body.push_str("</g>");
    } else {
        let _ = write!(
            body,
            "<g transform=\"translate({tx:.1},{ty:.1})\">{}</g>",
            inner.trim()
        );
    }
}

fn render_hero_svg(t: DocTheme) -> String {
    let (w, h) = (920.0_f32, 410.0_f32);
    let mut defs = String::new();
    let mut seen = BTreeSet::new();
    let mut b = String::with_capacity(14_000);

    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 16.0, t.canvas, Some(t.border));

    brand_mark(&mut b, 28.0, 26.0, 0.68, t.accent, t.text);
    text(&mut b, 72.0, 42.0, 20, 800, false, t.text, "start", "Native View Engine");
    text(&mut b, 72.0, 60.0, 12, 500, false, t.muted, "start", "Write declarative UI once in Rust. Render natively on OS Views, Skia GPU, and Web WASM/SSR.");
    pill(&mut b, 676.0, 28.0, 102.0, "ZERO VDOM", t.accent_soft, t.accent);
    pill(&mut b, 786.0, 28.0, 106.0, "ZERO JS VM", t.elevated, t.teal);

    rect(&mut b, 28.0, 82.0, 324.0, 300.0, 12.0, t.card, Some(t.border));
    text(&mut b, 44.0, 104.0, 11, 700, true, t.muted, "start", "src/app.rs");
    pill(&mut b, 250.0, 89.0, 88.0, "nativeview", t.accent_soft, t.accent);

    let lines: [(usize, &str, Rgba); 14] = [
        (0, "#[component]", t.violet),
        (0, "fn Dashboard() -> impl View {", t.text),
        (1, "let count = Signal::new(42);", t.teal),
        (1, "view! {", t.text),
        (2, "Card {", t.accent),
        (3, "Text(\"Live Metrics\")", t.amber),
        (3, "ChartView(spec: metrics())", t.text),
        (3, "Row(gap: 8.0) {", t.accent),
        (4, "Badge(label: \"OKLCH\")", t.teal),
        (4, "Button(", t.accent),
        (5, "on_press: move |()| count.set(43),", t.muted),
        (4, ") { Text(\"Sync (42)\") }", t.amber),
        (3, "}", t.accent),
        (2, "} } }", t.text),
    ];
    for (idx, (indent, line, col)) in lines.iter().enumerate() {
        text(
            &mut b,
            42.0 + (*indent as f32) * 10.0,
            132.0 + idx as f32 * 17.5,
            10,
            500,
            true,
            *col,
            "start",
            line,
        );
    }

    arrow_h(&mut b, 356.0, 384.0, 232.0, t.accent);

    rect(&mut b, 390.0, 82.0, 290.0, 198.0, 12.0, t.card, Some(t.border));
    rect(&mut b, 390.0, 82.0, 290.0, 28.0, 12.0, t.elevated, Some(t.border));
    let _ = write!(
        b,
        "<circle cx=\"406\" cy=\"96\" r=\"4\" fill=\"{}\"/><circle cx=\"420\" cy=\"96\" r=\"4\" fill=\"{}\"/><circle cx=\"434\" cy=\"96\" r=\"4\" fill=\"{}\"/>",
        hex(t.rose), hex(t.amber), hex(t.teal)
    );
    text(&mut b, 452.0, 100.0, 10, 700, true, t.muted, "start", "Skia GPU · Metal / Vulkan / D3D12");
    text(&mut b, 406.0, 128.0, 12, 700, false, t.text, "start", "Live Metrics");
    pill(&mut b, 588.0, 114.0, 78.0, "120 Hz", t.accent_soft, t.accent);

    let mini_chart = ChartSpec::line()
        .show_axes(false)
        .show_grid(true)
        .series(
            ChartSeries::new("Frame", ChartColorSlot::Series1)
                .area_fill(true)
                .points(vec![
                    ChartPoint::new(0.0, 18.0),
                    ChartPoint::new(1.0, 26.0),
                    ChartPoint::new(2.0, 23.0),
                    ChartPoint::new(3.0, 34.0),
                    ChartPoint::new(4.0, 31.0),
                    ChartPoint::new(5.0, 44.0),
                ]),
        );
    embed_chart(&mini_chart, &t.palette, 404.0, 138.0, 262.0, 92.0, &mut defs, &mut seen, &mut b);
    pill(&mut b, 406.0, 244.0, 96.0, "OKLCH Theme", t.elevated, t.teal);
    rect(&mut b, 564.0, 242.0, 102.0, 26.0, 8.0, t.accent_fill, None);
    text(&mut b, 615.0, 259.0, 11, 700, false, t.on_accent, "middle", "Sync (42)");

    rect(&mut b, 696.0, 82.0, 196.0, 300.0, 22.0, t.card, Some(t.border));
    rect(&mut b, 764.0, 92.0, 60.0, 6.0, 3.0, t.border, None);
    text(&mut b, 794.0, 116.0, 10, 700, true, t.muted, "middle", "UIKit · SwiftUI · Android");
    rect(&mut b, 712.0, 128.0, 164.0, 72.0, 10.0, t.elevated, Some(t.border));
    text(&mut b, 724.0, 148.0, 11, 700, false, t.text, "start", "Live Metrics");
    text(&mut b, 724.0, 170.0, 18, 800, true, t.accent, "start", "42 ops/ms");
    text(&mut b, 724.0, 188.0, 10, 500, false, t.teal, "start", "0 allocs / frame");

    rect(&mut b, 712.0, 212.0, 164.0, 56.0, 10.0, t.elevated, Some(t.border));
    text(&mut b, 724.0, 232.0, 10, 700, false, t.muted, "start", "HOST NATIVE");
    text(&mut b, 724.0, 250.0, 11, 600, false, t.text, "start", "Direct C ABI · NvSceneView");

    rect(&mut b, 712.0, 280.0, 164.0, 34.0, 10.0, t.accent_fill, None);
    text(&mut b, 794.0, 301.0, 12, 700, false, t.on_accent, "middle", "Sync (42)");
    pill(&mut b, 738.0, 330.0, 112.0, "WidgetKit + APK", t.elevated, t.amber);

    rect(&mut b, 390.0, 294.0, 290.0, 88.0, 12.0, t.card, Some(t.border));
    text(&mut b, 406.0, 316.0, 10, 700, true, t.muted, "start", "Web WASM DOM + Streaming DSD SSR");
    text(&mut b, 406.0, 338.0, 11, 600, false, t.text, "start", "Semantic HTML5 · Zero Inline JS CSP");
    pill(&mut b, 406.0, 349.0, 82.0, "CBOR RPC", t.elevated, t.violet);
    pill(&mut b, 496.0, 349.0, 82.0, "CRDT Sync", t.elevated, t.teal);
    pill(&mut b, 586.0, 349.0, 78.0, "Hot Reload", t.accent_soft, t.accent);

    finish_svg(w, h, "Native View Engine Hero Overview", &defs, &b)
}

fn render_arch_svg(t: DocTheme) -> String {
    let (w, h) = (920.0_f32, 340.0_f32);
    let mut b = String::with_capacity(8_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));

    text(&mut b, 24.0, 32.0, 15, 800, false, t.text, "start", "Native View Engine — Single-IR Data-Oriented Architecture");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "One NodeStore · Zero VDOM · All Platforms");

    rect(&mut b, 24.0, 50.0, 872.0, 64.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 72.0, 11, 800, true, t.accent, "start", "1. DECLARATIVE UI & FULLSTACK FRAMEWORK");
    let fw = ["nativeview-view (view!)", "nativeview-reactive", "nativeview-ui (OKLCH)", "nativeview-router", "rpc · query · ssr · sync"];
    for (i, label) in fw.iter().enumerate() {
        let bx = 40.0 + i as f32 * 169.0;
        rect(&mut b, bx, 82.0, 160.0, 24.0, 6.0, t.elevated, Some(t.border));
        text(&mut b, bx + 80.0, 98.0, 10, 600, true, t.text, "middle", label);
    }

    arrow_v(&mut b, 460.0, 114.0, 134.0, t.accent);

    rect(&mut b, 24.0, 134.0, 872.0, 76.0, 10.0, t.card, Some(t.accent));
    text(&mut b, 40.0, 156.0, 11, 800, true, t.teal, "start", "2. DATA-ORIENTED CORE IR & ZERO-COPY ABI");
    let core_boxes = [
        ("NodeStore", "32B NodeRow + u32 word tables", t.teal),
        ("Layout & Physics", "Taffy Flexbox/Grid + Scroll/Spring", t.accent),
        ("Transaction → ChangeSet", "In-process (&NodeStore) or NV02 wire", t.violet),
        ("NvSceneView C ABI", "6-lang codegen (C++/Swift/Java/Dart/TS)", t.amber),
    ];
    for (i, (title, sub, col)) in core_boxes.iter().enumerate() {
        let bx = 40.0 + i as f32 * 212.0;
        rect(&mut b, bx, 164.0, 202.0, 38.0, 7.0, t.elevated, Some(*col));
        text(&mut b, bx + 10.0, 180.0, 10, 700, true, *col, "start", title);
        text(&mut b, bx + 10.0, 194.0, 9, 500, false, t.muted, "start", sub);
    }

    arrow_v(&mut b, 240.0, 210.0, 232.0, t.teal);
    arrow_v(&mut b, 680.0, 210.0, 232.0, t.amber);

    rect(&mut b, 24.0, 232.0, 428.0, 88.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 254.0, 11, 800, true, t.teal, "start", "3A. RENDERING BACKENDS & NATIVE HOSTS");
    text(&mut b, 40.0, 274.0, 11, 600, false, t.text, "start", "Native OS Views: AppKit, UIKit/SwiftUI, Android/Compose, GTK4, Qt6, Win32");
    text(&mut b, 40.0, 293.0, 11, 600, false, t.text, "start", "GPU & Web: Skia (Metal/Vulkan/D3D12), Web WASM + SSR, Headless");
    text(&mut b, 40.0, 310.0, 10, 500, true, t.muted, "start", "Flutter dart:ffi · React Native Fabric · Zero C++ shadow tree");

    rect(&mut b, 468.0, 232.0, 428.0, 88.0, 10.0, t.card, Some(t.border));
    text(&mut b, 484.0, 254.0, 11, 800, true, t.amber, "start", "3B. STANDALONE CAPABILITY MODULES (OPT-IN)");
    text(&mut b, 484.0, 274.0, 11, 600, false, t.text, "start", "Visuals: charts · svg · gauge · progress · icons · image · gpu-canvas · motion");
    text(&mut b, 484.0, 293.0, 11, 600, false, t.text, "start", "OS Services: clipboard · linking · haptics · system-env · tv · accessibility");
    text(&mut b, 484.0, 310.0, 10, 500, true, t.muted, "start", "Zero core coupling · Table & Direct-FFI extension points");

    finish_svg(w, h, "Native View Engine Architecture Overview", "", &b)
}

fn render_reactivity_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 240.0_f32);
    let mut b = String::with_capacity(5_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "Push-Pull Fine-Grained Reactivity → Direct NodeStore Writes");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "Zero VDOM · Glitch-Free Two-Wave Flush");

    let stages = [
        ("1. Signal<T>", "Flat-slab StateSlab", "or LocalSignal<T>", t.accent),
        ("2. Memo<T>", "Clean | Check | Dirty", "Lazy pull recompute", t.violet),
        ("3. Effect / View", "Fine-grained prop", "bindings in view!", t.teal),
        ("4. NodeStore Tx", "Branchless u32 word", "writes → ChangeSet", t.amber),
    ];
    for (i, (title, l1, l2, col)) in stages.iter().enumerate() {
        let bx = 24.0 + i as f32 * 208.0;
        rect(&mut b, bx, 60.0, 186.0, 96.0, 10.0, t.card, Some(*col));
        text(&mut b, bx + 14.0, 84.0, 12, 800, true, *col, "start", title);
        text(&mut b, bx + 14.0, 108.0, 11, 600, false, t.text, "start", l1);
        text(&mut b, bx + 14.0, 126.0, 11, 500, false, t.muted, "start", l2);
        if i < 3 {
            arrow_h(&mut b, bx + 188.0, bx + 206.0, 108.0, *col);
        }
    }

    rect(&mut b, 24.0, 174.0, 812.0, 46.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 40.0, 194.0, 10, 700, true, t.teal, "start", "EVENT LOOP:");
    text(&mut b, 124.0, 194.0, 11, 500, false, t.text, "start", "EventRegistry (stack bubbling) → mutates Signal → ReactiveSurface::reconcile() → StoreBackend::apply()");
    text(&mut b, 40.0, 211.0, 10, 500, true, t.muted, "start", "Hot reload snapshots StateSlab verbatim with XXH64 checksum & 3-way merge.");

    finish_svg(w, h, "NativeView Push-Pull Reactivity Flow", "", &b)
}

fn render_nodestore_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 260.0_f32);
    let mut b = String::with_capacity(5_500);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "NodeStore — Cache-Line Word Tables, Zero-Copy Commit & NV02 Wire");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "0 steady-state heap allocs");

    rect(&mut b, 24.0, 52.0, 444.0, 184.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 74.0, 11, 800, true, t.accent, "start", "SINGLE-OWNER NODESTORE");
    let rows = [
        ("NodeRow [N]", "32 B fixed · parent, Span<Child>, TableSet mask", t.accent),
        ("Dense / Sparse Columns", "#[derive(NvTable)] <= 32 u32 words/row", t.teal),
        ("StrArena + SpanPool", "Contiguous validated UTF-8 & child spans", t.violet),
        ("ResourceStore", "Deduplicated FlatResource blobs (SVG, Charts)", t.amber),
    ];
    for (i, (k, v, col)) in rows.iter().enumerate() {
        let ry = 86.0 + i as f32 * 35.0;
        rect(&mut b, 40.0, ry, 412.0, 28.0, 6.0, t.elevated, Some(t.border));
        text(&mut b, 50.0, ry + 18.0, 10, 700, true, *col, "start", k);
        text(&mut b, 198.0, ry + 18.0, 10, 500, false, t.muted, "start", v);
    }

    arrow_h(&mut b, 472.0, 502.0, 104.0, t.teal);
    arrow_h(&mut b, 472.0, 502.0, 184.0, t.amber);

    rect(&mut b, 508.0, 52.0, 328.0, 84.0, 10.0, t.card, Some(t.teal));
    text(&mut b, 524.0, 74.0, 11, 800, true, t.teal, "start", "TIER 1 · IN-PROCESS (ZERO ENCODE)");
    text(&mut b, 524.0, 96.0, 11, 600, false, t.text, "start", "Transaction::commit_into() → &ChangeSet");
    text(&mut b, 524.0, 116.0, 10, 500, false, t.muted, "start", "SkiaBackend · WebBackend · HeadlessBackend");

    rect(&mut b, 508.0, 152.0, 328.0, 84.0, 10.0, t.card, Some(t.amber));
    text(&mut b, 524.0, 174.0, 11, 800, true, t.amber, "start", "TIER 2 · C ABI & NV02 WIRE");
    text(&mut b, 524.0, 196.0, 11, 600, false, t.text, "start", "NvSceneView slabs + table-major NV02 frames");
    text(&mut b, 524.0, 216.0, 10, 500, false, t.muted, "start", "C++20 · Swift · Kotlin/JNI · Dart · TS · Frame-0");

    finish_svg(w, h, "NodeStore Memory Layout and Wire Pipeline", "", &b)
}

fn render_fullstack_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 260.0_f32);
    let mut b = String::with_capacity(5_500);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "Fullstack Rust — Typed CBOR RPC, Streaming SSR, Query Cache & CRDT Sync");

    let cols = [
        ("RPC & Server", "nativeview-rpc · server", "Integer-keyed CBOR", "Hyper · Fetch · WASI-P2", "Tag64 invalidation", t.accent),
        ("Query & Streaming SSR", "nativeview-query · ssr", "Flat-SoA QueryClient", "Out-of-order DSD <slot>", "NV0Q v2 hydration", t.violet),
        ("Multiplayer Sync", "nativeview-sync · wire", "64B CRDT SyncDoc", "48B PresenceTable", "QUIC / WT / WSS", t.teal),
    ];
    for (i, (title, crates, a, c, d, col)) in cols.iter().enumerate() {
        let bx = 24.0 + i as f32 * 276.0;
        rect(&mut b, bx, 52.0, 260.0, 184.0, 10.0, t.card, Some(*col));
        text(&mut b, bx + 16.0, 76.0, 13, 800, false, *col, "start", title);
        text(&mut b, bx + 16.0, 94.0, 10, 600, true, t.muted, "start", crates);
        for (j, item) in [a, c, d].iter().enumerate() {
            let iy = 112.0 + j as f32 * 36.0;
            rect(&mut b, bx + 16.0, iy, 228.0, 28.0, 6.0, t.elevated, Some(t.border));
            text(&mut b, bx + 26.0, iy + 18.0, 11, 600, false, t.text, "start", item);
        }
        if i < 2 {
            arrow_h(&mut b, bx + 262.0, bx + 274.0, 144.0, *col);
        }
    }

    finish_svg(w, h, "NativeView Fullstack RPC, SSR, Query, and Sync", "", &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_url_refs(svg: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut rest = svg;
        while let Some(idx) = rest.find("url(#") {
            let after = &rest[idx + 5..];
            if let Some(end) = after.find(')') {
                out.push(&after[..end]);
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        out
    }

    #[test]
    fn all_docs_svgs_are_valid_and_github_crates_io_safe() {
        let svgs = build_all_docs_svgs();
        assert_eq!(svgs.len(), 76);
        for (name, svg) in svgs {
            assert!(
                svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""),
                "{name}: missing svg root"
            );
            assert!(svg.trim_end().ends_with("</svg>"), "{name}: unclosed svg");
            for forbidden in ["<script", "<foreignObject", "<style", "NaN", "Infinity"] {
                assert!(!svg.contains(forbidden), "{name}: contains forbidden `{forbidden}`");
            }
            let defs_section = svg
                .find("<defs>")
                .and_then(|s| svg.find("</defs>").map(|e| &svg[s..e]))
                .unwrap_or("");
            for id in collect_url_refs(&svg) {
                assert!(
                    defs_section.contains(&format!("id=\"{id}\"")),
                    "{name}: url(#{id}) missing from <defs>"
                );
            }
        }
    }

    #[test]
    fn emit_docs_svgs_writes_assets_docs_directory() {
        let tmp = std::env::temp_dir().join(format!("nv_docs_svgs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let summary = emit_docs_svgs(&tmp).expect("emit docs svgs");
        assert_eq!(summary.len(), 76);
        assert!(tmp.join("assets/docs/hero-dark.svg").exists());
        assert!(tmp.join("assets/docs/module-camera-dark.svg").exists());
        assert!(tmp.join("assets/docs/module-camera-light.svg").exists());
        assert!(tmp.join("assets/docs/module-charts-light.svg").exists());
        assert!(tmp.join("assets/docs/module-gauge-dark.svg").exists());
        assert!(tmp.join("assets/docs/module-gauge-light.svg").exists());
        assert!(tmp.join("assets/docs/core-style-light.svg").exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
