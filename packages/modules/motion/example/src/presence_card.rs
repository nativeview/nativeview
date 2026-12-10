//! `Presence` card of the Motion showcase: a panel mounted and unmounted with a selectable enter /
//! exit preset (toggling it again mid-exit re-enters from wherever the exit is), a keyed chip list
//! whose items enter and exit on their own, and a `PresenceMode` switcher (`Sync` / `Wait` /
//! `PopLayout`) that remounts both demos under the chosen mode.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::projection::LayoutAnimMode;
use nativeview_motion::{
    EnterExitPreset, FadeIn, FadeOut, NodeMotionExt, Presence, PresenceMode, SlideInUp, SlideOutDown, SpringSpec,
    ZoomIn, ZoomOut,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, KeyedRemount, View};

use crate::card_style;

/// Enter / exit preset pairs selectable in the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresencePreset {
    Fade,
    Slide,
    Zoom,
}

impl PresencePreset {
    pub const ALL: [Self; 3] = [Self::Fade, Self::Slide, Self::Zoom];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fade => "Fade",
            Self::Slide => "Slide",
            Self::Zoom => "Zoom",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Fade => "presence-preset-fade",
            Self::Slide => "presence-preset-slide",
            Self::Zoom => "presence-preset-zoom",
        }
    }

    /// Entering and exiting animations of the preset (slower than the defaults so a second
    /// toggle easily lands mid-exit).
    #[must_use]
    pub fn presets(self) -> (EnterExitPreset, EnterExitPreset) {
        match self {
            Self::Fade => (FadeIn::new().duration_ms(320), FadeOut::new().duration_ms(420)),
            Self::Slide => (
                SlideInUp::by(36.0).opacity(0.0).spring(SpringSpec::bouncy()),
                SlideOutDown::by(36.0).opacity(0.0).duration_ms(420),
            ),
            Self::Zoom => (ZoomIn::new().spring(SpringSpec::snappy()), ZoomOut::new().duration_ms(420)),
        }
    }
}

/// Labels and test ids of the three [`PresenceMode`]s.
#[must_use]
pub const fn mode_meta(mode: PresenceMode) -> (&'static str, &'static str) {
    match mode {
        PresenceMode::Sync => ("Sync", "presence-mode-sync"),
        PresenceMode::Wait => ("Wait", "presence-mode-wait"),
        PresenceMode::PopLayout => ("PopLayout", "presence-mode-pop"),
    }
}

const MODES: [PresenceMode; 3] = [PresenceMode::Sync, PresenceMode::Wait, PresenceMode::PopLayout];
const CHIP_COLORS: [ColorRgba; 4] = [
    ColorRgba::rgb(37, 99, 235),
    ColorRgba::rgb(16, 185, 129),
    ColorRgba::rgb(234, 179, 8),
    ColorRgba::rgb(244, 63, 94),
];

fn label(text: &'static str) -> impl View {
    view! {
        Text(text, style: move || TypedStyle::new().color(use_theme().text.on_accent).font_size(12.0))
    }
}

/// Mounted panel or its fallback, swapped by `Presence` under `mode`.
fn panel_demo(mode: PresenceMode, preset: PresencePreset, shown: LocalSignal<bool>) -> AnyView {
    let (enter, exit) = preset.presets();
    let (enter_b, exit_b) = (enter.clone(), exit.clone());
    AnyView::new(view! {
        Node(
            test_id: "presence-panel-slot",
            style: TypedStyle::row().position_relative().align(FlexAlign::Center).gap(8.0).width_px(300.0).height_px(96.0),
        ) {
            {Presence::show(mode, shown, move || view! {
                Node(
                    test_id: "presence-panel",
                    style: TypedStyle::row()
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .width_px(140.0)
                        .height_px(80.0)
                        .radius(12.0)
                        .bg(ColorRgba::rgb(168, 85, 247)),
                    entering: enter.clone(),
                    exiting: exit.clone(),
                ) {
                    {label("Panel")}
                }
            })
            .fallback(move || view! {
                Node(
                    test_id: "presence-placeholder",
                    style: TypedStyle::row()
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .width_px(140.0)
                        .height_px(80.0)
                        .radius(12.0)
                        .bg(ColorRgba::rgb(71, 85, 105)),
                    entering: enter_b.clone(),
                    exiting: exit_b.clone(),
                ) {
                    {label("Hidden")}
                }
            })}
        }
    })
}

/// Keyed chip list: added chips enter, removed chips exit, and the others glide to their new
/// places (at once under `PopLayout`, after the exit otherwise).
fn list_demo(mode: PresenceMode, preset: PresencePreset, items: LocalSignal<Vec<u32>>) -> AnyView {
    let (enter, exit) = preset.presets();
    AnyView::new(view! {
        Node(
            test_id: "presence-list",
            style: TypedStyle::row().position_relative().align(FlexAlign::Center).gap(8.0).width_px(330.0).height_px(96.0),
        ) {
            {Presence::for_keyed(mode, move || items.get(), |&id| id, move |id| {
                let color = CHIP_COLORS[id as usize % CHIP_COLORS.len()];
                view! {
                    Node(
                        test_id: format!("presence-chip-{id}"),
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::Center)
                            .width_px(48.0)
                            .height_px(48.0)
                            .radius(10.0)
                            .bg(color),
                        entering: enter.clone(),
                        exiting: exit.clone(),
                        // Neighbors glide into the space a chip leaves or makes (FLIP).
                        layout_mode: LayoutAnimMode::Bounds,
                    ) {
                        Text(format!("{id}"), style: move || TypedStyle::new().color(use_theme().text.on_accent).font_size(13.0))
                    }
                }
            })}
        }
    })
}

/// Enter / exit demo card.
#[component]
pub fn PresenceCard() -> impl View {
    let mode = LocalSignal::new(PresenceMode::Sync);
    let preset = LocalSignal::new(PresencePreset::Slide);
    let shown = LocalSignal::new(true);
    let items = LocalSignal::new(vec![1u32, 2, 3]);
    let next_id = LocalSignal::new(4u32);

    let mode_buttons: Vec<AnyView> = MODES
        .into_iter()
        .map(|m| {
            let (text, id) = mode_meta(m);
            AnyView::new(view! {
                Button(
                    test_id: id,
                    size: ButtonSize::Sm,
                    variant: move || if mode.get() == m { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    on_press: move |()| mode.set(m),
                ) {
                    Text(text)
                }
            })
        })
        .collect();
    let preset_buttons: Vec<AnyView> = PresencePreset::ALL
        .into_iter()
        .map(|p| {
            AnyView::new(view! {
                Button(
                    test_id: p.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || if preset.get() == p { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    on_press: move |()| preset.set(p),
                ) {
                    Text(p.label())
                }
            })
        })
        .collect();
    let add = move |()| {
        let id = next_id.peek();
        next_id.set(id + 1);
        items.with_mut(|v| v.insert(v.len().min(1), id));
    };
    let remove = move |()| {
        items.with_mut(|v| {
            if !v.is_empty() {
                v.remove(0);
            }
        });
    };

    view! {
        Node(test_id: "presence-card", style: move || card_style().gap(10.0)) {
            Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                {mode_buttons}
                Node(style: TypedStyle::new().width_px(12.0)) {}
                {preset_buttons}
            }
            Node(style: TypedStyle::row().align(FlexAlign::Center).gap(16.0)) {
                {KeyedRemount::new(move || (mode.get(), preset.get()), move |&(m, p)| panel_demo(m, p, shown))}
                {KeyedRemount::new(move || (mode.get(), preset.get()), move |&(m, p)| list_demo(m, p, items))}
            }
            Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                Button(
                    test_id: "presence-toggle",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| shown.set(!shown.peek()),
                ) {
                    Text(move || if shown.get() { "Hide panel" } else { "Show panel" })
                }
                Button(test_id: "presence-add", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: add) {
                    Text("Add chip")
                }
                Button(test_id: "presence-remove", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: remove) {
                    Text("Remove chip")
                }
            }
        }
    }
}
