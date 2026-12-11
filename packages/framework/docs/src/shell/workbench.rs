//! Navbar workbench popover (`docs-workbench-toggle`): color theme (Auto / Light / Dark),
//! platform look, text size, reduced motion, layout inspector, and the site's native run commands.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::projection::LayoutGroup;
use nativeview_reactive::create_effect;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{use_theme, PlatformLook, Theme, ThemeMode};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::primitives::{Popover, TabItem, TabView};
use crate::render::focusable_mod;
use crate::shell::icons;
use crate::state::{use_docs_state, DocsState};
use crate::tokens::{
    above_indicator, control, control_radius, eyebrow, icon, press_ms, quiet_row, row_radius,
    sliding_fill, surface, text, COMPACT_MAX_PX, THEME_ACTIVE_LAYOUT_ID,
};

/// Text-size options as percent (exact equality for the selected tab).
const TEXT_SCALES: [(u16, &str); 4] = [(85, "0.85×"), (100, "1×"), (115, "1.15×"), (130, "1.3×")];

/// `cargo nv run` targets listed for the site's native app: `(label, flags)`.
const NATIVE_TARGETS: [(&str, &str); 4] = [
    ("macOS", "-t macos"),
    ("Skia", "-t macos --shell skia"),
    ("iOS Simulator", "-t ios-sim"),
    ("Android", "-t android"),
];

fn section(label: &'static str, control: impl View + 'static) -> AnyView {
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
            .child(Text(label).style(move || eyebrow(&use_theme())))
            .child(control),
    )
}

/// A labelled `role="switch"` row.
fn switch_row(
    test_id: &'static str,
    label: &'static str,
    on: impl Fn() -> bool + Clone + 'static,
    set: impl Fn(bool) + 'static,
) -> AnyView {
    let (on_aria, on_track, on_thumb, on_press) = (on.clone(), on.clone(), on.clone(), on);
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Switch)
                    .label(label)
                    .checked(move || Some(if on_aria() { AriaTriState::True } else { AriaTriState::False })),
            )
            .with(focusable_mod())
            .style(move || {
                quiet_row(&use_theme())
                    .width_pct(100.0)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(8.0, 6.0)
            })
            .on_press(move |_| set(!on_press()))
            .child(Text(label).style(move || {
                let theme = use_theme();
                text(theme.typography.ui.size, 500, theme.text.primary)
            }))
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let on = on_track();
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(if on { FlexJustify::FlexEnd } else { FlexJustify::FlexStart })
                            .width_px(30.0)
                            .height_px(18.0)
                            .padding(2.0)
                            .radius(999.0)
                            .bg(if on { theme.text.primary } else { theme.state.active })
                            .border(1.0, if on { theme.text.primary } else { theme.border.strong })
                            .transition_all()
                            .duration_ms(press_ms(&theme))
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let fill = if on_thumb() { surface::elevated(&theme) } else { theme.text.secondary };
                        TypedStyle::new().width_px(12.0).height_px(12.0).radius(999.0).bg(fill)
                    })),
            ),
    )
}

/// One copyable `cargo nv run` command row.
fn command_row(state: DocsState, label: &'static str, flags: &'static str, command: String) -> AnyView {
    let key = format!("docs-workbench-run-{}", label.to_ascii_lowercase().replace(' ', "-"));
    let (copied_key, press_key) = (key.clone(), key.clone());
    let copied = move || state.signals.copied_code_key().with(|k| k.as_deref() == Some(copied_key.as_str()));
    let copied_icon = copied.clone();
    AnyView::new(
        Node::new()
            .test_id(key)
            .aria(AriaProps::new().role(AriaRole::Button).label(format!("Copy {label} run command")))
            .with(focusable_mod())
            .style(move || {
                quiet_row(&use_theme())
                    .width_pct(100.0)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding_xy(8.0, 6.0)
            })
            .on_press(move |_| {
                state.copy_code(&press_key, &command);
            })
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(2.0).min_width_px(0.0).flex_shrink(1.0))
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        text(theme.typography.label.size, 600, theme.text.primary)
                    }))
                    .child(Text(flags).style(move || {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 400, theme.text.secondary)
                            .font_family(theme.typography.code.family.css())
                    })),
            )
            .child(Show::new(
                move || copied_icon(),
                || icon(icons::CHECK, 14.0, |t| t.status.success.text),
            ))
            .child(Show::new(
                move || !copied(),
                || icon(icons::COPY, 14.0, |t| t.text.tertiary),
            )),
    )
}

#[component]
fn ThemeModeOption(mode: ThemeMode) -> impl View {
    let state = use_docs_state();
    let (hint, label, glyph) = match mode {
        ThemeMode::System => ("Follow the system theme", "Auto", icons::MONITOR),
        ThemeMode::Light => ("Light theme", "Light", icons::SUN),
        ThemeMode::Dark => ("Dark theme", "Dark", icons::MOON),
    };
    let selected = move || state.theme_mode() == mode;
    let color = move |theme: &Theme| {
        if selected() { theme.text.primary } else { theme.text.secondary }
    };
    Node::new()
        .test_id(format!("docs-theme-mode-{}", mode.as_str()))
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(hint)
                .pressed(move || Some(if selected() { AriaTriState::True } else { AriaTriState::False })),
        )
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            let hover = theme.text.primary;
            let focus = theme.border.focus;
            TypedStyle::new()
                .position_relative()
                .flex_grow(1.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(6.0)
                .padding_xy(8.0, 5.0)
                .radius(row_radius(&theme))
                .cursor(CursorKind::Pointer)
                .color(color(&theme))
                .on_hover_with(|p| p.color(hover))
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
        })
        .on_press(move |_| state.set_theme_mode(mode))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " " | "Space") {
                cx.stop_propagation();
                state.set_theme_mode(mode);
            }
        })
        .child(Show::new(selected, || {
            // Selection reads as a lifted segment; its 1px edge keeps a 3:1 boundary (WCAG 1.4.11).
            sliding_fill(THEME_ACTIVE_LAYOUT_ID, |t| {
                TypedStyle::new()
                    .bg(surface::elevated(t))
                    .border(1.0, t.border.strong)
                    .radius(row_radius(t))
            })
        }))
        .child(Node::new().style(above_indicator(TypedStyle::new().flex_row())).child(icon(glyph, 14.0, move |t| color(t))))
        .child(Text(label).style(move || {
            let theme = use_theme();
            above_indicator(text(theme.typography.label.size, 500, color(&theme)))
        }))
}

#[component]
fn ThemeModeControl() -> impl View {
    LayoutGroup::provide("docs-workbench-theme");
    let options: Vec<AnyView> = ThemeMode::ALL
        .into_iter()
        .map(|mode| AnyView::new(ThemeModeOption::new(mode)))
        .collect();
    Node::new()
        .test_id("docs-theme-mode")
        .aria(AriaProps::new().role(AriaRole::Group).label("Color theme"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .gap(2.0)
                .padding(2.0)
                .radius(control_radius(&theme))
                .bg(surface::sidebar(&theme))
                .border(1.0, theme.border.subtle)
        })
        .children(options)
}

/// Panel offset below the toggle's top edge, and the viewport margin it keeps when clamped.
fn panel(state: DocsState) -> Node {
    let look = TabView::new(
        "docs-workbench-look",
        "Platform look",
        PlatformLook::ALL.into_iter().map(|l| TabItem::new(l, l.label())).collect(),
        move || state.platform_look(),
        move |l| state.set_platform_look(l),
    );
    let scale = TabView::new(
        "docs-workbench-text-scale",
        "Text size",
        TEXT_SCALES.into_iter().map(|(v, label)| TabItem::new(v, label)).collect(),
        move || (state.text_scale() * 100.0).round() as u16,
        move |v| state.set_text_scale(f32::from(v) / 100.0),
    );
    // The inspector switch drives a host overlay, so it exists only where the host has one.
    let has_inspector = state.with_untracked(|s| s.host_services.layout_inspector().is_some());
    let toggles = Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
        .child(switch_row(
            "docs-workbench-reduced-motion",
            "Reduce motion",
            move || state.reduced_motion(),
            move |on| state.set_reduced_motion(on),
        ))
        .child(has_inspector.then(|| {
            switch_row(
                "docs-workbench-inspector",
                "Layout inspector",
                move || state.inspector_open(),
                move |on| state.set_inspector_open(on),
            )
        }));
    let native = state.config().native_package.map(|package| {
        let base = format!("cargo nv run -p {package}");
        let caption = Text(base.clone()).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 400, theme.text.secondary)
                .font_family(theme.typography.code.family.css())
                .padding_xy(8.0, 0.0)
        });
        let rows: Vec<AnyView> = std::iter::once(AnyView::new(caption))
            .chain(NATIVE_TARGETS.into_iter().map(|(label, flags)| command_row(state, label, flags, format!("{base} {flags}"))))
            .collect();
        section("Run natively", Node::new().style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0)).children(rows))
    });
    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
        .child(section("Appearance", ThemeModeControl::new()))
        .child(section("Platform look", look.tab_list()))
        .child(section("Text size", scale.tab_list()))
        .child(toggles)
        .child(native)
}

fn toggle_style(theme: &Theme, open: bool) -> TypedStyle {
    let bg = if open { theme.state.active } else { surface::sidebar(theme) };
    control(theme, bg).width_px(28.0).height_px(28.0).cursor(CursorKind::Pointer)
}

/// Navbar button opening the workbench popover (hidden on compact viewports).
#[component]
pub fn DocsWorkbench() -> impl View {
    let state = use_docs_state();
    // Grows with the text scale so the look tabs never clip.
    let popover = Popover::new("docs-workbench", "Workbench").width(move || 348.0 * state.text_scale().max(1.0));
    let open = popover.open_signal();
    // Turning the layout inspector on hands the page to its picker: close the popover so the next
    // click inspects the page instead of being spent on the click-away layer.
    create_effect(move || {
        if state.inspector_open() {
            open.set(false);
        }
    });
    let trigger = Node::new()
        .style(move || toggle_style(&use_theme(), open.get()))
        .child(icon(icons::SLIDERS, 16.0, |t| t.text.secondary));
    popover.build(trigger, move || panel(state)).show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1))
}
