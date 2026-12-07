//! Dedicated single-crate SVGs for data-indicator modules:
//! `nativeview-gauge`, `nativeview-progress`, `nativeview-toggle`, and `nativeview-date-text`.

use std::fmt::Write as _;

use super::{finish_svg, hex, pill, rect, text, DocTheme};

pub(super) fn render_gauge_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(5_000);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-gauge — Bounded Circular, Arc & Linear Gauges");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.gauge · GaugeStyle");

    // Card 1: Circular Ring
    rect(&mut b, 24.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.muted, "start", "GaugeStyle::Circular");
    let _ = write!(
        b,
        "<circle cx=\"154\" cy=\"124\" r=\"38\" fill=\"none\" stroke=\"{}\" stroke-width=\"9\"/>\
         <circle cx=\"154\" cy=\"124\" r=\"38\" fill=\"none\" stroke=\"{}\" stroke-width=\"9\" stroke-linecap=\"round\" stroke-dasharray=\"184 55\" transform=\"rotate(-90 154 124)\"/>",
        hex(t.border),
        hex(t.teal)
    );
    text(&mut b, 154.0, 129.0, 17, 800, true, t.text, "middle", "77%");
    text(&mut b, 154.0, 184.0, 10, 500, false, t.muted, "middle", "Full 360° ring · normalized [0, 1]");

    // Card 2: Open Arc
    rect(&mut b, 300.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 70.0, 10, 700, true, t.muted, "start", "GaugeStyle::Arc");
    let _ = write!(
        b,
        "<circle cx=\"430\" cy=\"130\" r=\"40\" fill=\"none\" stroke=\"{}\" stroke-width=\"9\" stroke-linecap=\"round\" stroke-dasharray=\"188 64\" transform=\"rotate(135 430 130)\"/>\
         <circle cx=\"430\" cy=\"130\" r=\"40\" fill=\"none\" stroke=\"{}\" stroke-width=\"9\" stroke-linecap=\"round\" stroke-dasharray=\"120 132\" transform=\"rotate(135 430 130)\"/>",
        hex(t.border),
        hex(t.accent)
    );
    text(&mut b, 430.0, 134.0, 17, 800, true, t.text, "middle", "64%");
    text(&mut b, 430.0, 184.0, 10, 500, false, t.muted, "middle", "270° open dial · SwiftUI / Compose / Skia");

    // Card 3: Linear Bar + Bounds
    rect(&mut b, 576.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.muted, "start", "GaugeStyle::Linear");
    text(&mut b, 592.0, 100.0, 11, 700, false, t.text, "start", "CPU Load");
    text(&mut b, 820.0, 100.0, 11, 700, true, t.amber, "end", "72 / 100");
    rect(&mut b, 592.0, 110.0, 228.0, 12.0, 6.0, t.elevated, Some(t.border));
    rect(&mut b, 592.0, 110.0, 164.0, 12.0, 6.0, t.amber, None);
    text(&mut b, 592.0, 144.0, 10, 600, true, t.muted, "start", "0.0");
    text(&mut b, 706.0, 144.0, 10, 600, true, t.teal, "middle", "normalize -> 0.72");
    text(&mut b, 820.0, 144.0, 10, 600, true, t.muted, "end", "1.0");
    text(&mut b, 706.0, 184.0, 10, 500, false, t.muted, "middle", "Out-of-range & inverted bounds clamp safely");

    finish_svg(w, h, "nativeview-gauge Circular, Arc, and Linear Styles", "", &b)
}

pub(super) fn render_progress_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_800);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-progress — Determinate & Indeterminate Indicators");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.progress · ProgressStyle");

    // Card 1: Determinate Linear
    rect(&mut b, 24.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.muted, "start", "Determinate Linear");
    text(&mut b, 40.0, 104.0, 11, 600, false, t.text, "start", "Syncing workspace");
    text(&mut b, 268.0, 104.0, 11, 700, true, t.accent, "end", "74%");
    rect(&mut b, 40.0, 114.0, 228.0, 10.0, 5.0, t.elevated, None);
    rect(&mut b, 40.0, 114.0, 169.0, 10.0, 5.0, t.accent_fill, None);
    text(&mut b, 40.0, 148.0, 10, 500, true, t.muted, "start", "value: Some(0.74)");
    text(&mut b, 40.0, 184.0, 10, 500, false, t.muted, "start", "ARIA progressbar · value clamped [0, 1]");

    // Card 2: Indeterminate Linear
    rect(&mut b, 300.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 70.0, 10, 700, true, t.muted, "start", "Indeterminate Linear");
    text(&mut b, 316.0, 104.0, 11, 600, false, t.text, "start", "Connecting to peer…");
    rect(&mut b, 316.0, 114.0, 228.0, 10.0, 5.0, t.elevated, None);
    rect(&mut b, 376.0, 114.0, 92.0, 10.0, 5.0, t.violet, None);
    text(&mut b, 316.0, 148.0, 10, 500, true, t.muted, "start", "value: None");
    text(&mut b, 316.0, 184.0, 10, 500, false, t.muted, "start", "Native OS spinner / track animation");

    // Card 3: Circular Progress
    rect(&mut b, 576.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.muted, "start", "ProgressStyle::Circular");
    let _ = write!(
        b,
        "<circle cx=\"706\" cy=\"124\" r=\"34\" fill=\"none\" stroke=\"{}\" stroke-width=\"7\"/>\
         <circle cx=\"706\" cy=\"124\" r=\"34\" fill=\"none\" stroke=\"{}\" stroke-width=\"7\" stroke-linecap=\"round\" stroke-dasharray=\"145 69\" transform=\"rotate(-90 706 124)\"/>",
        hex(t.border),
        hex(t.teal)
    );
    text(&mut b, 706.0, 129.0, 15, 800, true, t.text, "middle", "68%");
    text(&mut b, 706.0, 184.0, 10, 500, false, t.muted, "middle", "SwiftUI · Compose · Skia · Web");

    finish_svg(w, h, "nativeview-progress Determinate and Indeterminate Indicators", "", &b)
}

pub(super) fn render_toggle_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_800);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-toggle — Platform-Native Switch, Checkbox & Radio");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.toggle · ToggleStyle");

    // Card 1: Switch
    rect(&mut b, 24.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.muted, "start", "ToggleStyle::Switch");
    rect(&mut b, 40.0, 90.0, 44.0, 24.0, 12.0, t.accent_fill, None);
    let _ = write!(b, "<circle cx=\"72\" cy=\"102\" r=\"8.5\" fill=\"{}\"/>", hex(t.on_accent));
    text(&mut b, 96.0, 106.0, 11, 600, false, t.text, "start", "Checked (true)");
    rect(&mut b, 40.0, 130.0, 44.0, 24.0, 12.0, t.elevated, Some(t.border));
    let _ = write!(b, "<circle cx=\"52\" cy=\"142\" r=\"8.5\" fill=\"{}\"/>", hex(t.muted));
    text(&mut b, 96.0, 146.0, 11, 500, false, t.muted, "start", "Unchecked (false)");
    text(&mut b, 40.0, 184.0, 10, 500, false, t.muted, "start", "role=\"switch\" · native OS thumb");

    // Card 2: Checkbox
    rect(&mut b, 300.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 70.0, 10, 700, true, t.muted, "start", "ToggleStyle::Checkbox");
    rect(&mut b, 316.0, 90.0, 22.0, 22.0, 5.0, t.accent_fill, None);
    let _ = write!(
        b,
        "<path d=\"M 321 101 L 325 105 L 333 96\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
        hex(t.on_accent)
    );
    text(&mut b, 350.0, 105.0, 11, 600, false, t.text, "start", "Checked");
    rect(&mut b, 316.0, 130.0, 22.0, 22.0, 5.0, t.elevated, Some(t.accent));
    let _ = write!(
        b,
        "<line x1=\"321\" y1=\"141\" x2=\"333\" y2=\"141\" stroke=\"{}\" stroke-width=\"2.4\" stroke-linecap=\"round\"/>",
        hex(t.accent)
    );
    text(&mut b, 350.0, 145.0, 11, 500, false, t.text, "start", "Indeterminate (mixed)");
    text(&mut b, 316.0, 184.0, 10, 500, false, t.muted, "start", "role=\"checkbox\" · tri-state support");

    // Card 3: Radio
    rect(&mut b, 576.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.muted, "start", "ToggleStyle::Radio");
    let _ = write!(
        b,
        "<circle cx=\"603\" cy=\"101\" r=\"10\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.2\"/>\
         <circle cx=\"603\" cy=\"101\" r=\"5\" fill=\"{}\"/>",
        hex(t.accent),
        hex(t.accent)
    );
    text(&mut b, 624.0, 105.0, 11, 600, false, t.text, "start", "Selected option");
    let _ = write!(
        b,
        "<circle cx=\"603\" cy=\"141\" r=\"10\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"/>",
        hex(t.border)
    );
    text(&mut b, 624.0, 145.0, 11, 500, false, t.muted, "start", "Unselected option");
    text(&mut b, 592.0, 184.0, 10, 500, false, t.muted, "start", "role=\"radio\" · keyboard Space toggle");

    finish_svg(w, h, "nativeview-toggle Switch, Checkbox, and Radio Styles", "", &b)
}

pub(super) fn render_date_text_svg(t: DocTheme) -> String {
    let (w, h) = (860.0_f32, 224.0_f32);
    let mut b = String::with_capacity(4_800);
    rect(&mut b, 0.5, 0.5, w - 1.0, h - 1.0, 14.0, t.canvas, Some(t.border));
    text(&mut b, 24.0, 32.0, 14, 800, false, t.text, "start", "nativeview-date-text — OS-Native Live Timers & Formatted Dates");
    text(&mut b, w - 24.0, 32.0, 10, 600, true, t.muted, "end", "nv.date_text · DateTextStyle");

    // Card 1: Live Timer
    rect(&mut b, 24.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 40.0, 70.0, 10, 700, true, t.muted, "start", "DateTextStyle::Timer");
    rect(&mut b, 40.0, 86.0, 228.0, 52.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 54.0, 118.0, 20, 800, true, t.amber, "start", "02:14");
    pill(&mut b, 154.0, 101.0, 100.0, "COUNTDOWN", t.accent_soft, t.accent);
    text(&mut b, 40.0, 160.0, 10, 500, true, t.muted, "start", "target_epoch_ms: u64");
    text(&mut b, 40.0, 184.0, 10, 500, false, t.muted, "start", "Ticks natively in WidgetKit / Chronometer");

    // Card 2: Relative Time
    rect(&mut b, 300.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 316.0, 70.0, 10, 700, true, t.muted, "start", "DateTextStyle::Relative");
    rect(&mut b, 316.0, 86.0, 228.0, 52.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 330.0, 118.0, 16, 700, false, t.teal, "start", "in 5 min");
    text(&mut b, 316.0, 160.0, 10, 500, true, t.muted, "start", "Zero Rust wakeups while idle");
    text(&mut b, 316.0, 184.0, 10, 500, false, t.muted, "start", "Locale-aware relative offset formatting");

    // Card 3: Formatted Date & Time
    rect(&mut b, 576.0, 48.0, 260.0, 152.0, 10.0, t.card, Some(t.border));
    text(&mut b, 592.0, 70.0, 10, 700, true, t.muted, "start", "DateTextStyle::Date / Time");
    rect(&mut b, 592.0, 86.0, 228.0, 52.0, 8.0, t.elevated, Some(t.border));
    text(&mut b, 606.0, 110.0, 13, 700, false, t.text, "start", "Dec 7, 2026");
    text(&mut b, 606.0, 128.0, 11, 600, true, t.violet, "start", "10:45 AM · UTC+1");
    text(&mut b, 592.0, 160.0, 10, 500, true, t.muted, "start", "Static calendar / clock snapshots");
    text(&mut b, 592.0, 184.0, 10, 500, false, t.muted, "start", "Consistent across Apple, Android, Skia, Web");

    finish_svg(w, h, "nativeview-date-text Timer, Relative, and Formatted Date Styles", "", &b)
}
