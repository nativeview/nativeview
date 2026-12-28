//! WCAG 2.1 + APCA contrast contract for every generated [`Theme`]: all four polarities ×
//! Default / Docs / Studio brands, plus every Studio runtime accent override.
//!
//! Each role pair is checked on every surface it can appear on (translucent tokens are
//! composited first). All violations are collected so one run reports the full matrix.

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_interop::{ColorScheme, ContrastLevel};
use nativeview_ui::{
    apca_contrast, composite, relative_luminance, wcag_contrast, Accent, Appearance,
    accent_indicator, badge_colors, badge_subtle_colors, button_colors, calendar_day_colors,
    checkbox_colors, error_indicator, error_text, radio_colors, select_colors, selected_text,
    slider_colors, switch_colors, tab_colors, toast_tone, BadgeVariant, Breakpoint, ButtonVariant,
    ControlColors, FontStack, Layer, Oklch, PlatformLook, Polarity, Scale, Skin, TenantBrand,
    Theme, ThemeConfig, ThemeMode, ToastVariant,
};

/// `(min WCAG ratio, min |APCA Lc|)` per role.
struct Bar {
    primary: (f64, f64),
    secondary: (f64, f64),
    tertiary: (f64, f64),
    readable: (f64, f64),
    non_text: f64,
}

const STANDARD: Bar = Bar {
    primary: (12.0, 90.0),
    secondary: (7.0, 70.0),
    tertiary: (4.5, 55.0),
    readable: (4.5, 55.0),
    non_text: 3.0,
};

const HIGH: Bar = Bar {
    primary: (15.0, 95.0),
    secondary: (10.0, 85.0),
    tertiary: (7.0, 70.0),
    readable: (7.0, 70.0),
    non_text: 4.5,
};

const STUDIO_ACCENTS: [(&str, Accent); 8] = [
    ("cyan", Accent::CYAN),
    ("violet", Accent::VIOLET),
    ("green", Accent::GREEN),
    ("amber", Accent::AMBER),
    ("cobalt", Accent::COBALT),
    ("blue", Accent::BLUE),
    ("indigo", Accent::INDIGO),
    ("red", Accent::RED),
];

fn all_themes() -> Vec<(String, Theme)> {
    let mut out = Vec::new();
    for p in Polarity::ALL {
        for s in Skin::ALL {
            out.push((format!("{p:?}/{s:?}"), Theme::preset(p, s)));
        }
        for (name, accent) in STUDIO_ACCENTS {
            let t = Theme::preset(p, Skin::Precision).with_accent(accent);
            out.push((format!("{p:?}/Studio+{name}"), t));
        }
        out.push((
            format!("{p:?}/Tenant:Docs"),
            Theme::preset(p, Skin::Precision).with_tenant(TenantBrand::DOCS),
        ));
        out.push((
            format!("{p:?}/Tenant:WarmHue"),
            Theme::preset(p, Skin::Precision)
                .with_tenant(TenantBrand::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48)).with_neutral_hue(45.0)),
        ));
        for look in PlatformLook::ALL {
            for s in Skin::ALL {
                let t = Theme::preset(p, s).with_platform_look(look);
                out.push((format!("{p:?}/{s:?}+look:{}", look.as_str()), t));
            }
        }
    }
    out
}

struct Report(Vec<String>);

impl Report {
    fn text(&mut self, ctx: &str, fg: ColorRgba, bg: ColorRgba, (wcag, lc): (f64, f64)) {
        let fg = composite(fg, bg);
        let r = wcag_contrast(fg, bg);
        let a = apca_contrast(fg, bg).abs();
        if r < wcag || a < lc {
            self.0.push(format!("{ctx}: WCAG {r:.2} (min {wcag}) APCA {a:.1} (min {lc})"));
        }
    }

    fn non_text(&mut self, ctx: &str, fg: ColorRgba, bg: ColorRgba, min: f64) {
        let r = wcag_contrast(composite(fg, bg), bg);
        if r < min {
            self.0.push(format!("{ctx}: WCAG {r:.2} (min {min})"));
        }
    }

    fn check(&mut self, cond: bool, msg: String) {
        if !cond {
            self.0.push(msg);
        }
    }
}

/// Every component variant's actual `(fg, bg)` pairing, through the same pure helpers the
/// components paint with (catches wrong token pairings that raw-token checks cannot).
#[test]
fn every_component_variant_pairing_is_readable_in_every_preset() {
    let mut rep = Report(Vec::new());
    for (name, t) in all_themes() {
        let bar = if t.is_high_contrast() { &HIGH } else { &STANDARD };
        let s = t.surface;
        let mut control = |label: String, c: ControlColors, on: ColorRgba| {
            let bg = composite(c.bg, on);
            rep.text(&label, c.fg, bg, bar.readable);
        };
        for (sn, on) in [("base", s.base), ("raised", s.raised), ("overlay", s.overlay)] {
            for v in [
                ButtonVariant::Primary,
                ButtonVariant::Secondary,
                ButtonVariant::Ghost,
                ButtonVariant::Destructive,
                ButtonVariant::Outline,
            ] {
                for focused in [false, true] {
                    let c = button_colors(&t, v, focused, false);
                    control(format!("{name} Button::{v:?} focused={focused}@{sn}"), c, on);
                }
            }
            for v in [
                BadgeVariant::Neutral,
                BadgeVariant::Accent,
                BadgeVariant::Success,
                BadgeVariant::Warning,
                BadgeVariant::Danger,
                BadgeVariant::Hairline,
                BadgeVariant::Glass,
            ] {
                control(format!("{name} Badge::{v:?}@{sn}"), badge_colors(&t, v), on);
                control(format!("{name} Badge::{v:?}(subtle)@{sn}"), badge_subtle_colors(&t, v), on);
            }
            for (selected, focused) in [(false, false), (false, true), (true, false), (true, true)] {
                let c = tab_colors(&t, selected, focused);
                control(format!("{name} Tab sel={selected} focus={focused}@{sn}"), c, on);
            }
        }
        // Stateful indicators (WCAG 1.4.11): the boundary that shows checked/on/selected must clear
        // the non-text bar against the surface, and inner ink against its fill.
        for (sn, on) in [("canvas", s.canvas), ("base", s.base), ("raised", s.raised), ("overlay", s.overlay)] {
            for (active, focused) in [(false, false), (false, true), (true, false), (true, true)] {
                let ctx = format!("{name} active={active} focus={focused}@{sn}");
                let c = checkbox_colors(&t, active, focused);
                rep.non_text(&format!("Checkbox boundary {ctx}"), c.border, on, bar.non_text);
                if active {
                    rep.text(&format!("Checkbox mark {ctx}"), c.fg, c.bg, bar.readable);
                }
                let (track, thumb) = switch_colors(&t, active, focused);
                rep.non_text(&format!("Switch track boundary {ctx}"), track.border, on, bar.non_text);
                rep.non_text(&format!("Switch thumb/track {ctx}"), thumb, track.bg, bar.non_text);
            }
            for selected in [false, true] {
                let ctx = format!("{name} Radio sel={selected}@{sn}");
                let (ring, dot) = radio_colors(&t, selected);
                rep.non_text(&format!("{ctx} ring boundary"), ring.border, on, bar.non_text);
                if selected {
                    rep.non_text(&format!("{ctx} dot/bg"), dot, ring.bg, bar.non_text);
                }
            }
            let (sl_track, sl_thumb, sl_fill) = slider_colors(&t);
            rep.non_text(&format!("{name} Slider track@{sn}"), sl_track.border, on, bar.non_text);
            rep.non_text(&format!("{name} Slider fill/track@{sn}"), sl_fill, sl_track.bg, bar.non_text);
            rep.non_text(&format!("{name} Slider thumb@{sn}"), sl_thumb.border, on, bar.non_text);
            for (open, has_err) in [(false, false), (true, false), (false, true)] {
                let c = select_colors(&t, open, has_err);
                let ctx = format!("{name} Select open={open} err={has_err}@{sn}");
                rep.text(&ctx, c.fg, composite(c.bg, on), bar.readable);
                rep.non_text(&format!("{ctx} border"), c.border, on, bar.non_text);
            }
            for (endpoint, in_range, today, muted) in [
                (true, false, false, false),
                (false, true, false, false),
                (false, false, true, false),
                (false, false, false, false),
                (false, false, false, true),
            ] {
                for focused in [false, true] {
                    let ctx = format!("{name} Calendar end={endpoint} range={in_range} today={today} muted={muted} focus={focused}@{sn}");
                    let c = calendar_day_colors(&t, endpoint, in_range, today, focused, muted);
                    rep.text(&ctx, c.fg, composite(c.bg, on), if muted { bar.tertiary } else { bar.readable });
                    if endpoint || today {
                        rep.non_text(&format!("{ctx} boundary"), c.border, on, bar.non_text);
                    }
                    if focused {
                        assert_eq!(c.outline_width, 2.0, "{ctx} must use layout-neutral 2px outline");
                        rep.non_text(&format!("{ctx} focus outline"), c.outline_color, on, bar.non_text);
                    }
                }
            }
        }
        for (sn, bg) in [("canvas", s.canvas), ("base", s.base), ("raised", s.raised), ("overlay", s.overlay)] {
            rep.text(&format!("{name} error_text/{sn}"), error_text(&t), bg, bar.readable);
            rep.text(&format!("{name} selected_text/{sn}"), selected_text(&t), bg, bar.readable);
            rep.non_text(&format!("{name} accent_indicator/{sn}"), accent_indicator(&t), bg, bar.non_text);
            rep.non_text(&format!("{name} error_indicator/{sn}"), error_indicator(&t), bg, bar.non_text);
        }
        for v in [
            ToastVariant::Info,
            ToastVariant::Success,
            ToastVariant::Warning,
            ToastVariant::Danger,
            ToastVariant::Loading,
        ] {
            let edge = toast_tone(&t, v).text;
            rep.non_text(&format!("{name} Toast::{v:?} edge/overlay"), edge, s.overlay, bar.non_text);
        }
        let ghost = button_colors(&t, ButtonVariant::Ghost, false, false);
        rep.check(
            (ghost.border_width - 1.0).abs() < 1e-6 && ghost.border == ColorRgba::TRANSPARENT,
            format!(
                "{name} Ghost button must reserve 1px transparent border for Forced Colors layout parity, got width={} color={:?}",
                ghost.border_width, ghost.border
            ),
        );
        rep.check(toast_tone(&t, ToastVariant::Info) == t.status.info, format!("{name} Toast::Info uses status.info"));
    }
    assert!(rep.0.is_empty(), "{} component contrast violations:\n{}", rep.0.len(), rep.0.join("\n"));
}

#[test]
fn every_role_pair_meets_wcag_and_apca_in_every_preset() {
    let mut rep = Report(Vec::new());
    for (name, t) in all_themes() {
        let bar = if t.is_high_contrast() { &HIGH } else { &STANDARD };
        let s = t.surface;
        let surfaces = [
            ("canvas", s.canvas),
            ("base", s.base),
            ("raised", s.raised),
            ("overlay", s.overlay),
            ("sunken", s.sunken),
            ("subtle", s.subtle),
        ];
        for (sn, bg) in surfaces {
            rep.text(&format!("{name} text.primary/{sn}"), t.text.primary, bg, bar.primary);
            rep.text(&format!("{name} text.secondary/{sn}"), t.text.secondary, bg, bar.secondary);
            rep.text(&format!("{name} text.tertiary/{sn}"), t.text.tertiary, bg, bar.tertiary);
            rep.text(&format!("{name} text.link/{sn}"), t.text.link, bg, bar.readable);
            rep.non_text(&format!("{name} border.focus/{sn}"), t.border.focus, bg, bar.non_text);
        }
        for (sn, bg) in [("base", s.base), ("raised", s.raised), ("overlay", s.overlay)] {
            rep.non_text(&format!("{name} border.strong/{sn}"), t.border.strong, bg, bar.non_text);
            for (ln, layer) in [("hover", t.state.hover), ("active", t.state.active), ("selected", t.state.selected)] {
                let bg = composite(layer, bg);
                rep.text(&format!("{name} text.primary/{ln}@{sn}"), t.text.primary, bg, bar.secondary);
                rep.text(&format!("{name} text.secondary/{ln}@{sn}"), t.text.secondary, bg, bar.readable);
            }
        }
        if t.is_high_contrast() {
            rep.non_text(&format!("{name} border.default/base"), t.border.default, s.base, 3.0);
        } else {
            rep.non_text(&format!("{name} border.default/base"), t.border.default, s.base, 1.15);
            rep.non_text(&format!("{name} border.subtle/base"), t.border.subtle, s.base, 1.08);
        }
        rep.text(&format!("{name} text.on_accent/accent"), t.text.on_accent, t.status.accent.solid, bar.readable);
        let st = t.status;
        rep.check(bar.non_text == t.non_text_min(), format!("{name} non_text_min matches the contract"));
        for (tn, tone) in [
            ("accent", st.accent), ("success", st.success), ("warning", st.warning), ("danger", st.danger),
            ("info", st.info), ("neutral", t.neutral_tone()),
        ] {
            rep.text(&format!("{name} {tn}.on_solid/solid"), tone.on_solid, tone.solid, bar.readable);
            rep.text(&format!("{name} {tn}.text/subtle"), tone.text, tone.subtle, bar.readable);
            // WCAG 1.4.11: a tone's border bounds tinted containers and filled controls.
            rep.non_text(&format!("{name} {tn}.border/base"), tone.border, s.base, bar.non_text);
            rep.non_text(&format!("{name} {tn}.border/subtle"), tone.border, tone.subtle, bar.non_text);
            for (sn, on) in [("canvas", s.canvas), ("base", s.base), ("raised", s.raised), ("overlay", s.overlay)] {
                let filled = ControlColors::solid(&t, tone);
                rep.non_text(&format!("{name} {tn} filled boundary/{sn}"), filled.border, on, bar.non_text);
            }
            for (sn, bg) in [("canvas", s.canvas), ("base", s.base), ("overlay", s.overlay)] {
                rep.text(&format!("{name} {tn}.text/{sn}"), tone.text, bg, bar.readable);
            }
            rep.check(tone.subtle != s.base, format!("{name} {tn}.subtle indistinct from base"));
        }
        let y = t.syntax;
        for (yn, c) in [
            ("plain", y.plain), ("keyword", y.keyword), ("type", y.type_name), ("string", y.string),
            ("comment", y.comment), ("number", y.number), ("function", y.function),
            ("macro", y.macro_name), ("attribute", y.attribute), ("punctuation", y.punctuation),
            ("diff_add", y.diff_add), ("diff_del", y.diff_del),
        ] {
            for (sn, bg) in [("sunken", s.sunken), ("base", s.base)] {
                rep.text(&format!("{name} syntax.{yn}/{sn}"), c, bg, bar.readable);
            }
        }
        let ch = t.charts;
        let ch_bg = ColorRgba::from(ch.bg);
        let ch_surf = ColorRgba::from(ch.surface);
        for (sn, bg) in [("charts.bg", ch_bg), ("charts.surface", ch_surf)] {
            rep.text(&format!("{name} charts.text/{sn}"), ColorRgba::from(ch.text), bg, bar.primary);
            rep.text(&format!("{name} charts.text_muted/{sn}"), ColorRgba::from(ch.text_muted), bg, bar.secondary);
            rep.text(&format!("{name} charts.threshold/{sn}"), ColorRgba::from(ch.threshold), bg, bar.readable);
            rep.non_text(&format!("{name} charts.axis/{sn}"), ColorRgba::from(ch.axis), bg, bar.non_text);
            rep.non_text(&format!("{name} charts.focus/{sn}"), ColorRgba::from(ch.focus), bg, bar.non_text);
            for (si, sc) in ch.series.iter().enumerate() {
                rep.text(&format!("{name} charts.series[{si}]/{sn}"), ColorRgba::from(*sc), bg, bar.readable);
            }
        }
    }
    assert!(rep.0.is_empty(), "{} contrast violations:\n{}", rep.0.len(), rep.0.join("\n"));
}

#[test]
fn surface_elevation_and_state_layers_are_ordered() {
    let lum = relative_luminance;
    for p in Polarity::ALL {
        let t = Theme::preset(p, Skin::Precision);
        let s = t.surface;
        if p == Polarity::Light {
            // Fixed inverted light elevation: tinted canvas under crisp white surfaces.
            assert!(lum(s.canvas) < lum(s.base), "{p:?}: canvas must sit below base");
            assert_eq!(s.base, ColorRgba::WHITE);
            assert_eq!(s.raised, ColorRgba::WHITE);
            assert_eq!(s.overlay, ColorRgba::WHITE);
            assert!(lum(s.sunken) < lum(s.base));
            assert!(t.elevation.overlay.is_some());
        }
        if p == Polarity::Dark {
            assert_eq!(s.canvas, ColorRgba::rgb(0x09, 0x09, 0x0b), "graphite canvas");
            assert_eq!(s.raised, ColorRgba::rgb(0x18, 0x18, 0x1b), "graphite raised");
            assert!(lum(s.canvas) < lum(s.base) && lum(s.base) < lum(s.raised));
            assert!(lum(s.raised) < lum(s.overlay));
            assert!(t.border.subtle.a < 0xff && t.border.default.a < 0xff, "translucent hairlines");
        }
        if t.is_high_contrast() {
            assert!(t.elevation.overlay.is_none(), "{p:?}: high contrast uses borders, not shadows");
        }
        for bg in [s.base, s.raised] {
            let (base_y, hover_y, active_y) = (lum(bg), lum(composite(t.state.hover, bg)), lum(composite(t.state.active, bg)));
            assert!((hover_y - base_y).abs() > 1e-3, "{p:?}: hover must be visible");
            assert!((active_y - base_y).abs() > (hover_y - base_y).abs(), "{p:?}: active stronger than hover");
        }
        assert!(t.scrim.a > 0x40);
        let n = Scale::neutral(p);
        assert_eq!(n.step::<12>(), t.text.primary);
    }
}

/// Checks an accent's every accent-bound role across every `Skin × Polarity` cell.
fn check_accent(rep: &mut Report, name: &str, accent: Accent) {
    for skin in Skin::ALL {
        for p in Polarity::ALL {
            let t = Theme::preset(p, skin).with_accent(accent);
            let bar = if t.is_high_contrast() { &HIGH } else { &STANDARD };
            let tone = t.status.accent;
            rep.text(
                &format!("{name} {p:?}/{skin:?} on_solid/solid"),
                tone.on_solid,
                tone.solid,
                bar.readable,
            );
            rep.text(
                &format!("{name} {p:?}/{skin:?} text/subtle"),
                tone.text,
                tone.subtle,
                bar.readable,
            );
            rep.non_text(
                &format!("{name} {p:?}/{skin:?} border/base"),
                tone.border,
                t.surface.base,
                bar.non_text,
            );
            rep.non_text(
                &format!("{name} {p:?}/{skin:?} border/subtle"),
                tone.border,
                tone.subtle,
                bar.non_text,
            );
            for (sn, bg) in [
                ("canvas", t.surface.canvas),
                ("base", t.surface.base),
                ("overlay", t.surface.overlay),
            ] {
                rep.text(
                    &format!("{name} {p:?}/{skin:?} link/{sn}"),
                    t.text.link,
                    bg,
                    bar.readable,
                );
                rep.non_text(
                    &format!("{name} {p:?}/{skin:?} focus/{sn}"),
                    t.border.focus,
                    bg,
                    bar.non_text,
                );
            }
        }
    }
}

/// Any runtime brand color (`Accent::from_srgb`) yields a contrast-safe accent: real Tailwind-500
/// brand colors, sRGB primaries, and a full hue × chroma × lightness sweep.
#[test]
fn every_runtime_accent_is_contrast_safe_in_every_polarity() {
    let mut rep = Report(Vec::new());
    let srgb = [
        0xef4444, 0xf97316, 0xf59e0b, 0xeab308, 0x84cc16, 0x22c55e, 0x10b981, 0x14b8a6, 0x06b6d4,
        0x0ea5e9, 0x3b82f6, 0x6366f1, 0x8b5cf6, 0xa855f7, 0xd946ef, 0xec4899, 0xf43f5e, 0xff00ff,
        0x00ff00, 0x0000ff, 0xffff00, 0xff0000, 0x000000, 0xffffff, 0x808080,
    ];
    for hex in srgb {
        let c = ColorRgba::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
        check_accent(&mut rep, &format!("#{hex:06x}"), Accent::from_srgb(c));
    }
    for hue in (0..360).step_by(15) {
        for chroma in [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3, 0.37] {
            for li in 0..=14 {
                let l = 0.25 + li as f32 * 0.05;
                check_accent(&mut rep, &format!("oklch({l:.2} {chroma} {hue})"), Accent::new(hue as f32, chroma, l));
            }
        }
    }
    assert!(rep.0.is_empty(), "{} accent violations:\n{}", rep.0.len(), rep.0.join("\n"));
}

/// Non-finite and out-of-range inputs never panic, poison the encode, or collapse saturated
/// colors to gray.
#[test]
fn oklch_and_accent_inputs_are_sanitized() {
    let saturated = Oklch::new(0.63, 0.4, 29.0).to_srgb();
    for c in [0.4, 100.0, 1e6, f32::INFINITY] {
        assert_eq!(Oklch::new(0.63, c, 29.0).to_srgb(), saturated, "chroma {c} caps to the gamut edge");
    }
    assert!(saturated.r > 200 && saturated.g < 80, "saturated red stays red: {saturated:?}");
    let gray = Oklch::new(0.63, 0.0, 29.0).to_srgb();
    assert_eq!(Oklch::new(0.63, f32::NAN, 29.0).to_srgb(), gray);
    assert_eq!(Oklch::new(f32::NAN, 0.1, 29.0).to_srgb(), ColorRgba::BLACK);
    assert_eq!(Oklch::new(0.63, 0.1, f32::NAN).to_srgb(), Oklch::new(0.63, 0.1, 0.0).to_srgb());
    assert_eq!(Oklch::new(2.0, 0.1, 29.0).to_srgb(), ColorRgba::WHITE);

    for (h, c, l) in [(f32::NAN, f32::NAN, f32::NAN), (f32::INFINITY, -1.0, -3.0), (-30.0, 9.0, 7.0)] {
        let a = Accent::new(h, c, l);
        assert!(a.hue.is_finite() && (0.0..360.0).contains(&a.hue), "{a:?}");
        assert!((0.0..=0.4).contains(&a.chroma) && (0.0..=1.0).contains(&a.solid_l), "{a:?}");
        let mut rep = Report(Vec::new());
        check_accent(&mut rep, &format!("{a:?}"), a);
        assert!(rep.0.is_empty(), "{}", rep.0.join("\n"));
    }
    assert_eq!(Accent::new(-30.0, 0.1, 0.5).hue, 330.0);

    // Huge finite hues are reduced in degrees before the radian wrap: black stays black and a
    // chromatic color keeps its chroma (no saturation through NaN or grey collapse).
    for h in [1e15_f32, -1e15, 1e20, -1e20, 1e30, -1e30, f32::MAX, f32::MIN] {
        assert_eq!(Oklch::new(0.0, 0.2, h).to_srgb(), ColorRgba::BLACK, "black at hue {h}");
        let c = Oklch::new(0.63, 0.2, h).to_srgb();
        let spread = c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b);
        assert!(spread > 40, "hue {h} must stay chromatic, got {c:?}");
        assert_eq!(c, Oklch::new(0.63, 0.2, h % 360.0).to_srgb(), "hue {h} ≡ its reduction");
    }
    for h in [-f32::MIN_POSITIVE, -1e-20, -1e-5, -360.0, 360.0, 720.0] {
        let hue = Accent::new(h, 0.2, 0.53).hue;
        assert!((0.0..360.0).contains(&hue), "Accent hue {h} → {hue} must lie in [0, 360)");
    }
}

#[test]
fn presets_are_compile_time_tables_and_tenants_share_one_base_scale() {
    for p in Polarity::ALL {
        let docs = Theme::preset(p, Skin::Precision).with_tenant(TenantBrand::DOCS);
        let studio = Theme::preset(p, Skin::Precision).with_tenant(TenantBrand::STUDIO);
        assert_eq!(Theme::preset(p, Skin::Precision), Theme::build(p, Skin::Precision));
        assert_eq!(Theme::preset(p, Skin::Shadcn), Theme::build(p, Skin::Shadcn));
        assert_eq!(Theme::preset(p, Skin::Editorial), Theme::build(p, Skin::Editorial));
        assert_eq!(Theme::preset(p, Skin::Soft), Theme::build(p, Skin::Soft));
        assert_eq!(docs.surface, studio.surface, "{p:?}: shared neutral base scale");
        assert_eq!(docs.text.primary, studio.text.primary);
        assert_ne!(docs.status.accent.solid, studio.status.accent.solid, "{p:?}: distinct tenant accents");
        let violet = studio.with_accent(Accent::VIOLET);
        assert_ne!(violet.border.focus, studio.border.focus);
        assert_eq!(violet.text.link, violet.status.accent.text);
        assert_eq!(violet.with_accent(Accent::CYAN), studio);
    }
}

#[test]
fn theme_config_follows_os_by_default_and_honors_explicit_overrides() {
    let docs = ThemeConfig::new(Skin::Precision).with_tenant(TenantBrand::DOCS);
    assert_eq!(docs.mode, ThemeMode::System);
    assert!(docs.resolve(Appearance::DARK).is_dark());
    assert!(!docs.resolve(Appearance::LIGHT).is_dark());
    let os_hc = Appearance { scheme: ColorScheme::Dark, contrast: ContrastLevel::High };
    assert_eq!(docs.resolve(os_hc).polarity, Polarity::HighContrastDark);

    let forced = ThemeConfig { mode: ThemeMode::Light, contrast: Some(ContrastLevel::Standard), ..docs };
    assert_eq!(forced.resolve(os_hc).polarity, Polarity::Light);

    let studio = ThemeConfig::new(Skin::Precision)
        .with_tenant(TenantBrand::STUDIO)
        .with_accent(Accent::AMBER)
        .with_density(UiDensity::Compact);
    let t = studio.resolve(Appearance::DARK);
    assert_eq!(t.status.accent, Theme::preset(Polarity::Dark, Skin::Precision).with_accent(Accent::AMBER).status.accent);
    assert!(t.spacing.md < Theme::DARK.spacing.md);
}

#[test]
fn layout_tokens_are_consistent() {
    assert!(Layer::Popover.z() < Layer::Modal.z() && Layer::Modal.z() < Layer::Tooltip.z());
    assert_eq!(Breakpoint::from_width(599.0), Breakpoint::Compact);
    assert_eq!(Breakpoint::from_width(600.0), Breakpoint::Medium);
    assert_eq!(Breakpoint::from_width(1024.0), Breakpoint::Expanded);
    assert_eq!(Breakpoint::Expanded.min_width(), 1024.0);
    let ty = Theme::LIGHT.typography;
    assert_eq!((ty.docs_body.size, ty.docs_body.line_height), (16.0, 1.6));
    assert_eq!((ty.ui.size, ty.label.size), (13.0, 12.0));
    assert_eq!([ty.display_lg.size, ty.display_md.size, ty.display_sm.size], [48.0, 36.0, 28.0]);
    assert!(ty.display_lg.tracking < 0.0);
    let m = Theme::LIGHT.motion;
    assert!((110..=150).contains(&m.fast_ms) && (110..=150).contains(&m.base_ms));
    assert_eq!(m.reduced().base_ms, 0);
    assert!(m.ease_out.evaluate(0.5) > 0.5);
    assert!(m.ease_in_out.evaluate(0.5) > 0.0 && m.ease_in_out.evaluate(0.5) < 1.0);
    let mut drag_spring = nativeview_physics::SpringState::new(0.0, 100.0);
    assert!(!drag_spring.step(&m.drag, 1.0 / 60.0));
    assert!(drag_spring.value > 0.0 && drag_spring.value < 100.0);
}

/// Runtime half of `[INV:ui-state-invariant-border-width]` (the AST guard in
/// `nativeview-arch-invariants` cannot see widths split across `if state { A } else { B }` struct
/// literals): every role paint keeps ONE border width across all non-focus states, per theme.
/// Focus (`focused: true`) is exempt until the layout-neutral `outline` primitive lands (BACKLOG).
#[test]
fn role_paint_border_width_is_identical_in_every_state_including_focus() {
    fn same(name: &str, what: &str, widths: impl IntoIterator<Item = f32>) {
        let w: Vec<f32> = widths.into_iter().collect();
        assert!(
            w.windows(2).all(|p| (p[0] - p[1]).abs() < 1e-6),
            "{name} {what}: border width must not depend on state ([INV:ui-state-invariant-border-width], [INV:ui-focus-ring-outline]), got {w:?}"
        );
    }
    const B: [bool; 2] = [false, true];
    for (name, t) in all_themes() {
        for v in [ButtonVariant::Primary, ButtonVariant::Secondary, ButtonVariant::Ghost, ButtonVariant::Outline, ButtonVariant::Destructive] {
            let mut widths = Vec::new();
            for focused in B {
                for disabled in B {
                    let c = button_colors(&t, v, focused, disabled);
                    widths.push(c.border_width);
                    assert_eq!(c.outline_width > 0.0, focused && !disabled);
                }
            }
            same(&name, &format!("Button::{v:?} focus/disabled"), widths);
        }
        same(
            &name,
            "Tab selected/focus",
            [(false, false), (false, true), (true, false), (true, true)]
                .map(|(s, f)| tab_colors(&t, s, f).border_width),
        );
        same(&name, "Select open/error", [(false, false), (true, false), (false, true), (true, true)].map(|(o, e)| select_colors(&t, o, e).border_width));
        same(
            &name,
            "Checkbox checked/focus",
            [(false, false), (false, true), (true, false), (true, true)]
                .map(|(a, f)| checkbox_colors(&t, a, f).border_width),
        );
        same(
            &name,
            "Switch checked/focus",
            [(false, false), (false, true), (true, false), (true, true)]
                .map(|(c, f)| switch_colors(&t, c, f).0.border_width),
        );
        let mut day = Vec::new();
        for endpoint in B {
            for in_range in B {
                for today in B {
                    for focused in B {
                        for muted in B {
                            let c = calendar_day_colors(&t, endpoint, in_range, today, focused, muted);
                            day.push(c.border_width);
                            assert_eq!(c.outline_width > 0.0, focused);
                        }
                    }
                }
            }
        }
        same(&name, "Calendar day", day);
    }
}

#[test]
fn editorial_skin_resolves_distinct_high_contrast_light_and_dark_tokens_and_serif_stack() {
    let cfg = ThemeConfig::new(Skin::Editorial);
    assert_eq!(cfg.mode, ThemeMode::System);

    let light = cfg.resolve(Appearance::LIGHT);
    let dark = cfg.resolve(Appearance::DARK);

    assert_eq!(light.skin, Skin::Editorial);
    assert_eq!(dark.skin, Skin::Editorial);
    assert!(!light.is_dark());
    assert!(dark.is_dark());

    // Warm Alabaster Light vs Archival Obsidian Dark must be completely distinct across all core roles.
    assert_eq!(light.surface.canvas, ColorRgba::rgb(0xF0, 0xED, 0xE6));
    assert_eq!(light.surface.base, ColorRgba::rgb(0xFF, 0xFE, 0xFB));
    assert_eq!(light.text.primary, ColorRgba::rgb(0x17, 0x16, 0x14));
    assert_eq!(light.status.accent.solid, ColorRgba::rgb(0x17, 0x16, 0x14));
    assert_eq!(light.status.accent.on_solid, ColorRgba::rgb(0xFF, 0xFE, 0xFB));

    assert_eq!(dark.surface.canvas, ColorRgba::rgb(0x0D, 0x0D, 0x0C));
    assert_eq!(dark.surface.base, ColorRgba::rgb(0x14, 0x14, 0x12));
    assert_eq!(dark.surface.raised, ColorRgba::rgb(0x1A, 0x1A, 0x17));
    assert_eq!(dark.text.primary, ColorRgba::rgb(0xF4, 0xF2, 0xEC));
    assert_eq!(dark.status.accent.solid, ColorRgba::rgb(0xE8, 0xE4, 0xDC));

    assert_ne!(light.surface.canvas, dark.surface.canvas);
    assert_ne!(light.surface.base, dark.surface.base);
    assert_ne!(light.text.primary, dark.text.primary);
    assert_ne!(light.border.default, dark.border.default);
    assert_ne!(light.status.accent.solid, Theme::preset(Polarity::Light, Skin::Precision).status.accent.solid);

    // High contrast check in both polarities.
    assert!(wcag_contrast(light.text.primary, light.surface.base) >= 15.0);
    assert!(wcag_contrast(dark.text.primary, dark.surface.base) >= 15.0);
    assert!(wcag_contrast(light.status.accent.on_solid, light.status.accent.solid) >= 15.0);
    assert!(wcag_contrast(dark.status.accent.on_solid, dark.status.accent.solid) >= 12.0);

    // Editorial Serif stack is exposed and preserved across Dynamic Type scaling.
    assert!(FontStack::Serif.css().contains("Iowan Old Style"));
    assert!(FontStack::Serif.css().contains("Georgia"));
    assert!(FontStack::Serif.css().contains("serif"));
    assert_eq!(light.typography.serif_body.family, FontStack::Serif);
    assert_eq!(light.typography.docs_body.family, FontStack::Serif);
    assert_eq!(light.with_text_scale(1.5).typography.serif_body.family, FontStack::Serif);
    assert_eq!(light.with_text_scale(1.5).typography.heading.family, FontStack::Serif);
}
