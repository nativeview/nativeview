//! Dedicated single-crate SVGs for vector graphics, motion, physics, graph layout, and icons:
//! `nativeview-svg`, `nativeview-motion`, `nativeview-physics` / `scroll-physics`,
//! `nativeview-graph-layout`, and `nativeview-icons` / `icons-macros`.

use std::fmt::Write as _;

use super::{arrow_h, finish_svg, hex, pill, rect, text, DocTheme};

pub(super) fn render_svg_module_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 228.0_f32);
    let mut b = String::with_capacity(5_200);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-svg — Flat-Op Vector Paths, Fill Rules & RTL Mirroring");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.svg · Vector Path Rendering");

    // Card 1: Cubic Beziers
    rect(&mut b, 24.0, 48.0, 260.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.accent, "start", "PathOp Stream (M / C / S / Z)");
    let _ = write!(
        b,
        "<path d=\"M 44 146 C 78 86, 128 86, 160 130 S 226 154, 262 98\" fill=\"none\" stroke=\"{}\" stroke-width=\"3\" stroke-linecap=\"round\"/>\
         <circle cx=\"44\" cy=\"146\" r=\"4.5\" fill=\"{}\"/>\
         <circle cx=\"160\" cy=\"130\" r=\"4.5\" fill=\"{}\"/>\
         <circle cx=\"262\" cy=\"98\" r=\"4.5\" fill=\"{}\"/>",
        hex(t.accent),
        hex(t.teal),
        hex(t.amber),
        hex(t.rose)
    );
    text(&mut b, 40.0, 186.0, 10, 500, false, t.muted, "start", "CoreGraphics · Android Path · D2D · Skia");

    // Card 2: FillRule EvenOdd vs NonZero
    rect(&mut b, 300.0, 48.0, 260.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 70.0, 10, 700, true, t.teal, "start", "FillRule::EvenOdd & Clips");
    let _ = write!(
        b,
        "<path d=\"M 374 90 A 34 34 0 1 0 374 158 A 34 34 0 1 0 374 90 Z M 374 106 A 18 18 0 1 0 374 142 A 18 18 0 1 0 374 106 Z\" fill=\"{}\" fill-rule=\"evenodd\"/>\
         <rect x=\"448\" y=\"96\" width=\"76\" height=\"56\" rx=\"10\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\
         <circle cx=\"486\" cy=\"124\" r=\"16\" fill=\"{}\"/>",
        hex(t.teal),
        hex(t.elevated),
        hex(t.violet),
        hex(t.violet)
    );
    text(&mut b, 316.0, 186.0, 10, 500, false, t.muted, "start", "Dynamic tinting · stroke caps & joins");

    // Card 3: RTL Directional Mirroring
    rect(&mut b, 576.0, 48.0, 260.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.amber, "start", "mirror_directional (LTR ↔ RTL)");
    rect(&mut b, 594.0, 92.0, 96.0, 62.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 642.0, 110.0, 9, 700, true, t.muted, "middle", "LTR");
    arrow_h(&mut b, 616.0, 668.0, 134.0, t.accent);
    rect(&mut b, 722.0, 92.0, 96.0, 62.0, 8.0, t.elevated, Some(t.amber));
    text(&mut b, 770.0, 110.0, 9, 700, true, t.amber, "middle", "RTL");
    let _ = write!(
        b,
        "<line x1=\"796\" y1=\"134\" x2=\"750\" y2=\"134\" stroke=\"{}\" stroke-width=\"2\"/>\
         <polygon points=\"744,134 752,129.5 752,138.5\" fill=\"{}\"/>",
        hex(t.amber),
        hex(t.amber)
    );
    text(&mut b, 592.0, 186.0, 10, 500, false, t.muted, "start", "Auto-flips directional glyphs under dir=rtl");

    finish_svg(w, h, "nativeview-svg Vector Paths, Fill Rules, and RTL Mirroring", "", &b)
}

pub(super) fn render_motion_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_800);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-motion — Declarative 120 Hz Compositor Animations");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.motion · 0-Alloc FrameTickHook");

    // Card 1: Spring Track
    rect(&mut b, 24.0, 48.0, 398.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.teal, "start", "Compositor Override Track (Transform / Opacity)");
    let _ = write!(
        b,
        "<line x1=\"40\" y1=\"116\" x2=\"404\" y2=\"116\" stroke=\"{}\" stroke-width=\"1\" stroke-dasharray=\"4 4\"/>\
         <path d=\"M 40 158 C 78 158, 98 86, 134 96 C 170 106, 188 126, 224 120 C 260 114, 294 117, 404 116\" fill=\"none\" stroke=\"{}\" stroke-width=\"3\" stroke-linecap=\"round\"/>",
        hex(t.border),
        hex(t.teal)
    );
    text(&mut b, 40.0, 184.0, 10, 500, false, t.muted, "start", "Patches PublishOverrideBuffers directly — zero layout re-run");

    // Card 2: Reduced Motion & Host Parity
    rect(&mut b, 438.0, 48.0, 398.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 454.0, 70.0, 10, 700, true, t.accent, "start", "OS prefers-reduced-motion & Interruptible Retargeting");
    pill(&mut b, 454.0, 88.0, 112.0, "SpringTrack", t.elevated, t.teal);
    pill(&mut b, 576.0, 88.0, 116.0, "KeyframeTrack", t.elevated, t.violet);
    pill(&mut b, 702.0, 88.0, 116.0, "ReducedMotion", t.accent_soft, t.accent);
    rect(&mut b, 454.0, 122.0, 364.0, 40.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 466.0, 140.0, 10, 600, true, t.text, "start", "base -> @media -> @container -> StateRules -> motion");
    text(&mut b, 466.0, 154.0, 9, 500, false, t.muted, "start", "C-ABI tick plugin drives Apple, Android, Qt, Flutter, Skia & Web");
    text(&mut b, 454.0, 184.0, 10, 500, false, t.muted, "start", "Preserves velocity on mid-flight target changes");

    finish_svg(w, h, "nativeview-motion Declarative Spring and Compositor Tracks", "", &b)
}

pub(super) fn render_physics_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_800);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "Spring, Decay & Overscroll Physics — Analytical Zero-Alloc Solvers");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "no_std-friendly · f64 Closed-Form");

    // Card 1: Spring Solver
    rect(&mut b, 24.0, 48.0, 398.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.accent, "start", "SpringSpec (Under / Critically / Over-Damped)");
    let _ = write!(
        b,
        "<line x1=\"40\" y1=\"114\" x2=\"404\" y2=\"114\" stroke=\"{}\" stroke-width=\"1\" stroke-dasharray=\"4 4\"/>\
         <path d=\"M 40 158 C 76 158, 96 84, 132 94 C 168 104, 188 124, 224 118 C 260 112, 300 115, 404 114\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.8\" stroke-linecap=\"round\"/>\
         <path d=\"M 40 158 C 88 156, 126 118, 210 115 L 404 114\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.2\" stroke-dasharray=\"5 3\" stroke-linecap=\"round\"/>",
        hex(t.border),
        hex(t.accent),
        hex(t.teal)
    );
    text(&mut b, 40.0, 184.0, 10, 500, false, t.muted, "start", "Exact O(1) evaluation at any timestamp t — no Euler drift");

    // Card 2: Velocity Decay & Rubber-Band
    rect(&mut b, 438.0, 48.0, 398.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 454.0, 70.0, 10, 700, true, t.amber, "start", "DecayState, VelocityTracker & Rubber-Band Overscroll");
    let _ = write!(
        b,
        "<line x1=\"454\" y1=\"156\" x2=\"816\" y2=\"156\" stroke=\"{}\" stroke-width=\"1\"/>\
         <path d=\"M 454 92 C 504 98, 568 134, 650 148 C 710 154, 760 155, 816 156\" fill=\"none\" stroke=\"{}\" stroke-width=\"3\" stroke-linecap=\"round\"/>\
         <circle cx=\"454\" cy=\"92\" r=\"4\" fill=\"{}\"/>\
         <circle cx=\"816\" cy=\"156\" r=\"4\" fill=\"{}\"/>",
        hex(t.border),
        hex(t.amber),
        hex(t.rose),
        hex(t.teal)
    );
    text(&mut b, 454.0, 184.0, 10, 500, false, t.muted, "start", "iOS/Android deceleration · snap-point landing · momentum fling");

    finish_svg(w, h, "NativeView Analytical Spring and Scroll Decay Physics", "", &b)
}

pub(super) fn render_graph_layout_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 228.0_f32);
    let mut b = String::with_capacity(5_200);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-graph-layout — Deterministic DAG & Force-Directed Layouts");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "Sugiyama · Force · Edge Routing");

    // Card 1: Hierarchical Layered DAG
    rect(&mut b, 24.0, 48.0, 420.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.accent, "start", "Sugiyama Layered DAG");
    // Edges first
    let _ = write!(
        b,
        "<path d=\"M 118 118 C 144 118, 144 98, 174 98\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"/>\
         <path d=\"M 118 118 C 144 118, 144 144, 174 144\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"/>\
         <path d=\"M 262 98 C 292 98, 292 121, 322 121\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"/>\
         <path d=\"M 262 144 C 292 144, 292 121, 322 121\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"/>",
        hex(t.border),
        hex(t.border),
        hex(t.teal),
        hex(t.teal)
    );
    rect(&mut b, 44.0, 104.0, 74.0, 28.0, 6.0, t.elevated, Some(t.accent));
    text(&mut b, 81.0, 122.0, 10, 700, true, t.text, "middle", "Input");
    rect(&mut b, 174.0, 84.0, 88.0, 28.0, 6.0, t.elevated, Some(t.teal));
    text(&mut b, 218.0, 102.0, 10, 700, true, t.text, "middle", "Parse");
    rect(&mut b, 174.0, 130.0, 88.0, 28.0, 6.0, t.elevated, Some(t.violet));
    text(&mut b, 218.0, 148.0, 10, 700, true, t.text, "middle", "Verify");
    rect(&mut b, 322.0, 107.0, 96.0, 28.0, 6.0, t.accent_soft, Some(t.accent));
    text(&mut b, 370.0, 125.0, 10, 700, true, t.accent, "middle", "Output");
    text(&mut b, 40.0, 186.0, 10, 500, false, t.muted, "start", "Topological ranking · Brandes–Köpf coordinates");

    // Card 2: Force-Directed Cluster
    rect(&mut b, 460.0, 48.0, 376.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 476.0, 70.0, 10, 700, true, t.violet, "start", "Force-Directed & Radial");
    let _ = write!(
        b,
        "<line x1=\"544\" y1=\"118\" x2=\"636\" y2=\"96\" stroke=\"{}\" stroke-width=\"1.8\"/>\
         <line x1=\"544\" y1=\"118\" x2=\"624\" y2=\"150\" stroke=\"{}\" stroke-width=\"1.8\"/>\
         <line x1=\"636\" y1=\"96\" x2=\"732\" y2=\"126\" stroke=\"{}\" stroke-width=\"1.8\"/>\
         <line x1=\"624\" y1=\"150\" x2=\"732\" y2=\"126\" stroke=\"{}\" stroke-width=\"1.8\"/>\
         <line x1=\"636\" y1=\"96\" x2=\"624\" y2=\"150\" stroke=\"{}\" stroke-width=\"1.4\" stroke-dasharray=\"3 3\"/>\
         <circle cx=\"544\" cy=\"118\" r=\"16\" fill=\"{}\" stroke=\"{}\" stroke-width=\"2\"/>\
         <circle cx=\"636\" cy=\"96\" r=\"14\" fill=\"{}\" stroke=\"{}\" stroke-width=\"2\"/>\
         <circle cx=\"624\" cy=\"150\" r=\"14\" fill=\"{}\" stroke=\"{}\" stroke-width=\"2\"/>\
         <circle cx=\"732\" cy=\"126\" r=\"18\" fill=\"{}\" stroke=\"{}\" stroke-width=\"2\"/>",
        hex(t.border),
        hex(t.border),
        hex(t.border),
        hex(t.border),
        hex(t.border),
        hex(t.elevated),
        hex(t.accent),
        hex(t.elevated),
        hex(t.teal),
        hex(t.elevated),
        hex(t.amber),
        hex(t.accent_soft),
        hex(t.violet)
    );
    text(&mut b, 544.0, 122.0, 10, 700, true, t.text, "middle", "A");
    text(&mut b, 636.0, 100.0, 10, 700, true, t.text, "middle", "B");
    text(&mut b, 624.0, 154.0, 10, 700, true, t.text, "middle", "C");
    text(&mut b, 732.0, 130.0, 10, 700, true, t.violet, "middle", "D");
    text(&mut b, 476.0, 186.0, 10, 500, false, t.muted, "start", "Deterministic seeded Barnes–Hut repulsion");

    finish_svg(w, h, "nativeview-graph-layout DAG and Force-Directed Graph Layouts", "", &b)
}

pub(super) fn render_icons_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(5_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-icons — Compile-Time Vector Icons & Zero-Parse Packs");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "icon!() · icon_pack!() · currentColor");

    // Left: Macro call card
    rect(&mut b, 24.0, 48.0, 316.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.accent, "start", "Compile-Time Macro Embedding");
    text(&mut b, 40.0, 100.0, 11, 600, true, t.violet, "start", "const CHECK: IconData =");
    text(&mut b, 52.0, 118.0, 11, 600, true, t.teal, "start", "icon!(\"assets/check.svg\");");
    text(&mut b, 40.0, 146.0, 10, 500, false, t.muted, "start", "Parsed once at compile time into");
    text(&mut b, 40.0, 162.0, 10, 500, false, t.muted, "start", "static PathOp tables — zero runtime XML.");
    text(&mut b, 40.0, 184.0, 10, 600, true, t.amber, "start", "Supports SF Symbols / Lucide / custom SVG");

    arrow_h(&mut b, 344.0, 374.0, 124.0, t.accent);

    // Right: Rendered icon grid
    rect(&mut b, 380.0, 48.0, 456.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 396.0, 70.0, 10, 700, true, t.muted, "start", "Crisp Vector Rendering Across All Hosts");

    let cells = [
        (396.0, "search", t.accent),
        (484.0, "check", t.teal),
        (572.0, "bell", t.amber),
        (660.0, "sparkle", t.violet),
        (748.0, "close", t.rose),
    ];
    for &(cx, label, col) in &cells {
        rect(&mut b, cx, 86.0, 74.0, 78.0, 8.0, t.elevated, Some(t.border));
        text(&mut b, cx + 37.0, 154.0, 9, 600, true, t.muted, "middle", label);
        let mid_x = cx + 37.0;
        let mid_y = 116.0;
        let c = hex(col);
        match label {
            "search" => {
                let _ = write!(b, "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"9\" fill=\"none\" stroke=\"{c}\" stroke-width=\"2.4\"/><line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{c}\" stroke-width=\"2.4\" stroke-linecap=\"round\"/>", mid_x - 2.0, mid_y - 2.0, mid_x + 4.5, mid_y + 4.5, mid_x + 11.0, mid_y + 11.0);
            }
            "check" => {
                let _ = write!(b, "<path d=\"M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}\" fill=\"none\" stroke=\"{c}\" stroke-width=\"2.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>", mid_x - 10.0, mid_y, mid_x - 3.0, mid_y + 8.0, mid_x + 11.0, mid_y - 8.0);
            }
            "bell" => {
                let _ = write!(b, "<path d=\"M {:.1} {:.1} A 9 9 0 0 1 {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} Z\" fill=\"none\" stroke=\"{c}\" stroke-width=\"2.2\" stroke-linejoin=\"round\"/><line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{c}\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>", mid_x - 8.0, mid_y - 2.0, mid_x + 8.0, mid_y - 2.0, mid_x + 10.0, mid_y + 7.0, mid_x - 10.0, mid_y + 7.0, mid_x - 3.0, mid_y + 11.0, mid_x + 3.0, mid_y + 11.0);
            }
            "sparkle" => {
                let _ = write!(b, "<path d=\"M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} Z\" fill=\"none\" stroke=\"{c}\" stroke-width=\"2\" stroke-linejoin=\"round\"/>", mid_x, mid_y - 12.0, mid_x + 3.0, mid_y - 3.0, mid_x + 12.0, mid_y, mid_x + 3.0, mid_y + 3.0, mid_x, mid_y + 12.0, mid_x - 3.0, mid_y + 3.0, mid_x - 12.0, mid_y, mid_x - 3.0, mid_y - 3.0);
            }
            _ => {
                let _ = write!(b, "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{c}\" stroke-width=\"2.6\" stroke-linecap=\"round\"/><line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{c}\" stroke-width=\"2.6\" stroke-linecap=\"round\"/>", mid_x - 8.0, mid_y - 8.0, mid_x + 8.0, mid_y + 8.0, mid_x + 8.0, mid_y - 8.0, mid_x - 8.0, mid_y + 8.0);
            }
        }
    }
    text(&mut b, 396.0, 184.0, 10, 500, false, t.muted, "start", "Dynamic tint inheritance · RTL directional mirroring · HiDPI sharp");

    finish_svg(w, h, "nativeview-icons Compile-Time Vector Icons", "", &b)
}
