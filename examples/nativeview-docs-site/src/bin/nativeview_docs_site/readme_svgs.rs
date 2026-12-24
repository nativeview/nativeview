//! Option 1A Dark/Light GitHub Pages README SVG generator (`dist/docs/assets/`).
//!
//! Emits 4 pure, GitHub-safe standalone SVGs (`920px` wide, zero `<style>`, zero
//! `<foreignObject>`, zero `<script>`, system sans/mono fonts) using
//! `nativeview_charts::svg::render_standalone_svg` + build-time embedded progress & benchmark tables.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use nativeview_charts::svg::{render_standalone_svg, write_xml_escaped};
use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartPalette, ChartPoint, ChartReferenceLine,
    ChartSeries, ChartSpec, TreemapWeighting,
};
use nativeview_docs_site::benchmarks::data::{
    BASELINE_BENCHMARKS, BASELINE_COMMIT, BASELINE_GENERATED_AT, BASELINE_MACHINE,
    BenchCategory, WasmBudgetSummary, build_hot_path_bar_spec, build_wall_clock_trend_spec,
    format_metric_value, friendly_deterministic_label, latest_deterministic_metrics,
    wasm_budget_summary,
};
use nativeview_docs_site::progress::data::{
    PROGRESS_CARGO_CRATES, PROGRESS_HOST_COUNT, PROGRESS_LEVEL_COUNTS, PROGRESS_MODULE_COUNT,
    PROGRESS_TOTAL_LOC, PROGRESS_TRACKED_DIRS, PROGRESS_UPDATED, build_growth_trend_spec,
    build_maturity_trend_spec, build_treemap_spec, format_loc_u64, readiness_percentages,
};
use nativeview_store::Rgba;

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
    danger: Rgba,
    palette: ChartPalette,
}

impl GithubSurfaceTheme {
    const DARK: Self = Self {
        canvas: Rgba::rgb(0x0d, 0x11, 0x17),
        card: Rgba::rgb(0x16, 0x1b, 0x22),
        border: Rgba::rgb(0x30, 0x36, 0x3d),
        text: Rgba::rgb(0xe6, 0xed, 0xf3),
        muted: Rgba::rgb(0x8b, 0x94, 0x9e),
        accent: Rgba::rgb(0x7c, 0x9e, 0xff),
        success: Rgba::rgb(0x34, 0xd3, 0x99),
        warning: Rgba::rgb(0xfb, 0xbf, 0x24),
        danger: Rgba::rgb(0xf8, 0x71, 0x71),
        palette: ChartPalette {
            bg: Rgba::rgb(0x16, 0x1b, 0x22),
            surface: Rgba::rgb(0x0d, 0x11, 0x17),
            grid: Rgba::rgb(0x30, 0x36, 0x3d),
            axis: Rgba::rgb(0x48, 0x4f, 0x58),
            text: Rgba::rgb(0xe6, 0xed, 0xf3),
            text_muted: Rgba::rgb(0x8b, 0x94, 0x9e),
            focus: Rgba::rgb(0x46, 0x72, 0xff),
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
        accent: Rgba::rgb(0x25, 0x43, 0xd1),
        success: Rgba::rgb(0x05, 0x96, 0x69),
        warning: Rgba::rgb(0xb4, 0x53, 0x09),
        danger: Rgba::rgb(0xcf, 0x22, 0x2e),
        palette: ChartPalette {
            bg: Rgba::rgb(0xf6, 0xf8, 0xfa),
            surface: Rgba::rgb(0xff, 0xff, 0xff),
            grid: Rgba::rgb(0xd0, 0xd7, 0xde),
            axis: Rgba::rgb(0x8c, 0x95, 0x9f),
            text: Rgba::rgb(0x1f, 0x23, 0x28),
            text_muted: Rgba::rgb(0x65, 0x6d, 0x76),
            focus: Rgba::rgb(0x2a, 0x4d, 0xf0),
            threshold: Rgba::rgb(0x9a, 0x67, 0x00),
            series: ChartPalette::DEFAULT_LIGHT.series,
        },
    };
}

/// Accumulates top-level SVG `<defs>` children across all composed panels while deduplicating by
/// element `id="..."` so later panels never have their patterns or clip-paths dropped.
#[derive(Default)]
struct DefsBag {
    seen_ids: BTreeSet<String>,
    raw: String,
}

impl DefsBag {
    fn push_element(&mut self, id: &str, element_xml: &str) {
        if self.seen_ids.insert(id.to_owned()) {
            self.raw.push_str(element_xml);
        }
    }

    fn merge_defs_fragment(&mut self, fragment: &str) {
        let mut rest = fragment.trim();
        while !rest.is_empty() {
            let Some(lt) = rest.find('<') else {
                break;
            };
            rest = &rest[lt..];
            let Some(tag_end) = rest.find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/') else {
                break;
            };
            let tag = &rest[1..tag_end];
            if tag.is_empty() || tag.starts_with('/') {
                break;
            }
            let close_tag = format!("</{tag}>");
            let elem_len = if let Some(gt) = rest.find('>') {
                if rest[..gt].ends_with('/') {
                    gt + 1
                } else if let Some(close_idx) = rest.find(&close_tag) {
                    close_idx + close_tag.len()
                } else {
                    rest.len()
                }
            } else {
                rest.len()
            };
            let elem = &rest[..elem_len];
            let id = extract_xml_attr(elem, "id").unwrap_or(elem);
            self.push_element(id, elem);
            rest = rest[elem_len..].trim_start();
        }
    }
}

fn extract_xml_attr<'a>(xml: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let start = xml.find(&needle)? + needle.len();
    let end = xml[start..].find('"')?;
    Some(&xml[start..start + end])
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
    defs: &mut DefsBag,
    body_out: &mut String,
) {
    let raw = render_standalone_svg(spec, palette, w, h);
    let (Some(open_end), Some(close_start)) = (raw.find('>'), raw.rfind("</svg>")) else {
        return;
    };
    let inner = &raw[open_end + 1..close_start];
    if let (Some(d_start), Some(d_end)) = (inner.find("<defs>"), inner.find("</defs>")) {
        defs.merge_defs_fragment(&inner[d_start + 6..d_end]);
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

/// Emits a crisp pill-clipped proportional readiness bar across `[L4, L3, L2, L1, L0]` with zero
/// inner rounded-corner seams, skipping 0-count levels cleanly and formatting every percentage
/// dynamically.
fn emit_readiness_bar(
    counts: [usize; 5],
    t: GithubSurfaceTheme,
    defs: &mut DefsBag,
    body: &mut String,
) {
    let [l0, l1, l2, l3, l4] = counts;
    let total = counts.iter().sum::<usize>();
    let denom = total.max(1) as f64;
    let l2_plus_pct = ((l2 + l3 + l4) as f64 / denom) * 100.0;
    let l1_pct = (l1 as f64 / denom) * 100.0;
    let l0_pct = (l0 as f64 / denom) * 100.0;
    let l3_l4 = l3 + l4;
    let l3_l4_pct = (l3_l4 as f64 / denom) * 100.0;

    let bar_x = 24.0_f32;
    let bar_y = 134.0_f32;
    let bar_w = SVG_WIDTH - 48.0;
    let bar_h = 12.0_f32;

    defs.push_element(
        "nv-readiness-clip",
        &format!(
            "<clipPath id=\"nv-readiness-clip\"><rect x=\"{bar_x:.1}\" y=\"{bar_y:.1}\" width=\"{bar_w:.1}\" height=\"{bar_h:.1}\" rx=\"6\"/></clipPath>"
        ),
    );
    let _ = write!(
        body,
        "<rect x=\"{bar_x:.1}\" y=\"{bar_y:.1}\" width=\"{bar_w:.1}\" height=\"{bar_h:.1}\" rx=\"6\" fill=\"{}\"/>",
        color_str(t.card)
    );

    if total > 0 {
        body.push_str("<g clip-path=\"url(#nv-readiness-clip)\">");
        let segments: [(usize, Rgba); 5] = [
            (l4, t.accent),
            (l3, t.palette.series[0]),
            (l2, t.success),
            (l1, t.warning),
            (l0, t.palette.series[5]),
        ];
        let mut cur_x = bar_x;
        let last_non_zero = segments.iter().rposition(|&(c, _)| c > 0);
        for (idx, (count, fill)) in segments.into_iter().enumerate() {
            if count == 0 {
                continue;
            }
            let seg_w = if Some(idx) == last_non_zero {
                (bar_x + bar_w - cur_x).max(0.0)
            } else {
                bar_w * (count as f32 / total as f32)
            };
            let _ = write!(
                body,
                "<rect x=\"{cur_x:.1}\" y=\"{bar_y:.1}\" width=\"{seg_w:.1}\" height=\"{bar_h:.1}\" fill=\"{}\"/>",
                color_str(fill)
            );
            cur_x += seg_w;
        }
        body.push_str("</g>");
    }

    write_text(
        body,
        bar_x,
        162.0,
        11,
        600,
        false,
        t.muted,
        "start",
        &format!(
            "L2 Working Core: {l2} ({l2_plus_pct:.1}% L2+)   ·   L1 Prototype (hatched amber): {l1} ({l1_pct:.1}%)   ·   L0 Stub: {l0} ({l0_pct:.1}%)   ·   L3–L4: {l3_l4} ({l3_l4_pct:.1}%)"
        ),
    );
}

fn render_progress_svg(t: GithubSurfaceTheme) -> String {
    let total_h: f32 = 840.0;
    let (_, _, l2_plus_pct) = readiness_percentages();
    let [l0, l1, l2, l3, l4] = PROGRESS_LEVEL_COUNTS;
    let l3_l4 = l3 + l4;

    let mut defs = DefsBag::default();
    let mut body = String::with_capacity(28_000);
    write_card(&mut body, (0.5, 0.5, SVG_WIDTH - 1.0, total_h - 1.0), 12.0, t.canvas, t.border);

    write_text(&mut body, 24.0, 34.0, 16, 700, false, t.text, "start", "Native View Engine — Live Project Progress & L0–L4 Maturity");
    write_text(&mut body, SVG_WIDTH - 24.0, 34.0, 11, 600, true, t.muted, "end", &format!("docs/progress.json · Updated {PROGRESS_UPDATED}"));

    let kpis = [
        ("TRACKED PACKAGES", format!("{PROGRESS_TRACKED_DIRS}"), format!("{PROGRESS_CARGO_CRATES} crates · {}", format_loc_u64(PROGRESS_TOTAL_LOC)), t.text),
        ("CAPABILITY MODULES", format!("{PROGRESS_MODULE_COUNT}"), "Standalone packages/modules/*".to_owned(), t.accent),
        ("PLATFORM HOSTS", format!("{PROGRESS_HOST_COUNT}"), "Native, GPU Skia & Web WASM".to_owned(), t.text),
        ("L2+ WORKING CORE", format!("{l2_plus_pct:.0}%"), format!("{l2} L2 · {l1} L1 · {l0} L0 · {l3_l4} L3–L4"), t.success),
    ];
    for (idx, (lbl, val, sub, val_col)) in kpis.iter().enumerate() {
        let cx = 24.0 + idx as f32 * 221.3;
        write_card(&mut body, (cx, 50.0, 208.0, 68.0), 8.0, t.card, t.border);
        write_text(&mut body, cx + 12.0, 69.0, 10, 700, false, t.muted, "start", lbl);
        write_text(&mut body, cx + 12.0, 94.0, 20, 800, true, *val_col, "start", val);
        write_text(&mut body, cx + 12.0, 110.0, 10, 500, false, t.muted, "start", sub);
    }

    emit_readiness_bar(PROGRESS_LEVEL_COUNTS, t, &mut defs, &mut body);

    // 100+ Package Hierarchical Squarified Treemap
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
    write_text(&mut body, rx + 12.0, row_y + 22.0, 12, 700, false, t.text, "start", "Codebase Growth (Source LOC)");
    compose_chart_panel(&build_growth_trend_spec(), &t.palette, rx + 6.0, row_y + 30.0, panel_w - 12.0, panel_h - 38.0, &mut defs, &mut body);

    finish_svg(total_h, "Native View Engine Progress & Maturity", &defs.raw, &body)
}

fn render_benchmarks_svg(t: GithubSurfaceTheme) -> String {
    let total_h: f32 = 620.0;
    let budget = wasm_budget_summary();
    let budget_col = if budget.is_within_budget() { t.success } else { t.danger };
    let mut defs = DefsBag::default();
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

    // Bottom Row: Left = WASM Release Budget Gauge, Right = Clean-Date Trend Chart
    let (row_y, panel_w, panel_h) = (352.0_f32, 428.0_f32, 244.0_f32);
    write_card(&mut body, (24.0, row_y, panel_w, panel_h), 10.0, t.card, t.border);
    write_text(
        &mut body, 36.0, row_y + 22.0, 12, 700, false, t.text, "start",
        &format!("WASM Release Budget vs {:.0} KiB {} Target", budget.budget_kib, budget.compression),
    );
    emit_wasm_budget_gauge(&mut body, t, budget, 124.0, row_y + 124.0, 56.0);

    write_text(&mut body, 214.0, row_y + 58.0, 11, 700, false, t.text, "start", "Studio WASM (wasm-opt -Oz)");
    write_text(
        &mut body, 214.0, row_y + 76.0, 11, 600, true, budget_col, "start",
        &format!("{:.1} / {:.0} KiB {}", budget.measured_kib, budget.budget_kib, budget.compression),
    );
    write_text(&mut body, 214.0, row_y + 106.0, 11, 700, false, t.text, "start", "Deterministic NV02 Wire Sizes");
    let bench_ds = nativeview_docs_site::benchmarks::data::benchmarks_dataset();
    for (idx, m) in latest_deterministic_metrics(&bench_ds).iter().take(4).enumerate() {
        let label = friendly_deterministic_label(&m.key);
        let formatted = format_metric_value(m.value, &m.unit);
        write_text(&mut body, 214.0, row_y + 126.0 + idx as f32 * 22.0, 10, 500, true, t.muted, "start", &format!("{label}: {formatted}"));
    }

    let rx = 24.0 + panel_w + 16.0;
    write_card(&mut body, (rx, row_y, panel_w, panel_h), 10.0, t.card, t.border);
    write_text(&mut body, rx + 12.0, row_y + 22.0, 12, 700, false, t.text, "start", "Wall-Clock Latency Trend (Machine-Scoped)");
    let trend_spec = build_wall_clock_trend_spec(true);
    let effective_trend = if trend_spec.series.is_empty() { fallback_bytes_trend_spec(budget) } else { trend_spec };
    compose_chart_panel(&effective_trend, &t.palette, rx + 6.0, row_y + 30.0, panel_w - 12.0, panel_h - 38.0, &mut defs, &mut body);

    finish_svg(total_h, "Native View Engine Benchmarks", &defs.raw, &body)
}

fn emit_wasm_budget_gauge(
    out: &mut String,
    t: GithubSurfaceTheme,
    budget: WasmBudgetSummary,
    cx: f32,
    cy: f32,
    r: f32,
) {
    let frac = budget.ratio();
    let status_col = if budget.is_within_budget() { t.success } else { t.danger };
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
        color_str(status_col), circ - filled
    );
    write_text(out, cx, cy + 2.0, 20, 800, true, t.text, "middle", &format!("{:.0}%", budget.pct()));
    write_text(
        out, cx, cy + 20.0, 10, 600, true, t.muted, "middle",
        &format!("{:.0} / {:.0} KiB", budget.measured_kib, budget.budget_kib),
    );
    write_text(out, cx, cy + 78.0, 10, 600, false, status_col, "middle", &budget.status_label());
}

fn fallback_bytes_trend_spec(budget: WasmBudgetSummary) -> ChartSpec {
    ChartSpec::bar()
        .show_axes(true)
        .show_grid(true)
        .y_scale(AxisScale::Log10)
        .y_format(AxisFormat::Bytes)
        .x_labels([format!("Studio {}", budget.compression)])
        .series(
            ChartSeries::new("Bundle", ChartColorSlot::Series1)
                .points(vec![ChartPoint::new(0.0, budget.measured_kib * 1024.0)]),
        )
        .reference_line(
            ChartReferenceLine::y_threshold(
                budget.budget_kib * 1024.0,
                format!("{:.0} KiB", budget.budget_kib),
            )
            .color_slot(ChartColorSlot::Threshold),
        )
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
    fn all_four_readme_svgs_are_github_safe_and_resolve_every_defs_ref() {
        for (name, svg) in [
            ("progress-dark", render_progress_svg(GithubSurfaceTheme::DARK)),
            ("progress-light", render_progress_svg(GithubSurfaceTheme::LIGHT)),
            ("benchmarks-dark", render_benchmarks_svg(GithubSurfaceTheme::DARK)),
            ("benchmarks-light", render_benchmarks_svg(GithubSurfaceTheme::LIGHT)),
        ] {
            assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""), "{name}");
            assert!(svg.contains("width=\"920\""), "{name}: missing width=920");
            assert!(svg.trim_end().ends_with("</svg>"), "{name}: unclosed svg");
            for forbidden in ["<script", "<foreignObject", "<style", "NaN", "Infinity", "inf"] {
                assert!(!svg.contains(forbidden), "{name}: forbidden token `{forbidden}`");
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
    fn defs_bag_merges_unique_definitions_across_multiple_panels() {
        let mut bag = DefsBag::default();
        bag.merge_defs_fragment("<pattern id=\"p1\"><line x1=\"0\"/></pattern>");
        bag.merge_defs_fragment(
            "<pattern id=\"p1\"><line x1=\"0\"/></pattern><clipPath id=\"c2\"><rect width=\"10\"/></clipPath>",
        );
        assert_eq!(bag.raw.matches("id=\"p1\"").count(), 1);
        assert_eq!(bag.raw.matches("id=\"c2\"").count(), 1);
    }

    #[test]
    fn readiness_bar_skips_zero_levels_and_formats_dynamic_l3_l4_pct() {
        let mut defs = DefsBag::default();
        let mut body = String::new();
        emit_readiness_bar([5, 10, 0, 20, 15], GithubSurfaceTheme::DARK, &mut defs, &mut body);
        assert!(defs.raw.contains("id=\"nv-readiness-clip\""));
        assert!(body.contains("clip-path=\"url(#nv-readiness-clip)\""));
        assert!(body.contains("L3–L4: 35 (70.0%)"), "{body}");
        assert!(body.contains("L0 Stub: 5 (10.0%)"), "{body}");
        // L2 is 0 -> exact 4 filled segment rects inside the clipped group (L4, L3, L1, L0).
        let group_start = body.find("<g clip-path").expect("clipped group");
        let seg_count = body[group_start..].matches("<rect ").count();
        assert_eq!(seg_count, 4, "expected 4 non-zero segments, got {seg_count}");
    }

    #[test]
    fn wasm_budget_gauge_status_reflects_over_and_under_budget() {
        let over = WasmBudgetSummary {
            measured_kib: 380.5,
            budget_kib: 350.0,
            compression: "gzip",
            from_history: true,
        };
        assert!(!over.is_within_budget());
        assert!(over.status_label().contains("Over 350 KiB gzip Budget (+30.5 KiB)"));
        let mut svg_body = String::new();
        emit_wasm_budget_gauge(&mut svg_body, GithubSurfaceTheme::DARK, over, 100.0, 100.0, 50.0);
        assert!(svg_body.contains("Over 350 KiB gzip Budget"), "{svg_body}");
    }
}
