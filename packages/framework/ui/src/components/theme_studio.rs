//! Interactive `tweakcn`-style [`ThemeStudio`] component for live OKLCH theme editing,
//! WCAG 2.1 / APCA contrast verification, isolated [`UiProvider`] preview, and instant
//! [`ThemePresetCode`] / Rust / `nativeview.toml` export.

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, AnyView, Node, Text, View};

use crate::components::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, Switch};
use crate::provider::UiProvider;
use crate::recipes::StylePreset;
use crate::theme::{
    apca_contrast, wcag_contrast, Accent, PresentationPresetKey, ThemeMode, ThemePresetCode,
};

const RADIUS_STEPS: &[u8] = &[0, 4, 8, 12, 16];

/// Interactive `tweakcn`-style visual theme editor and live contrast/code-export studio.
#[component]
pub fn ThemeStudio(
    #[prop(default)] initial: ThemePresetCode,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<ThemePresetCode>>,
) -> impl View {
    let state = LocalSignal::new(initial);
    let preview_switch = LocalSignal::new(true);

    let update = move |f: &dyn Fn(&mut ThemePresetCode)| {
        let next = state.with_mut(|cfg| {
            f(cfg);
            *cfg
        });
        if let Some(cb) = on_change {
            let _ = cb.try_call(next);
        }
    };

    let preset_buttons = {
        let mut row = Node::new().class(tw!("flex-row flex-wrap gap-2"));
        for p in StylePreset::ALL {
            row = row.child(
                Button::builder()
                    .variant(move || {
                        if state.get().preset == p {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    })
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.preset = p)))
                    .children(AnyView::new(Text(p.label())))
                    .build(),
            );
        }
        row
    };

    let mode_buttons = {
        let mut row = Node::new().class(tw!("flex-row gap-2"));
        for m in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System] {
            row = row.child(
                Button::builder()
                    .variant(move || {
                        if state.get().mode == m {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    })
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.mode = m)))
                    .children(AnyView::new(Text(m.label())))
                    .build(),
            );
        }
        row
    };

    let radius_buttons = {
        let mut row = Node::new().class(tw!("flex-row gap-2"));
        for &r in RADIUS_STEPS {
            row = row.child(
                Button::builder()
                    .variant(move || {
                        if state.get().radius_px == r {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    })
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.radius_px = r)))
                    .children(AnyView::new(Text(format!("{r}px"))))
                    .build(),
            );
        }
        row
    };

    let accent_buttons = {
        let swatches: &[(&str, Option<Accent>)] = &[
            ("Default", None),
            ("Cobalt", Some(Accent::COBALT)),
            ("Cyan", Some(Accent::CYAN)),
            ("Indigo", Some(Accent::INDIGO)),
            ("Emerald", Some(Accent::from_srgb(ColorRgba::rgb(0x10, 0xb9, 0x81)))),
            ("Rose", Some(Accent::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48)))),
        ];
        let mut row = Node::new().class(tw!("flex-row flex-wrap gap-2"));
        for &(label, acc) in swatches {
            row = row.child(
                Button::builder()
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.accent = acc)))
                    .children(AnyView::new(Text(label)))
                    .build(),
            );
        }
        row
    };

    let density_buttons = {
        let items: &[(&str, UiDensity)] = &[
            ("Compact", UiDensity::Compact),
            ("Comfortable", UiDensity::Comfortable),
            ("Spacious", UiDensity::Spacious),
        ];
        let mut row = Node::new().class(tw!("flex-row gap-2"));
        for &(label, den) in items {
            row = row.child(
                Button::builder()
                    .variant(move || {
                        if state.get().density == den {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    })
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.density = den)))
                    .children(AnyView::new(Text(label)))
                    .build(),
            );
        }
        row
    };

    let presentation_buttons = {
        let items: &[(&str, PresentationPresetKey)] = &[
            ("Custom", PresentationPresetKey::Custom),
            ("Adaptive", PresentationPresetKey::Adaptive),
            ("NativePopup", PresentationPresetKey::NativePopup),
            ("Native", PresentationPresetKey::Native),
        ];
        let mut row = Node::new().class(tw!("flex-row flex-wrap gap-2"));
        for &(label, key) in items {
            row = row.child(
                Button::builder()
                    .variant(move || {
                        if state.get().presentation == key {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    })
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.presentation = key)))
                    .children(AnyView::new(Text(label)))
                    .build(),
            );
        }
        row
    };

    let contrast_readout = Text(move || {
        let cfg = state.get();
        let dark = cfg.mode == ThemeMode::Dark;
        let t = cfg.to_theme(dark);
        let text_wcag = wcag_contrast(t.text.primary, t.surface.base);
        let accent_wcag = wcag_contrast(t.status.accent.on_solid, t.status.accent.solid);
        let text_apca = apca_contrast(t.text.primary, t.surface.base).abs();
        format!(
            "Contrast — Body WCAG {text_wcag:.1}:1 (APCA Lc {text_apca:.0}) · Accent WCAG {accent_wcag:.1}:1"
        )
    })
    .class(tw!("text-xs text-muted-foreground"));

    let preview_pane = UiProvider::builder()
        .preset(move || state.get().preset)
        .mode(move || state.get().mode)
        .accent(move || state.get().accent)
        .density(move || Some(state.get().density))
        .theme_override(move || Some(state.get().to_theme_override()))
        .presentation(move || Some(state.get().to_presentation_policy()))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col gap-4 rounded-lg border border-border bg-background p-5"))
                .child(
                    Card::builder()
                        .class(tw!("p-4 gap-3"))
                        .children(AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-3"))
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row items-center justify-between gap-2"))
                                        .child(
                                            Text("Live Theme Preview")
                                                .class(tw!("text-base font-semibold text-foreground")),
                                        )
                                        .child(
                                            Badge::builder()
                                                .label(move || state.get().preset.label())
                                                .variant(BadgeVariant::Accent)
                                                .build(),
                                        ),
                                )
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row items-center justify-between gap-3"))
                                        .child(
                                            Text("Enable adaptive presentation")
                                                .class(tw!("text-sm text-muted-foreground")),
                                        )
                                        .child(
                                            Switch::builder()
                                                .checked(preview_switch)
                                                .label("Enable adaptive presentation")
                                                .on_change(Callback::new(move |next| {
                                                    preview_switch.set(next);
                                                }))
                                                .build(),
                                        ),
                                )
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row gap-2"))
                                        .child(
                                            Button::builder()
                                                .variant(ButtonVariant::Primary)
                                                .size(ButtonSize::Sm)
                                                .children(AnyView::new(Text("Primary")))
                                                .build(),
                                        )
                                        .child(
                                            Button::builder()
                                                .variant(ButtonVariant::Secondary)
                                                .size(ButtonSize::Sm)
                                                .children(AnyView::new(Text("Secondary")))
                                                .build(),
                                        )
                                        .child(
                                            Button::builder()
                                                .variant(ButtonVariant::Ghost)
                                                .size(ButtonSize::Sm)
                                                .children(AnyView::new(Text("Ghost")))
                                                .build(),
                                        ),
                                ),
                        ))
                        .build(),
                ),
        ))
        .build();

    Node::new()
        .data_slot("theme-studio")
        .class(tw!("flex-col gap-5 p-4"))
        .child(
            Node::new()
                .class(tw!("flex-col gap-3"))
                .child(Text("Preset").class(tw!("text-xs font-semibold text-muted-foreground")))
                .child(preset_buttons)
                .child(Text("Appearance").class(tw!("text-xs font-semibold text-muted-foreground")))
                .child(mode_buttons)
                .child(Text("Radius").class(tw!("text-xs font-semibold text-muted-foreground")))
                .child(radius_buttons)
                .child(Text("Accent").class(tw!("text-xs font-semibold text-muted-foreground")))
                .child(accent_buttons)
                .child(Text("Density").class(tw!("text-xs font-semibold text-muted-foreground")))
                .child(density_buttons)
                .child(Text("Presentation").class(tw!("text-xs font-semibold text-muted-foreground")))
                .child(presentation_buttons)
                .child(contrast_readout),
        )
        .child(preview_pane)
        .child(
            Node::new()
                .class(tw!("flex-col gap-1 rounded-md border border-border bg-surface p-3"))
                .child(
                    Text(move || format!("Preset code: {}", state.get().encode()))
                        .class(tw!("text-xs font-mono text-foreground")),
                )
                .child(
                    Text(move || state.get().to_toml_snippet())
                        .class(tw!("text-xs font-mono text-muted-foreground")),
                ),
        )
}
