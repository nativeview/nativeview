//! Zero-remount interactive component workbench ([`WorkbenchPreset`], [`WorkbenchHandle`],
//! [`use_workbench_state`], [`ComponentWorkbench`]) wrapping any story in live reactive
//! `TraitScope` + `ThemeProvider` overrides (Light/Dark, High Contrast, Dynamic Type `TextScale`,
//! `UiDensity`, and `@container` viewport sizing).

use std::rc::Rc;

use nativeview_abi::{ColorRgba, ColorScheme};
use nativeview_interop::traits::{HighContrast, TextScale, TraitOverrides, UiDensity};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Text, TextProp,
    TraitScope, View,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{use_theme, AppBrand, ThemeConfig, ThemeMode, ThemeProvider};

/// Complete reactive preview environment preset for [`ComponentWorkbench`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkbenchPreset {
    /// Preview color scheme (`Light` or `Dark`).
    pub color_scheme: ColorScheme,
    /// Enables WCAG high-contrast theme tokens.
    pub high_contrast: bool,
    /// Dynamic Type text scale multiplier (clamped to `[0.75, 2.5]`).
    pub text_scale: f32,
    /// Preview container width in logical dp (`>= 240.0`).
    pub viewport_width: f32,
    /// Preview container height in logical dp (`>= 200.0`).
    pub viewport_height: f32,
    /// Interactive control density (`Compact`, `Comfortable`, `Touch`).
    pub density: UiDensity,
    /// Design-system brand preset resolved by `ThemeProvider`.
    pub brand: AppBrand,
}

impl WorkbenchPreset {
    /// Desktop light-mode preset (`960 × 640`, `1.0×` text, standard contrast).
    pub const DESKTOP_LIGHT: Self = Self {
        color_scheme: ColorScheme::Light,
        high_contrast: false,
        text_scale: 1.0,
        viewport_width: 960.0,
        viewport_height: 640.0,
        density: UiDensity::Comfortable,
        brand: AppBrand::Default,
    };

    /// Desktop dark-mode preset (`960 × 640`, `1.0×` text, standard contrast).
    pub const DESKTOP_DARK: Self = Self {
        color_scheme: ColorScheme::Dark,
        high_contrast: false,
        text_scale: 1.0,
        viewport_width: 960.0,
        viewport_height: 640.0,
        density: UiDensity::Comfortable,
        brand: AppBrand::Default,
    };

    /// Compact mobile preset (`390 × 844`, `1.0×` text, touch density).
    pub const MOBILE_COMPACT: Self = Self {
        color_scheme: ColorScheme::Light,
        high_contrast: false,
        text_scale: 1.0,
        viewport_width: 390.0,
        viewport_height: 844.0,
        density: UiDensity::Spacious,
        brand: AppBrand::Default,
    };

    /// Accessibility audit preset (`390 × 844`, high contrast, `1.75×` Dynamic Type).
    pub const A11Y_HIGH_CONTRAST_LARGE: Self = Self {
        color_scheme: ColorScheme::Dark,
        high_contrast: true,
        text_scale: 1.75,
        viewport_width: 390.0,
        viewport_height: 844.0,
        density: UiDensity::Spacious,
        brand: AppBrand::Default,
    };

    /// Returns a sanitized copy with finite clamped `text_scale` and viewport bounds.
    #[inline]
    pub fn sanitized(mut self) -> Self {
        self.text_scale = if self.text_scale.is_finite() {
            self.text_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        self.viewport_width = if self.viewport_width.is_finite() {
            self.viewport_width.clamp(240.0, 3840.0)
        } else {
            960.0
        };
        self.viewport_height = if self.viewport_height.is_finite() {
            self.viewport_height.clamp(200.0, 2160.0)
        } else {
            640.0
        };
        self
    }

    /// Converts this preset into scoped [`TraitOverrides`] for [`TraitScope`].
    #[inline]
    pub fn to_trait_overrides(self) -> TraitOverrides {
        let s = self.sanitized();
        TraitOverrides::new()
            .with::<ColorScheme>(s.color_scheme)
            .with::<HighContrast>(s.high_contrast)
            .with::<TextScale>(s.text_scale)
            .with::<UiDensity>(s.density)
            .with_container_size(s.viewport_width, s.viewport_height)
    }

    /// Converts this preset into a [`ThemeConfig`] for [`ThemeProvider`].
    #[inline]
    pub fn to_theme_config(self) -> ThemeConfig {
        let mut cfg = ThemeConfig::new(self.brand);
        cfg.mode = match self.color_scheme {
            ColorScheme::Dark => ThemeMode::Dark,
            _ => ThemeMode::Light,
        };
        cfg.density = self.density;
        cfg
    }
}

impl Default for WorkbenchPreset {
    #[inline]
    fn default() -> Self {
        Self::DESKTOP_LIGHT
    }
}

/// `Copy` reactive handle driving a [`ComponentWorkbench`] without remounting the previewed story.
#[derive(Clone, Copy)]
pub struct WorkbenchHandle {
    preset: LocalSignal<WorkbenchPreset>,
}

impl PartialEq for WorkbenchHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.preset == other.preset
    }
}

impl Eq for WorkbenchHandle {}

/// Allocates a [`WorkbenchHandle`] in the current reactive scope initialized to `initial`.
#[inline]
pub fn use_workbench_state(initial: WorkbenchPreset) -> WorkbenchHandle {
    WorkbenchHandle {
        preset: LocalSignal::new(initial.sanitized()),
    }
}

impl WorkbenchHandle {
    /// Reads the active [`WorkbenchPreset`] reactively.
    #[inline]
    pub fn preset(&self) -> WorkbenchPreset {
        self.preset.get()
    }

    /// Replaces the active [`WorkbenchPreset`] (sanitized, no-op if unchanged).
    #[inline]
    pub fn set_preset(&self, next: WorkbenchPreset) {
        self.preset.set_if_changed(next.sanitized());
    }

    /// Toggles between `ColorScheme::Light` and `ColorScheme::Dark`.
    #[inline]
    pub fn toggle_color_scheme(&self) {
        let mut cur = self.preset.with_untracked(|p| *p);
        cur.color_scheme = match cur.color_scheme {
            ColorScheme::Dark => ColorScheme::Light,
            _ => ColorScheme::Dark,
        };
        self.preset.set_if_changed(cur);
    }

    /// Toggles high-contrast mode.
    #[inline]
    pub fn toggle_high_contrast(&self) {
        let mut cur = self.preset.with_untracked(|p| *p);
        cur.high_contrast = !cur.high_contrast;
        self.preset.set_if_changed(cur);
    }

    /// Updates Dynamic Type `text_scale` (clamped to `[0.75, 2.5]`).
    #[inline]
    pub fn set_text_scale(&self, scale: f32) {
        let mut cur = self.preset.with_untracked(|p| *p);
        cur.text_scale = scale;
        self.preset.set_if_changed(cur.sanitized());
    }

    /// Updates preview viewport dimensions (clamped to `[240..=3840] × [200..=2160]`).
    #[inline]
    pub fn set_viewport(&self, width: f32, height: f32) {
        let mut cur = self.preset.with_untracked(|p| *p);
        cur.viewport_width = width;
        cur.viewport_height = height;
        self.preset.set_if_changed(cur.sanitized());
    }
}

fn workbench_toggle_chip(
    id: Option<String>,
    label: &'static str,
    pressed: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let pressed = Rc::new(pressed);
    let pressed_aria = Rc::clone(&pressed);
    let pressed_style = Rc::clone(&pressed);

    let mut btn = Node::new()
        .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
            Some(if pressed_aria() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_press(move |_| on_press())
        .style(move || {
            let theme = use_theme();
            let active = pressed_style();
            let bg = if active {
                theme.status.accent.subtle
            } else {
                theme.surface.subtle
            };
            let fg = if active {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            with_pressable_states(
                TypedStyle::new()
                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                    .cursor(CursorKind::Pointer)
                    .surface(TypedSurfaceStyle {
                        background: bg,
                        border_width: 1.0,
                        border_color: if active {
                            theme.border.strong
                        } else {
                            theme.border.subtle
                        },
                        border_radius: theme.radius.sm,
                        opacity: 1.0,
                        box_shadow: None,
                    })
                    .color(fg)
                    .font_size(theme.typography.label.size)
                    .font_weight(theme.typography.label.weight),
                &theme,
                bg,
                false,
            )
        })
        .child(Text(label));
    if let Some(tid) = id {
        btn = btn.test_id(tid);
    }
    AnyView::new(btn)
}

/// Interactive component workbench hosting a live story inside reactive [`TraitScope`] and
/// [`ThemeProvider`] presets (Light/Dark, High Contrast, Dynamic Type, and Viewport framing) with
/// **zero story remounts** across preset changes.
#[component]
pub fn ComponentWorkbench(
    workbench: WorkbenchHandle,
    #[prop(default = "Component Workbench")] title: TextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let title = title.into_copy();
    let nv_style = nv_style.into_copy();
    let test_id = test_id.into_copy();
    let base_id = untrack(|| test_id.get().map(|t| t.as_ref().to_owned()));

    let chip_id = |suffix: &str| base_id.as_ref().map(|b| format!("{b}-{suffix}"));

    let toolbar = Node::new()
        .aria(AriaProps::new().role(AriaRole::Group).label("Workbench environment controls"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .gap(theme.spacing.xs)
                .padding(theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.raised,
                    border_width: 1.0,
                    border_color: theme.border.subtle,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .color(theme.text.primary)
                        .font_size(theme.typography.label.size)
                        .font_weight(theme.typography.label.weight)
                })
                .child(Text(move || title.get())),
        )
        .child(workbench_toggle_chip(
            chip_id("dark"),
            "Dark",
            move || matches!(workbench.preset().color_scheme, ColorScheme::Dark),
            move || workbench.toggle_color_scheme(),
        ))
        .child(workbench_toggle_chip(
            chip_id("hc"),
            "High Contrast",
            move || workbench.preset().high_contrast,
            move || workbench.toggle_high_contrast(),
        ))
        .child(workbench_toggle_chip(
            chip_id("scale-150"),
            "1.5x Text",
            move || workbench.preset().text_scale >= 1.5,
            move || {
                let next = if workbench.preset().text_scale >= 1.5 { 1.0 } else { 1.5 };
                workbench.set_text_scale(next);
            },
        ))
        .child(workbench_toggle_chip(
            chip_id("mobile"),
            "Mobile 390",
            move || workbench.preset().viewport_width <= 420.0,
            move || {
                if workbench.preset().viewport_width <= 420.0 {
                    workbench.set_viewport(960.0, 640.0);
                } else {
                    workbench.set_viewport(390.0, 844.0);
                }
            },
        ));

    let preview_frame = Node::new()
        .style(move || {
            let preset = workbench.preset();
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_px(preset.viewport_width)
                .min_height_px(200.0)
                .container_inline_size()
                .padding(theme.spacing.md)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.lg,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .child(children);

    let scoped_preview = TraitScope::new(
        move || workbench.preset().to_trait_overrides(),
        ThemeProvider::builder()
            .config(move || Some(workbench.preset().to_theme_config()))
            .children(preview_frame)
            .build(),
    );

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.sm)
                .width_pct(100.0)
                .surface(TypedSurfaceStyle {
                    background: ColorRgba::TRANSPARENT,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: 0.0,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(toolbar)
        .child(scoped_preview)
}
