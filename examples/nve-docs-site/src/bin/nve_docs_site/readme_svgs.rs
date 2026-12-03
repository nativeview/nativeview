//! Option 1A Dark/Light GitHub Pages README SVG generator (`dist/docs/assets/`).
//!
//! Emits 4 pure, GitHub-safe standalone SVGs (`920px` wide, zero `<style>`, zero
//! `<foreignObject>`, zero `<script>`, system sans/mono fonts) using
//! `nve_charts::svg::render_standalone_svg` + `nve_progress_schema` + `nve_bench_schema`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use nve_charts::svg::{render_standalone_svg, write_xml_escaped};
use nve_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartPalette, ChartPoint, ChartReferenceLine,
    ChartSeries, ChartSpec, TreemapWeighting,
};
use nve_docs_site::benchmarks::data::{
    BASELINE_BENCHMARKS, BASELINE_COMMIT, BASELINE_GENERATED_AT, BASELINE_MACHINE,
    BenchCategory, STUDIO_WASM_GZIP_KIB, WASM_BROTLI_BUDGET_KB, build_hot_path_bar_spec,
    build_wall_clock_trend_spec, format_bytes, latest_deterministic_metrics,
};
use nve_docs_site::progress::data::{
    PROGRESS_CARGO_CRATES, PROGRESS_HOST_COUNT, PROGRESS_LEVEL_COUNTS, PROGRESS_MODULE_COUNT,
    PROGRESS_TRACKED_DIRS, PROGRESS_UPDATED, build_growth_trend_spec, build_maturity_trend_spec,
    build_treemap_spec, readiness_percentages,
};
use nve_store::Rgba;

const SANS_FONT: &str =
    "-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica Neue,sans-serif";
const MONO_FONT: &str = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace";
const SVG_WIDTH: f32 = 920.0;

#[derive(Clone, Copy)]
struct GithubSurfaceTheme {
    canvas: Rgba,
    card: Rgba,
    border: Rgba,
    text: Rgba,
    muted: Rgba,
    accent: Rgba,
    success: Rgba,
    warning: Rgba,
    palette: ChartPalette,
}

impl GithubSurfaceTheme {
    const DARK: Self = Self {
        canvas: Rgba::rgb(0x0d, 0x11, 0x17),
        card: Rgba::rgb(0x16, 0x1b, 0x22),
        border: Rgba::rgb(0x30, 0x36, 0x3d),
        text: Rgba::rgb(0xe6, 0xed, 0xf3),
        muted: Rgba::rgb(0x8b, 0x94, 0x9e),
        accent: Rgba::rgb(0x58, 0xa6, 0xff),
        success: Rgba::rgb(0x34, 0xd3, 0x99),
        warning: Rgba::rgb(0xfb, 0xbf, 0x24),
        palette: ChartPalette {
            bg: Rgba::rgb(0x16, 0x1b, 0x22),
            surface: Rgba::rgb(0x0d, 0x11, 0x17),
            grid: Rgba::rgb(0x30, 0x36, 0x3d),
            axis: Rgba::rgb(0x48, 0x4f, 0x58),
            text: Rgba::rgb(0xe6, 0xed, 0xf3),
            text_muted: Rgba::rgb(0x8b, 0x94, 0x9e),
            focus: Rgba::rgb(0x58, 0xa6, 0xff),
            threshold: Rgba::rgb(0xd2, 0x99, 0x22),
            series: ChartPalette::DEFAULT_DARK.series,
        },
    };

    const LIGHT: Self = Self {
        canvas: Rgba::rgb(0xff, 0xff, 0xff),
        card: Rgba::rgb(0xf6, 0xf8, 0xfa),
        border: Rgba::rgb(0xd0, 0xd7, 0xde),
        text: Rgba::rgb(0x1f, 0x23, 0x28),
        muted: Rgba::rgb(0x65, 0x6d, 0x76),
        accent: Rgba::rgb(0x09, 0x69, 0xda),
        success: Rgba::rgb(0x05, 0x96, 0x69),
        warning: Rgba::rgb(0xb4, 0x53, 0x09),
        palette: ChartPalette {
            bg: Rgba::rgb(0xf6, 0xf8, 0xfa),
            surface: Rgba::rgb(0xff, 0xff, 0xff),
            grid: Rgba::rgb(0xd0, 0xd7, 0xde),
            axis: Rgba::rgb(0x8c, 0x95, 0x9f),
            text: Rgba::rgb(0x1f, 0x23, 0x28),
            text_muted: Rgba::rgb(0x65, 0x6d, 0x76),
            focus: Rgba::rgb(0x09, 0x69, 0xda),
            threshold: Rgba::rgb(0x9a, 0x67, 0x00),
            series: ChartPalette::DEFAULT_LIGHT.series,
        },
    };
}

/// Emits all 4 Option 1A GitHub Pages README SVGs into `<out_dir>/assets/`.
pub(crate) fn emit_readme_svgs(out_dir: &Path) -> Result<Vec<(String, usize)>, String> {
    let assets_dir = out_dir.join("assets");
    fs::create_dir_all(&assets_dir)
        .map_err(|e| format!("create {}: {e}", assets_dir.display()))?;

    let files = [
        ("readme-progress-dark.svg", render_progress_svg(GithubSurfaceTheme::DARK)),
        ("readme-progress-light.svg", render_progress_svg(GithubSurfaceTheme::LIGHT)),
        ("readme-benchmarks-dark.svg", render_benchmarks_svg(GithubSurfaceTheme::DARK)),
        ("readme-benchmarks-light.svg", render_benchmarks_svg(GithubSurfaceTheme::LIGHT)),
    ];

    let mut summary = Vec::with_capacity(files.len());
    for (name, content) in files {
        let path = assets_dir.join(name);
        fs::write(&path, &content).map_err(|e| format!("write {}: {e}", path.display()))?;
        summary.push((name.to_owned(), content.len()));
    }
    Ok(summary)
}

fn color_str(c: Rgba) -> String {
    let mut s = String::with_capacity(24);
    ChartPalette::write_svg_color(c, &mut s);
    s
}

#[allow(clippy::too_many_arguments)]
fn compose_chart_panel(
    spec: &ChartSpec,
    palette: &ChartPalette,
    tx: f32,
    ty: f32,
    w: f32,
    h: f32,
    defs_out: &mut String,
    body_out: &mut String,
) {
    let raw = render_standalone_svg(spec, palette, w, h);
    let (Some(open_end), Some(close_start)) = (raw.find('>'), raw.rfind("</svg>")) else {
        return;
    };
    let inner = &raw[open_end + 1..close_start];
    if let (Some(d_start), Some(d_end)) = (inner.find("<defs>"), inner.find("</defs>")) {
        if defs_out.is_empty() {
            defs_out.push_str(&inner[d_start + 6..d_end]);
        }
        let _ = write!(body_out, "<g transform=\"translate({tx:.1},{ty:.1})\">");
        body_out.push_str(&inner[..d_start]);
        body_out.push_str(&inner[d_end + 7..]);
        body_out.push_str("</g>");
        return;
    }
    let _ = write!(
        body_out,
        "<g transform=\"translate({tx:.1},{ty:.1})\">{}</g>",
        inner.trim()
    );
}

#[allow(clippy::too_many_arguments)]
fn write_text(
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
        color_str(fill)
    );
    write_xml_escaped(content, out);
    out.push_str("</text>");
}

fn write_card(out: &mut String, rect: (f32, f32, f32, f32), rx: f32, fill: Rgba, border: Rgba) {
    let (x, y, w, h) = rect;
    let _ = write!(
        out,
        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"{rx:.1}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
        color_str(fill),
        color_str(border)
    );
}

fn render_progress_svg(t: GithubSurfaceTheme) -> String {
    let total_h: f32 = 840.0;
    let (_, l1_pct, l2_plus_pct) = readiness_percentages();
    let (l0, l1, l2) = (PROGRESS_LEVEL_COUNTS[0], PROGRESS_LEVEL_COUNTS[1], PROGRESS_LEVEL_COUNTS[2]);
    let l3_l4 = PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4];

    let mut defs = String::new();
    let mut body = String::with_capacity(28_000);
    write_card(&mut body, (0.5, 0.5, SVG_WIDTH - 1.0, total_h - 1.0), 12.0, t.canvas, t.border);

    write_text(&mut body, 24.0, 34.0, 16, 700, false, t.text, "start", "Native View Engine — Live Project Progress & L0–L4 Maturity");
    write_text(&mut body, SVG_WIDTH - 24.0, 34.0, 11, 600, true, t.muted, "end", &format!("docs/progress.json · Updated {PROGRESS_UPDATED}"));

    let kpis = [
        ("TRACKED PACKAGES", format!("{PROGRESS_TRACKED_DIRS}"), format!("{PROGRESS_CARGO_CRATES} Cargo crates"), t.text),
        ("CAPABILITY MODULES", format!("{PROGRESS_MODULE_COUNT}"), "Standalone packages/modules/*".to_owned(), t.accent),
        ("PLATFORM HOSTS", format!("{PROGRESS_HOST_COUNT}"), "Native, GPU Skia & Web WASM".to_owned(), t.text),
        ("L2 WORKING CORE", format!("{l2_plus_pct:.0}%"), format!("{l2} L2 · {l1} L1 · {l0} L0 · {l3_l4} L3–L4"), t.success),
    ];
    for (idx, (lbl, val, sub, val_col)) in kpis.iter().enumerate() {
        let cx = 24.0 + idx as f32 * 221.3;
        write_card(&mut body, (cx, 50.0, 208.0, 68.0), 8.0, t.card, t.border);
        write_text(&mut body, cx + 12.0, 69.0, 10, 700, false, t.muted, "start", lbl);
        write_text(&mut body, cx + 12.0, 94.0, 20, 800, true, *val_col, "start", val);
        write_text(&mut body, cx + 12.0, 110.0, 10, 500, false, t.muted, "start", sub);
    }

    // Segmented L0–L4 Readiness Bar
    let bar_w = SVG_WIDTH - 48.0;
    let l2_w = (bar_w * (l2_plus_pct as f32 / 100.0)).max(2.0);
    let l1_w = (bar_w - l2_w).max(0.0);
    let _ = write!(body, "<rect x=\"24\" y=\"134\" width=\"{bar_w:.1}\" height=\"12\" rx=\"6\" fill=\"{}\"/>", color_str(t.card));
    let _ = write!(body, "<rect x=\"24\" y=\"134\" width=\"{l2_w:.1}\" height=\"12\" rx=\"6\" fill=\"{}\"/>", color_str(t.success));
    if l1_w > 1.0 {
        let _ = write!(body, "<rect x=\"{:.1}\" y=\"134\" width=\"{l1_w:.1}\" height=\"12\" rx=\"3\" fill=\"{}\"/>", 24.0 + l2_w, color_str(t.warning));
    }
    write_text(
        &mut body, 24.0, 162.0, 11, 600, false, t.muted, "start",
        &format!("L2 Working Core: {l2} ({l2_plus_pct:.1}%)   ·   L1 Prototype (hatched amber): {l1} ({l1_pct:.1}%)   ·   L0 Stub: {l0}   ·   L3–L4: {l3_l4} (0%)"),
    );

    // 100-Package Hierarchical Squarified Treemap
    write_card(&mut body, (24.0, 178.0, 872.0, 376.0), 10.0, t.card, t.border);
    write_text(
        &mut body, 36.0, 200.0, 12, 700, false, t.text, "start",
        &format!("Workspace Treemap — All {PROGRESS_TRACKED_DIRS} Tracked Packages (Balanced √LOC · Amber Hatched = L1 Prototype)"),
    );
    let tm_spec = build_treemap_spec(TreemapWeighting::Sqrt, None);
    compose_chart_panel(&tm_spec, &t.palette, 32.0, 208.0, 856.0, 338.0, &mut defs, &mut body);

    // Bottom 2 side-by-side Trend Charts
    let (row_y, panel_w, panel_h) = (570.0_f32, 428.0_f32, 248.0_f32);
    write_card(&mut body, (24.0, row_y, panel_w, panel_h), 10.0, t.card, t.border);
    write_text(&mut body, 36.0, row_y + 22.0, 12, 700, false, t.text, "start", "L2+ Maturity Over Time (%)");
    compose_chart_panel(&build_maturity_trend_spec(), &t.palette, 30.0, row_y + 30.0, panel_w - 12.0, panel_h - 38.0, &mut defs, &mut body);

    let rx = 24.0 + panel_w + 16.0;
    write_card(&mut body, (rx, row_y, panel_w, panel_h), 10.0, t.card, t.border);
    write_text(&mut body, rx + 12.0, row_y + 22.0, 12, 700, false, t.text, "start", "Codebase Growth (Crates, Packages & Modules)");
    compose_chart_panel(&build_growth_trend_spec(), &t.palette, rx + 6.0, row_y + 30.0, panel_w - 12.0, panel_h - 38.0, &mut defs, &mut body);

    finish_svg(total_h, "Native View Engine Progress & Maturity", &defs, &body)
}

fn render_benchmarks_svg(t: GithubSurfaceTheme) -> String {
    let total_h: f32 = 620.0;
    let mut defs = String::new();
    let mut body = String::with_capacity(18_000);
    write_card(&mut body, (0.5, 0.5, SVG_WIDTH - 1.0, total_h - 1.0), 12.0, t.canvas, t.border);

    let short_machine = BASELINE_MACHINE.rsplit(" · ").next().unwrap_or(BASELINE_MACHINE);
    write_text(&mut body, 24.0, 34.0, 16, 700, false, t.text, "start", "Native View Engine — Live Cross-Layer Benchmarks");
    write_text(
        &mut body, SVG_WIDTH - 24.0, 34.0, 11, 600, true, t.muted, "end",
        &format!("{short_machine} · {BASELINE_GENERATED_AT} ({BASELINE_COMMIT}) · {} metrics", BASELINE_BENCHMARKS.len()),
    );

    // Top Panel: Cross-Layer Hot-Path Latency Bar Chart
    write_card(&mut body, (24.0, 50.0, 872.0, 286.0), 10.0, t.card, t.border);
    write_text(&mut body, 36.0, 72.0, 12, 700, false, t.text, "start", "Cross-Layer Hot-Path Medians (Rust Criterion + C++20 SceneReader · Log10 Scale)");
    let hot_spec = build_hot_path_bar_spec(BenchCategory::All, true);
    compose_chart_panel(&hot_spec, &t.palette, 32.0, 80.0, 856.0, 248.0, &mut defs, &mut body);

    // Bottom Row: Left = WASM Brotli Budget Gauge, Right = Clean-Date Trend Chart
    let (row_y, panel_w, panel_h) = (352.0_f32, 428.0_f32, 244.0_f32);
    write_card(&mut body, (24.0, row_y, panel_w, panel_h), 10.0, t.card, t.border);
    write_text(&mut body, 36.0, row_y + 22.0, 12, 700, false, t.text, "start", "WASM Release Budget vs 350 KB Target");
    emit_wasm_budget_gauge(&mut body, t, 124.0, row_y + 124.0, 56.0);

    write_text(&mut body, 214.0, row_y + 58.0, 11, 700, false, t.text, "start", "Studio WASM (wasm-opt -Oz)");
    write_text(&mut body, 214.0, row_y + 76.0, 11, 600, true, t.success, "start", &format!("{STUDIO_WASM_GZIP_KIB:.1} KiB gz / {WASM_BROTLI_BUDGET_KB:.0} KB cap"));
    write_text(&mut body, 214.0, row_y + 106.0, 11, 700, false, t.text, "start", "Deterministic NVE2 Wire Sizes");
    for (idx, m) in latest_deterministic_metrics().iter().take(4).enumerate() {
        let short = m.key.rsplit('/').next().unwrap_or(m.key);
        write_text(&mut body, 214.0, row_y + 126.0 + idx as f32 * 22.0, 10, 500, true, t.muted, "start", &format!("{short}: {}", format_bytes(m.value)));
    }

    let rx = 24.0 + panel_w + 16.0;
    write_card(&mut body, (rx, row_y, panel_w, panel_h), 10.0, t.card, t.border);
    write_text(&mut body, rx + 12.0, row_y + 22.0, 12, 700, false, t.text, "start", "Wall-Clock Latency Trend (Machine-Scoped)");
    let trend_spec = build_wall_clock_trend_spec(true);
    let effective_trend = if trend_spec.series.is_empty() { fallback_bytes_trend_spec() } else { trend_spec };
    compose_chart_panel(&effective_trend, &t.palette, rx + 6.0, row_y + 30.0, panel_w - 12.0, panel_h - 38.0, &mut defs, &mut body);

    finish_svg(total_h, "Native View Engine Benchmarks", &defs, &body)
}

fn emit_wasm_budget_gauge(out: &mut String, t: GithubSurfaceTheme, cx: f32, cy: f32, r: f32) {
    let frac = (STUDIO_WASM_GZIP_KIB / WASM_BROTLI_BUDGET_KB).clamp(0.0, 1.0);
    let circ = 2.0 * core::f32::consts::PI * r;
    let arc = circ * 0.75;
    let filled = arc * frac;
    let _ = write!(
        out,
        "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r:.1}\" fill=\"none\" stroke=\"{}\" stroke-width=\"12\" stroke-linecap=\"round\" stroke-dasharray=\"{arc:.1} {:.1}\" transform=\"rotate(135 {cx:.1} {cy:.1})\"/>",
        color_str(t.border), circ - arc
    );
    let _ = write!(
        out,
        "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r:.1}\" fill=\"none\" stroke=\"{}\" stroke-width=\"12\" stroke-linecap=\"round\" stroke-dasharray=\"{filled:.1} {:.1}\" transform=\"rotate(135 {cx:.1} {cy:.1})\"/>",
        color_str(t.success), circ - filled
    );
    write_text(out, cx, cy + 2.0, 20, 800, true, t.text, "middle", &format!("{:.0}%", frac * 100.0));
    write_text(out, cx, cy + 20.0, 10, 600, true, t.muted, "middle", &format!("{STUDIO_WASM_GZIP_KIB:.0} / {WASM_BROTLI_BUDGET_KB:.0} KB"));
    write_text(out, cx, cy + 78.0, 10, 600, false, t.success, "middle", "Within 350 KB Budget");
}

fn fallback_bytes_trend_spec() -> ChartSpec {
    ChartSpec::bar()
        .show_axes(true)
        .show_grid(true)
        .y_scale(AxisScale::Log10)
        .y_format(AxisFormat::Bytes)
        .x_labels(["Studio gz"])
        .series(ChartSeries::new("Bundle", ChartColorSlot::Series1).points(vec![ChartPoint::new(0.0, STUDIO_WASM_GZIP_KIB * 1024.0)]))
        .reference_line(ChartReferenceLine::y_threshold(WASM_BROTLI_BUDGET_KB * 1024.0, "350 KB").color_slot(ChartColorSlot::Threshold))
}

fn finish_svg(height: f32, title: &str, defs: &str, body: &str) -> String {
    let mut out = String::with_capacity(defs.len() + body.len() + 256);
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {SVG_WIDTH:.0} {height:.0}\" width=\"{SVG_WIDTH:.0}\" height=\"{height:.0}\" role=\"img\"><title>"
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
