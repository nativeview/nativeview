//! Interactive `tweakcn`-style [`ThemeStudio`] component for live OKLCH theme editing,
//! WCAG 2.1 / APCA contrast verification, isolated [`UiProvider`] preview, and instant
//! [`ThemePresetCode`] / Rust / `nativeview.toml` export.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel};
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{tw, SemanticColor};
use nativeview_tables::tables::AriaTriState;
use nativeview_view::{component, AnyView, ChildrenFn, Node, OptTextProp, Text, View};

use crate::components::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, Switch, TabList, TabPanel,
    TabTrigger, TabsRoot,
};
use crate::provider::UiProvider;
use crate::recipes::StylePreset;
use crate::theme::{
    apca_contrast, use_system_appearance, wcag_contrast, Accent, PresentationPresetKey, ThemeMode,
    ThemePresetCode,
};

const RADIUS_STEPS: &[u8] = &[0, 4, 8, 12, 16];

const ACCENT_SWATCHES: [(&str, &str, Option<Accent>); 6] = [
    ("Default", "default", None),
    ("Cobalt", "cobalt", Some(Accent::COBALT)),
    ("Cyan", "cyan", Some(Accent::CYAN)),
    ("Indigo", "indigo", Some(Accent::INDIGO)),
    ("Emerald", "emerald", Some(Accent::from_srgb(ColorRgba::rgb(0x10, 0xb9, 0x81)))),
    ("Rose", "rose", Some(Accent::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48)))),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportTab {
    Code,
    Rust,
    Toml,
}

impl ExportTab {
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Code, "code", "nv1:... Code"),
        (Self::Rust, "rust", "Rust UiProvider"),
        (Self::Toml, "toml", "nativeview.toml"),
    ];

    const fn key(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(_, key, _)| *key == raw)
            .map(|(tab, _, _)| tab)
    }

    fn render(self, cfg: &ThemePresetCode) -> String {
        match self {
            Self::Code => cfg.encode(),
            Self::Rust => cfg.to_rust_snippet(),
            Self::Toml => cfg.to_toml_snippet(),
        }
    }
}

#[inline]
const fn toggle_variant(active: bool) -> ButtonVariant {
    if active {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Outline
    }
}

#[inline]
const fn toggle_pressed(active: bool) -> Option<AriaTriState> {
    Some(if active {
        AriaTriState::True
    } else {
        AriaTriState::False
    })
}

fn accents_match(a: Option<Accent>, b: Option<Accent>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            let dh = (x.hue - y.hue).rem_euclid(360.0);
            let hue_close = dh.is_finite() && dh.min(360.0 - dh) <= 0.6;
            hue_close
                && (x.chroma - y.chroma).abs() <= 0.0015
                && (x.solid_l - y.solid_l).abs() <= 0.015
        }
        _ => false,
    }
}

/// Interactive `tweakcn`-style visual theme editor and live contrast/code-export studio.
#[component]
pub fn ThemeStudio(
    #[prop(default)] initial: ThemePresetCode,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<ThemePresetCode>>,
    #[prop(optional, strip_option, into)] on_copy: Option<Callback<String>>,
) -> impl View {
    let state = LocalSignal::new(initial);
    let preview_switch = LocalSignal::new(true);
    let export_tab = LocalSignal::new(ExportTab::Code);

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
                    .variant(move || toggle_variant(state.get().preset == p))
                    .aria_pressed(move || toggle_pressed(state.get().preset == p))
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
                    .variant(move || toggle_variant(state.get().mode == m))
                    .aria_pressed(move || toggle_pressed(state.get().mode == m))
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
                    .variant(move || toggle_variant(state.get().radius_px == r))
                    .aria_pressed(move || toggle_pressed(state.get().radius_px == r))
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| update(&|c| c.radius_px = r)))
                    .children(AnyView::new(Text(format!("{r}px"))))
                    .build(),
            );
        }
        row
    };

    let accent_buttons = {
        let mut row = Node::new().class(tw!("flex-row flex-wrap gap-2"));
        for &(label, slug, acc) in &ACCENT_SWATCHES {
            row = row.child(
                Button::builder()
                    .test_id(format!("theme-studio-accent-{slug}"))
                    .variant(move || toggle_variant(accents_match(state.get().accent, acc)))
                    .aria_pressed(move || toggle_pressed(accents_match(state.get().accent, acc)))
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
                    .variant(move || toggle_variant(state.get().density == den))
                    .aria_pressed(move || toggle_pressed(state.get().density == den))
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
                    .variant(move || toggle_variant(state.get().presentation == key))
                    .aria_pressed(move || toggle_pressed(state.get().presentation == key))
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
        let appearance = use_system_appearance();
        let effective_preset = if appearance.contrast == ContrastLevel::High {
            StylePreset::HighContrast
        } else {
            cfg.preset
        };
        let dark = matches!(cfg.mode.resolve(appearance.scheme), ColorScheme::Dark);
        let tv = effective_preset.theme_values_with(dark, cfg.accent, Some(cfg.density));
        let fg = tv.color(SemanticColor::Foreground);
        let bg = tv.color(SemanticColor::Surface);
        let primary = tv.color(SemanticColor::Primary);
        let on_primary = tv.color(SemanticColor::PrimaryForeground);
        let text_wcag = wcag_contrast(fg, bg);
        let primary_wcag = wcag_contrast(on_primary, primary);
        let text_apca = apca_contrast(fg, bg).abs();
        format!(
            "Contrast — Body WCAG {text_wcag:.1}:1 (APCA Lc {text_apca:.0}) · Primary WCAG {primary_wcag:.1}:1"
        )
    })
    .test_id("theme-studio-contrast")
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
                                                .accessibility_label("Enable adaptive presentation")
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
        .child({
            let make_trigger = |key: &'static str, label: &'static str| {
                TabTrigger::builder()
                    .value(key)
                    .test_id(format!("theme-studio-export-tab-{key}"))
                    .children(AnyView::new(Text(label)))
                    .build()
            };
            let triggers = AnyView::new((
                make_trigger("code", "nv1:... Code"),
                make_trigger("rust", "Rust UiProvider"),
                make_trigger("toml", "nativeview.toml"),
            ));
            let mut header = Node::new()
                .class(tw!("w-full flex-row flex-wrap items-center justify-between gap-2"))
                .child(
                    TabList::builder()
                        .test_id("theme-studio-export-tablist")
                        .accessibility_label("Export format")
                        .class(tw!("w-auto flex-1 min-w-0 flex-wrap gap-1"))
                        .children(triggers)
                        .build(),
                );
            if let Some(copy_cb) = on_copy {
                header = header.child(
                    Button::builder()
                        .test_id("theme-studio-export-copy")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .class(tw!("shrink-0"))
                        .on_press(Callback::new(move |()| {
                            let snippet = export_tab.get().render(&state.get());
                            let _ = copy_cb.try_call(snippet);
                        }))
                        .children(AnyView::new(Text("Copy")))
                        .build(),
                );
            }
            let mut panels = Node::new()
                .class(tw!("flex-col gap-2"))
                .child(header);
            for (tab, key, _) in ExportTab::ALL {
                panels = panels.child(
                    TabPanel::builder()
                        .value(key)
                        .test_id(format!("theme-studio-export-panel-{key}"))
                        .children(ChildrenFn::new(move || {
                            AnyView::new(
                                Text(move || tab.render(&state.get()))
                                    .class(tw!("text-xs font-mono text-foreground")),
                            )
                        }))
                        .build(),
                );
            }
            Node::new()
                .class(tw!("flex-col gap-2 rounded-md border border-border bg-surface p-3"))
                .child(
                    TabsRoot::builder()
                        .value(OptTextProp::Derived(Box::new(move || {
                            Some(Cow::Borrowed(export_tab.get().key()))
                        })))
                        .on_change(Callback::new(move |next: String| {
                            if let Some(tab) = ExportTab::parse(&next) {
                                export_tab.set(tab);
                            }
                        }))
                        .children(AnyView::new(panels))
                        .build(),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_interop::traits::TraitOverrides;
    use nativeview_store::NodeId;
    use nativeview_tables::tables::{Accessibility, AriaRole, TextContent};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{ReactiveSurface, TraitScope};

    fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
        surface.store().find_by_test_id(tid)
    }

    fn collect_text(surface: &ReactiveSurface, id: NodeId) -> String {
        let store = surface.store();
        let mut out = String::new();
        if let Some(tc) = store.try_row::<TextContent>(id) {
            out.push_str(tc.text());
        }
        for &cid in store.children(id) {
            out.push_str(&collect_text(surface, cid));
        }
        out
    }

    fn press_test_id(
        surface: &mut ReactiveSurface,
        headless: &mut HeadlessBackend,
        tid: &str,
        frame: u64,
    ) {
        let id = find_by_test_id(surface, tid).expect("test_id present");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, TimestampUs(frame * 16_000), 8.0, 8.0);
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(frame), headless).unwrap();
    }

    #[test]
    fn theme_studio_highlights_active_accent_swatch_and_switches_export_tabs_with_copy() {
        let changed: Rc<RefCell<Vec<ThemePresetCode>>> = Rc::new(RefCell::new(Vec::new()));
        let copied: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let changed_c = Rc::clone(&changed);
        let copied_c = Rc::clone(&copied);

        let initial = ThemePresetCode {
            preset: StylePreset::Shadcn,
            mode: ThemeMode::Dark,
            density: UiDensity::Compact,
            radius_px: 12,
            accent: None,
            presentation: PresentationPresetKey::Adaptive,
        };

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            ThemeStudio::builder()
                .initial(initial)
                .on_change(Callback::new(move |cfg| changed_c.borrow_mut().push(cfg)))
                .on_copy(Callback::new(move |text| copied_c.borrow_mut().push(text)))
                .build()
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let default_btn = find_by_test_id(&surface, "theme-studio-accent-default").unwrap();
        let rose_btn = find_by_test_id(&surface, "theme-studio-accent-rose").unwrap();
        assert_eq!(
            surface.store().try_row::<Accessibility>(default_btn).unwrap().pressed(),
            Some(AriaTriState::True)
        );
        assert_eq!(
            surface.store().try_row::<Accessibility>(rose_btn).unwrap().pressed(),
            Some(AriaTriState::False)
        );

        // WAI-ARIA: every direct child of role="tablist" must be a role="tab" trigger.
        let tablist_id = find_by_test_id(&surface, "theme-studio-export-tablist").unwrap();
        let tab_children = surface.store().children(tablist_id);
        assert_eq!(tab_children.len(), 3);
        for &cid in tab_children {
            assert_eq!(
                surface.store().try_row::<Accessibility>(cid).and_then(|a| a.role()),
                Some(AriaRole::Tab)
            );
        }

        // Selecting Rose highlights the Rose swatch, clears Default, and notifies on_change.
        press_test_id(&mut surface, &mut headless, "theme-studio-accent-rose", 2);
        assert_eq!(
            surface.store().try_row::<Accessibility>(default_btn).unwrap().pressed(),
            Some(AriaTriState::False)
        );
        assert_eq!(
            surface.store().try_row::<Accessibility>(rose_btn).unwrap().pressed(),
            Some(AriaTriState::True)
        );
        let latest = *changed.borrow().last().expect("on_change fired");
        assert!(latest.accent.is_some());

        // Default export tab is `nv1:...` code; Copy returns the encoded code.
        let code_panel = find_by_test_id(&surface, "theme-studio-export-panel-code").unwrap();
        assert_eq!(collect_text(&surface, code_panel), latest.encode());
        press_test_id(&mut surface, &mut headless, "theme-studio-export-copy", 3);
        assert_eq!(copied.borrow().last().map(String::as_str), Some(latest.encode().as_str()));

        // Switch to Rust UiProvider tab and copy lossless snippet.
        press_test_id(&mut surface, &mut headless, "theme-studio-export-tab-rust", 4);
        let rust_panel = find_by_test_id(&surface, "theme-studio-export-panel-rust").unwrap();
        assert_eq!(collect_text(&surface, rust_panel), latest.to_rust_snippet());
        press_test_id(&mut surface, &mut headless, "theme-studio-export-copy", 5);
        assert_eq!(
            copied.borrow().last().map(String::as_str),
            Some(latest.to_rust_snippet().as_str())
        );

        // Switch to nativeview.toml tab and copy TOML snippet.
        press_test_id(&mut surface, &mut headless, "theme-studio-export-tab-toml", 6);
        let toml_panel = find_by_test_id(&surface, "theme-studio-export-panel-toml").unwrap();
        assert_eq!(collect_text(&surface, toml_panel), latest.to_toml_snippet());
        press_test_id(&mut surface, &mut headless, "theme-studio-export-copy", 7);
        assert_eq!(
            copied.borrow().last().map(String::as_str),
            Some(latest.to_toml_snippet().as_str())
        );
    }

    #[test]
    fn theme_studio_contrast_readout_resolves_system_mode_against_os_scheme() {
        let render_readout = |scheme: ColorScheme, mode: ThemeMode| -> String {
            let cfg = ThemePresetCode {
                preset: StylePreset::Soft,
                mode,
                ..ThemePresetCode::default()
            };
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                TraitScope::new(
                    TraitOverrides::single::<ColorScheme>(scheme),
                    ThemeStudio::builder().initial(cfg).build(),
                )
            });
            let mut headless = HeadlessBackend::new();
            surface.commit_to(FrameId(1), &mut headless).unwrap();
            let id = find_by_test_id(&surface, "theme-studio-contrast").unwrap();
            collect_text(&surface, id)
        };

        let sys_dark = render_readout(ColorScheme::Dark, ThemeMode::System);
        let explicit_dark = render_readout(ColorScheme::Light, ThemeMode::Dark);
        let sys_light = render_readout(ColorScheme::Light, ThemeMode::System);
        let explicit_light = render_readout(ColorScheme::Dark, ThemeMode::Light);

        assert_eq!(sys_dark, explicit_dark, "System mode on dark OS must match Dark contrast readout");
        assert_eq!(sys_light, explicit_light, "System mode on light OS must match Light contrast readout");
        assert_ne!(sys_dark, sys_light, "Light and Dark readouts should differ for Soft preset");
        assert!(sys_dark.contains("Primary WCAG"));

        // Verify hue wrap-around matching and non-finite guard in accents_match.
        assert!(accents_match(
            Some(Accent::new(359.8, 0.18, 0.53)),
            Some(Accent::new(0.2, 0.18, 0.53))
        ));
        assert!(!accents_match(
            Some(Accent { hue: f32::NAN, chroma: 0.18, solid_l: 0.53 }),
            Some(Accent::new(0.0, 0.18, 0.53))
        ));
    }
}
