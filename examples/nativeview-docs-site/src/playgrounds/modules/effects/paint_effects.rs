//! `module-paint-effects`: the patterned background of an empty page.

use nativeview_docs::{DemoPanel, demo_choice, demo_toggle};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_paint_effects::{PatternKind, TypedStylePaintExt};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{View, component, view};

/// What people see before they have a project.
#[component]
pub fn EmptyProjects(pattern: LocalSignal<PatternKind>, fade: LocalSignal<bool>) -> impl View {
    let background = move || {
        let line = use_theme().border.strong;
        let style = TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_left_px(0.0)
            .width_pct(100.0)
            .height_pct(100.0);
        let style = match pattern.get() {
            PatternKind::Grid => style.pattern_grid(24.0, 1.0, line),
            PatternKind::Stripes => style.pattern_stripes(45.0, 12.0, 1.0, line),
            PatternKind::Rings => style.pattern_rings(0.5, 0.0, 20.0, 1.0, line),
            _ => style.pattern_dots(16.0, 1.5, line),
        };
        // Clear at the bottom, behind the text; full at the top.
        if fade.get() { style.mask_fade(0.0, 0.35, 1.0) } else { style }
    };

    view! {
        Node(
            style: move || TypedStyle::col()
                .position_relative()
                .width_pct(100.0)
                .height_px(280.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::FlexEnd)
                .gap(4.0)
                .padding(28.0)
                .radius(12.0)
                .border(1.0, use_theme().border.default)
                .bg(use_theme().surface.base)
                .overflow_clip(),
        ) {
            Node(test_id: "projects-background", style: background)
            Text(
                "No projects yet",
                style: move || TypedStyle::new()
                    .position_relative()
                    .font_size(18.0)
                    .font_weight(600)
                    .color(use_theme().text.primary),
            )
            Text(
                "Projects you create appear here.",
                style: move || TypedStyle::new()
                    .position_relative()
                    .font_size(14.0)
                    .color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("paint_effects.rs"), "demo")
}

#[component]
pub fn ModulePaintEffectsDemo() -> impl View {
    const PATTERNS: [(PatternKind, &str, &str); 4] = [
        (PatternKind::Dots, "dots", "Dots"),
        (PatternKind::Grid, "grid", "Grid"),
        (PatternKind::Stripes, "stripes", "Stripes"),
        (PatternKind::Rings, "rings", "Rings"),
    ];
    let pattern = LocalSignal::new(PatternKind::Dots);
    let fade = LocalSignal::new(true);
    DemoPanel::new("pg-mod-paint-effects-root")
        .control(demo_choice("pg-mod-paint-effects-pattern", "Pattern", &PATTERNS, move || pattern.get(), move |p| pattern.set(p)))
        .control(demo_toggle("pg-mod-paint-effects-fade", "Fade", fade))
        .demo(EmptyProjects::new(pattern, fade))
        .fill()
        .build()
}
