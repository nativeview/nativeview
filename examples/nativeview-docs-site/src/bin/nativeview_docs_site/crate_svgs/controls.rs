//! Dedicated single-crate SVGs for text-input, shortcuts, adaptive-paint, style, i18n, and docs/MDX.

use std::fmt::Write as _;

use super::{arrow_h, finish_svg, hex, pill, rect, text, DocTheme};

pub(super) fn render_text_input_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 228.0_f32);
    let mut b = String::with_capacity(5_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-text-input — BiDi Caret, Selection, IME & Password Masking");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.text_input · UAX #29 Editing");

    // Card 1: Selection & Caret
    rect(&mut b, 24.0, 48.0, 260.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.muted, "start", "Selection & Snapped Caret");
    rect(&mut b, 40.0, 88.0, 228.0, 38.0, 8.0, t.canvas, Some(t.accent));
    rect(&mut b, 118.0, 96.0, 44.0, 22.0, 3.0, t.accent_soft, None);
    text(&mut b, 52.0, 111.0, 12, 500, false, t.text, "start", "Native View Engine");
    rect(&mut b, 162.0, 95.0, 2.0, 24.0, 1.0, t.accent_fill, None);
    text(&mut b, 40.0, 150.0, 10, 500, true, t.muted, "start", "Double/triple-click · drag select");
    text(&mut b, 40.0, 186.0, 10, 500, false, t.muted, "start", "Device-pixel snapped caret · BiDi");

    // Card 2: IME Composition
    rect(&mut b, 300.0, 48.0, 260.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 70.0, 10, 700, true, t.muted, "start", "IME Preedit Composition");
    rect(&mut b, 316.0, 88.0, 228.0, 38.0, 8.0, t.canvas, Some(t.teal));
    text(&mut b, 328.0, 111.0, 12, 500, false, t.text, "start", "Hello");
    text(&mut b, 362.0, 111.0, 12, 600, false, t.teal, "start", "nihongo");
    let _ = write!(
        b,
        "<line x1=\"362\" y1=\"116\" x2=\"408\" y2=\"116\" stroke=\"{}\" stroke-width=\"1.8\" stroke-dasharray=\"3 2\"/>",
        hex(t.teal)
    );
    text(&mut b, 316.0, 150.0, 10, 500, true, t.muted, "start", "CompositionStart / Update / End");
    text(&mut b, 316.0, 186.0, 10, 500, false, t.muted, "start", "Exact candidate-window cursor rect");

    // Card 3: Password & Multiline Hints
    rect(&mut b, 576.0, 48.0, 260.0, 156.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.muted, "start", "Password & Input Hints");
    rect(&mut b, 592.0, 88.0, 228.0, 36.0, 8.0, t.canvas, Some(t.border));
    text(&mut b, 604.0, 111.0, 14, 700, true, t.text, "start", "••••••••••••");
    pill(&mut b, 592.0, 138.0, 74.0, "Password", t.elevated, t.amber);
    pill(&mut b, 672.0, 138.0, 70.0, "Email", t.elevated, t.violet);
    pill(&mut b, 748.0, 138.0, 72.0, "Autofill", t.accent_soft, t.accent);
    text(&mut b, 592.0, 186.0, 10, 500, false, t.muted, "start", "InputKind · InputMode · AutofillHint");

    finish_svg(w, h, "nativeview-text-input Editing, IME, and Password Masking", "", &b)
}

pub(super) fn render_shortcuts_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 220.0_f32);
    let mut b = String::with_capacity(4_600);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-shortcuts — Scoped Keyboard Chords & Platform Normalization");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "Primary (Cmd / Ctrl) · Focus-Scoped");

    let rows = [
        ("Cmd/Ctrl", "K", "Open Command Palette", "Global", t.accent),
        ("Shift + Cmd", "P", "Run Workspace Action", "Window", t.teal),
        ("Cmd/Ctrl", "S", "Save Active Document", "Editor", t.violet),
    ];
    for (i, (mods, key, action, scope, col)) in rows.iter().enumerate() {
        let ry = 52.0 + i as f32 * 48.0;
        rect(&mut b, 24.0, ry, 812.0, 38.0, 8.0, t.card, Some(t.border));
        rect(&mut b, 38.0, ry + 7.0, 96.0, 24.0, 5.0, t.elevated, Some(*col));
        text(&mut b, 86.0, ry + 23.0, 10, 700, true, *col, "middle", mods);
        text(&mut b, 144.0, ry + 23.0, 11, 700, true, t.muted, "middle", "+");
        rect(&mut b, 154.0, ry + 7.0, 30.0, 24.0, 5.0, t.elevated, Some(*col));
        text(&mut b, 169.0, ry + 23.0, 11, 800, true, t.text, "middle", key);
        text(&mut b, 206.0, ry + 23.0, 12, 600, false, t.text, "start", action);
        pill(&mut b, 730.0, ry + 8.0, 90.0, scope, t.elevated, *col);
    }

    finish_svg(w, h, "nativeview-shortcuts Scoped Keyboard Chords", "", &b)
}

pub(super) fn render_adaptive_paint_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_600);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-adaptive-paint — OS SystemColor Roles & Light/Dark Pairs");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.adaptive_paint · Dynamic Color Roles");

    let light = DocTheme::light();
    let dark = DocTheme::dark();

    // Step 1: AdaptiveColor input
    rect(&mut b, 24.0, 50.0, 244.0, 148.0, 10.0, t.card, Some(t.accent));
    text(&mut b, 40.0, 74.0, 11, 800, true, t.accent, "start", "1. AdaptiveColor");
    text(&mut b, 40.0, 100.0, 10, 600, true, t.text, "start", "SystemColor::Accent");
    text(&mut b, 40.0, 120.0, 10, 600, true, t.teal, "start", "AdaptiveColor::pair(l, d)");
    text(&mut b, 40.0, 140.0, 10, 600, true, t.violet, "start", "SemanticTone::Surface");
    text(&mut b, 40.0, 174.0, 10, 500, false, t.muted, "start", "Fixed RGBA pays 0 row overhead");

    arrow_h(&mut b, 272.0, 304.0, 124.0, t.accent);

    // Step 2: Light vs Dark live swap
    rect(&mut b, 310.0, 50.0, 250.0, 148.0, 10.0, t.card, Some(t.border));
    text(&mut b, 326.0, 74.0, 11, 800, true, t.teal, "start", "2. Live Light / Dark Pair");
    rect(&mut b, 326.0, 88.0, 104.0, 74.0, 8.0, light.card, Some(t.border));
    rect(&mut b, 336.0, 98.0, 22.0, 22.0, 5.0, light.accent_fill, None);
    text(&mut b, 366.0, 113.0, 11, 700, false, light.text, "start", "Light");
    text(&mut b, 336.0, 146.0, 9, 600, true, light.muted, "start", "Visual row");

    rect(&mut b, 440.0, 88.0, 104.0, 74.0, 8.0, dark.elevated, Some(t.border));
    rect(&mut b, 450.0, 98.0, 22.0, 22.0, 5.0, dark.accent_fill, None);
    text(&mut b, 480.0, 113.0, 11, 700, false, dark.text, "start", "Dark");
    text(&mut b, 450.0, 146.0, 9, 600, true, dark.muted, "start", "Adaptive row");
    text(&mut b, 326.0, 182.0, 10, 500, false, t.muted, "start", "Instant host appearance switch");

    arrow_h(&mut b, 564.0, 596.0, 124.0, t.teal);

    // Step 3: Native OS roles
    rect(&mut b, 602.0, 50.0, 234.0, 148.0, 10.0, t.card, Some(t.border));
    text(&mut b, 618.0, 74.0, 11, 800, true, t.violet, "start", "3. Native OS Roles");
    pill(&mut b, 618.0, 90.0, 200.0, "SwiftUI Color.*", t.elevated, t.accent);
    pill(&mut b, 618.0, 120.0, 200.0, "Android Material You", t.elevated, t.teal);
    pill(&mut b, 618.0, 150.0, 200.0, "WinUI / Adaptive Cards", t.elevated, t.amber);

    finish_svg(w, h, "nativeview-adaptive-paint System Colors and Light/Dark Pairs", "", &b)
}

pub(super) fn render_style_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_800);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-style — TypedStyle Builder & Zero-CSS Cascade");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "No Runtime CSS Parser · Deterministic Precedence");

    // Step 1: Builder
    rect(&mut b, 24.0, 50.0, 254.0, 148.0, 10.0, t.card, Some(t.accent));
    text(&mut b, 40.0, 74.0, 11, 800, true, t.accent, "start", "TypedStyle (Rust)");
    text(&mut b, 40.0, 98.0, 10, 600, true, t.text, "start", "TypedStyle::new()");
    text(&mut b, 48.0, 114.0, 10, 500, true, t.teal, "start", ".padding(16.0).gap(8.0)");
    text(&mut b, 48.0, 130.0, 10, 500, true, t.violet, "start", ".on_hover(|s| s.opacity(0.9))");
    text(&mut b, 48.0, 146.0, 10, 500, true, t.amber, "start", ".at_container(480.0, ...)");
    text(&mut b, 40.0, 180.0, 10, 500, false, t.muted, "start", "Type-checked lengths, colors & rules");

    arrow_h(&mut b, 282.0, 314.0, 124.0, t.accent);

    // Step 2: Cascade
    rect(&mut b, 320.0, 50.0, 246.0, 148.0, 10.0, t.card, Some(t.border));
    text(&mut b, 336.0, 74.0, 11, 800, true, t.teal, "start", "StyleCascade Precedence");
    pill(&mut b, 336.0, 88.0, 214.0, "1. Base TypedStyle", t.elevated, t.text);
    pill(&mut b, 336.0, 114.0, 214.0, "2. @media / @container", t.elevated, t.violet);
    pill(&mut b, 336.0, 140.0, 214.0, "3. :hover / :focus / :active", t.elevated, t.teal);
    text(&mut b, 336.0, 182.0, 10, 500, false, t.muted, "start", "Single cascade across all hosts");

    arrow_h(&mut b, 570.0, 602.0, 124.0, t.teal);

    // Step 3: Output style properties
    rect(&mut b, 608.0, 50.0, 228.0, 148.0, 10.0, t.card, Some(t.border));
    text(&mut b, 624.0, 74.0, 11, 800, true, t.amber, "start", "Resolved Style Output");
    text(&mut b, 624.0, 102.0, 10, 600, true, t.text, "start", "Layout · Visual");
    text(&mut b, 624.0, 120.0, 10, 600, true, t.text, "start", "Typography · Transform");
    text(&mut b, 624.0, 138.0, 10, 600, true, t.text, "start", "Responsive · StateRules");
    text(&mut b, 624.0, 178.0, 10, 500, false, t.muted, "start", "Shared across all platform backends");

    finish_svg(w, h, "nativeview-style TypedStyle and StyleCascade", "", &b)
}

pub(super) fn render_i18n_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 220.0_f32);
    let mut b = String::with_capacity(4_600);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-i18n — BCP-47 Locales, CLDR Plurals & RTL Direction");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "OS ICU · Zero Bundled Data Bloat");

    let locales = [
        ("en-US · LTR", "3 items · Dec 7, 2026 · $1,240.50", "Direction::Ltr", t.accent),
        ("de-DE · LTR", "3 Einträge · 7. Dez. 2026 · 1.240,50 €", "Direction::Ltr", t.teal),
        ("ar-SA · RTL", "Arabic (Saudi Arabia) · RTL layout & directional mirror", "Direction::Rtl", t.amber),
    ];
    for (i, (loc, sample, dir, col)) in locales.iter().enumerate() {
        let ry = 52.0 + i as f32 * 48.0;
        rect(&mut b, 24.0, ry, 812.0, 38.0, 8.0, t.card, Some(t.border));
        pill(&mut b, 38.0, ry + 8.0, 118.0, loc, t.elevated, *col);
        text(&mut b, 174.0, ry + 23.0, 12, 600, false, t.text, "start", sample);
        pill(&mut b, 704.0, ry + 8.0, 118.0, dir, t.accent_soft, *col);
    }

    finish_svg(w, h, "nativeview-i18n Locales, Plurals, and RTL Direction", "", &b)
}

pub(super) fn render_docs_mdx_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_600);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "MDX & Interactive Documentation Pipeline — nativeview-mdx · nativeview-docs");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "Pure-Rust Parser · LiveDemo Islands");

    // Step 1: MDX Source
    rect(&mut b, 24.0, 50.0, 236.0, 148.0, 10.0, t.card, Some(t.accent));
    text(&mut b, 40.0, 74.0, 11, 800, true, t.accent, "start", "1. Author (.mdx)");
    text(&mut b, 40.0, 100.0, 10, 600, true, t.muted, "start", "title: \"Quickstart\"");
    text(&mut b, 40.0, 118.0, 10, 600, true, t.text, "start", "## Signals & Views");
    text(&mut b, 40.0, 136.0, 10, 600, true, t.teal, "start", "<LiveDemo id=\"counter\"/>");
    text(&mut b, 40.0, 176.0, 10, 500, false, t.muted, "start", "YAML frontmatter + fenced code");

    arrow_h(&mut b, 264.0, 296.0, 124.0, t.accent);

    // Step 2: nativeview-mdx
    rect(&mut b, 302.0, 50.0, 242.0, 148.0, 10.0, t.card, Some(t.teal));
    text(&mut b, 318.0, 74.0, 11, 800, true, t.teal, "start", "2. nativeview-mdx");
    pill(&mut b, 318.0, 90.0, 210.0, "Typed AST & Frontmatter", t.elevated, t.text);
    pill(&mut b, 318.0, 118.0, 210.0, "Syntax Highlight & ToC", t.elevated, t.violet);
    pill(&mut b, 318.0, 146.0, 210.0, "Full-Text Search Index", t.elevated, t.amber);
    text(&mut b, 318.0, 184.0, 10, 500, false, t.muted, "start", "Zero JS build pipeline");

    arrow_h(&mut b, 548.0, 580.0, 124.0, t.teal);

    // Step 3: nativeview-docs
    rect(&mut b, 586.0, 50.0, 250.0, 148.0, 10.0, t.card, Some(t.violet));
    text(&mut b, 602.0, 74.0, 11, 800, true, t.violet, "start", "3. nativeview-docs");
    text(&mut b, 602.0, 102.0, 10, 600, false, t.text, "start", "Sidebar Nav · Scroll-Spy ToC");
    text(&mut b, 602.0, 122.0, 10, 600, false, t.text, "start", "⌘K Instant Search Modal");
    text(&mut b, 602.0, 142.0, 10, 600, false, t.teal, "start", "SSR HTML + Interactive WASM");
    text(&mut b, 602.0, 178.0, 10, 500, false, t.muted, "start", "Same View tree on Web & Desktop");

    finish_svg(w, h, "MDX and NativeView Docs Pipeline", "", &b)
}
