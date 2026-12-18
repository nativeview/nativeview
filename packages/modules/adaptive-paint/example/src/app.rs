//! Interactive `view!` showcase UI exercising `nativeview-adaptive-paint`:
//! `AdaptiveColor::{system, system_with_fallbacks, pair, pair_with_tone, fixed}`,
//! `TypedStyleAdaptiveExt`, `AdaptiveNodeExt`, standalone `adaptive_{bg,color,border_color}`
//! modifiers, all 6 `SemanticTone` variants, and live `NodeStore` sparse-row telemetry.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptiveNodeExt, SemanticTone, SystemColor, TypedStyleAdaptiveExt,
    adaptive_bg, adaptive_border_color, adaptive_color, default_system_fallbacks,
};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::FlexWrap;
use nativeview_view::{AnyView, Node, Text, View, component, view};

use crate::state::{
    BRAND_DARK_BG, BRAND_DARK_BORDER, BRAND_DARK_FG, BRAND_LIGHT_BG, BRAND_LIGHT_BORDER,
    BRAND_LIGHT_FG, ColorScheme, SchemeShowcase, FIXED_CARD_BG, FIXED_CARD_BORDER, FIXED_CARD_FG,
    FIXED_CARD_MUTED, PrecedenceTier, SANDBOX_FIXED_BG, SANDBOX_FIXED_BORDER, SWATCH_ROLES,
    StoreAudit, TONE_PRESETS, contrasting_label, format_hex, preview_pair, preview_pair_default,
    preview_system, run_store_audit, semantic_tone_name, system_color_name, tone_preset,
};

/// Root canvas `data-testid`.
pub const CANVAS_TEST_ID: &str = "adaptive-paint-canvas";
/// Interactive 3-tier precedence sandbox card `data-testid`.
pub const SANDBOX_CARD_TEST_ID: &str = "precedence-sandbox-card";
/// Custom Light/Dark brand pair card `data-testid`.
pub const BRAND_CARD_TEST_ID: &str = "brand-pair-card";
/// Fixed RGBA control card `data-testid` (zero `AdaptivePaint` rows).
pub const FIXED_CARD_TEST_ID: &str = "fixed-rgba-card";

/// Default backdrop used when cropping desktop CPU-Skia frames in Light mode.
pub const LIGHT_CANVAS_BACKDROP: ColorRgba = ColorRgba::rgb(248, 250, 252);

fn sys_text_style(size: f32, weight: u16, role: SystemColor, scheme: ColorScheme) -> TypedStyle {
    TypedStyle::new()
        .font_size(size)
        .font_weight(weight)
        .color_adaptive(preview_system(role, scheme))
}

fn brand_fg_style(size: f32, weight: u16, scheme: ColorScheme) -> TypedStyle {
    TypedStyle::new()
        .font_size(size)
        .font_weight(weight)
        .color_adaptive(preview_pair_default(BRAND_LIGHT_FG, BRAND_DARK_FG, scheme))
}

fn pill_button(
    test_id: &'static str,
    label: &'static str,
    is_active: impl Fn() -> bool + 'static,
    scheme: LocalSignal<ColorScheme>,
    on_press: impl Fn() + 'static,
) -> AnyView {
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .style(move || {
                let s = scheme.get();
                let (bg, fg, border) = if is_active() {
                    (
                        preview_system(SystemColor::Accent, s),
                        preview_system(SystemColor::OnAccent, s),
                        preview_system(SystemColor::Accent, s),
                    )
                } else {
                    (
                        preview_system(SystemColor::SurfaceSubtle, s),
                        preview_system(SystemColor::LabelPrimary, s),
                        preview_system(SystemColor::BorderSubtle, s),
                    )
                };
                TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .padding_xy(10.0, 5.0)
                    .radius(7.0)
                    .cursor(CursorKind::Pointer)
                    .bg_adaptive(bg)
                    .color_adaptive(fg)
                    .border_adaptive(1.0, border)
                    .font_size(11.0)
                    .font_weight(600)
            })
            .on_press(move |_ev| on_press())
            .child(Text(label)),
    )
}

fn build_header(scheme: LocalSignal<ColorScheme>) -> AnyView {
    let light_btn = pill_button(
        ColorScheme::Light.test_id(),
        "Light",
        move || scheme.get() == ColorScheme::Light,
        scheme,
        move || scheme.set(ColorScheme::Light),
    );
    let dark_btn = pill_button(
        ColorScheme::Dark.test_id(),
        "Dark",
        move || scheme.get() == ColorScheme::Dark,
        scheme,
        move || scheme.set(ColorScheme::Dark),
    );
    let toggle_btn = Node::new()
        .test_id("scheme-toggle-btn")
        .style(move || {
            let s = scheme.get();
            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_xy(12.0, 5.0)
                .radius(7.0)
                .cursor(CursorKind::Pointer)
                .bg_adaptive(preview_system(SystemColor::SurfaceElevated, s))
                .color_adaptive(preview_system(SystemColor::LabelPrimary, s))
                .border_adaptive(1.0, preview_system(SystemColor::BorderStrong, s))
                .font_size(11.0)
                .font_weight(600)
        })
        .on_press(move |_ev| scheme.set(scheme.peek().toggle()))
        .child(Text(move || format!("Switch to {}", scheme.get().toggle().label())));

    let title = Text("Adaptive Paint Showcase")
        .style(TypedStyle::new().font_size(20.0).font_weight(700))
        .color_adaptive(move || preview_system(SystemColor::LabelPrimary, scheme.get()));
    let subtitle = Text("nv.adaptive_paint · 16 B sparse table · 3-tier precedence")
        .style(TypedStyle::new().font_size(12.0))
        .color_adaptive(move || preview_system(SystemColor::LabelSecondary, scheme.get()));

    AnyView::new(view! {
        Node(
            style: TypedStyle::row()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(12.0),
        ) {
            Node(style: TypedStyle::col().gap(2.0)) {
                {title}
                {subtitle}
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(6.0)) {
                {light_btn}
                {dark_btn}
                {toggle_btn}
            }
        }
    })
}

fn build_telemetry_strip(scheme: LocalSignal<ColorScheme>, audit: Memo<StoreAudit>) -> AnyView {
    AnyView::new(view! {
        Node(
            test_id: "telemetry-strip",
            style: move || {
                let s = scheme.get();
                TypedStyle::row()
                    .width_pct(100.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(12.0)
                    .padding_xy(14.0, 9.0)
                    .radius(10.0)
                    .bg_adaptive(preview_system(SystemColor::SurfaceElevated, s))
                    .border_adaptive(1.0, preview_system(SystemColor::BorderSubtle, s))
            },
        ) {
            Text(
                move || format!("Scheme: {}", scheme.get().label()),
                test_id: "telemetry-scheme",
                style: move || sys_text_style(11.0, 700, SystemColor::Accent, scheme.get()),
            )
            Text(
                move || {
                    audit.with(|a| {
                        format!(
                            "Sparse rows: {} / {} ({} B · {} B/row)",
                            a.adaptive_rows, a.total_nodes, a.total_adaptive_bytes, a.row_bytes
                        )
                    })
                },
                test_id: "telemetry-rows",
                style: move || sys_text_style(11.0, 600, SystemColor::LabelPrimary, scheme.get()),
            )
            Text(
                move || {
                    audit.with(|a| format!("Fixed card rows: {}", usize::from(a.fixed_node_has_row)))
                },
                test_id: "telemetry-fixed-proof",
                style: move || sys_text_style(11.0, 600, SystemColor::Success, scheme.get()),
            )
            Text(
                move || {
                    audit.with(|a| {
                        format!(
                            "Active {} (L {} · D {})",
                            format_hex(a.sandbox_active),
                            format_hex(a.sandbox_light),
                            format_hex(a.sandbox_dark),
                        )
                    })
                },
                test_id: "telemetry-resolved",
                style: move || sys_text_style(11.0, 500, SystemColor::LabelSecondary, scheme.get()),
            )
        }
    })
}

fn build_sandbox_card(
    scheme: LocalSignal<ColorScheme>,
    tier: LocalSignal<PrecedenceTier>,
    selected_role: LocalSignal<SystemColor>,
    selected_tone: LocalSignal<SemanticTone>,
    audit: Memo<StoreAudit>,
) -> AnyView {
    let tier_buttons: Vec<AnyView> = PrecedenceTier::ALL
        .into_iter()
        .map(|item| {
            pill_button(
                item.test_id(),
                item.short_label(),
                move || tier.get() == item,
                scheme,
                move || tier.set(item),
            )
        })
        .collect();

    let tone_buttons: Vec<AnyView> = TONE_PRESETS
        .into_iter()
        .map(|preset| {
            let tone = preset.tone;
            pill_button(
                preset.test_id,
                preset.label,
                move || selected_tone.get() == tone,
                scheme,
                move || {
                    selected_tone.set(tone);
                    if tier.peek() == PrecedenceTier::FixedRgba {
                        tier.set(PrecedenceTier::CustomPair);
                    }
                },
            )
        })
        .collect();

    let sandbox_fg = move || audit.with(|a| contrasting_label(a.sandbox_active));

    let sandbox_card = Node::new()
        .test_id(SANDBOX_CARD_TEST_ID)
        .style(
            TypedStyle::col()
                .flex_grow(1.0)
                .gap(9.0)
                .padding(14.0)
                .radius(12.0)
                .border_width(1.5),
        )
        .bg_adaptive(move || {
            let s = scheme.get();
            match tier.get() {
                PrecedenceTier::SystemRole => preview_system(selected_role.get(), s),
                PrecedenceTier::CustomPair => {
                    let p = tone_preset(selected_tone.get());
                    preview_pair(p.light_bg, p.dark_bg, p.tone, s)
                }
                PrecedenceTier::FixedRgba => AdaptiveColor::fixed(SANDBOX_FIXED_BG),
            }
        })
        .border_color_adaptive(move || {
            let s = scheme.get();
            match tier.get() {
                PrecedenceTier::SystemRole => preview_system(SystemColor::BorderStrong, s),
                PrecedenceTier::CustomPair => {
                    let p = tone_preset(selected_tone.get());
                    preview_pair_default(p.light_border, p.dark_border, s)
                }
                PrecedenceTier::FixedRgba => AdaptiveColor::fixed(SANDBOX_FIXED_BORDER),
            }
        })
        .child(view! {
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    "3-Tier Precedence Sandbox",
                    style: move || TypedStyle::new().font_size(14.0).font_weight(700).color(sandbox_fg()),
                )
                Text(
                    move || tier.get().rule_label(),
                    test_id: "sandbox-tier-label",
                    style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(sandbox_fg()),
                )
            }
        })
        .child(view! {
            Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                {tier_buttons}
            }
        })
        .child(view! {
            Node(style: TypedStyle::col().gap(4.0)) {
                Text(
                    "SemanticTone (Tier 2 custom Light/Dark pairs)",
                    style: move || TypedStyle::new().font_size(10.0).font_weight(600).color(sandbox_fg()),
                )
                Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(5.0)) {
                    {tone_buttons}
                }
            }
        })
        .child(view! {
            Node(
                test_id: "sandbox-inspector-box",
                style: move || {
                    let s = scheme.get();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .gap(3.0)
                        .padding_xy(10.0, 8.0)
                        .radius(8.0)
                        .bg_adaptive(preview_system(SystemColor::SurfaceElevated, s))
                        .border_adaptive(1.0, preview_system(SystemColor::BorderSubtle, s))
                },
            ) {
                Text(
                    move || {
                        audit.with(|a| {
                            let row_status = if a.sandbox_has_row {
                                "ATTACHED (16 B)"
                            } else {
                                "DETACHED (0 B)"
                            };
                            format!(
                                "bg_system: {} · bg_tone: {} · row: {}",
                                system_color_name(a.sandbox_bg_system),
                                semantic_tone_name(a.sandbox_bg_tone),
                                row_status,
                            )
                        })
                    },
                    test_id: "sandbox-row-fields",
                    style: move || sys_text_style(11.0, 600, SystemColor::LabelPrimary, scheme.get()),
                )
                Text(
                    move || {
                        audit.with(|a| {
                            let dark_str =
                                a.sandbox_dark_bg.map_or_else(|| "None".to_owned(), format_hex);
                            format!(
                                "dark_bg: {} · Light: {} · Dark: {} · Resolved: {}",
                                dark_str,
                                format_hex(a.sandbox_light),
                                format_hex(a.sandbox_dark),
                                format_hex(a.sandbox_active),
                            )
                        })
                    },
                    test_id: "sandbox-row-hex",
                    style: move || sys_text_style(11.0, 500, SystemColor::LabelSecondary, scheme.get()),
                )
            }
        });

    AnyView::new(sandbox_card)
}

fn build_brand_card(
    scheme: LocalSignal<ColorScheme>,
    selected_tone: LocalSignal<SemanticTone>,
) -> AnyView {
    let badge = Node::new()
        .style(TypedStyle::row().padding_xy(8.0, 3.0).radius(6.0).border_width(1.0))
        .with(adaptive_bg(move || preview_system(SystemColor::AccentSubtle, scheme.get())))
        .with(adaptive_border_color(move || preview_system(SystemColor::Accent, scheme.get())))
        .child(
            Text("Tier 2 · Custom Pair")
                .style(TypedStyle::new().font_size(10.0).font_weight(700))
                .with(adaptive_color(move || preview_system(SystemColor::Accent, scheme.get()))),
        );

    AnyView::new(view! {
        Node(
            test_id: BRAND_CARD_TEST_ID,
            style: move || {
                let s = scheme.get();
                TypedStyle::col()
                    .width_px(214.0)
                    .align_items(FlexAlign::FlexStart)
                    .gap(8.0)
                    .padding(14.0)
                    .radius(12.0)
                    .bg_adaptive(preview_pair(BRAND_LIGHT_BG, BRAND_DARK_BG, selected_tone.get(), s))
                    .color_adaptive(preview_pair_default(BRAND_LIGHT_FG, BRAND_DARK_FG, s))
                    .border_adaptive(1.5, preview_pair_default(BRAND_LIGHT_BORDER, BRAND_DARK_BORDER, s))
            },
        ) {
            {badge}
            Text(
                "Custom Brand Pair",
                test_id: "brand-card-title",
                style: move || brand_fg_style(14.0, 700, scheme.get()),
            )
            Text(
                "AdaptiveColor::pair_with_tone writes Light to Visual and Dark into sparse AdaptivePaint.",
                style: move || brand_fg_style(11.0, 400, scheme.get()).line_height_ratio(1.35),
            )
            Text(
                move || format!("Tone: {} · Row: 16 B", semantic_tone_name(selected_tone.get())),
                test_id: "brand-tone-readout",
                style: move || brand_fg_style(11.0, 600, scheme.get()),
            )
            Text(
                format!("L {} · D {}", format_hex(BRAND_LIGHT_BG), format_hex(BRAND_DARK_BG)),
                style: move || brand_fg_style(10.0, 500, scheme.get()),
            )
        }
    })
}

fn build_fixed_card() -> AnyView {
    let fixed_badge = Node::new()
        .style(
            TypedStyle::row()
                .padding_xy(8.0, 3.0)
                .radius(6.0)
                .bg_adaptive(AdaptiveColor::fixed(ColorRgba::rgb(120, 53, 15)))
                .border_adaptive(1.0, AdaptiveColor::fixed(FIXED_CARD_BORDER)),
        )
        .child(Text("Tier 3 · Fixed RGBA").style(
            TypedStyle::new()
                .font_size(10.0)
                .font_weight(700)
                .color_adaptive(AdaptiveColor::fixed(ColorRgba::rgb(254, 243, 199))),
        ));

    AnyView::new(view! {
        Node(
            test_id: FIXED_CARD_TEST_ID,
            style: TypedStyle::col()
                .width_px(214.0)
                .align_items(FlexAlign::FlexStart)
                .gap(8.0)
                .padding(14.0)
                .radius(12.0)
                .bg_adaptive(AdaptiveColor::fixed(FIXED_CARD_BG))
                .color_adaptive(AdaptiveColor::fixed(FIXED_CARD_FG))
                .border_adaptive(1.5, AdaptiveColor::fixed(FIXED_CARD_BORDER)),
        ) {
            {fixed_badge}
            Text(
                "Fixed RGBA Control",
                test_id: "fixed-card-title",
                style: TypedStyle::new()
                    .font_size(14.0)
                    .font_weight(700)
                    .color_adaptive(AdaptiveColor::fixed(FIXED_CARD_FG)),
            )
            Text(
                "Uses AdaptiveColor::fixed(...). Allocates 0 AdaptivePaint rows and never shifts across Light & Dark.",
                style: TypedStyle::new()
                    .font_size(11.0)
                    .line_height_ratio(1.35)
                    .color_adaptive(AdaptiveColor::fixed(FIXED_CARD_MUTED)),
            )
            Text(
                "AdaptivePaint row: NONE (0 B)",
                test_id: "fixed-card-proof",
                style: TypedStyle::new()
                    .font_size(11.0)
                    .font_weight(700)
                    .color_adaptive(AdaptiveColor::fixed(FIXED_CARD_BORDER)),
            )
            Text(
                format!("BG {} · Border {}", format_hex(FIXED_CARD_BG), format_hex(FIXED_CARD_BORDER)),
                style: TypedStyle::new()
                    .font_size(10.0)
                    .color_adaptive(AdaptiveColor::fixed(FIXED_CARD_MUTED)),
            )
        }
    })
}

fn build_swatch_gallery(
    scheme: LocalSignal<ColorScheme>,
    tier: LocalSignal<PrecedenceTier>,
    selected_role: LocalSignal<SystemColor>,
) -> AnyView {
    let cards: Vec<AnyView> = SWATCH_ROLES
        .into_iter()
        .map(|swatch| {
            let (light_fb, dark_fb) = default_system_fallbacks(swatch.role);
            let hex_pair = format!("{} -> {}", format_hex(light_fb), format_hex(dark_fb));

            let chip = Node::new()
                .test_id(swatch.chip_test_id)
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .height_px(36.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .radius(7.0)
                        .border_width(1.0),
                )
                .with(adaptive_bg(move || preview_system(swatch.role, scheme.get())))
                .with(adaptive_border_color(move || {
                    preview_system(SystemColor::BorderSubtle, scheme.get())
                }))
                .child(Text(swatch.group).style(move || {
                    let active_bg = match scheme.get() {
                        ColorScheme::Light => light_fb,
                        ColorScheme::Dark => dark_fb,
                    };
                    TypedStyle::new()
                        .font_size(10.0)
                        .font_weight(700)
                        .color(contrasting_label(active_bg))
                }));

            AnyView::new(
                Node::new()
                    .test_id(swatch.card_test_id)
                    .style(move || {
                        let s = scheme.get();
                        let selected = tier.get() == PrecedenceTier::SystemRole
                            && selected_role.get() == swatch.role;
                        let border_role = if selected {
                            SystemColor::Accent
                        } else {
                            SystemColor::BorderSubtle
                        };
                        TypedStyle::col()
                            .width_px(168.0)
                            .gap(6.0)
                            .padding(10.0)
                            .radius(10.0)
                            .cursor(CursorKind::Pointer)
                            .bg_adaptive(preview_system(SystemColor::SurfaceBase, s))
                            .border_adaptive(
                                if selected { 1.5 } else { 1.0 },
                                preview_system(border_role, s),
                            )
                    })
                    .on_press(move |_ev| {
                        selected_role.set(swatch.role);
                        tier.set(PrecedenceTier::SystemRole);
                    })
                    .child(chip)
                    .child(Text(swatch.name).style(move || {
                        sys_text_style(11.0, 700, SystemColor::LabelPrimary, scheme.get())
                    }))
                    .child(Text(hex_pair).style(move || {
                        sys_text_style(10.0, 400, SystemColor::LabelSecondary, scheme.get())
                    })),
            )
        })
        .collect();

    AnyView::new(view! {
        Node(test_id: "swatch-gallery", style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween),
            ) {
                Text(
                    "SystemColor Role Gallery (click a swatch to inspect in Tier 1)",
                    style: move || sys_text_style(12.0, 700, SystemColor::LabelPrimary, scheme.get()),
                )
                Text(
                    "10 semantic OS roles · default_system_fallbacks()",
                    style: move || sys_text_style(11.0, 400, SystemColor::LabelSecondary, scheme.get()),
                )
            }
            Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(10.0)) {
                {cards}
            }
        }
    })
}

/// Root interactive `view!` component for the standalone `nativeview-adaptive-paint` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let scheme = LocalSignal::new(ColorScheme::Light);
    let tier = LocalSignal::new(PrecedenceTier::SystemRole);
    let selected_role = LocalSignal::new(SystemColor::SurfaceElevated);
    let selected_tone = LocalSignal::new(SemanticTone::Accent);
    let audit = Memo::new(move || {
        run_store_audit(tier.get(), selected_role.get(), selected_tone.get(), scheme.get())
    });

    let header = build_header(scheme);
    let telemetry = build_telemetry_strip(scheme, audit);
    let sandbox = build_sandbox_card(scheme, tier, selected_role, selected_tone, audit);
    let brand_card = build_brand_card(scheme, selected_tone);
    let fixed_card = build_fixed_card();
    let gallery = build_swatch_gallery(scheme, tier, selected_role);

    view! {
        Node(
            test_id: CANVAS_TEST_ID,
            style: move || {
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .gap(12.0)
                    .padding_xy(20.0, 16.0)
                    .bg_adaptive(preview_system(SystemColor::SurfaceCanvas, scheme.get()))
            },
        ) {
            {header}
            {telemetry}
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .align_items(FlexAlign::Stretch)
                    .gap(12.0),
            ) {
                {sandbox}
                {brand_card}
                {fixed_card}
            }
            {gallery}
        }
    }
}
