//! Interactive NativeView UI panel sections for [`super::theme_env_devtools_plugin`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::{
    CanHover, ColorScheme, HasHardwareKeyboard, HighContrast, HostToolkit, Locale, PlatformOs,
    PointerKind, ReactiveTraitStore, ReducedMotion, SafeAreaInsets, ScaleFactor, SizeClass,
    TextScale, UiDensity, ViewportOrientation,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;

use super::{format_hex, ThemeEnvDevToolsHandle, INSPECTED_SEMANTIC_COLORS, SAFE_AREA_PRESETS};
use crate::devtools::kit::{
    dt_badge_reactive, dt_button, dt_chip, dt_kv_reactive, dt_label, dt_row, dt_scroll_pane,
    dt_section, DtPalette,
};
use crate::devtools::PluginUiContext;
use crate::{AnyView, IntoAnyView, Node, Text};

const TEXT_SCALE_PRESETS: [(&str, &str, f32); 5] = [
    ("theme-scale-085", "0.85x", 0.85),
    ("theme-scale-100", "1.0x", 1.0),
    ("theme-scale-125", "1.25x", 1.25),
    ("theme-scale-150", "1.5x", 1.5),
    ("theme-scale-200", "2.0x", 2.0),
];

const LOCALE_PRESETS: [(&str, &str); 6] = [
    ("theme-locale-en-us", "en-US"),
    ("theme-locale-de-de", "de-DE"),
    ("theme-locale-fr-fr", "fr-FR"),
    ("theme-locale-ja-jp", "ja-JP"),
    ("theme-locale-ar-eg", "ar-EG"),
    ("theme-locale-he-il", "he-IL"),
];

const RADIUS_PRESETS: [(&str, &str, f32); 5] = [
    ("theme-radius-0", "0px", 0.0),
    ("theme-radius-4", "4px", 4.0),
    ("theme-radius-8", "8px", 8.0),
    ("theme-radius-12", "12px", 12.0),
    ("theme-radius-16", "16px", 16.0),
];

pub(super) fn build_theme_env_ui(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
) -> AnyView {
    let rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();
    let bump = move || rev.set(rev.get().wrapping_add(1));

    dt_scroll_pane(
        pal,
        vec![
            build_appearance_section(Rc::clone(&handle), ctx, rev, pal, bump),
            build_typography_section(Rc::clone(&handle), ctx, rev, pal, bump),
            build_locale_section(Rc::clone(&handle), ctx, rev, pal, bump),
            build_safe_area_section(Rc::clone(&handle), ctx, rev, pal, bump),
            build_tokens_section(Rc::clone(&handle), ctx, rev, pal, bump),
            build_host_section(handle, ctx, rev, pal),
        ],
    )
    .into_any_view()
}

fn build_appearance_section(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let h_light_a = Rc::clone(&handle);
    let h_light_p = Rc::clone(&handle);
    let h_dark_a = Rc::clone(&handle);
    let h_dark_p = Rc::clone(&handle);
    let h_hc_a = Rc::clone(&handle);
    let h_hc_p = Rc::clone(&handle);
    let h_rm_a = Rc::clone(&handle);
    let h_rm_p = Rc::clone(&handle);

    dt_section(
        "Appearance & Accessibility",
        pal,
        vec![dt_row(vec![
            dt_chip(
                "theme-scheme-light",
                "Light",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    h_light_a.borrow().traits().peek::<ColorScheme>() == ColorScheme::Light
                },
                pal,
                move || {
                    h_light_p.borrow_mut().set_color_scheme(ColorScheme::Light);
                    bump();
                },
            ),
            dt_chip(
                "theme-scheme-dark",
                "Dark",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    h_dark_a.borrow().traits().peek::<ColorScheme>() == ColorScheme::Dark
                },
                pal,
                move || {
                    h_dark_p.borrow_mut().set_color_scheme(ColorScheme::Dark);
                    bump();
                },
            ),
            dt_chip(
                "theme-high-contrast",
                "High Contrast",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    h_hc_a.borrow().traits().peek::<HighContrast>()
                },
                pal,
                move || {
                    let next = !h_hc_p.borrow().traits().peek::<HighContrast>();
                    h_hc_p.borrow_mut().set_high_contrast(next);
                    bump();
                },
            ),
            dt_chip(
                "theme-reduced-motion",
                "Reduced Motion",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    h_rm_a.borrow().traits().peek::<ReducedMotion>()
                },
                pal,
                move || {
                    let next = !h_rm_p.borrow().traits().peek::<ReducedMotion>();
                    h_rm_p.borrow_mut().set_reduced_motion(next);
                    bump();
                },
            ),
        ])],
    )
    .into_any_view()
}

fn build_typography_section(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let scale_chips: Vec<AnyView> = TEXT_SCALE_PRESETS
        .iter()
        .map(|&(tid, label, scale)| {
            let ha = Rc::clone(&handle);
            let hp = Rc::clone(&handle);
            dt_chip(
                tid,
                label,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    (ha.borrow().traits().peek::<TextScale>() - scale).abs() < 0.01
                },
                pal,
                move || {
                    hp.borrow_mut().set_text_scale(scale);
                    bump();
                },
            )
        })
        .collect();

    let density_presets = [
        ("theme-density-compact", "Compact", UiDensity::Compact),
        ("theme-density-comfortable", "Comfortable", UiDensity::Comfortable),
        ("theme-density-spacious", "Spacious", UiDensity::Spacious),
    ];
    let density_chips: Vec<AnyView> = density_presets
        .into_iter()
        .map(|(tid, label, density)| {
            let ha = Rc::clone(&handle);
            let hp = Rc::clone(&handle);
            dt_chip(
                tid,
                label,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    ha.borrow().traits().peek::<UiDensity>() == density
                },
                pal,
                move || {
                    hp.borrow_mut().set_density(density);
                    bump();
                },
            )
        })
        .collect();

    dt_section(
        "Typography & Density",
        pal,
        vec![dt_row(scale_chips), dt_row(density_chips)],
    )
    .into_any_view()
}

fn build_locale_section(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let mut chips: Vec<AnyView> = LOCALE_PRESETS
        .iter()
        .map(|&(tid, tag)| {
            let ha = Rc::clone(&handle);
            let hp = Rc::clone(&handle);
            dt_chip(
                tid,
                tag,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    ha.borrow()
                        .traits()
                        .peek::<Locale>()
                        .as_str()
                        .eq_ignore_ascii_case(tag)
                },
                pal,
                move || {
                    hp.borrow_mut().set_locale(Locale::new(tag));
                    bump();
                },
            )
        })
        .collect();

    let h_dir_t = Rc::clone(&handle);
    let h_dir_c = Rc::clone(&handle);
    chips.push(dt_badge_reactive(
        move || {
            let _ = (rev.get(), ctx.refresh_tick.get());
            if h_dir_t.borrow().traits().peek::<Locale>().is_rtl() {
                "RTL".to_owned()
            } else {
                "LTR".to_owned()
            }
        },
        move || {
            let _ = (rev.get(), ctx.refresh_tick.get());
            let p = pal();
            if h_dir_c.borrow().traits().peek::<Locale>().is_rtl() {
                (p.warn, p.warn_bg)
            } else {
                (p.success, p.success_bg)
            }
        },
    ));

    let h_active = Rc::clone(&handle);
    dt_section(
        "Locale & RTL",
        pal,
        vec![
            dt_row(chips),
            dt_kv_reactive(
                "Active Locale",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    let loc = h_active.borrow().traits().peek::<Locale>();
                    format!(
                        "{} ({})",
                        loc.as_str(),
                        if loc.is_rtl() { "RTL" } else { "LTR" }
                    )
                },
                pal,
            ),
        ],
    )
    .into_any_view()
}

fn build_safe_area_section(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let chips: Vec<AnyView> = SAFE_AREA_PRESETS
        .iter()
        .map(|&(tid, _slug, label, insets)| {
            let ha = Rc::clone(&handle);
            let hp = Rc::clone(&handle);
            dt_chip(
                tid,
                label,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    let cur = ha.borrow().traits().peek::<SafeAreaInsets>();
                    (cur.top - insets.top).abs() < 0.5
                        && (cur.right - insets.right).abs() < 0.5
                        && (cur.bottom - insets.bottom).abs() < 0.5
                        && (cur.left - insets.left).abs() < 0.5
                },
                pal,
                move || {
                    hp.borrow_mut().set_safe_area(insets);
                    bump();
                },
            )
        })
        .collect();

    let h_read = Rc::clone(&handle);
    dt_section(
        "Safe-Area Simulator",
        pal,
        vec![
            dt_row(chips),
            dt_label(
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    let s = h_read.borrow().traits().peek::<SafeAreaInsets>();
                    format!(
                        "Insets: top {:.0}px · right {:.0}px · bottom {:.0}px · left {:.0}px",
                        s.top, s.right, s.bottom, s.left
                    )
                },
                pal,
            ),
        ],
    )
    .into_any_view()
}

fn build_tokens_section(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let mut controls: Vec<AnyView> = RADIUS_PRESETS
        .iter()
        .map(|&(tid, label, radius)| {
            let ha = Rc::clone(&handle);
            let hp = Rc::clone(&handle);
            dt_chip(
                tid,
                label,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    (ha.borrow().theme().base_radius - radius).abs() < 0.01
                },
                pal,
                move || {
                    hp.borrow_mut().set_base_radius(radius);
                    bump();
                },
            )
        })
        .collect();

    let h_reset = Rc::clone(&handle);
    controls.push(dt_button(
        "theme-reset-overrides",
        "Reset Overrides",
        pal,
        move || {
            h_reset.borrow_mut().reset_overrides();
            bump();
        },
    ));

    let mut rows = vec![dt_row(controls)];
    for role in INSPECTED_SEMANTIC_COLORS {
        let h_sw = Rc::clone(&handle);
        let h_hex = Rc::clone(&handle);
        rows.push(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0)
                        .padding_xy(4.0, 2.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(Node::new().style(move || {
                            let _ = (rev.get(), ctx.refresh_tick.get());
                            let p = pal();
                            let c = h_sw.borrow().theme().color(role);
                            TypedStyle::new()
                                .width_px(14.0)
                                .height_px(14.0)
                                .border_radius(3.0)
                                .border_width(1.0)
                                .border_color(p.border)
                                .bg(c)
                        }))
                        .child(
                            Node::new()
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .text_color(p.tag)
                                        .font_size(11.0)
                                        .font_weight(500)
                                })
                                .child(Text(role.as_str())),
                        ),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new().text_color(p.text).font_size(11.0)
                        })
                        .child(Text(move || {
                            let _ = (rev.get(), ctx.refresh_tick.get());
                            format_hex(h_hex.borrow().theme().color(role))
                        })),
                )
                .into_any_view(),
        );
    }

    dt_section("Design Tokens (@theme)", pal, rows).into_any_view()
}

fn build_host_section(
    handle: Rc<RefCell<ThemeEnvDevToolsHandle>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let kv = |label: &'static str, read: fn(&ReactiveTraitStore) -> String| {
        let h = Rc::clone(&handle);
        dt_kv_reactive(
            label,
            move || {
                let _ = (rev.get(), ctx.refresh_tick.get());
                read(h.borrow().traits())
            },
            pal,
        )
    };
    dt_section(
        "Host Environment",
        pal,
        vec![
            kv("PlatformOs", |t| format!("{:?}", t.peek::<PlatformOs>())),
            kv("HostToolkit", |t| format!("{:?}", t.peek::<HostToolkit>())),
            kv("SizeClass", |t| format!("{:?}", t.peek::<SizeClass>())),
            kv("Orientation", |t| {
                format!("{:?}", t.peek::<ViewportOrientation>())
            }),
            kv("ScaleFactor", |t| format!("{:.2}x", t.peek::<ScaleFactor>())),
            kv("PointerKind", |t| format!("{:?}", t.peek::<PointerKind>())),
            kv("CanHover", |t| t.peek::<CanHover>().to_string()),
            kv("HasHardwareKeyboard", |t| {
                t.peek::<HasHardwareKeyboard>().to_string()
            }),
        ],
    )
    .into_any_view()
}
