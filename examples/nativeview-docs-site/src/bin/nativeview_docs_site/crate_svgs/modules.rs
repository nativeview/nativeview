//! Module, UI theme, and rendering backend SVG panels for `crate_svgs`.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartPoint, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem, TreemapWeighting,
};
use nativeview_store::Rgba;

use super::{arrow_h, embed_chart, finish_svg, hex, pill, rect, text, DocTheme};

pub(super) fn render_ui_theme_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 290.0_f32);
    let mut b = String::with_capacity(6_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-ui — OKLCH 4-Polarity Theme & Accessible Primitives");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "Zero External CSS · WCAG Contrast Roles");

    let swatches = [
        ("Light", Rgba::rgb(0xff, 0xff, 0xff), Rgba::rgb(0x2a, 0x4d, 0xf0), Rgba::rgb(0x0f, 0x17, 0x2a)),
        ("Dark", Rgba::rgb(0x13, 0x19, 0x24), Rgba::rgb(0x46, 0x72, 0xff), Rgba::rgb(0xf0, 0xf4, 0xfa)),
        ("High-Contrast Light", Rgba::rgb(0xff, 0xff, 0xff), Rgba::rgb(0x10, 0x2a, 0xc8), Rgba::rgb(0x00, 0x00, 0x00)),
        ("High-Contrast Dark", Rgba::rgb(0x00, 0x00, 0x00), Rgba::rgb(0x7c, 0x9e, 0xff), Rgba::rgb(0xff, 0xff, 0xff)),
    ];
    for (i, (label, bg, acc, fg)) in swatches.iter().enumerate() {
        let sx = 24.0 + i as f32 * 206.0;
        rect(&mut b, sx, 50.0, 194.0, 62.0, 10.0, *bg, Some(t.border));
        rect(&mut b, sx + 12.0, 62.0, 26.0, 26.0, 6.0, *acc, None);
        text(&mut b, sx + 48.0, 76.0, 11, 700, false, *fg, "start", label);
        text(&mut b, sx + 48.0, 92.0, 9, 500, true, *acc, "start", "OKLCH Role Tokens");
    }

    // Card 1: Buttons & Badges
    rect(&mut b, 24.0, 128.0, 260.0, 140.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 150.0, 10, 700, true, t.muted, "start", "BUTTONS & BADGES");
    rect(&mut b, 40.0, 162.0, 104.0, 32.0, 8.0, t.accent, None);
    text(&mut b, 92.0, 182.0, 11, 700, false, Rgba::rgb(0xff, 0xff, 0xff), "middle", "Primary");
    rect(&mut b, 154.0, 162.0, 104.0, 32.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 206.0, 182.0, 11, 700, false, t.text, "middle", "Secondary");
    pill(&mut b, 40.0, 210.0, 70.0, "Success", t.elevated, t.teal);
    pill(&mut b, 118.0, 210.0, 72.0, "Warning", t.elevated, t.amber);
    pill(&mut b, 198.0, 210.0, 68.0, "Accent", t.accent_soft, t.accent);
    text(&mut b, 40.0, 254.0, 10, 500, true, t.muted, "start", "FocusScope · RovingFocus · Shortcuts");

    // Card 2: Form & Controls
    rect(&mut b, 300.0, 128.0, 260.0, 140.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 150.0, 10, 700, true, t.muted, "start", "FORMS, INPUTS & TOGGLES");
    rect(&mut b, 316.0, 162.0, 228.0, 32.0, 8.0, t.canvas, Some(t.accent));
    text(&mut b, 328.0, 182.0, 11, 500, false, t.text, "start", "workspace@nativeview.org");
    rect(&mut b, 316.0, 208.0, 42.0, 22.0, 11.0, t.accent, None);
    let _ = write!(b, "<circle cx=\"347\" cy=\"219\" r=\"8\" fill=\"#ffffff\"/>");
    text(&mut b, 368.0, 223.0, 11, 600, false, t.text, "start", "Auto-sync drafts");
    text(&mut b, 316.0, 254.0, 10, 500, true, t.muted, "start", "FormState · Slider · Checkbox · Radio");

    // Card 3: Overlays & VirtualList
    rect(&mut b, 576.0, 128.0, 260.0, 140.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 150.0, 10, 700, true, t.muted, "start", "OVERLAYS & 100K VIRTUAL LIST");
    rect(&mut b, 592.0, 162.0, 228.0, 68.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 604.0, 182.0, 11, 700, false, t.text, "start", "Command Dialog / Popover");
    text(&mut b, 604.0, 200.0, 10, 500, false, t.muted, "start", "Safe-polygon hover · Escape restore");
    text(&mut b, 604.0, 218.0, 10, 600, true, t.teal, "start", "FenwickHeightTree O(log n) rows");
    text(&mut b, 592.0, 254.0, 10, 500, true, t.muted, "start", "Dialog · Select · Combobox · DatePicker");

    finish_svg(w, h, "nativeview-ui Theme and Component Showcase", "", &b)
}

pub(super) fn render_backends_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 230.0_f32);
    let mut b = String::with_capacity(4_500);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "StoreBackend Pipeline — One Commit Drives Every Renderer");

    rect(&mut b, 24.0, 60.0, 188.0, 134.0, 10.0, t.card, Some(t.accent));
    text(&mut b, 40.0, 88.0, 12, 800, true, t.accent, "start", "(&NodeStore,");
    text(&mut b, 40.0, 106.0, 12, 800, true, t.accent, "start", " &ChangeSet)");
    text(&mut b, 40.0, 134.0, 10, 500, false, t.muted, "start", "Direct typed word");
    text(&mut b, 40.0, 150.0, 10, 500, false, t.muted, "start", "table reads with");
    text(&mut b, 40.0, 166.0, 10, 500, false, t.muted, "start", "zero mirror tree");

    let backends = [
        ("SkiaBackend", "CPU · Metal · Vulkan · D3D12 · CosmicText · 120Hz Compositor", t.teal),
        ("WebBackend", "WASM DOM Sync · Option 5 Streaming SSR · Hydration", t.violet),
        ("HeadlessBackend", "Deterministic Taffy Layout · Hit-Test · A11y · Frame-0 Tests", t.amber),
    ];
    for (i, (name, desc, col)) in backends.iter().enumerate() {
        let by = 52.0 + i as f32 * 54.0;
        arrow_h(&mut b, 214.0, 246.0, by + 22.0, *col);
        rect(&mut b, 250.0, by, 586.0, 44.0, 8.0, t.card, Some(*col));
        text(&mut b, 266.0, by + 20.0, 12, 800, true, *col, "start", name);
        text(&mut b, 412.0, by + 20.0, 11, 500, false, t.text, "start", desc);
        text(&mut b, 266.0, by + 35.0, 9, 500, true, t.muted, "start", "Pluggable TableSystem slots (charts · svg · gauge · progress · motion · image)");
    }

    finish_svg(w, h, "NativeView StoreBackend Rendering Pipeline", "", &b)
}

pub(super) fn render_charts_showcase_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 300.0_f32);
    let mut defs = String::new();
    let mut seen = BTreeSet::new();
    let mut b = String::with_capacity(12_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-charts — Live Pure-Rust SVG Output (Line, Bar & Treemap)");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "Rendered by nativeview_charts::render_standalone_svg");

    rect(&mut b, 24.0, 48.0, 400.0, 232.0, 10.0, t.card, Some(t.border));
    text(&mut b, 38.0, 70.0, 11, 700, false, t.text, "start", "Frame Latency — Multi-Series Area & Line");
    let line_spec = ChartSpec::line()
        .show_axes(true)
        .show_grid(true)
        .show_legend(true)
        .y_format(AxisFormat::DurationNs)
        .x_labels(["F1", "F2", "F3", "F4", "F5", "F6"])
        .series(
            ChartSeries::new("Skia GPU", ChartColorSlot::Series1)
                .area_fill(true)
                .points(vec![
                    ChartPoint::new(0.0, 140_000.0),
                    ChartPoint::new(1.0, 125_000.0),
                    ChartPoint::new(2.0, 132_000.0),
                    ChartPoint::new(3.0, 118_000.0),
                    ChartPoint::new(4.0, 112_000.0),
                    ChartPoint::new(5.0, 108_000.0),
                ]),
        )
        .series(
            ChartSeries::new("Web DOM", ChartColorSlot::Series2)
                .points(vec![
                    ChartPoint::new(0.0, 210_000.0),
                    ChartPoint::new(1.0, 198_000.0),
                    ChartPoint::new(2.0, 204_000.0),
                    ChartPoint::new(3.0, 186_000.0),
                    ChartPoint::new(4.0, 179_000.0),
                    ChartPoint::new(5.0, 172_000.0),
                ]),
        );
    embed_chart(&line_spec, &t.palette, 32.0, 78.0, 384.0, 194.0, &mut defs, &mut seen, &mut b);

    rect(&mut b, 438.0, 48.0, 398.0, 232.0, 10.0, t.card, Some(t.border));
    text(&mut b, 452.0, 70.0, 11, 700, false, t.text, "start", "Squarified Treemap (Bruls–Huizing–van Wijk)");
    let tm_spec = ChartSpec::treemap()
        .weighting(TreemapWeighting::Sqrt)
        .treemap_group(
            ChartTreemapGroup::new("Core", ChartColorSlot::Series1).items(vec![
                ChartTreemapItem::new("store", 42.0, ChartColorSlot::Series1),
                ChartTreemapItem::new("view", 36.0, ChartColorSlot::Series1),
                ChartTreemapItem::new("layout", 28.0, ChartColorSlot::Series1),
            ]),
        )
        .treemap_group(
            ChartTreemapGroup::new("Framework", ChartColorSlot::Series2).items(vec![
                ChartTreemapItem::new("ui", 48.0, ChartColorSlot::Series2),
                ChartTreemapItem::new("sync", 30.0, ChartColorSlot::Series2),
                ChartTreemapItem::new("ssr", 22.0, ChartColorSlot::Series2),
            ]),
        )
        .treemap_group(
            ChartTreemapGroup::new("Modules", ChartColorSlot::Series3).items(vec![
                ChartTreemapItem::new("charts", 26.0, ChartColorSlot::Series3),
                ChartTreemapItem::new("svg", 20.0, ChartColorSlot::Series3),
            ]),
        );
    embed_chart(&tm_spec, &t.palette, 446.0, 78.0, 382.0, 194.0, &mut defs, &mut seen, &mut b);

    finish_svg(w, h, "nativeview-charts Live SVG Showcase", &defs, &b)
}

pub(super) fn render_gauge_progress_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 210.0_f32);
    let mut b = String::with_capacity(4_500);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "Data Indicators — Gauge, Progress, Toggle & DateText Modules");

    rect(&mut b, 24.0, 48.0, 250.0, 140.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.muted, "start", "nativeview-gauge");
    let _ = write!(
        b,
        "<circle cx=\"149\" cy=\"126\" r=\"42\" fill=\"none\" stroke=\"{}\" stroke-width=\"10\" stroke-linecap=\"round\" stroke-dasharray=\"198 66\" transform=\"rotate(135 149 126)\"/><circle cx=\"149\" cy=\"126\" r=\"42\" fill=\"none\" stroke=\"{}\" stroke-width=\"10\" stroke-linecap=\"round\" stroke-dasharray=\"152 112\" transform=\"rotate(135 149 126)\"/>",
        hex(t.border), hex(t.teal)
    );
    text(&mut b, 149.0, 130.0, 18, 800, true, t.text, "middle", "77%");
    text(&mut b, 149.0, 176.0, 10, 500, false, t.muted, "middle", "Ring · Arc · Linear Styles");

    rect(&mut b, 290.0, 48.0, 270.0, 140.0, 10.0, t.card, Some(t.border));
    text(&mut b, 306.0, 70.0, 10, 700, true, t.muted, "start", "nativeview-progress");
    rect(&mut b, 306.0, 92.0, 238.0, 10.0, 5.0, t.elevated, None);
    rect(&mut b, 306.0, 92.0, 176.0, 10.0, 5.0, t.accent, None);
    text(&mut b, 306.0, 118.0, 10, 600, true, t.text, "start", "Syncing workspace · 74%");
    rect(&mut b, 306.0, 134.0, 238.0, 10.0, 5.0, t.elevated, None);
    rect(&mut b, 356.0, 134.0, 88.0, 10.0, 5.0, t.violet, None);
    text(&mut b, 306.0, 160.0, 10, 500, false, t.muted, "start", "Determinate & Indeterminate");

    rect(&mut b, 576.0, 48.0, 260.0, 140.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.muted, "start", "toggle · date-text");
    rect(&mut b, 592.0, 88.0, 44.0, 24.0, 12.0, t.teal, None);
    let _ = write!(b, "<circle cx=\"624\" cy=\"100\" r=\"8.5\" fill=\"#ffffff\"/>");
    text(&mut b, 646.0, 104.0, 11, 600, false, t.text, "start", "Live Notifications");
    rect(&mut b, 592.0, 126.0, 228.0, 44.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 604.0, 146.0, 12, 700, true, t.amber, "start", "02:14 remaining");
    text(&mut b, 604.0, 162.0, 9, 500, false, t.muted, "start", "OS-native live timer (WidgetKit / Chronometer)");

    finish_svg(w, h, "Gauge, Progress, Toggle, and DateText Showcase", "", &b)
}

pub(super) fn render_svg_motion_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 220.0_f32);
    let mut b = String::with_capacity(4_500);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "Vector Graphics & Spring Physics — nativeview-svg · nativeview-motion");

    rect(&mut b, 24.0, 48.0, 398.0, 150.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.accent, "start", "nativeview-svg (Flat-Op Vector Stream)");
    let _ = write!(
        b,
        "<path d=\"M 52 142 C 92 80, 152 80, 194 128 S 282 154, 336 96\" fill=\"none\" stroke=\"{}\" stroke-width=\"3\" stroke-linecap=\"round\"/>",
        hex(t.accent)
    );
    let _ = write!(
        b,
        "<circle cx=\"52\" cy=\"142\" r=\"4.5\" fill=\"{}\"/><circle cx=\"194\" cy=\"128\" r=\"4.5\" fill=\"{}\"/><circle cx=\"336\" cy=\"96\" r=\"4.5\" fill=\"{}\"/>",
        hex(t.teal), hex(t.amber), hex(t.rose)
    );
    text(&mut b, 40.0, 184.0, 10, 500, false, t.muted, "start", "Replayed onto native CoreGraphics / Android Path / Direct2D / Cairo / Skia");

    rect(&mut b, 438.0, 48.0, 398.0, 150.0, 10.0, t.card, Some(t.border));
    text(&mut b, 454.0, 70.0, 10, 700, true, t.teal, "start", "nativeview-motion & physics (Damped Spring)");
    let _ = write!(
        b,
        "<line x1=\"454\" y1=\"114\" x2=\"816\" y2=\"114\" stroke=\"{}\" stroke-width=\"1\" stroke-dasharray=\"4 4\"/>",
        hex(t.border)
    );
    let _ = write!(
        b,
        "<path d=\"M 454 156 C 492 156, 512 84, 548 94 C 584 104, 600 124, 636 118 C 672 112, 704 115, 816 114\" fill=\"none\" stroke=\"{}\" stroke-width=\"3\" stroke-linecap=\"round\"/>",
        hex(t.teal)
    );
    text(&mut b, 454.0, 184.0, 10, 500, false, t.muted, "start", "Analytical closed-form spring solver · 0-alloc 120 Hz compositor tracks");

    finish_svg(w, h, "SVG Vector Paths and Motion Spring Physics", "", &b)
}

pub(super) fn render_platform_host_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 220.0_f32);
    let mut b = String::with_capacity(4_500);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "Standalone Capability Modules — Single Spec → Every OS Host");

    rect(&mut b, 24.0, 52.0, 232.0, 144.0, 10.0, t.card, Some(t.accent));
    text(&mut b, 40.0, 76.0, 11, 800, true, t.accent, "start", "Pure-Rust Module Spec");
    text(&mut b, 40.0, 98.0, 10, 600, true, t.text, "start", "#[nativeview_hybrid_spec]");
    text(&mut b, 40.0, 116.0, 10, 600, true, t.teal, "start", "#[derive(NvTable)]");
    text(&mut b, 40.0, 134.0, 10, 600, true, t.violet, "start", "nv_policy! constants");
    text(&mut b, 40.0, 162.0, 10, 500, false, t.muted, "start", "Zero backend or OS coupling;");
    text(&mut b, 40.0, 178.0, 10, 500, false, t.muted, "start", "in-memory test backend built-in.");

    arrow_h(&mut b, 260.0, 294.0, 124.0, t.accent);

    rect(&mut b, 300.0, 52.0, 536.0, 144.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 76.0, 11, 800, true, t.teal, "start", "Generated Direct-FFI & Table Leaves Across Every Platform");
    let hosts = [
        ("Apple", "Swift / AppKit / UIKit", t.accent),
        ("Android", "Kotlin / JNI / Compose", t.teal),
        ("Windows", "Win32 / Direct2D / UIA", t.violet),
        ("Linux", "Wayland / GTK4 / Qt 6", t.amber),
        ("Web", "WASM DOM / Browser APIs", t.rose),
        ("Flutter & Skia", "dart:ffi / PluginCanvas", t.accent),
    ];
    for (i, (name, sub, col)) in hosts.iter().enumerate() {
        let col_i = (i % 3) as f32;
        let row_i = (i / 3) as f32;
        let hx = 316.0 + col_i * 172.0;
        let hy = 90.0 + row_i * 48.0;
        rect(&mut b, hx, hy, 162.0, 40.0, 7.0, t.elevated, Some(*col));
        text(&mut b, hx + 10.0, hy + 16.0, 10, 700, true, *col, "start", name);
        text(&mut b, hx + 10.0, hy + 31.0, 9, 500, false, t.muted, "start", sub);
    }

    finish_svg(w, h, "NativeView Capability Module Architecture", "", &b)
}
